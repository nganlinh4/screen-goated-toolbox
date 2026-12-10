//! Proof that a recovery record was written by this installation.
//!
//! Recovery cleanup deletes only what a record says the app quarantined, so a
//! record must be one the app wrote. Each record carries an HMAC-SHA256 tag
//! over its own canonical JSON (written without the tag), keyed by a random
//! per-installation secret in local app data. The proof survives restarts; a
//! record that was edited, copied from another profile, written by an older
//! build, or tagged while the key was unavailable verifies as unproven and
//! its files are preserved.
//!
//! The key file is sealed with DPAPI for the current Windows user. A bare key
//! written by an earlier build is read, sealed, and atomically replaced on
//! first use. A key that cannot be unsealed (another user or machine, a reset
//! password, damaged bytes) is never trusted: it is replaced by a new key, so
//! every record tagged with the old one stays unproven and keeps its files. A
//! key file that cannot be opened at all is left as it is, and nothing is
//! signed or verified until it can be.
//!
//! ```text
//!  quarantine ─► canonical JSON ─► HMAC(key) ─► record.authentication
//!  cleanup    ─► parse ─► drop tag ─► canonical JSON ─► HMAC(key) == tag ? clean : preserve
//!  key file   ─► MAGIC + DPAPI(key) ─unseal ok─► key
//!                 32 bare bytes ─────────────► key, then sealed in place
//!                 anything else ─────────────► new sealed key (old tags unproven)
//! ```

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Result, bail};

const KEY_BYTES: usize = 32;
const DOMAIN: &[u8] = b"screen-goated-toolbox/component-recovery-record/v1\0";
/// Starts a sealed key file; an earlier build wrote the bare key instead.
const SEALED_MAGIC: &[u8] = b"SGT-RECOVERY-KEY-DPAPI-1\n";
/// Binds the sealed key to this purpose, so another program's DPAPI blob for
/// the same user does not unseal as the recovery key.
const ENTROPY: &[u8] = b"screen-goated-toolbox/component-recovery-key/v1";
const MAX_KEY_FILE_BYTES: u64 = 16 * 1024;
static KEY: Mutex<Option<[u8; KEY_BYTES]>> = Mutex::new(None);

/// The tag for a record serialized without its tag, or `None` when the key is
/// unavailable; such a record is preserved rather than cleaned.
pub(crate) fn sign(unsigned: &[u8]) -> Option<String> {
    match key() {
        Ok(key) => Some(tag(&key, unsigned)),
        Err(error) => {
            crate::log_info!("[Components] recovery records cannot be authenticated: {error:#}");
            None
        }
    }
}

/// Whether `tag` proves this installation wrote the record `unsigned`.
pub(crate) fn verify(unsigned: &[u8], tag_value: Option<&str>) -> bool {
    let Some(tag_value) = tag_value else {
        return false;
    };
    key().is_ok_and(|key| {
        crate::crypto::constant_time_eq(tag(&key, unsigned).as_bytes(), tag_value.as_bytes())
    })
}

fn tag(key: &[u8; KEY_BYTES], unsigned: &[u8]) -> String {
    crate::crypto::hmac_sha256_hex(key, &[DOMAIN, unsigned].concat())
}

fn key() -> Result<[u8; KEY_BYTES]> {
    let mut cached = KEY.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(key) = *cached {
        return Ok(key);
    }
    let key = load_or_create(&key_path())?;
    *cached = Some(key);
    Ok(key)
}

enum Stored {
    Sealed([u8; KEY_BYTES]),
    /// A bare key from an earlier build.
    Unsealed([u8; KEY_BYTES]),
    /// Readable bytes that do not unseal to a key for this user.
    Unusable(anyhow::Error),
}

