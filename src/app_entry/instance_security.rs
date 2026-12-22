//! Same-user names and security for the desktop singleton at every integrity level.
//!
//! An elevated autostart instance and an ordinary launch run as the same user
//! at different integrity levels. Kernel objects created with an elevated
//! token's default security admit only Administrators and SYSTEM, so an
//! ordinary launch could neither detect nor reach the running instance. These
//! descriptors grant the token user only the rights the handoff needs and
//! carry an explicit Medium no-write-up label, so every same-user caller at
//! Medium or above is admitted and lower-integrity callers stay excluded.
//!
//! Any local account can create a `Global\` object or a pipe under the same
//! name first. Each descriptor therefore names the token user as owner, which
//! another unprivileged account cannot assign, and a later launch trusts an
//! existing mutex or pipe only after reading back that owner.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS,
    GetLastError, HANDLE,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, IsValidSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::READ_CONTROL;
use windows::Win32::System::Threading::{
    CreateMutexExW, GetCurrentProcess, OpenMutexW, OpenProcessToken, SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::core::{HRESULT, PCWSTR, PWSTR};

/// `SYNCHRONIZE | MUTEX_MODIFY_STATE`: enough to create or open the singleton.
const MUTEX_ACCESS: u32 = 0x0010_0001;
const MEDIUM_NO_WRITE_UP: &str = "S:(ML;;NW;;;ME)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InstanceNames {
    pub(super) mutex: String,
    pub(super) pipe: String,
}

/// Scope the executable-bound singleton name to one user, so a second user or
/// a second integrity level of the same user resolves the same objects only
/// when it is the same account.
pub(super) fn instance_names(base_mutex: &[u16], sid: &str) -> Result<InstanceNames> {
    ensure!(
        sid.len() <= 184
            && sid.strip_prefix("S-1-").is_some_and(|rest| !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'-')),
        "Current user SID is not a valid account SID"
    );
    let base = base_mutex.strip_suffix(&[0]).unwrap_or(base_mutex);
    let base = String::from_utf16(base).context("Singleton name is not UTF-16")?;
    let object = base
        .strip_prefix("Global\\")
        .filter(|object| !object.is_empty() && !object.contains(['\\', '/']))
        .context("Singleton name is outside the global namespace")?;
    Ok(InstanceNames {
        mutex: format!("{base}-{sid}"),
        pipe: format!(r"\\.\pipe\{object}-{sid}-activation"),
    })
}

pub(super) fn current_user_sid() -> Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .context("Open the current process token")?;
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&token));
    let mut length = 0;
    let size = unsafe { GetTokenInformation(handle, TokenUser, None, 0, &mut length) };
    ensure!(
        size.is_err_and(|error| error.code() == HRESULT::from_win32(ERROR_INSUFFICIENT_BUFFER.0))
            && (length as usize) >= size_of::<TOKEN_USER>()
            && length <= 65_536,
        "Cannot read the current user"
    );
    let mut buffer = vec![0_u64; (length as usize).div_ceil(size_of::<u64>())];
    unsafe {
        GetTokenInformation(
            handle,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            length,
            &mut length,
        )?;
        sid_text((*(buffer.as_ptr().cast::<TOKEN_USER>())).User.Sid)
    }
}

/// # Safety
/// `sid` must be null or point to memory that stays valid for this call.
unsafe fn sid_text(sid: PSID) -> Result<String> {
    unsafe {
        ensure!(
            !sid.0.is_null() && IsValidSid(sid).as_bool(),
            "SID is invalid"
        );
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let _guard = crate::win_raii::LocalMemGuard::new(text.0.cast());
        String::from_utf16(text.as_wide()).context("SID is not UTF-16")
    }
}

/// Refuses a singleton object that the token user does not own. The handle
/// needs `READ_CONTROL`, which the owner always holds.
pub(super) fn ensure_owned_by(handle: HANDLE, sid: &str) -> Result<()> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
    };
    ensure!(
        status == ERROR_SUCCESS,
        "Read the singleton object owner: {status:?}"
    );
    // `owner` points into the descriptor, which this guard frees afterwards.
    let _descriptor = unsafe { crate::win_raii::LocalMemGuard::new(descriptor.0) };
    let observed = unsafe { sid_text(owner) }?;
    ensure!(
        observed == sid,
        "The singleton object belongs to another account ({observed})"
    );
    Ok(())
}

/// A self-relative security descriptor owned by this process.
pub(super) struct ObjectSecurity(crate::win_raii::LocalMemGuard);

impl ObjectSecurity {
    pub(super) fn for_mutex(sid: &str) -> Result<Self> {
        Self::from_sddl(&mutex_sddl(sid))
    }

    /// Read and write for the user; pipe instances are additionally limited
    /// to one, so this cannot be used to add a competing server instance.
    pub(super) fn for_pipe(sid: &str) -> Result<Self> {
        Self::from_sddl(&format!("O:{sid}D:P(A;;GRGW;;;{sid}){MEDIUM_NO_WRITE_UP}"))
    }

    fn from_sddl(sddl: &str) -> Result<Self> {
        let wide = sddl.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .context("Build singleton security descriptor")?;
        Ok(Self(unsafe {
            crate::win_raii::LocalMemGuard::new(descriptor.0)
        }))
    }

    /// The returned value borrows the descriptor; keep `self` alive across use.
    pub(super) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.as_mut_ptr(),
            bInheritHandle: false.into(),
        }
    }
}

fn mutex_sddl(sid: &str) -> String {
    format!("O:{sid}D:P(A;;0x{MUTEX_ACCESS:x};;;{sid}){MEDIUM_NO_WRITE_UP}")
}

/// Create the singleton, or open the existing one, requesting only the rights
/// the descriptor grants plus the owner's `READ_CONTROL`; returns whether
/// another process of `owner_sid` already holds it. An existing object of any
/// other owner is an error, never a running instance.
pub(super) fn create_singleton_mutex(
    name: &str,
    security: &ObjectSecurity,
    owner_sid: &str,
) -> Result<(OwnedHandle, bool)> {
    let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let attributes = security.attributes();
    let handle = unsafe {
        CreateMutexExW(
            Some(&attributes),
            PCWSTR(wide.as_ptr()),
            0,
            MUTEX_ACCESS | READ_CONTROL.0,
        )
    }
    .context("Create the single-instance mutex")?;
    // Read before any other Win32 call can replace the creation status.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    if existed {
        ensure_owned_by(HANDLE(handle.as_raw_handle()), owner_sid)?;
    }
    Ok((handle, existed))
}

/// Opens an existing singleton or successor mutex without creating it, and
/// confirms `owner_sid` owns it. Returns `Ok(None)` when absent.
pub(super) fn open_existing_singleton_mutex(
    name: &str,
    owner_sid: &str,
) -> Result<Option<OwnedHandle>> {
    let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let handle = match unsafe {
        OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(MUTEX_ACCESS | READ_CONTROL.0),
            false,
            PCWSTR(wide.as_ptr()),
        )
    } {
        Ok(handle) => unsafe { OwnedHandle::from_raw_handle(handle.0) },
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(None),
        Err(error) => return Err(error).context("Open existing single-instance mutex"),
    };
    ensure_owned_by(HANDLE(handle.as_raw_handle()), owner_sid)?;
    Ok(Some(handle))
}

#[cfg(test)]
#[path = "instance_security_tests.rs"]
mod tests;
