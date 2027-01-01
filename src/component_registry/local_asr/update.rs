use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use anyhow::{Result, bail};
use serde::Deserialize;

use super::{LocalAsrDelivery, LocalAsrFile, Runtime};

/// The catalog sequence each runtime's delivery was read from.
type CachedDeliveries = HashMap<&'static str, (u64, &'static LocalAsrDelivery)>;
static CACHE: LazyLock<Mutex<CachedDeliveries>> = LazyLock::new(Mutex::default);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    schema_version: u32,
    windows: Platform,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Platform {
    architecture: String,
    components: Vec<Delivery>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
    id: String,
    version: String,
    asset: String,
    download_url: String,
    size_bytes: u64,
    sha256: String,
    unpacked_size_bytes: u64,
    files: Vec<File>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    size_bytes: u64,
    sha256: String,
}

pub(super) fn delivery(runtime: Runtime) -> Option<&'static LocalAsrDelivery> {
    let (sequence, value) = super::super::update_catalog::contract(runtime.contract())?;
    let mut cache = CACHE.lock().unwrap_or_else(|value| value.into_inner());
    if let Some(&(cached_sequence, delivery)) = cache.get(runtime.id())
        && cached_sequence == sequence
    {
        return Some(delivery);
    }
    let delivery = &*Box::leak(Box::new(parse(value, runtime).ok()?));
    cache.insert(runtime.id(), (sequence, delivery));
    Some(delivery)
}

fn parse(value: serde_json::Value, runtime: Runtime) -> Result<LocalAsrDelivery> {
    let contract: Contract = serde_json::from_value(value)?;
    if contract.schema_version != 1 || contract.windows.architecture != super::ARCHITECTURE {
        bail!("signed local-ASR contract header is invalid");
    }
    let Ok([delivery]) = <[Delivery; 1]>::try_from(contract.windows.components) else {
        bail!("signed local-ASR contract must hold one runtime");
    };
    if delivery.id != runtime.id()
        || delivery.files.is_empty()
        || delivery.files.len() > super::MAX_COMPONENT_FILES
        || delivery.size_bytes == 0
        || delivery.unpacked_size_bytes == 0
    {
        bail!("signed local-ASR delivery is invalid");
    }
    super::super::validate_identifier(&delivery.version)?;
    validate_sha(&delivery.sha256)?;
    let expected_asset = format!(
        "{}-{}-{}.zip",
        delivery.id,
        delivery.version,
        &delivery.sha256[..16]
    );
    if delivery.asset != expected_asset {
        bail!("signed local-ASR asset is not content-addressed");
    }
    super::super::update_catalog::validate_runtime_bundle_asset(
        &delivery.asset,
        &delivery.download_url,
        &delivery.sha256,
        "zip",
    )?;
    let files = delivery
        .files
        .into_iter()
        .map(|file| {
            super::super::receipt::validate_relative_path(std::path::Path::new(&file.path))?;
            validate_sha(&file.sha256)?;
            if file.size_bytes == 0 {
                bail!("signed local-ASR file is empty");
            }
            Ok(LocalAsrFile {
                path: leak(file.path),
                size_bytes: file.size_bytes,
                sha256: leak(file.sha256),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(LocalAsrDelivery {
        id: leak(delivery.id),
        version: leak(delivery.version),
        download_url: leak(delivery.download_url),
        size_bytes: delivery.size_bytes,
        sha256: leak(delivery.sha256),
        unpacked_size_bytes: delivery.unpacked_size_bytes,
        files: Box::leak(files.into_boxed_slice()),
    })
}

fn validate_sha(value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("signed local-ASR digest is invalid");
    }
    Ok(())
}

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

#[test]
fn tracked_contracts_parse_for_their_own_runtime_only() {
    let graphics = include_str!("../../../component-delivery/windows/local-asr-v1.json");
    let processor = include_str!("../../../component-delivery/windows/openvino-v1.json");
    for (runtime, own, other) in [
        (Runtime::Graphics, graphics, processor),
        (Runtime::Processor, processor, graphics),
    ] {
        parse(serde_json::from_str(own).unwrap(), runtime).unwrap();
        assert!(parse(serde_json::from_str(other).unwrap(), runtime).is_err());
    }
}
