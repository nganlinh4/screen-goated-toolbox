//! What this PC gives the worker.

use windows::Win32::System::{
    SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    },
    Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    },
};

/// Asks Windows not to slow this process down. It has no window, so Windows would take it
/// for background work and move it to slow cores on battery, and the music would stutter.
pub(crate) fn stay_fast() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: The state lives through the call and its size is its own.
    let asked = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        )
    };
    if let Err(error) = asked {
        // Older versions of Windows do not slow processes down this way.
        eprintln!("[LiveMusic] keep full speed: {error}");
    }
}

/// How many cores the processor has. Two threads of one core count once.
pub(crate) fn cores() -> usize {
    physical_cores().unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, |threads| threads.get().div_ceil(2))
    })
}

fn physical_cores() -> Option<usize> {
    let mut length = 0;
    // SAFETY: Without a buffer the call only reports the length it needs.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut length) };
    // The records hold 64-bit numbers, so the buffer starts at such an address.
    let mut buffer = vec![0_u64; (length as usize).div_ceil(size_of::<u64>())];
    let first = buffer
        .as_mut_ptr()
        .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: The buffer is as long as the call was told.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(first), &mut length) }
        .ok()?;
    let bytes: Vec<u8> = buffer.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let mut rest = bytes.get(..length as usize)?;
    let mut cores = 0;
    // Every record starts with its kind and its length, four bytes each.
    while let Some(size) = rest.get(4..8) {
        let size = u32::from_ne_bytes(size.try_into().ok()?) as usize;
        rest = rest.get(size.max(8)..)?;
        cores += 1;
    }
    (cores > 0).then_some(cores)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_a_core_and_never_more_than_threads() {
        let threads = std::thread::available_parallelism().unwrap().get();
        assert!((1..=threads).contains(&physical_cores().unwrap()));
    }

    #[test]
    fn full_speed_can_be_asked_for() {
        stay_fast();
    }
}
