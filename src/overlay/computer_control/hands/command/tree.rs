//! A command together with everything it starts, so that all of it can be ended
//! and a program that outlives it is known.

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::core::PCWSTR;

pub(super) struct Tree {
    job: OwnedHandle,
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

    pub(super) fn end(&self) {
        let _ = unsafe { TerminateJobObject(self.handle(), 1) };
    }

    pub(super) fn is_running(&self) -> bool {
        let mut count = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let known = unsafe {
            QueryInformationJobObject(
                Some(self.handle()),
                JobObjectBasicAccountingInformation,
                (&raw mut count).cast::<c_void>(),
                size_of_val(&count) as u32,
                None,
            )
        };
        known.is_ok() && count.ActiveProcesses > 0
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.job.as_raw_handle())
    }
}
