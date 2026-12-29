//! Durable record of prunes still to do: for each component, the version
//! whose verified publish superseded the others. A prune clears its entry
//! only after it finishes, so one interrupted by a crash resumes at startup.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::component_registry::catalog::validate_identifier;
use crate::component_registry::receipt::is_reparse_point;

const SCHEMA_VERSION: u32 = 1;
const MAX_COMPONENTS: usize = 256;
const MAX_BYTES: u64 = 64 * 1024;
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Intents {
    schema_version: u32,
    components: BTreeMap<String, String>,
}

impl Default for Intents {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            components: BTreeMap::new(),
        }
    }
}

pub(super) fn record(id: &str, version: &str) -> Result<()> {
    validate_identifier(id)?;
    validate_identifier(version)?;
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let path = path();
    let mut intents = read(&path)?;
    if intents.components.get(id).map(String::as_str) == Some(version) {
        return Ok(());
    }
    intents
        .components
        .insert(id.to_string(), version.to_string());
    write(&path, &intents)
}

pub(super) fn get(id: &str) -> Result<Option<String>> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    Ok(read(&path())?.components.remove(id))
}

pub(super) fn list() -> Result<Vec<String>> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    Ok(read(&path())?.components.into_keys().collect())
}

/// Clears `id` only while it still names `version`; a newer publish keeps its
/// own entry.
pub(super) fn clear(id: &str, version: &str) -> Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let path = path();
    let mut intents = read(&path)?;
    if intents.components.get(id).map(String::as_str) != Some(version) {
        return Ok(());
    }
    intents.components.remove(id);
    write(&path, &intents)
}

/// I/O failures are returned so the caller retries. Content this build cannot
/// use is dropped: losing an entry only leaves old versions on disk.
fn read(path: &Path) -> Result<Intents> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Intents::default());
        }
        Err(error) => return Err(error.into()),
    };
    let parsed = if !metadata.is_file() || is_reparse_point(&metadata) || metadata.len() > MAX_BYTES
    {
        Err(anyhow::anyhow!("component prune record is unsafe"))
    } else {
        let mut body = Vec::new();
        crate::component_registry::native_file::open_regular(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut body)?;
        serde_json::from_slice::<Intents>(&body)
            .map_err(anyhow::Error::from)
            .and_then(|intents| validate(&intents).map(|()| intents))
    };
    Ok(parsed.unwrap_or_else(|error| {
        crate::log_info!("[Components] ignoring unusable prune record: {error:#}");
        Intents::default()
    }))
}

fn validate(intents: &Intents) -> Result<()> {
    if intents.schema_version != SCHEMA_VERSION || intents.components.len() > MAX_COMPONENTS {
        bail!("component prune record is invalid");
    }
    for (id, version) in &intents.components {
        validate_identifier(id)?;
        validate_identifier(version)?;
    }
    Ok(())
}

fn write(path: &Path, intents: &Intents) -> Result<()> {
    validate(intents)?;
    if intents.components.is_empty() {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::atomic_json::write_json_atomic(path, intents)?;
    Ok(())
}

fn path() -> PathBuf {
    #[cfg(test)]
    return crate::paths::test_scratch_dir()
        .join(format!("sgt-component-prunes-{}.json", std::process::id()));
    #[cfg(not(test))]
    crate::paths::app_runtime_local_data_dir().join("pending-component-prunes.json")
}
