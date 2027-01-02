use super::*;

fn preset(id: &str, kind: &str) -> Preset {
    Preset {
        id: id.to_owned(),
        preset_type: kind.to_owned(),
        ..Preset::default()
    }
}

/// Lower case is an image, upper case a text preset.
fn list(names: &str) -> Vec<Preset> {
    names
        .split(' ')
        .map(|id| preset(id, if id < "a" { "text" } else { "image" }))
        .collect()
}

fn names(presets: &[Preset]) -> String {
    let ids: Vec<_> = presets.iter().map(|preset| preset.id.as_str()).collect();
    ids.join(" ")
}

fn inserted(before: &str, id: &str, active: usize) -> (String, String) {
    let mut presets = list(before);
    let mut active_idx = active;
    let new = list(id).remove(0);
    insert_in_place(&mut presets, &mut active_idx, new, &list("a b c A B C"));
    (names(&presets), presets[active_idx].id.clone())
}

fn placed(before: &str, offered: &str) -> String {
    let mut presets = list(before);
    let offered: Vec<_> = offered.split(' ').map(str::to_owned).collect();
    place_appended(&mut presets, &mut 0, &offered, &list("a b c d A B C"));
    names(&presets)
}

#[test]
fn a_new_preset_lands_behind_its_shipped_neighbour() {
    assert_eq!(inserted("a c A B C", "b", 0).0, "a b c A B C");
    assert_eq!(inserted("c own a A", "b", 0).0, "c own a b A", "dragged");
    assert_eq!(
        inserted("c A", "b", 0).0,
        "b c A",
        "nothing ships before it"
    );
    assert_eq!(
        inserted("own A B", "b", 0).0,
        "own A B b",
        "an emptied column"
    );
    assert_eq!(inserted("a b c A B", "C", 0).0, "a b c A B C");
}

#[test]
fn the_chosen_preset_stays_chosen() {
    assert_eq!(inserted("a c A", "b", 0).1, "a");
    assert_eq!(inserted("a c A", "b", 1).1, "c");
    let (mut presets, mut active) = (list("a own b A c"), 4);
    let offered = ["a", "b", "A", "c"].map(str::to_owned);
    place_appended(&mut presets, &mut active, &offered, &list("a c b A"));
    assert_eq!((names(&presets).as_str(), active), ("a c own b A", 1));
}

#[test]
fn presets_an_update_put_at_the_bottom_move_to_their_place() {
    assert_eq!(placed("a d A C c b B", "a d A C c b B"), "a b c d A B C");
    assert_eq!(
        placed("a d own A b", "a d A b"),
        "a b d own A",
        "own presets keep their place"
    );
}

#[test]
fn a_column_somebody_dragged_in_stays_as_it_is() {
    // `a` was moved down by hand, in the other column nothing was.
    assert_eq!(placed("d a A C b B", "a d A C b B"), "d a A B C b");
    // `b` came with an update and somebody already moved it up.
    assert_eq!(placed("b a d", "a d b"), "b a d");
    // Nothing came later, so the order is the user's.
    assert_eq!(placed("a c d b", "a b c d"), "a c d b");
}

#[cfg(not(feature = "recorder-worker"))]
#[test]
fn restoring_keeps_own_presets_behind_the_shipped_ones() {
    let (mut presets, mut active) = (list("own2 c a own1 B A"), 0);
    restore(&mut presets, &mut active, &list("a b c A B"));
    assert_eq!(names(&presets), "a c A B own2 own1");
    assert_eq!(presets[active].id, "own2");
}
