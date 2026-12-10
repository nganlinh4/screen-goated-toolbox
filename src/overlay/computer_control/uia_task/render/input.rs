//! Native pointer/raw-input helpers bound to a model-visible frame surface.

use super::super::*;

pub(in crate::overlay::computer_control::uia_task) struct InputContext<'a> {
    pub dry: bool,
    pub profile: &'a HumanProfile,
    pub cancel: &'a AtomicBool,
    pub target: Option<&'a str>,
    pub source: Option<&'a FrameSource>,
}

pub(in crate::overlay::computer_control::uia_task) fn click_screen(
    sx: i32,
    sy: i32,
    button: &str,
    input: InputContext<'_>,
) -> Value {
    let (vx, vy, vw, vh) = uia::virtual_desktop();
    let nx = (sx - vx) as f64 / vw.max(1) as f64 * 1000.0;
    let ny = (sy - vy) as f64 / vh.max(1) as f64 * 1000.0;
    if input.dry {
        return json!({"ok": true, "note": "dry", "screen_px": [sx, sy], "button": button});
    }
    execute_guarded_input(
        "click",
        json!({"x": nx, "y": ny, "button": button, "uncertain": true}),
        input,
    )
}

/// Run one native input action against the model-visible surface. A refused
/// guard returns before any input reaches the desktop, so every pointer route
/// publishes it as the same proven no-effect failure.
pub(in crate::overlay::computer_control::uia_task) fn execute_guarded_input(
    name: &str,
    args: Value,
    input: InputContext<'_>,
) -> Value {
    match guarded_input_args(args, input.target, input.source) {
        Ok(guarded) => executor::execute_ex(name, &guarded, input.profile, input.cancel),
        Err(error) => dispatch_telemetry::pre_dispatch_failure(error),
    }
}

/// Outcome fields the runtime reads only at the top level of a tool result:
/// the failure class for the repeat-outcome guard and the host effect evidence.
const PUBLISHED_RECEIPT_FIELDS: [&str; 9] = [
    "status",
    "code",
    "error",
    "retryable",
    "dispatch_ok",
    "executed",
    "effect_may_have_occurred",
    "effect_verified",
    "input_injection",
];

/// Add tool context to a native input receipt while publishing the receipt's
/// own outcome at the outer boundary. A wrapper that only nested the receipt
/// would deliver a refused or failed input as a silent success.
pub(in crate::overlay::computer_control::uia_task) fn input_receipt_result(
    input_result: Value,
    context: Value,
) -> Value {
    let mut fields = match context {
        Value::Object(fields) => fields,
        _ => serde_json::Map::new(),
    };
    let ok = input_result
        .get("ok")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    fields.insert("ok".to_string(), json!(ok));
    for field in PUBLISHED_RECEIPT_FIELDS {
        if let Some(value) = input_result.get(field) {
            fields.insert(field.to_string(), value.clone());
        }
    }
    fields.insert("input_result".to_string(), input_result);
    Value::Object(fields)
}

pub(in crate::overlay::computer_control::uia_task) fn pointer_result(
    input_result: Value,
    view: View,
    view_norm: (f64, f64),
    screen_px: (i32, i32),
    extra: Value,
) -> Value {
    let mut fields = match extra {
        Value::Object(fields) => fields,
        _ => serde_json::Map::new(),
    };
    fields.insert("view_norm".to_string(), json!([view_norm.0, view_norm.1]));
    fields.insert("screen_px".to_string(), json!([screen_px.0, screen_px.1]));
    fields.insert(
        "view_rect".to_string(),
        json!([view.x, view.y, view.w, view.h]),
    );
    fields.insert(
        "coordinate_spaces".to_string(),
        json!({
            "view_norm": "0..1000 relative to view_rect",
            "screen_px": "virtual-desktop pixels",
            "view_rect": "screen pixels [x,y,width,height]",
        }),
    );
    input_receipt_result(input_result, Value::Object(fields))
}

pub(in crate::overlay::computer_control::uia_task) fn screen_to_view_norm(
    view: View,
    sx: i32,
    sy: i32,
) -> (f64, f64) {
    view.screen_to_norm(sx, sy)
}

