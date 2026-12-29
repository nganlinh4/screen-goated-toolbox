//! Renderers launched by this host can use its independent observer. The
//! registration pipe is private to the host and observer. A renderer without
//! an acknowledged registration starts a standalone observer as before.
use super::{Client, creation_time, event, handle};
use crate::process_job::OwnedProcess;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::process::ChildStdin;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{Builder, JoinHandle};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{SetEvent, WaitForSingleObject};

const CAPACITY: usize = 16;
const ATTACH: &str = "renderer-ready";
type Registration = [u8; 12];

pub(super) struct Sender(mpsc::SyncSender<Registration>);

impl Sender {
    pub(super) fn start(mut pipe: ChildStdin) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<Registration>(CAPACITY);
        // Neither a slow observer nor a full pipe may block a hotkey or a
        // compositor restart. Registration is optional and bounded.
        Builder::new()
            .name("diagnostic-registration".into())
            .spawn(move || {
                for record in rx {
                    if pipe.write_all(&record).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self(tx))
    }
}

impl Client {
    /// Only the owner of a newly created, still suspended renderer enrolls it.
    /// Retain the startup event with the job until the child has opened it.
    pub(in crate::crash_report) fn register_renderer(&self, child: &mut OwnedProcess) {
        let Some(sender) = &self.renderers else {
            return;
        };
        let pid = child.id();
        let Ok(created) = creation_time(HANDLE(child.as_raw_handle())) else {
            return;
        };
        let session = format!("sgt-{pid}-{created}");
        let Ok(invitation) = event(&session, ATTACH, true) else {
            return;
        };
        let mut registration = [0; 12];
        registration[..4].copy_from_slice(&pid.to_le_bytes());
        registration[4..].copy_from_slice(&created.to_le_bytes());
        if sender.0.try_send(registration).is_ok() {
            child.retain(invitation);
        }
    }
}

/// The ordinary startup acknowledgement still occurs only after the
/// observer holds the exact process and owns the session lock.
pub(super) fn attach(session: &str, done: &OwnedHandle) -> bool {
    let Ok(invitation) = event(session, ATTACH, false) else {
        return false;
    };
    unsafe {
        SetEvent(handle(&invitation)).is_ok()
            && WaitForSingleObject(handle(done), 1_000) == WAIT_OBJECT_0
    }
}

type Workers = Arc<Mutex<Option<Vec<JoinHandle<()>>>>>;

pub(super) struct Group(Workers);

impl Group {
    pub(super) fn start() -> Self {
        let workers = Arc::new(Mutex::new(Some(Vec::new())));
        let active = workers.clone();
        let _ = Builder::new()
            .name("renderer-diagnostics".into())
            .spawn(move || receive(&active));
        Self(workers)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // The host can die before Windows finishes shutting down its jobs.
        // Keep watching every acknowledged renderer until publication ends.
        let handles = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        for thread in handles.into_iter().flatten() {
            let _ = thread.join();
        }
    }
}

fn receive(workers: &Workers) {
    let mut pipe = std::io::stdin().lock();
    let mut record = [0_u8; 12];
    while pipe.read_exact(&mut record).is_ok() {
        let pid = u32::from_le_bytes(record[..4].try_into().unwrap());
        let created = u64::from_le_bytes(record[4..].try_into().unwrap());
        let session = format!("sgt-{pid}-{created}");
        let Ok(invitation) = event(&session, ATTACH, false) else {
            continue;
        };
        let mut lock = workers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(active) = lock.as_mut() else { return };
        active.retain(|worker| !worker.is_finished());
        if active.len() >= CAPACITY {
            continue;
        }
        let worker = Builder::new()
            .name("renderer-report".into())
            .spawn(move || {
                // No active session is opened until this renderer has installed
                // its own notification events and completed its identity record.
                if unsafe { WaitForSingleObject(handle(&invitation), 5_000) } == WAIT_OBJECT_0 {
                    let _ = super::observe(&session, true);
                }
            });
        if let Ok(worker) = worker {
            active.push(worker);
        }
    }
}
