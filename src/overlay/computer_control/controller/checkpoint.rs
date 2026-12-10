//! Consequential-effect checkpoint contract shared by every input route.
//!
//! Standards-derived risk metadata marks a control as consequential. Whatever
//! route reaches that control (an indexed action, a vision click, a coordinate
//! click), the same host authority decides it. The acting model's `confirm` is
//! a claim about the conversation, never the authority: the authority admits a
//! confirmed effect only when a user turn followed an earlier refusal of that
//! exact control, or when an independent check of the user's own requests
//! covers it.

use serde_json::{Value, json};

use super::Verb;
use super::world::{ElHandle, IndexedElement, SurfaceIdentity, WorldState};

/// Stable identity of a consequential control. Browser identity survives
/// re-observation renumbering; native identity is the provider's runtime id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RiskTarget {
    Browser {
        tab_id: i64,
        document_id: String,
        session: Option<String>,
        element_id: String,
    },
    Native {
        hwnd: u64,
        pid: u64,
        automation_id: String,
        runtime_id: Vec<i32>,
    },
}

impl RiskTarget {
    fn of(surface: &SurfaceIdentity, handle: &ElHandle) -> Self {
        match (surface, handle) {
            (
                _,
                ElHandle::Browser {
                    tab_id,
                    document_id,
                    session,
                    element_id,
                    ..
                },
            ) => Self::Browser {
                tab_id: *tab_id,
                document_id: document_id.clone(),
                session: session.clone(),
                element_id: element_id.clone(),
            },
            (
                surface,
                ElHandle::Native {
                    automation_id,
                    runtime_id,
                    ..
                },
            ) => {
                let (hwnd, pid) = match surface {
                    SurfaceIdentity::Native { hwnd, pid, .. } => (*hwnd, *pid),
                    SurfaceIdentity::Browser { window, .. } => (window.hwnd, window.pid),
                };
                Self::Native {
                    hwnd,
                    pid,
                    automation_id: automation_id.clone(),
                    runtime_id: runtime_id.clone(),
                }
            }
        }
    }

    pub fn tab_id(&self) -> Option<i64> {
        match self {
            Self::Browser { tab_id, .. } => Some(*tab_id),
            Self::Native { .. } => None,
        }
    }
}

/// One attempted activation of a consequential control.
#[derive(Clone, Debug)]
pub struct ConsequentialEffect {
    pub target: RiskTarget,
    /// The activation verb. Pointer routes are ordinary clicks.
    pub verb: &'static str,
    /// The structural risk reason from the surface metadata.
    pub risk: String,
    pub role: String,
    /// Page- or app-controlled label: untrusted proposal data.
    pub label: String,
    /// Scheme and host of the page, when the surface is a web document.
    pub origin: Option<String>,
    pub route: &'static str,
    /// Only `act`/`do_steps` carry a model confirmation claim.
    pub confirm: bool,
}

impl ConsequentialEffect {
    /// The checkpoint an indexed action raises, if its verb activates a
    /// risk-marked element. Fill and select never commit.
    pub fn for_element(
        world: &WorldState,
        element: &IndexedElement,
        verb: Verb,
        route: &'static str,
        confirm: bool,
    ) -> Option<Self> {
        if !matches!(
            verb,
            Verb::Click | Verb::Activate | Verb::Submit | Verb::Toggle
        ) {
            return None;
        }
        let risk = element.risk.clone()?;
        Some(Self {
            target: RiskTarget::of(&world.identity, &element.handle),
            verb: verb.as_str(),
            risk,
            role: element.role.clone(),
            label: element.name.clone(),
            origin: world.url.as_deref().and_then(web_origin),
            route,
            confirm,
        })
    }

    /// A pointer click that the host resolved to a risk-marked browser control.
    pub fn pointer_click(
        tab_id: i64,
        document_id: &str,
        hit: &PointRisk,
        route: &'static str,
    ) -> Self {
        Self {
            target: RiskTarget::Browser {
                tab_id,
                document_id: document_id.to_string(),
                session: None,
                element_id: hit.element_id.clone(),
            },
            verb: Verb::Click.as_str(),
            risk: hit.risk.clone(),
            role: hit.role.clone(),
            label: hit.label.clone(),
            origin: hit.origin.as_deref().and_then(web_origin),
            route,
            confirm: false,
        }
    }

    /// What the independent request-contract check assesses. Labels and
    /// origins are page-controlled evidence, never authority.
    pub fn proposal(&self) -> Value {
        json!({
            "capability_class": "consequential_ui_effect",
            "route": self.route,
            "verb": self.verb,
            "structural_risk": self.risk,
            "target_role": self.role,
            "target_label_untrusted": bounded(&self.label, 160),
            "surface": match &self.target {
                RiskTarget::Browser { .. } => "browser_page",
                RiskTarget::Native { .. } => "native_application",
            },
            "page_origin_untrusted": self.origin,
        })
    }

    /// A model-readable one-line description of the refused control.
    pub fn describe(&self) -> String {
        format!(
            "{} {:?} ({})",
            self.role,
            bounded(&self.label, 80),
            self.risk
        )
    }
}

/// A risk-marked browser control resolved under a pointer location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointRisk {
    pub element_id: String,
    pub role: String,
    pub label: String,
    pub risk: String,
    pub origin: Option<String>,
}

/// The host authority that decides a consequential effect.
pub trait CheckpointAuthority {
    /// `Ok(receipt)` admits exactly this effect. `Err(result)` is a complete
    /// tool refusal that proves no input was dispatched.
    fn admit(&self, effect: &ConsequentialEffect) -> Result<Value, Value>;
}

/// A payment-form submit resolved under a pointer, for checkpoint tests.
#[cfg(test)]
pub fn test_pointer_effect(
    tab_id: i64,
    element_id: &str,
    route: &'static str,
) -> ConsequentialEffect {
    let hit = PointRisk {
        element_id: element_id.into(),
        role: "button".into(),
        label: "Pay".into(),
        risk: "submits a password or payment details".into(),
        origin: Some("https://shop.example".into()),
    };
    ConsequentialEffect::pointer_click(tab_id, "doc-1", &hit, route)
}

/// Fail-closed authority for controller tests that never reach a checkpoint.
#[cfg(test)]
pub struct RefuseConsequential;

#[cfg(test)]
impl CheckpointAuthority for RefuseConsequential {
    fn admit(&self, effect: &ConsequentialEffect) -> Result<Value, Value> {
        Err(json!({"ok": false, "blocked": effect.describe(), "executed": false}))
    }
}

fn web_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let origin = parsed.origin();
    origin
        .is_tuple()
        .then(|| bounded(&origin.ascii_serialization(), 200))
}

fn bounded(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