pub(in crate::overlay::computer_control::uia_task) fn point_screen(
    sx: i32,
    sy: i32,
    dwell_ms: u64,
    input: InputContext<'_>,
) -> Value {
    let (vx, vy, vw, vh) = uia::virtual_desktop();
    let nx = (sx - vx) as f64 / vw.max(1) as f64 * 1000.0;
    let ny = (sy - vy) as f64 / vh.max(1) as f64 * 1000.0;
    if input.dry {
        return json!({"ok": true, "note": "dry", "screen_px": [sx, sy]});
    }
    execute_guarded_input(
        "point",
        json!({"x": nx, "y": ny, "dwell_ms": dwell_ms}),
        input,
    )
}

pub(in crate::overlay::computer_control::uia_task) fn drag_screen(
    from: (i32, i32),
    to: (i32, i32),
    input: InputContext<'_>,
) -> Value {
    let ((fx, fy), (tx, ty)) = (from, to);
    if input.dry {
        return json!({"ok": true, "note": "dry", "from_px": [fx, fy], "to_px": [tx, ty]});
    }
    let (fnx, fny) = executor::screen_to_norm(fx, fy);
    let (tnx, tny) = executor::screen_to_norm(tx, ty);
    execute_guarded_input(
        "drag",
        json!({"x": fnx, "y": fny, "dest_x": tnx, "dest_y": tny}),
        input,
    )
}

pub(in crate::overlay::computer_control::uia_task) fn guarded_input_args(
    mut args: Value,
    target: Option<&str>,
    source: Option<&FrameSource>,
) -> Result<Value> {
    let source =
        source.ok_or_else(|| anyhow::anyhow!("model-visible source frame is unavailable"))?;
    if source.native_identity().is_some()
        && let Some(target) = target
        && !uia::raise_window(target)?
    {
        anyhow::bail!("the pinned input target could not become foreground");
    }
    args["expected_input_target"] = source.input_guard();
    Ok(args)
}

pub(in crate::overlay::computer_control::uia_task) fn guarded_direct_input_args(
    name: &str,
    args: Value,
    target: Option<&str>,
    source: Option<&FrameSource>,
    refocus_required: bool,
) -> Result<Value> {
    if !matches!(name, "type_text" | "key_combination") {
        return guarded_input_args(args, target, source);
    }
    if refocus_required {
        anyhow::bail!(
            "raw keyboard target is stale after a failed window selection; successfully focus the intended window first"
        );
    }
    guarded_keyboard_args(args, target, source)
}

pub(in crate::overlay::computer_control::uia_task) fn guarded_artifact_paste_args(
    args: Value,
    target: Option<&str>,
    source: Option<&FrameSource>,
    refocus_required: bool,
) -> Result<Value> {
    if refocus_required {
        anyhow::bail!("keyboard target requires a successful focus before pasting");
    }
    guarded_input_args(args, target, source)
}

fn guarded_keyboard_args(
    mut args: Value,
    pinned_target: Option<&str>,
    source: Option<&FrameSource>,
) -> Result<Value> {
    let source =
        source.ok_or_else(|| anyhow::anyhow!("model-visible source frame is unavailable"))?;
    let requested = args
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .ok_or_else(|| anyhow::anyhow!("raw keyboard input requires a stable window target"))?;
    let stable = uia::stable_window_target(requested)?;
    ensure_keyboard_window(source, uia::window_identity(&stable)?)?;
    if !uia::raise_window(&stable)? {
        anyhow::bail!("the explicit keyboard target could not become foreground");
    }
    args["target"] = Value::String(stable);
    guarded_input_args(args, pinned_target, Some(source))
}

