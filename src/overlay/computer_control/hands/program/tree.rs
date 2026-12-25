//! The shell together with everything its programs start, so that a stop ends
//! what is running now and leaves alone what was opened for the user before.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
};
use windows::core::{Owned, PCWSTR};

use crate::win_raii::process_parents;

const MOST_PROCESSES: usize = 512;

/// A moment in the time that Windows stamps processes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Moment(u64);

impl Moment {
    fn now() -> Self {
        Self::from(unsafe { GetSystemTimePreciseAsFileTime() })
    }
}

impl From<FILETIME> for Moment {
    fn from(time: FILETIME) -> Self {
        Self(u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime))
    }
}

/// What there was when a program began.
pub(super) struct Before {
    moment: Moment,
    processes: HashSet<u32>,
}

impl Before {
    /// Whether the program that began then started the process `id`, itself or
    /// through others. What an older program starts meanwhile is not its own:
    /// the window of a console or a new page of a browser.
    fn is_followed_by(
        &self,
        id: u32,
        shell: u32,
        parents: &HashMap<u32, u32>,
        began: impl Fn(u32) -> Option<Moment>,
    ) -> bool {
        let (mut child, Some(mut child_began)) = (id, began(id)) else {
            return false;
        };
        while child_began > self.moment {
            let Some(&parent) = parents.get(&child) else {
                return true;
            };
            if parent == shell {
                return true;
            }
            match began(parent) {
                Some(at) if at < child_began => (child, child_began) = (parent, at),
                // The parent has ended, and its number may have a new owner.
                _ => return !self.processes.contains(&parent),
            }
        }
        false
    }
}

/// The ids of a job, in the layout that Windows fills in.
#[repr(C)]
struct Listed {
    head: JOBOBJECT_BASIC_PROCESS_ID_LIST,
    more: [usize; MOST_PROCESSES],
}

pub(super) struct Tree {
    job: OwnedHandle,
    shell: u32,
}

impl Tree {
    /// Take hold of a process that was started a moment ago. What it starts
    /// lives on when this is dropped, and may leave when it asks to: some
    /// programs do not start otherwise.
    pub(super) fn of(child: &Child) -> windows::core::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let tree = Self {
                job: OwnedHandle::from_raw_handle(job.0),
                shell: child.id(),
            };
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
            Ok(tree)
        }
    }

    pub(super) fn before(&self) -> Before {
        Before {
            moment: Moment::now(),
            processes: self.processes().into_iter().collect(),
        }
    }

    /// End all that the program started that began right after `before`. The
    /// shell has to be gone already, or it could start more.
    pub(super) fn end_what_followed(&self, before: &Before) {
        let parents = process_parents();
        for id in self.processes() {
            if !before.is_followed_by(id, self.shell, &parents, began) {
                continue;
            }
            if let Ok(process) = unsafe { OpenProcess(PROCESS_TERMINATE, false, id) } {
                let process = unsafe { Owned::new(process) };
                let _ = unsafe { TerminateProcess(*process, 1) };
            }
        }
    }

    fn processes(&self) -> Vec<u32> {
        let mut listed = Listed {
            head: JOBOBJECT_BASIC_PROCESS_ID_LIST::default(),
            more: [0; MOST_PROCESSES],
        };
        let known = unsafe {
            QueryInformationJobObject(
                Some(HANDLE(self.job.as_raw_handle())),
                JobObjectBasicProcessIdList,
                (&raw mut listed).cast::<c_void>(),
                size_of::<Listed>() as u32,
                None,
            )
        };
        if known.is_err() {
            return Vec::new();
        }
        let count = listed.head.NumberOfProcessIdsInList as usize;
        let ids = listed.head.ProcessIdList.iter().chain(&listed.more);
        ids.take(count).map(|id| *id as u32).collect()
    }
}

fn began(id: u32) -> Option<Moment> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
    let process = unsafe { Owned::new(process) };
    let (mut began, mut ended) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(*process, &mut began, &mut ended, &mut kernel, &mut user) }.ok()?;
    Some(began.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_program_started_follows_it() {
        // Number, parent, beginning. The program began at 10, the shell is 1.
        let all = [
            (1, 90, 1),
            (2, 1, 5),
            (3, 1, 11),
            (4, 3, 12),
            (5, 2, 13),
            (6, 5, 14),
            (7, 70, 15),
            (8, 80, 16),
            (9, 6, 13),
        ];
        let parents = all.iter().map(|&(id, parent, _)| (id, parent)).collect();
        let began = |id| {
            let found = all.iter().find(|&&(other, _, _)| other == id);
            found.map(|&(_, _, at)| Moment(at))
        };
        // 80 was there before and has ended, 70 came and went meanwhile, and 6
        // is younger than 9, which therefore had another parent.
        let before = Before {
            moment: Moment(10),
            processes: HashSet::from([1, 2, 80]),
        };
        let ended: Vec<u32> = (1..=9)
            .filter(|&id| before.is_followed_by(id, 1, &parents, began))
            .collect();
        assert_eq!(ended, [3, 4, 7, 9]);
    }
}
