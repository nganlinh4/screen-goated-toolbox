//! Consequential checkpoints for routes that carry no confirmation field.
//!
//! Pointer tools (vision, coordinate, mark and cursor clicks) and arbitrary
//! page script cannot carry the user's answer. A pointer that resolves to a
//! consequential browser control is refused and recorded in the same ledger
//! the semantic `act` route consults, so the model is directed to ask the user
//! and then use the confirmable action. Native surfaces expose no
//! language-neutral consequential metadata, so they raise no checkpoint here.

use serde_json::{Value, json};

use super::super::controller::checkpoint::ConsequentialEffect;
use super::super::controller::probe_point_risk;
use super::super::controller::world::SurfaceIdentity;
use super::super::uia;
use super::Brain;

impl Brain {
    fn checkpoint_turn(&self) -> u64 {
        self.current_turn_id.unwrap_or_default()
    }

    /// Check a CDP pointer location (CSS pixels of the top-level viewport) on
    /// the exact source document right before input dispatch.
    pub(super) fn browser_point_checkpoint(
        &mut self,
        tab_id: i64,
        document_id: &str,
        css: (f64, f64),
        route: &'static str,
    ) -> Result<(), Value> {
        let probe = probe_point_risk(tab_id, Some(css))
            .map_err(|error| probe_unavailable(route, &error.to_string()))?;
        if probe.document_id != document_id {
            return Err(stale_document(route));
        }
        match probe.hit {
            Some(hit) => {
                let effect = ConsequentialEffect::pointer_click(tab_id, document_id, &hit, route);
                let turn = self.checkpoint_turn();
                Err(self.consequential.refuse(&effect, turn))
            }
            None => Ok(()),
        }
    }

    /// Check an OS-level pointer click at a physical screen point aimed at
    /// `surface` (the frame the point was taken from; the model-visible source
    /// frame when `None`). Only a browser surface carries consequential
    /// metadata; when the page has a consequential control and the point
    /// cannot be placed in its viewport, the click is refused, not guessed.
    pub(super) fn screen_point_checkpoint(
        &mut self,
        surface: Option<SurfaceIdentity>,
        screen: (i32, i32),
        route: &'static str,
    ) -> Result<(), Value> {
        let surface = surface.or_else(|| {
            self.source_frame
                .as_ref()
                .map(|source| source.surface.clone())
        });
        let Some(SurfaceIdentity::Browser {
            tab_id,
            document_id,
            ..
        }) = surface
        else {
            return Ok(());
        };
        let probe = probe_point_risk(tab_id, None)
            .map_err(|error| probe_unavailable(route, &error.to_string()))?;
        if probe.document_id != document_id {
            return Err(stale_document(route));
        }
        if !probe.any_risk {
            return Ok(());
        }
        let css = uia::document_rect_at(screen.0, screen.1)
            .ok()
            .flatten()
            .and_then(|document| {
                uia::screen_to_css(
                    screen,
                    document,
                    probe.device_pixel_ratio,
                    probe.viewport_css,
                )
            });
        match css {
            Some(css) => self.browser_point_checkpoint(tab_id, &document_id, css, route),
            None => Err(unplaced_point(route)),
        }
    }

    /// Check each physical screen point of a multi-point gesture (such as a drag)
    /// against the same consequential-control gate before dispatching input.
    pub(super) fn screen_points_checkpoint(
        &mut self,
        points: &[(i32, i32)],
        route: &'static str,
    ) -> Result<(), Value> {
        for &point in points {
            self.screen_point_checkpoint(None, point, route)?;
        }
        Ok(())
    }

    /// Gate a direct-input tool before dispatch: `click_here` is a pointer
    /// click at the live cursor; typed text and key chords are raw keys.
    pub(super) fn direct_input_checkpoint(&mut self, tool: &'static str) -> Result<(), Value> {
        if tool != "click_here" {
            return self.source_tab_checkpoint();
        }
        let mut cursor = windows::Win32::Foundation::POINT::default();
        // SAFETY: GetCursorPos writes only to the provided POINT.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor) }
            .map_err(|error| probe_unavailable(tool, &error.to_string()))?;
        self.screen_point_checkpoint(None, (cursor.x, cursor.y), tool)
    }

