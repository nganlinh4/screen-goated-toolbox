use super::{CommitContext, HistoryCache, HistoryItem, MediaRef, notify_ui, run_history_action};
use crate::config::types::{MAX_HISTORY_LIMIT, MIN_HISTORY_LIMIT};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Change {
    snapshot: Vec<HistoryItem>,
    removed: Vec<MediaRef>,
}

pub(super) fn insert(
    item: HistoryItem,
    token: Option<Arc<crate::overlay::result::ChainCancelToken>>,
    clear_epoch: u64,
    context: &CommitContext<'_>,
) -> Option<Change> {
    let change = {
        let items = context.cache.snapshot();
        retain_newest(&items, Some(item), context.max_items)?
    };
    let mut admitted = false;
    run_history_action(token, || {
        admitted = context.epoch.load(Ordering::Acquire) == clear_epoch;
    });
    admitted.then_some(change)
}

pub(super) fn delete(cache: &HistoryCache, target: &HistoryItem) -> Option<Change> {
    let items = cache.snapshot();
    let index = items.iter().position(|item| item == target)?;
    let mut snapshot = Vec::with_capacity(items.len() - 1);
    snapshot.extend_from_slice(&items[..index]);
    snapshot.extend_from_slice(&items[index + 1..]);
    let removed = vec![MediaRef::from(&items[index])];
    Some(Change { snapshot, removed })
}

pub(super) fn clear(cache: &HistoryCache) -> Change {
    let removed = cache.snapshot().iter().map(MediaRef::from).collect();
    Change {
        snapshot: Vec::new(),
        removed,
    }
}

pub(super) fn prune(cache: &HistoryCache, limit: usize) -> Option<Change> {
    let items = cache.snapshot();
    retain_newest(&items, None, limit)
}

// Only the entries that will be written need their text copied. Evicted
// entries contribute just the proof needed after the new snapshot commits.
fn retain_newest(items: &[HistoryItem], new: Option<HistoryItem>, limit: usize) -> Option<Change> {
    let limit = limit.clamp(MIN_HISTORY_LIMIT, MAX_HISTORY_LIMIT);
    if new.is_none() && items.len() <= limit {
        return None;
    }
    let extra = usize::from(new.is_some());
    let (kept, trimmed) = items.split_at(items.len().min(limit - extra));
    let mut snapshot = Vec::with_capacity(kept.len() + extra);
    snapshot.extend(new);
    snapshot.extend_from_slice(kept);
    let removed = trimmed.iter().map(MediaRef::from).collect();
    Some(Change { snapshot, removed })
}

pub(super) fn publish_with(
    cache: &HistoryCache,
    failed: &AtomicBool,
    change: Change,
    mut persist: impl FnMut(&[HistoryItem]) -> bool,
    before_publish: impl FnOnce(),
) -> Option<Vec<MediaRef>> {
    if !persist(&change.snapshot) {
        failed.store(true, Ordering::Release);
        notify_ui();
        return None;
    }
    before_publish();
    cache.publish(change.snapshot);
    failed.store(false, Ordering::Release);
    notify_ui();
    Some(change.removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryType;

    fn item(id: i64) -> HistoryItem {
        HistoryItem {
            id,
            timestamp: String::new(),
            item_type: HistoryType::Image,
            text: format!("result {id}"),
            media_path: format!("{id}.png"),
            media_proof: None,
        }
    }

    #[test]
    fn retained_prefix_and_evicted_attachments_share_one_limit() {
        let items: Vec<_> = (0..12).map(item).collect();
        assert!(retain_newest(&items, None, 12).is_none());
        let change = retain_newest(&items, Some(item(13)), 0).unwrap();
        assert_eq!(change.snapshot.len(), MIN_HISTORY_LIMIT);
        assert_eq!(change.snapshot[0], item(13));
        assert_eq!(&change.snapshot[1..], &items[..MIN_HISTORY_LIMIT - 1]);
        let files: Vec<_> = change
            .removed
            .iter()
            .map(|entry| entry.filename.as_str())
            .collect();
        assert_eq!(files, ["9.png", "10.png", "11.png"]);

        let many: Vec<_> = (0..(MAX_HISTORY_LIMIT + 2) as i64).map(item).collect();
        let change = retain_newest(&many, None, usize::MAX).unwrap();
        assert_eq!(change.snapshot.len(), MAX_HISTORY_LIMIT);
        assert_eq!(change.removed.len(), 2);
    }

    #[test]
    fn failed_prune_keeps_the_full_library_and_returns_no_files_for_removal() {
        let before: Vec<_> = (0..12).map(item).collect();
        let items = HistoryCache::new(before.clone());
        let failed = AtomicBool::new(false);
        let original = items.snapshot();
        let change = prune(&items, 10).unwrap();
        let removed = publish_with(
            &items,
            &failed,
            change,
            |snapshot| {
                assert_eq!(snapshot, &before[..10]);
                false
            },
            || panic!("failed writes cannot publish"),
        );
        assert!(removed.is_none());
        assert!(failed.load(Ordering::Acquire));
        assert!(Arc::ptr_eq(&items.snapshot(), &original));
        assert_eq!(items.snapshot()[..], before);
    }
}
