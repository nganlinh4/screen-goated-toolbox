//! Pure target-agreement, staleness, rejection matching, and step-note helpers.

use super::PLACE_WAS_USED;
use crate::eyes_shared::{
    Spot, changed_around, changed_share, is_same_name, likeness, plain, strip_tab_status,
};
use crate::steps::Target;
use crate::types::{Area, ControlSummary, RejectedTarget, Screen};

/// Maximum model-space drift (0..1000) allowed between an indexed `#id`
/// control center and an explicit `(x, y)` point outside its padded box.
const MAX_ID_DRIFT: f64 = 30.0;
/// Share of the full monitor that must change inside an unchanged foreground
/// window with an unchanged title before rejecting a coordinate as stale
/// (large embedded video players easily animate 40-65% of the screen).
const SAME_PAGE_STALE_SHARE: f64 = 0.78;
const REJECTED_IOU_MIN: f64 = 0.5;
const REJECTED_POINT_TOL: f32 = 25.0;

/// The kind of a target without a name of its own that was seen at its place,
/// and not only taken to be there because the model said so.
pub const SEEN: &str = "seen";

/// Verify that an indexed `#id` agrees with any accompanying `target.name` or
/// `target.point` so a misread or stale ID can never hijack an explicit label
/// or coordinate.
pub fn by_id_agrees(target: &Target, ctrl: &ControlSummary, screen: Screen) -> bool {
    if let Some(asked) = &target.name
        && likeness(&plain(asked), &plain(&ctrl.name)) == 0.0
    {
        return false;
    }
    if let Some((px, py)) = target.point {
        let pixel = screen.to_pixels(px, py);
        let drift = (f64::from(ctrl.x) - px).hypot(f64::from(ctrl.y) - py);
        if !ctrl.area.with_margin().contains(pixel) && drift > MAX_ID_DRIFT {
            return false;
        }
    }
    true
}

/// Whether name and place say which one of several equal controls is meant,
/// even though no number came with them.
pub fn is_one_of_several(target: &Target, known: &ControlSummary, screen: Screen) -> bool {
    let (Some(name), Some((x, y))) = (&target.name, target.point) else {
        return false;
    };
    known.has_namesake
        && is_same_name(name, &known.name)
        && known.area.with_margin().contains(screen.to_pixels(x, y))
}

/// Check whether a cached target place is stale:
/// - foreground window handle changed, OR
/// - foreground window title changed (tab/page navigation) AND target area changed, OR
/// - same window & title, yet nearly the whole screen (>= 78%) replaced itself.
///
/// Playing media or animations inside the same window and title are never rejected.
pub fn is_stale_against(
    prev_window: Option<u64>,
    cur_window: Option<u64>,
    prev_title: Option<&str>,
    cur_title: Option<&str>,
    before: &[u8],
    after: &[u8],
    place: (i32, i32),
) -> bool {
    if prev_window.is_some_and(|prev| cur_window != Some(prev)) {
        return true;
    }
    if !changed_around(before, after, place) {
        return false;
    }
    let title_changed = match (prev_title, cur_title) {
        (Some(a), Some(b)) => strip_tab_status(a) != strip_tab_status(b),
        _ => false,
    };
    title_changed || changed_share(before, after) >= SAME_PAGE_STALE_SHARE
}

/// Tell the model which control was used whenever it omitted the name or
/// resolved to a differently named control.
pub fn renamed(target: &Target, spot: &Spot) -> Option<String> {
    if target.is_it() {
        return None;
    }
    let Some(asked) = target.name.as_ref() else {
        let name = spot.name.trim();
        return (!name.is_empty()).then(|| format!("used {name:?}"));
    };
    match spot.kind.as_str() {
        "" if spot.name == *asked => {
            return Some(format!(
                "nothing is called {asked:?}, {PLACE_WAS_USED}; see in the picture whether it was right"
            ));
        }
        SEEN if spot.name == *asked => {
            return Some(format!(
                "{asked:?} has no name there; it was found by its look"
            ));
        }
        _ => {}
    }
    (plain(asked) != plain(&spot.name)).then(|| format!("used {:?}", spot.name))
}

/// Candidate control fields compared against previously rejected targets.
#[derive(Clone, Copy, Debug, Default)]
pub struct TargetCandidate<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub owner: Option<&'a str>,
    pub mark: Option<&'a str>,
    pub href: Option<&'a str>,
    pub area: Option<Area>,
    pub model_point: Option<(f32, f32)>,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

/// Whether a candidate control matches a previously rejected target on the same page.
///
/// Priority:
/// 1. URL scope (`from_url` mismatch -> not rejected).
/// 2. Destination `href` (both non-empty and equal -> rejected).
/// 3. Element `mark` (both non-empty and equal -> rejected).
/// 4. Normalized `(owner, kind, name)` (non-empty `kind` & `name` match, and `owner`
///    matches when both are present -> rejected).
/// 5. Spatial place (`area` overlap / `model_point` proximity) ONLY when none of
///    `href`, `mark`, or `name` are known on either side.
pub fn is_rejected_target(
    current_url: Option<&str>,
    candidate: &TargetCandidate<'_>,
    rejected: &[RejectedTarget],
) -> bool {
    rejected.iter().any(|prev| {
        if let (Some(from), Some(cur)) = (prev.from_url.as_deref(), current_url)
            && from != cur
        {
            return false;
        }
        let prev_href = non_empty(prev.dest_url.as_deref());
        let cand_href = non_empty(candidate.href);
        if let (Some(ph), Some(ch)) = (prev_href, cand_href)
            && ph == ch
        {
            return true;
        }
        let prev_mark = non_empty(prev.mark.as_deref());
        let cand_mark = non_empty(candidate.mark);
        if let (Some(pm), Some(cm)) = (prev_mark, cand_mark)
            && pm == cm
        {
            return true;
        }
        let prev_name = non_empty(Some(prev.resolved_name.as_str()));
        let cand_name = non_empty(Some(candidate.name));
        let prev_kind = non_empty(Some(prev.resolved_kind.as_str()));
        let cand_kind = non_empty(Some(candidate.kind));
        if let (Some(pn), Some(cn)) = (prev_name, cand_name) {
            let kind_matches = match (prev_kind, cand_kind) {
                (Some(pk), Some(ck)) => plain(pk) == plain(ck),
                _ => false,
            };
            let owner_matches = match (non_empty(prev.owner.as_deref()), non_empty(candidate.owner))
            {
                (Some(po), Some(co)) => plain(po) == plain(co),
                _ => true,
            };
            if kind_matches && owner_matches && plain(pn) == plain(cn) {
                return true;
            }
        }
        if prev_href.is_some()
            || cand_href.is_some()
            || prev_mark.is_some()
            || cand_mark.is_some()
            || prev_name.is_some()
            || cand_name.is_some()
        {
            return false;
        }
        if let (Some(pa), Some(ca)) = (prev.area, candidate.area) {
            return pa.iou(ca) >= REJECTED_IOU_MIN;
        }
        if let (Some((px, py)), Some((cx, cy))) = (prev.model_point, candidate.model_point) {
            return (px - cx).hypot(py - cy) <= REJECTED_POINT_TOL;
        }
        false
    })
}

#[cfg(test)]
#[path = "aim_check_tests.rs"]
mod tests;