    /// Page script and raw keyboard input cannot be bound to one control; they
    /// wait while a consequential control on their tab awaits the user's reply.
    pub(super) fn tab_checkpoint(&self, tab_id: Option<i64>) -> Result<(), Value> {
        match self
            .consequential
            .pending_on_tab(tab_id, self.checkpoint_turn())
        {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }

    /// The tab-level hold for raw keys aimed at the model-visible source frame.
    pub(super) fn source_tab_checkpoint(&self) -> Result<(), Value> {
        match self.source_frame.as_ref().map(|source| &source.surface) {
            Some(SurfaceIdentity::Browser { tab_id, .. }) => self.tab_checkpoint(Some(*tab_id)),
            _ => Ok(()),
        }
    }
}

fn refusal(code: &str, route: &str, error: String, instruction: &str) -> Value {
    json!({
        "ok": false,
        "code": code,
        "stage": "consequential_checkpoint",
        "route": route,
        "error": error,
        "instruction": instruction,
        "effect_may_have_occurred": false,
        "effect_verified": false,
        "executed": false,
    })
}

fn probe_unavailable(route: &str, error: &str) -> Value {
    refusal(
        "ERR_CONSEQUENTIAL_CHECKPOINT_UNAVAILABLE",
        route,
        format!("could not check the pointer target before input: {error}"),
        "No input was sent. Observe again, then retry or use act on the indexed control.",
    )
}

fn stale_document(route: &str) -> Value {
    refusal(
        "ERR_STALE_FRAME_SURFACE",
        route,
        "the page changed after the frame this pointer was aimed at".to_string(),
        "No input was sent. Look at the current page and aim again.",
    )
}

fn unplaced_point(route: &str) -> Value {
    refusal(
        "ERR_CONSEQUENTIAL_POINTER_UNPLACED",
        route,
        "this page has a consequential control and the screen point could not be placed in its viewport"
            .to_string(),
        "No input was sent. Use observe and act on the indexed control, or click_target, so the host can identify what the click would commit.",
    )
}

#[cfg(test)]
mod tests {
    use super::super::super::controller::checkpoint::test_pointer_effect;
    use super::super::super::controller::world::BrowserWindowIdentity;
    use super::super::super::session::View;
    use super::super::FrameSource;
    use super::*;

    fn source(surface: SurfaceIdentity) -> FrameSource {
        FrameSource {
            frame_id: 1,
            view: View {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            },
            surface,
        }
    }

    fn browser(tab_id: i64) -> FrameSource {
        source(SurfaceIdentity::Browser {
            tab_id,
            document_id: "doc-1".into(),
            window: BrowserWindowIdentity {
                browser_window_id: 2,
                hwnd: 3,
                pid: 4,
                generation: 5,
            },
        })
    }

    #[test]
    fn native_surfaces_raise_no_pointer_checkpoint() {
        let mut brain = Brain::new(None);
        let native = source(SurfaceIdentity::Native {
            hwnd: 1,
            pid: 2,
            generation: 3,
        });
        brain.begin_job(5, Some(native), false);
        assert!(
            brain
                .screen_point_checkpoint(None, (10, 10), "click_at")
                .is_ok()
        );
    }

    #[test]
    fn raw_keys_wait_for_a_same_turn_block_on_the_source_tab_only() {
        let mut brain = Brain::new(None);
        brain.begin_job(5, Some(browser(7)), false);
        assert!(brain.direct_input_checkpoint("type_text").is_ok());
        brain
            .consequential
            .refuse(&test_pointer_effect(7, "node-a", "click_at"), 5);
        for tool in ["type_text", "key_combination"] {
            let held = brain.direct_input_checkpoint(tool).unwrap_err();
            assert_eq!(held["code"], "ERR_CONSEQUENTIAL_CHECKPOINT_PENDING");
            assert_eq!(held["executed"], false);
        }
        assert!(brain.source_tab_checkpoint().is_err());
        assert!(brain.tab_checkpoint(None).is_err());
        assert!(brain.tab_checkpoint(Some(8)).is_ok());
        // The user's reply lifts the hold; the control itself stays gated.
        brain.begin_job(6, Some(browser(7)), false);
        assert!(brain.direct_input_checkpoint("type_text").is_ok());
    }

    #[test]
    fn every_pointer_refusal_proves_no_input_was_sent() {
        for value in [
            probe_unavailable("click_at", "bridge offline"),
            stale_document("click_mark"),
            unplaced_point("click_here"),
        ] {
            assert_eq!(value["ok"], false);
            assert_eq!(value["executed"], false);
            assert_eq!(value["effect_may_have_occurred"], false);
            assert!(value["code"].as_str().unwrap().starts_with("ERR_"));
            assert!(
                value["instruction"]
                    .as_str()
                    .unwrap()
                    .contains("No input was sent")
            );
        }
    }
}
