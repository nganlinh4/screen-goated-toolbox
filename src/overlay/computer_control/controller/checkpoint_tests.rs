use super::*;
use crate::overlay::computer_control::controller::world::BrowserWindowIdentity;

fn browser_world(url: &str, element_id: &str) -> (WorldState, IndexedElement) {
    let element = IndexedElement {
        id: 4,
        role: "button".into(),
        name: "Continue".into(),
        value: None,
        value_preview: None,
        editable: false,
        protected: false,
        state: None,
        enabled: true,
        required: false,
        submit: true,
        form: Some(0),
        risk: Some("submits a password or payment details".into()),
        handle: ElHandle::Browser {
            selector: "[data-sgt-id=\"4\"]".into(),
            session: None,
            tab_id: 7,
            document_id: "doc-1".into(),
            element_id: element_id.into(),
        },
    };
    let world = WorldState {
        elements: vec![element.clone()],
        url: Some(url.into()),
        title: None,
        identity: SurfaceIdentity::Browser {
            tab_id: 7,
            document_id: "doc-1".into(),
            window: BrowserWindowIdentity {
                browser_window_id: 1,
                hwnd: 2,
                pid: 3,
                generation: 4,
            },
        },
    };
    (world, element)
}

#[test]
fn risk_identity_survives_renumbering_but_not_a_different_node() {
    let (world, mut element) = browser_world("https://shop.example/pay?card=1#x", "node-a");
    let first = ConsequentialEffect::for_element(&world, &element, Verb::Submit, "act", false)
        .expect("risk-marked submit raises a checkpoint");
    element.id = 9;
    if let ElHandle::Browser { selector, .. } = &mut element.handle {
        *selector = "[data-sgt-id=\"9\"]".into();
    }
    let renumbered =
        ConsequentialEffect::for_element(&world, &element, Verb::Submit, "act", true).unwrap();
    assert_eq!(first.target, renumbered.target);
    assert_eq!(first.target.tab_id(), Some(7));

    let (_, other) = browser_world("https://shop.example/", "node-b");
    let different =
        ConsequentialEffect::for_element(&world, &other, Verb::Submit, "act", false).unwrap();
    assert_ne!(first.target, different.target);
}

#[test]
fn proposal_keeps_only_origin_and_marks_page_data_untrusted() {
    let (world, element) = browser_world("https://user:pw@shop.example:8443/pay?card=1#x", "n");
    let effect =
        ConsequentialEffect::for_element(&world, &element, Verb::Click, "act", true).unwrap();
    let proposal = effect.proposal();
    assert_eq!(
        proposal["page_origin_untrusted"],
        "https://shop.example:8443"
    );
    assert_eq!(proposal["target_label_untrusted"], "Continue");
    assert_eq!(
        proposal["structural_risk"],
        "submits a password or payment details"
    );
    assert_eq!(proposal["surface"], "browser_page");
    assert!(proposal.get("confirm").is_none());
}

#[test]
fn pointer_clicks_are_unconfirmed_clicks_on_the_same_identity() {
    let (world, element) = browser_world("https://shop.example/", "node-a");
    let indexed =
        ConsequentialEffect::for_element(&world, &element, Verb::Click, "act", true).unwrap();
    let pointer = test_pointer_effect(7, "node-a", "click_target");
    assert_eq!(pointer.target, indexed.target);
    assert_eq!(pointer.verb, indexed.verb);
    assert_eq!(pointer.risk, indexed.risk);
    assert!(!pointer.confirm);
}
