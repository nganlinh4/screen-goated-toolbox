//! UI and background readers share one immutable list per successful commit.
use super::HistoryItem;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) struct HistorySnapshot {
    pub(crate) revision: u64,
    items: Vec<HistoryItem>,
}

impl HistorySnapshot {
    fn new(items: Vec<HistoryItem>) -> Arc<Self> {
        // Separate managers can feed the same view, including after a reload.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Self {
            revision: NEXT.fetch_add(1, Ordering::Relaxed),
            items,
        })
    }
}

impl std::ops::Deref for HistorySnapshot {
    type Target = [HistoryItem];

    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

pub(super) struct HistoryCache(Mutex<Arc<HistorySnapshot>>);

impl HistoryCache {
    pub(super) fn new(items: Vec<HistoryItem>) -> Self {
        Self(Mutex::new(HistorySnapshot::new(items)))
    }

    pub(super) fn snapshot(&self) -> Arc<HistorySnapshot> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Called only by the ordered writer after persistence succeeds.
    pub(super) fn publish(&self, items: Vec<HistoryItem>) {
        let next = HistorySnapshot::new(items);
        let previous =
            std::mem::replace(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()), next);
        drop(previous);
    }

    #[cfg(test)]
    pub(super) fn try_snapshot(&self) -> Option<Arc<HistorySnapshot>> {
        self.0.try_lock().ok().map(|items| items.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_length_replacement_has_a_fresh_revision_and_readers_keep_their_snapshot() {
        let item = |text: &str| HistoryItem {
            id: 7,
            timestamp: String::new(),
            item_type: crate::history::HistoryType::Text,
            text: text.into(),
            media_path: String::new(),
            media_proof: None,
        };
        let cache = HistoryCache::new(vec![item("first")]);
        let before = cache.snapshot();
        assert!(Arc::ptr_eq(&before, &cache.snapshot()));
        cache.publish(vec![item("other")]);
        let after = cache.snapshot();
        assert_ne!(before.revision, after.revision);
        assert_eq!(before[0].text, "first");
        assert_eq!(after[0].text, "other");
        let retired = Arc::downgrade(&before);
        drop(before);
        assert!(retired.upgrade().is_none());
    }
}
