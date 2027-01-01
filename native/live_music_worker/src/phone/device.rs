//! What the phone gives the engine: its cores, its graphics chip and its clock.

mod door;
mod fitness;
mod litert;
mod opencl;
mod pace;
mod sound;
mod stage;

pub(crate) use sound::Sound;
pub use stage::Stage;
pub(crate) use stage::{Composer, Meaning};

use std::ffi::CString;

pub(crate) fn log(message: &str) {
    const INFO: libc::c_int = 4;
    eprintln!("[LiveMusic] {message}");
    if let Ok(message) = CString::new(message) {
        // SAFETY: both texts end with a zero and live through the call.
        unsafe { __android_log_write(INFO, c"LiveMusic".as_ptr(), message.as_ptr()) };
    }
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(
        priority: libc::c_int,
        tag: *const libc::c_char,
        text: *const libc::c_char,
    ) -> libc::c_int;
}

/// The app ends the process itself once the music has returned to it.
pub(crate) fn host_left() {}

/// Ends the process without the clean-up of the libraries in it, which may wait for threads
/// that are gone.
pub(crate) fn leave(code: i32) -> ! {
    // SAFETY: nothing in the process is used afterwards.
    unsafe { libc::_exit(code) }
}

pub(super) fn thread_id() -> i32 {
    // SAFETY: the call has no conditions.
    unsafe { libc::gettid() }
}

/// Keeps the calling thread on these cores. The system may refuse, for example while the
/// app is in the background, and then chooses itself.
pub(super) fn sit(cores: &[usize]) {
    if cores.is_empty() {
        return;
    }
    // SAFETY: an empty set is all zeros, and the set lives through the calls.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &core in cores {
            libc::CPU_SET(core, &mut set);
        }
        libc::sched_setaffinity(0, size_of_val(&set), &raw const set);
    }
}

/// How strong each core is, compared with the others. Empty if the phone does not tell.
pub(super) fn core_strengths() -> Vec<u32> {
    let core = |core: usize| {
        let read = |file| {
            let path = format!("/sys/devices/system/cpu/cpu{core}/{file}");
            std::fs::read_to_string(path).ok()?.trim().parse().ok()
        };
        read("cpu_capacity").or_else(|| read("cpufreq/cpuinfo_max_freq"))
    };
    (0..).map_while(core).collect()
}