/// The installation's key stored at `path`, creating, sealing or replacing
/// it as described in the module docs. An error means no key is available.
fn load_or_create(path: &Path) -> Result<[u8; KEY_BYTES]> {
    match read_stored(path) {
        Ok(Stored::Sealed(key)) => Ok(key),
        Ok(Stored::Unsealed(key)) => {
            if let Err(error) = store_sealed(path, &key) {
                crate::log_info!(
                    "[Components] recovery key stays unsealed until a later start: {error:#}"
                );
            }
            Ok(key)
        }
        Ok(Stored::Unusable(reason)) => {
            crate::log_info!(
                "[Components] recovery key cannot be unsealed; recoveries it tagged keep their files: {reason:#}"
            );
            store_sealed(path, &random_key()?)?;
            // A concurrent replacement may have won; the file is the key.
            match read_stored(path)? {
                Stored::Sealed(key) => Ok(key),
                _ => bail!("component recovery key could not be replaced"),
            }
        }
        Err(error) if is_not_found(&error) => create_key(path),
        Err(error) => Err(error),
    }
}

fn read_stored(path: &Path) -> Result<Stored> {
    let file = crate::component_registry::open_regular(path)?;
    if file.metadata()?.len() > MAX_KEY_FILE_BYTES {
        return Ok(Stored::Unusable(anyhow::anyhow!("key file is too large")));
    }
    let mut body = Vec::new();
    (&file).take(MAX_KEY_FILE_BYTES).read_to_end(&mut body)?;
    if let Ok(key) = <[u8; KEY_BYTES]>::try_from(body.as_slice()) {
        return Ok(Stored::Unsealed(key));
    }
    let Some(sealed) = body.strip_prefix(SEALED_MAGIC) else {
        return Ok(Stored::Unusable(anyhow::anyhow!(
            "key file format is unknown"
        )));
    };
    Ok(match unseal(sealed) {
        Ok(plain) => match <[u8; KEY_BYTES]>::try_from(plain.as_slice()) {
            Ok(key) => Stored::Sealed(key),
            Err(_) => Stored::Unusable(anyhow::anyhow!("unsealed key has an invalid size")),
        },
        Err(error) => Stored::Unusable(error.into()),
    })
}

fn sealed_body(key: &[u8; KEY_BYTES]) -> Result<Vec<u8>> {
    Ok([SEALED_MAGIC, seal(key)?.as_slice()].concat())
}

/// Replaces the key file atomically with `key` sealed for this user.
fn store_sealed(path: &Path, key: &[u8; KEY_BYTES]) -> Result<()> {
    crate::atomic_json::write_bytes_atomic(path, &sealed_body(key)?)?;
    Ok(())
}

fn random_key() -> Result<[u8; KEY_BYTES]> {
    let mut key = [0_u8; KEY_BYTES];
    getrandom::fill(&mut key).map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(key)
}

/// Publishes a new key without replacing one another process created first.
fn create_key(path: &Path) -> Result<[u8; KEY_BYTES]> {
    let key = random_key()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let staged = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&staged)?;
        file.write_all(&sealed_body(&key)?)?;
        file.sync_all()?;
        Ok(())
    })();
    let published = written.and_then(|()| super::no_replace_move(&staged, path));
    let _ = std::fs::remove_file(&staged);
    match published {
        Ok(()) => Ok(key),
        // Another process won the race; its key is the installation's key.
        Err(_) => match read_stored(path)? {
            Stored::Sealed(key) | Stored::Unsealed(key) => Ok(key),
            Stored::Unusable(reason) => Err(reason),
        },
    }
}

fn seal(plaintext: &[u8]) -> windows::core::Result<Vec<u8>> {
    crate::crypto::dpapi::seal(plaintext, ENTROPY)
}

fn unseal(sealed: &[u8]) -> windows::core::Result<Vec<u8>> {
    crate::crypto::dpapi::unseal(sealed, ENTROPY)
}

fn is_not_found(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    })
}

fn key_path() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!(
        "sgt-component-recovery-key-{}.bin",
        std::process::id()
    ));
    #[cfg(not(test))]
    crate::paths::app_runtime_local_data_dir().join("component-recovery-key.bin")
}

#[cfg(test)]
pub(crate) fn forget_cached_key() {
    *KEY.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

/// The tag a record would carry under another installation's `key`.
#[cfg(test)]
pub(crate) fn tag_with(key: &[u8; KEY_BYTES], unsigned: &[u8]) -> String {
    tag(key, unsigned)
}

#[cfg(test)]
mod tests;
