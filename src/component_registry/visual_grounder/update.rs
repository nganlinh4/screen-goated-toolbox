use std::sync::{LazyLock, Mutex};

use anyhow::{Result, bail};
use serde::Deserialize;

use super::{
    ARCHITECTURE, EXECUTABLE_PATH, GrounderFile, GrounderPackage, MAX_COMPONENT_FILES, MMPROJ_PATH,
    MODEL_ID, MODEL_PATH, RUNTIME_ID,
};

type CachedDeliveries = (u64, &'static GrounderPackage, &'static GrounderPackage);
static CACHE: LazyLock<Mutex<Option<CachedDeliveries>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    schema_version: u32,
    architecture: String,
    runtime: PackageJson,
    model: PackageJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackageJson {
    id: String,
    version: String,
    asset: String,
    download_url: String,
    size_bytes: u64,
    sha256: String,
    unpacked_size_bytes: u64,
    files: Vec<FileJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileJson {
    path: String,
    size_bytes: u64,
    sha256: String,
}

pub(super) fn deliveries() -> Option<(&'static GrounderPackage, &'static GrounderPackage)> {
    let (sequence, value) = super::super::update_catalog::contract("windows-visual-grounder-v1")?;
    let mut cache = CACHE.lock().unwrap_or_else(|value| value.into_inner());
    if let Some((cached_sequence, rt, model)) = *cache
        && cached_sequence == sequence
    {
        return Some((rt, model));
    }
    let (rt, model) = parse(value).ok()?;
    let rt = Box::leak(Box::new(rt));
    let model = Box::leak(Box::new(model));
    *cache = Some((sequence, rt, model));
    Some((rt, model))
}

fn parse(value: serde_json::Value) -> Result<(GrounderPackage, GrounderPackage)> {
    let contract: Contract = serde_json::from_value(value)?;
    if contract.schema_version != 1 || contract.architecture != ARCHITECTURE {
        bail!("signed visual grounder delivery header is invalid");
    }
    let rt = parse_pkg(contract.runtime, RUNTIME_ID, &[EXECUTABLE_PATH])?;
    let model = parse_pkg(contract.model, MODEL_ID, &[MODEL_PATH, MMPROJ_PATH])?;
    Ok((rt, model))
}

fn parse_pkg(
    pkg: PackageJson,
    expected_id: &str,
    required_paths: &[&str],
) -> Result<GrounderPackage> {
    if pkg.id != expected_id
        || pkg.files.is_empty()
        || pkg.files.len() > MAX_COMPONENT_FILES
        || pkg.size_bytes == 0
        || pkg.unpacked_size_bytes == 0
    {
        bail!("signed visual grounder package {expected_id} is invalid");
    }
    super::super::validate_identifier(&pkg.version)?;
    validate_sha(&pkg.sha256)?;
    let expected_asset = format!("{expected_id}-{}-{}.zip", pkg.version, &pkg.sha256[..16]);
    if pkg.asset != expected_asset {
        bail!("signed visual grounder asset is not content-addressed");
    }
    super::super::update_catalog::validate_runtime_bundle_asset(
        &pkg.asset,
        &pkg.download_url,
        &pkg.sha256,
        "zip",
    )?;
    for req in required_paths {
        if !pkg.files.iter().any(|file| file.path == *req) {
            bail!("signed visual grounder package {expected_id} missing {req}");
        }
    }
    let files = pkg
        .files
        .into_iter()
        .map(|file| {
            super::super::receipt::validate_relative_path(std::path::Path::new(&file.path))?;
            validate_sha(&file.sha256)?;
            if file.size_bytes == 0 {
                bail!("signed visual grounder file is empty");
            }
            Ok(GrounderFile {
                path: leak(file.path),
                size_bytes: file.size_bytes,
                sha256: leak(file.sha256),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(GrounderPackage {
        id: leak(pkg.id),
        version: leak(pkg.version),
        asset: leak(pkg.asset),
        download_url: leak(pkg.download_url),
        size_bytes: pkg.size_bytes,
        sha256: leak(pkg.sha256),
        unpacked_size_bytes: pkg.unpacked_size_bytes,
        files: Box::leak(files.into_boxed_slice()),
    })
}

fn validate_sha(value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("signed visual grounder digest is invalid");
    }
    Ok(())
}

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}
