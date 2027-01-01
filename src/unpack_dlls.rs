//! Removal entry point for the downloaded local AI runtimes, used by the
//! Downloaded Tools "clean everything" action.

#[cfg(not(feature = "recorder-worker"))]
pub fn remove_ai_runtimes() -> anyhow::Result<()> {
    let removed =
        crate::component_registry::local_asr::Runtime::ALL.map(|runtime| runtime.remove());
    removed.into_iter().collect()
}
