//! Current-user DPAPI sealing for secrets the app keeps at rest.
//!
//! Every caller passes its own purpose entropy, so a blob sealed for one
//! purpose (or by another program for the same user) does not unseal as
//! another. Output buffers are wiped before the system frees them.

use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
};

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    }
}

/// Copies a DPAPI output blob, wipes it, and releases the system buffer.
fn take_output(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: on success DPAPI returns `cbData` writable bytes at `pbData`,
    // allocated with LocalAlloc; they are copied and wiped before being freed
    // once by the guard.
    unsafe {
        let _guard = crate::win_raii::LocalMemGuard::new(out.pbData.cast());
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
        bytes
    }
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn seal(plaintext: &[u8], entropy: &[u8]) -> windows::core::Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::CryptProtectData;
    let input = blob(plaintext);
    let entropy = blob(entropy);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input and entropy blobs borrow slices that outlive the call,
    // and `out` is only read after DPAPI reports success.
    unsafe {
        CryptProtectData(
            &input,
            windows::core::PCWSTR::null(),
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )?;
    }
    Ok(take_output(out))
}

pub(crate) fn unseal(sealed: &[u8], entropy: &[u8]) -> windows::core::Result<Vec<u8>> {
    let input = blob(sealed);
    let entropy = blob(entropy);
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `seal`; both borrowed slices outlive the call.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )?;
    }
    Ok(take_output(out))
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::{seal, unseal};

    #[test]
    fn a_sealed_secret_opens_only_with_its_own_purpose() {
        let sealed = seal(b"secret", b"purpose-a").unwrap();
        assert_ne!(sealed.as_slice(), b"secret");
        assert_eq!(unseal(&sealed, b"purpose-a").unwrap(), b"secret");
        assert!(unseal(&sealed, b"purpose-b").is_err());
    }
}
