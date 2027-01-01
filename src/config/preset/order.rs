//! Where the built-in presets belong in a list.
//!
//! Each column of the preset list shows one kind, and the shipped list says in which order.
//! An update puts a new preset next to its shipped neighbour and moves nothing else, because
//! people find their presets by place and may have dragged them.

use super::Preset;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetColumn {
    Image,
    Text,
    AudioVideo,
}

impl PresetColumn {
    const ALL: [Self; 3] = [Self::Image, Self::Text, Self::AudioVideo];
}

impl Preset {
    pub fn column(&self) -> PresetColumn {
        match self.preset_type.as_str() {
            "text" => PresetColumn::Text,
            "audio" | "video" => PresetColumn::AudioVideo,
            _ => PresetColumn::Image,
        }
    }
}

/// Puts a built-in preset behind the closest one that ships before it in its column, or
/// else in front of the closest one that ships after it.
pub fn insert_in_place(
    presets: &mut Vec<Preset>,
    active_idx: &mut usize,
    preset: Preset,
    shipped: &[Preset],
) {
    let listed = |neighbour: &Preset| {
        presets
            .iter()
            .position(|it| it.id == neighbour.id && it.column() == preset.column())
    };
    let rank = rank(&preset.id, shipped);
    let (before, after) = shipped.split_at(rank.min(shipped.len()));
    let at = before
        .iter()
        .rev()
        .find_map(listed)
        .map(|idx| idx + 1)
        .or_else(|| after.iter().find_map(listed))
        .unwrap_or(presets.len());
    if at <= *active_idx && !presets.is_empty() {
        *active_idx += 1;
    }
    presets.insert(at, preset);
}

/// Updates used to put new presets at the bottom of their column. Moves those to their
/// place, in every column where nothing has been dragged since. `offered` keeps the order
/// in which this installation got to know the built-ins, so it tells the later ones apart.
pub fn place_appended(
    presets: &mut Vec<Preset>,
    active_idx: &mut usize,
    offered: &[String],
    shipped: &[Preset],
) {
    let known: Vec<_> = offered
        .iter()
        .filter(|id| rank(id, shipped) < shipped.len())
        .collect();
    let first_batch = known
        .windows(2)
        .position(|pair| rank(pair[1], shipped) < rank(pair[0], shipped))
        .map_or(known.len(), |idx| idx + 1);
    let later = &known[first_batch..];

    for column in PresetColumn::ALL {
        let current: Vec<_> = presets
            .iter()
            .filter(|preset| preset.column() == column && rank(&preset.id, shipped) < shipped.len())
            .map(|preset| preset.id.clone())
            .collect();
        let (appended, mut untouched): (Vec<_>, Vec<_>) =
            current.iter().cloned().partition(|id| later.contains(&id));
        untouched.sort_by_key(|id| rank(id, shipped));
        let mut as_appended = appended.clone();
        as_appended.sort_by_key(|id| later.iter().position(|it| *it == id));
        if current != [untouched, as_appended].concat() {
            continue;
        }
        keep_active(presets, active_idx, |presets| {
            // All of them leave first, so none is placed next to one still at the bottom.
            let (mut moving, staying): (Vec<_>, Vec<_>) = std::mem::take(presets)
                .into_iter()
                .partition(|preset| appended.contains(&preset.id));
            moving.sort_by_key(|preset| rank(&preset.id, shipped));
            *presets = staying;
            for preset in moving {
                insert_in_place(presets, &mut 0, preset, shipped);
            }
        });
    }
}

/// Back to the shipped order, with the user's own presets behind it in the order they had.
#[cfg(not(feature = "recorder-worker"))]
pub fn restore(presets: &mut Vec<Preset>, active_idx: &mut usize, shipped: &[Preset]) {
    keep_active(presets, active_idx, |presets| {
        presets.sort_by_key(|preset| rank(&preset.id, shipped));
    });
}

/// Position in the shipped list. Everything that is not in it comes last.
fn rank(id: &str, shipped: &[Preset]) -> usize {
    shipped
        .iter()
        .position(|preset| preset.id == id)
        .unwrap_or(shipped.len())
}

fn keep_active(
    presets: &mut Vec<Preset>,
    active_idx: &mut usize,
    rearrange: impl FnOnce(&mut Vec<Preset>),
) {
    let active = presets.get(*active_idx).map(|preset| preset.id.clone());
    rearrange(presets);
    if let Some(idx) = active.and_then(|id| presets.iter().position(|preset| preset.id == id)) {
        *active_idx = idx;
    }
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
