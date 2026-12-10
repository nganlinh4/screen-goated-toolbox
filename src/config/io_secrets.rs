//! At-rest protection for the provider API keys in the config file.
//!
//! Keys are wrapped with Windows DPAPI (current-user scope) when the config is
//! written and unwrapped when it is read, so the in-memory `Config` always holds
//! plaintext and no other serializer of `Config` changes. A sealed value is
//! stored as `dpapi:v1:<base64>`; an empty key stays empty. Plaintext values
//! written by older builds still load, and the loader re-saves them sealed.
//! A value that cannot be unsealed (for example a profile copied to another
//! machine or user) loads as an empty key with a logged warning; every other
//! setting is unaffected, and saves keep writing the stored value back until
//! the user enters a replacement, so a failed unseal never erases the key.

use crate::config::Config;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

const SEALED_PREFIX: &str = "dpapi:v1:";

/// Binds sealed values to this purpose, so a DPAPI blob made by another
/// program for the same user does not unseal as an API key.
const ENTROPY: &[u8] = b"screen-goated-toolbox/config/api-key/v1";

/// The config fields that hold provider credentials, by JSON field name.
fn secret_fields(config: &mut Config) -> [(&'static str, &mut String); 4] {
    [
        ("api_key", &mut config.api_key),
        ("gemini_api_key", &mut config.gemini_api_key),
        ("openrouter_api_key", &mut config.openrouter_api_key),
        ("nvidia_api_key", &mut config.nvidia_api_key),
    ]
}

/// Stored values that could not be unsealed when the config was read, by
/// position in `secret_fields`. The recorder worker never saves, so it drops
/// them after loading.
pub(super) type UnreadableKeys = [Option<String>; 4];

pub(super) struct Unsealed {
    /// A key was stored as legacy plaintext, so the caller should re-save
    /// the file to hold it sealed.
    pub(super) legacy_plaintext: bool,
    pub(super) unreadable: UnreadableKeys,
}

/// Replace every sealed key in a config just read from disk with its
/// plaintext, setting aside any stored value that cannot be unsealed.
pub(super) fn unseal_api_keys(config: &mut Config) -> Unsealed {
    let mut unsealed = Unsealed {
        legacy_plaintext: false,
        unreadable: UnreadableKeys::default(),
    };
    for (index, (field, value)) in secret_fields(config).into_iter().enumerate() {
        let Some(encoded) = value.strip_prefix(SEALED_PREFIX) else {
            unsealed.legacy_plaintext |= !value.is_empty();
            continue;
        };
        match unseal(encoded) {
            Ok(plaintext) => *value = plaintext,
            Err(reason) => {
                crate::log_info!(
                    "[config] WARNING: stored {field} could not be decrypted for this \
                     Windows user ({reason}); it must be entered again here, and the \
                     stored value is kept until it is"
                );
                unsealed.unreadable[index] = Some(std::mem::take(value));
            }
        }
    }
    unsealed
}

/// What the config read at startup could not unseal; every save consults it.
#[cfg(not(feature = "recorder-worker"))]
static UNREADABLE_AT_LOAD: std::sync::Mutex<UnreadableKeys> =
    std::sync::Mutex::new([None, None, None, None]);

#[cfg(not(feature = "recorder-worker"))]
pub(super) fn keep_unreadable_for_saves(keys: UnreadableKeys) {
    *UNREADABLE_AT_LOAD
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = keys;
}

/// A copy of `config` sealed for the config file, keeping stored values that
/// could not be unsealed at startup.
#[cfg(not(feature = "recorder-worker"))]
pub(super) fn sealed_for_save(config: &Config) -> std::io::Result<Config> {
    let mut unreadable = UNREADABLE_AT_LOAD
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    sealed_for_disk(config, &mut unreadable)
}

/// A copy of `config` whose keys are sealed for writing to disk. An empty key
/// whose stored value could not be unsealed writes that value back unchanged;
/// a key the user entered replaces it for good.
#[cfg(not(feature = "recorder-worker"))]
pub(super) fn sealed_for_disk(
    config: &Config,
    unreadable: &mut UnreadableKeys,
) -> std::io::Result<Config> {
    let mut sealed = config.clone();
    for (index, (field, value)) in secret_fields(&mut sealed).into_iter().enumerate() {
        if value.is_empty() {
            if let Some(stored) = &unreadable[index] {
                value.clone_from(stored);
            }
            continue;
        }
        let encoded = seal(value.as_bytes())
            .map_err(|e| std::io::Error::other(format!("could not encrypt {field}: {e}")))?;
        *value = format!("{SEALED_PREFIX}{encoded}");
        unreadable[index] = None;
    }
    Ok(sealed)
}

#[cfg(not(feature = "recorder-worker"))]
fn seal(plaintext: &[u8]) -> windows::core::Result<String> {
    crate::crypto::dpapi::seal(plaintext, ENTROPY).map(|sealed| BASE64.encode(sealed))
}

fn unseal(encoded: &str) -> Result<String, String> {
    let sealed = BASE64
        .decode(encoded.trim())
        .map_err(|e| format!("invalid encoding: {e}"))?;
    let plaintext = crate::crypto::dpapi::unseal(&sealed, ENTROPY).map_err(|e| e.message())?;
    String::from_utf8(plaintext).map_err(|_| "decrypted value is not text".to_string())
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "io_secrets_tests.rs"]
mod tests;
