//! Reads newer versions of a worker from the signed update catalog.

use std::sync::PoisonError;

use anyhow::{Result, bail};
use serde::Deserialize;

use super::{AiWorker, DeliveredFile, Delivery};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    schema_version: u32,
    architecture: String,
    component: Component,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Component {
    protocol: Option<String>,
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

impl AiWorker {
    pub(super) fn updated_delivery(&self) -> Option<&'static Delivery> {
        let (sequence, value) = super::super::update_catalog::contract(self.contract)?;
        let mut updated = self
            .state
            .updated
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((known, delivery)) = *updated
            && known == sequence
        {
            return Some(delivery);
        }
        let delivery = Box::leak(Box::new(self.parse(value).ok()?));
        *updated = Some((sequence, delivery));
        Some(delivery)
    }

    pub(in crate::component_registry) fn parse(
        &self,
        value: serde_json::Value,
    ) -> Result<Delivery> {
        let contract: Contract = serde_json::from_value(value)?;
        let delivery = contract.component;
        (self.compatible)(&delivery.version, delivery.protocol.as_deref())
            .map_err(anyhow::Error::msg)?;
        if contract.schema_version != 1
            || contract.architecture != super::ARCHITECTURE
            || delivery.id != self.id
            || delivery.files.is_empty()
            || delivery.files.len() > super::MAX_COMPONENT_FILES
            || delivery.size_bytes == 0
            || delivery.unpacked_size_bytes == 0
        {
            bail!("signed component delivery is invalid");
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
            bail!("signed component asset is not content-addressed");
        }
        super::super::update_catalog::validate_runtime_bundle_asset(
            &delivery.asset,
            &delivery.download_url,
            &delivery.sha256,
            "zip",
        )?;
        if !self
            .needs
            .iter()
            .chain([&self.executable])
            .all(|required| delivery.files.iter().any(|file| file.path == *required))
        {
            bail!("signed component inventory does not match its protocol");
        }
        let files = delivery
            .files
            .into_iter()
            .map(|file| {
                super::super::receipt::validate_relative_path(std::path::Path::new(&file.path))?;
                validate_sha(&file.sha256)?;
                if file.size_bytes == 0 {
                    bail!("signed component file is empty");
                }
                Ok(DeliveredFile {
                    path: leak(file.path),
                    size_bytes: file.size_bytes,
                    sha256: leak(file.sha256),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Delivery {
            version: leak(delivery.version),
            asset: leak(delivery.asset),
            download_url: leak(delivery.download_url),
            size_bytes: delivery.size_bytes,
            sha256: leak(delivery.sha256),
            unpacked_size_bytes: delivery.unpacked_size_bytes,
            files: Box::leak(files.into_boxed_slice()),
        })
    }
}

fn validate_sha(value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("signed component digest is invalid");
    }
    Ok(())
}

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}
