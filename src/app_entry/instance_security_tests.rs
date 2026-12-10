use super::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_SUCCESS};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION,
};
use windows::Win32::Storage::FileSystem::READ_CONTROL;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};

const BASE: &str =
    "Global\\ScreenGoatedToolboxSingleInstanceMutex-0123456789abcdef0123456789abcdef";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn sddl_text(descriptor: PSECURITY_DESCRIPTOR, information: OBJECT_SECURITY_INFORMATION) -> String {
    let mut text = PWSTR::null();
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            information,
            &mut text,
            None,
        )
        .unwrap();
        let applied = String::from_utf16(text.as_wide()).unwrap();
        drop(crate::win_raii::LocalMemGuard::new(text.0.cast()));
        applied
    }
}

#[test]
fn names_are_scoped_to_one_user_and_reject_unsafe_input() {
    let sid = "S-1-5-21-1-2-3-1001";
    let names = instance_names(&wide(BASE), sid).unwrap();
    assert_eq!(names.mutex, format!("{BASE}-{sid}"));
    assert_eq!(
        names.pipe,
        format!(
            r"\\.\pipe\ScreenGoatedToolboxSingleInstanceMutex-0123456789abcdef0123456789abcdef-{sid}-activation"
        )
    );
    let other_user = instance_names(&wide(BASE), "S-1-5-21-1-2-3-1002").unwrap();
    assert_ne!(names.mutex, other_user.mutex);
    assert_ne!(names.pipe, other_user.pipe);
    for sid in [
        "",
        "S-1-",
        "X-1-5-18",
        "S-1-5\\18",
        "S-1-5-18-a",
        "S-1-5/18",
    ] {
        assert!(instance_names(&wide(BASE), sid).is_err(), "{sid:?}");
    }
    for base in [
        "Local\\Name",
        "Global\\",
        "Global\\a\\b",
        "Global\\a/b",
        "Name",
    ] {
        assert!(instance_names(&wide(base), "S-1-5-18").is_err(), "{base:?}");
    }
}

#[test]
fn singleton_grants_only_the_token_user_and_labels_medium_no_write_up() {
    let sid = current_user_sid().unwrap();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("Local\\sgt-singleton-test-{}-{nonce}", std::process::id());
    let security = ObjectSecurity::for_mutex(&sid).unwrap();

    let (_owner, existed) = create_singleton_mutex(&name, &security, &sid).unwrap();
    assert!(!existed);
    // A later launch opens the same object with only the granted rights.
    let (_later, existed) = create_singleton_mutex(&name, &security, &sid).unwrap();
    assert!(existed);
    // The previous full-access request is refused: the explicit DACL is applied.
    let full = unsafe { CreateMutexW(None, false, PCWSTR(wide(&name).as_ptr())) };
    assert_eq!(
        full.unwrap_err().code(),
        ERROR_ACCESS_DENIED.to_hresult(),
        "explicit descriptor was not applied"
    );

    let reader = unsafe {
        OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(READ_CONTROL.0),
            false,
            PCWSTR(wide(&name).as_ptr()),
        )
    }
    .unwrap();
    let information = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let status = unsafe {
        GetSecurityInfo(
            reader,
            SE_KERNEL_OBJECT,
            information,
            None,
            None,
            None,
            None,
            Some(&mut descriptor),
        )
    };
    assert_eq!(status, ERROR_SUCCESS);
    let applied = sddl_text(descriptor, information);
    unsafe {
        drop(crate::win_raii::LocalMemGuard::new(descriptor.0));
        let _ = CloseHandle(reader);
    }
    // The kernel reports the label's SACL as auto-inherited; its ACE is unchanged.
    let expected =
        ObjectSecurity::from_sddl(&format!("D:P(A;;0x100001;;;{sid})S:AI(ML;;NW;;;ME)")).unwrap();
    assert_eq!(
        applied,
        sddl_text(PSECURITY_DESCRIPTOR(expected.0.as_mut_ptr()), information)
    );
}

#[test]
fn an_existing_singleton_is_trusted_only_when_the_token_user_owns_it() {
    let sid = current_user_sid().unwrap();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("Local\\sgt-singleton-owner-{}-{nonce}", std::process::id());
    let security = ObjectSecurity::for_mutex(&sid).unwrap();
    let (owner, existed) = create_singleton_mutex(&name, &security, &sid).unwrap();
    assert!(!existed);
    // The descriptor names the token user as owner at every integrity level.
    ensure_owned_by(HANDLE(owner.as_raw_handle()), &sid).unwrap();

    // Seen from an account that did not create it, the same object is refused
    // instead of being reported as that account's running instance.
    let other_account = "S-1-5-21-1-2-3-1002";
    assert_ne!(sid, other_account);
    let error = create_singleton_mutex(&name, &security, other_account).unwrap_err();
    assert!(
        format!("{error:#}").contains("another account"),
        "{error:#}"
    );
    let (_later, existed) = create_singleton_mutex(&name, &security, &sid).unwrap();
    assert!(existed);
}