fn ensure_keyboard_window(source: &FrameSource, requested: (u64, u64)) -> Result<()> {
    if source.window_identity() != requested {
        anyhow::bail!(
            "explicit keyboard target does not match the exact model-visible window identity"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::effect_receipt::EffectStatus;

    fn drag_target_result(input_result: Value) -> Value {
        input_receipt_result(
            input_result,
            json!({"kind": "drag_target", "from": "source", "to": "destination"}),
        )
    }

    #[test]
    fn refused_drag_is_published_as_a_proven_no_effect_failure() {
        let cancel = AtomicBool::new(false);
        let profile = HumanProfile::instant();
        let refused = drag_screen(
            (10, 10),
            (20, 20),
            InputContext {
                dry: false,
                profile: &profile,
                cancel: &cancel,
                target: None,
                source: None,
            },
        );
        let result = drag_target_result(refused);

        assert_eq!(result["ok"], false);
        assert_eq!(result["code"], "ERR_INPUT_PREFLIGHT_FAILED");
        assert_eq!(result["retryable"], true);
        assert_eq!(result["input_result"]["ok"], false);
        assert_eq!(
            EffectStatus::after_dispatch(&result, true),
            EffectStatus::ProvenNoEffect
        );
    }

    #[test]
    fn interrupted_drag_keeps_its_failure_class_and_effect_uncertainty() {
        let result = drag_target_result(json!({
            "ok": false,
            "status": "aborted_by_user",
            "retryable": false,
            "effect_may_have_occurred": true,
            "input_injection": {"requested": 4, "inserted": 2, "fully_inserted": false},
        }));

        assert_eq!(result["ok"], false);
        assert_eq!(result["status"], "aborted_by_user");
        assert_eq!(result["retryable"], false);
        assert_eq!(
            EffectStatus::after_dispatch(&result, true),
            EffectStatus::MayHaveOccurred
        );
    }

    #[test]
    fn input_wrapper_takes_its_outcome_only_from_the_receipt() {
        let rejected = json!({"ok": false, "error": "input target changed"});
        let context = json!({"ok": true, "error": "context", "kind": "click_target"});
        let result = input_receipt_result(rejected.clone(), context.clone());
        assert_eq!(result["ok"], false);
        assert_eq!(result["error"], "input target changed");
        assert_eq!(result["kind"], "click_target");
        assert_eq!(result["input_result"], rejected);

        let missing = input_receipt_result(json!({"clicked": [1, 2]}), context);
        assert_eq!(missing["ok"], false);

        let view = View {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        };
        let delivered = json!({
            "ok": true,
            "input_injection": {"requested": 3, "inserted": 3, "fully_inserted": true},
        });
        let click = pointer_result(delivered, view, (500.0, 500.0), (50, 50), json!({}));
        assert_eq!(click["ok"], true);
        assert_eq!(click["screen_px"], json!([50, 50]));
        assert_eq!(click["input_injection"]["fully_inserted"], true);
        assert_eq!(
            EffectStatus::after_dispatch(&click, true),
            EffectStatus::MayHaveOccurred
        );
    }

    #[test]
    fn raw_keyboard_requires_refocus_and_an_explicit_target() {
        let source = FrameSource::native(1, (11, 12, 13));
        assert!(
            guarded_direct_input_args(
                "type_text",
                json!({"text": "value"}),
                None,
                Some(&source),
                true,
            )
            .unwrap_err()
            .to_string()
            .contains("stale")
        );
        assert!(
            guarded_direct_input_args(
                "type_text",
                json!({"text": "value"}),
                None,
                Some(&source),
                false,
            )
            .unwrap_err()
            .to_string()
            .contains("stable window target")
        );
    }

    #[test]
    fn keyboard_window_identity_must_match_the_visible_frame() {
        let source = FrameSource::native(1, (11, 12, 13));
        ensure_keyboard_window(&source, (11, 12)).unwrap();
        assert!(ensure_keyboard_window(&source, (11, 99)).is_err());
    }

    #[test]
    fn artifact_paste_requires_an_observed_surface_and_no_failed_refocus() {
        let source = FrameSource::native(1, (11, 12, 13));
        assert!(guarded_artifact_paste_args(json!({"id":"a"}), None, None, false).is_err());
        assert!(guarded_artifact_paste_args(json!({"id":"a"}), None, Some(&source), true).is_err());
        let guarded =
            guarded_artifact_paste_args(json!({"id":"a"}), None, Some(&source), false).unwrap();
        assert_eq!(guarded["expected_input_target"], source.input_guard());
    }
}
