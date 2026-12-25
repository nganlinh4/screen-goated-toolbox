//! Lets a test watch a real preset chain step by step, and answer in place of
//! its models.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use super::AutoPasteDestination;
use super::execution::{ExecuteBlockRequest, execute_block};

/// One model that a step asked, and why it could not answer.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Attempt {
    pub model: String,
    pub error: Option<String>,
}

pub(crate) trait ChainObserver: Send + Sync {
    fn entered(&self, _step: usize, _destination: AutoPasteDestination) {}

    /// What the step gives when no model shall be asked.
    fn answer(&self, _request: &ExecuteBlockRequest<'_>) -> Option<String> {
        None
    }

    fn finished(
        &self,
        _request: &ExecuteBlockRequest<'_>,
        _attempts: Vec<Attempt>,
        _output: Option<&str>,
    ) {
    }
}

static OBSERVERS: LazyLock<Mutex<HashMap<String, Arc<dyn ChainObserver>>>> =
    LazyLock::new(Mutex::default);

thread_local! {
    static ATTEMPTS: RefCell<Vec<Attempt>> = const { RefCell::new(Vec::new()) };
}

/// Watches the chain with this id for as long as it is kept.
pub(crate) struct Observation(String);

impl Drop for Observation {
    fn drop(&mut self) {
        OBSERVERS.lock().unwrap().remove(&self.0);
    }
}

pub(crate) fn observe(chain_id: &str, observer: Arc<dyn ChainObserver>) -> Observation {
    let id = chain_id.to_string();
    let previous = OBSERVERS.lock().unwrap().insert(id.clone(), observer);
    assert!(previous.is_none(), "{chain_id} is watched already");
    Observation(id)
}

fn observer(chain_id: &str) -> Option<Arc<dyn ChainObserver>> {
    OBSERVERS.lock().unwrap().get(chain_id).cloned()
}

pub(super) fn entered(chain_id: &str, step: usize, destination: AutoPasteDestination) {
    if let Some(observer) = observer(chain_id) {
        observer.entered(step, destination);
    }
}

/// The models of a step are asked one after another on the thread of the step.
pub(super) fn attempted(model: &str, error: Option<&anyhow::Error>) {
    ATTEMPTS.with_borrow_mut(|attempts| {
        attempts.push(Attempt {
            model: model.to_string(),
            error: error.map(|error| format!("{error:#}")),
        });
    });
}

pub(super) fn execute(chain_id: &str, request: ExecuteBlockRequest<'_>) -> Option<String> {
    let Some(observer) = observer(chain_id) else {
        return execute_block(request);
    };
    ATTEMPTS.take();
    let output = observer
        .answer(&request)
        .or_else(|| execute_block(request.clone()));
    observer.finished(&request, ATTEMPTS.take(), output.as_deref());
    output
}
