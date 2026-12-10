use std::cmp::Reverse;
use std::collections::HashSet;
use std::io::Read;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::parse_verified;

// Stable identity of the append-only sgt-runtime-bundles release. Enumerating
// assets directly avoids downloading the growing embedded asset list in metadata.
const ASSETS_API: &str =
    "https://api.github.com/repos/nganlinh4/screen-goated-toolbox/releases/322595086/assets";
const PAGE_SIZE: usize = 100;
const PREFIX: &str = "sgt-component-catalog-v";
const MAX_RELEASE_RESPONSE: u64 = 2 * 1024 * 1024;
const MAX_CATALOG_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

pub(super) struct Candidate {
    pub(super) name: String,
    pub(super) catalog: Vec<u8>,
    pub(super) signature: Vec<u8>,
}

/// Bounds one discovery round, enumeration and downloads together.
const DISCOVERY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// Catalog downloads one round may attempt; later rounds continue past
/// candidates already rejected.
const MAX_CANDIDATE_DOWNLOADS: usize = 16;

/// Published catalog assets are immutable, so one that cannot activate on
/// this host (another host range, a bad digest or signature) is skipped for
/// the rest of the process instead of being downloaded on every refresh.
static REJECTED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Finds the highest signed catalog at or above `minimum_sequence` that this
/// host accepts.
pub(super) fn fetch_highest_compatible(minimum_sequence: u64) -> Result<Candidate> {
    let deadline = Instant::now() + DISCOVERY_DEADLINE;
    let assets = catalog_assets(|page| {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            bail!("component catalog enumeration timed out");
        }
        let response = crate::api::client::with_request_timeout(
            crate::api::client::UREQ_AGENT
                .get(format!("{ASSETS_API}?per_page={PAGE_SIZE}&page={page}"))
                .header("User-Agent", "ScreenGoatedToolbox-ComponentCatalog"),
            Some(remaining.min(std::time::Duration::from_secs(10))),
        )
        .call()
        .context("component catalog release lookup failed")?;
        let bytes = read_bounded(response.into_body().into_reader(), MAX_RELEASE_RESPONSE)?;
        serde_json::from_slice(&bytes).context("component catalog asset page is invalid")
    })?;
    let mut rejected = REJECTED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    select_candidate(
        &assets,
        minimum_sequence,
        &mut rejected,
        &mut |asset, maximum| download(asset, maximum, deadline),
        &|catalog, signature| parse_verified(catalog, signature).map(|parsed| parsed.sequence),
    )
}

/// Downloads one asset up to a byte bound.
type AssetDownload<'a> = dyn FnMut(&Asset, u64) -> Result<Vec<u8>> + 'a;
/// The sequence of a signed catalog this host accepts, or why it cannot.
type CatalogVerifier<'a> = dyn Fn(&[u8], &[u8]) -> Result<u64> + 'a;

/// Tries candidates from the highest sequence down. A failed download is
/// transient and moves on to the next candidate; a candidate that downloads
/// but cannot activate here is remembered in `rejected`.
fn select_candidate(
    assets: &[Asset],
    minimum_sequence: u64,
    rejected: &mut HashSet<String>,
    download: &mut AssetDownload<'_>,
    verified_sequence: &CatalogVerifier<'_>,
) -> Result<Candidate> {
    let mut catalogs = assets
        .iter()
        .filter(|asset| !rejected.contains(&asset.name))
        .filter_map(|asset| parse_catalog_name(&asset.name).map(|parts| (parts, asset)))
        .filter(|((sequence, _), _)| *sequence >= minimum_sequence)
        .collect::<Vec<_>>();
    catalogs.sort_by_key(|candidate| Reverse(candidate.0.0));
    let mut first_failure = None;
    for ((sequence, digest_prefix), catalog_asset) in
        catalogs.into_iter().take(MAX_CANDIDATE_DOWNLOADS)
    {
        let stem = catalog_asset.name.trim_end_matches(".json");
        let signature_name = format!("{stem}.sig");
        let Some(signature_asset) = assets
            .iter()
            .find(|asset| asset.name == signature_name && asset.size == 64)
        else {
            continue;
        };
        let downloaded = download(catalog_asset, MAX_CATALOG_BYTES)
            .and_then(|catalog| Ok((catalog, download(signature_asset, 64)?)));
        let (catalog, signature) = match downloaded {
            Ok(bytes) => bytes,
            Err(error) => {
                crate::log_info!(
                    "[Components] skipping component catalog {}: {error:#}",
                    catalog_asset.name
                );
                first_failure.get_or_insert(error);
                continue;
            }
        };
        let actual = format!("{:x}", Sha256::digest(&catalog));
        if !actual.starts_with(&digest_prefix)
            || verified_sequence(&catalog, &signature).ok() != Some(sequence)
        {
            rejected.insert(catalog_asset.name.clone());
            continue;
        }
        return Ok(Candidate {
            name: catalog_asset.name.clone(),
            catalog,
            signature,
        });
    }
    match first_failure {
        Some(error) => {
            Err(error.context("no newer compatible signed component catalog was verified"))
        }
        None => bail!("no newer compatible signed component catalog is available"),
    }
}

fn catalog_assets(mut fetch: impl FnMut(u32) -> Result<Vec<Asset>>) -> Result<Vec<Asset>> {
    let mut catalogs = Vec::new();
    for page in 1.. {
        let assets = fetch(page)?;
        let count = assets.len();
        if count > PAGE_SIZE {
            bail!("component asset page exceeded its entry limit");
        }
        catalogs.extend(assets.into_iter().filter(|asset| {
            let json_name = asset
                .name
                .strip_suffix(".sig")
                .map(|stem| format!("{stem}.json"));
            parse_catalog_name(json_name.as_deref().unwrap_or(&asset.name)).is_some()
        }));
        if count < PAGE_SIZE {
            return Ok(catalogs);
        }
    }
    unreachable!("bounded enumeration deadline stops before page-number exhaustion")
}

pub(super) fn parse_catalog_name(name: &str) -> Option<(u64, String)> {
    let body = name.strip_prefix(PREFIX)?.strip_suffix(".json")?;
    let (sequence, digest) = body.split_once('-')?;
    if sequence.len() != 6
        || digest.len() != 16
        || !sequence.bytes().all(|byte| byte.is_ascii_digit())
        || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    Some((sequence.parse().ok()?, digest.to_ascii_lowercase()))
}

fn download(asset: &Asset, maximum: u64, deadline: Instant) -> Result<Vec<u8>> {
    if asset.size == 0 || asset.size > maximum {
        bail!("component catalog asset has an invalid declared size");
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        bail!("component catalog discovery timed out");
    }
    let response = crate::api::client::with_request_timeout(
        crate::api::client::UREQ_DOWNLOAD_AGENT
            .get(&asset.browser_download_url)
            .header("User-Agent", "ScreenGoatedToolbox-ComponentCatalog"),
        Some(remaining.min(DOWNLOAD_TIMEOUT)),
    )
    .call()
    .with_context(|| format!("component catalog asset download failed: {}", asset.name))?;
    if response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|size| size != asset.size)
    {
        bail!("component catalog response length is invalid");
    }
    let bytes = read_bounded(response.into_body().into_reader(), asset.size)?;
    if bytes.len() as u64 != asset.size {
        bail!("component catalog asset length is invalid");
    }
    Ok(bytes)
}

fn read_bounded(mut reader: impl Read, maximum: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take(maximum.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > maximum {
        bail!("component catalog response exceeded its size limit");
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::parse_catalog_name;
    #[test]
    fn catalog_and_signature_can_follow_many_unrelated_pages() {
        let mut pages = 0;
        let assets = super::catalog_assets(|page| {
            pages += 1;
            let count = if page <= 4 { super::PAGE_SIZE } else { 1 };
            Ok((0..count)
                .map(|index| super::Asset {
                    name: if page == 4 && index == 99 {
                        "sgt-component-catalog-v000012-0123456789abcdef.json".into()
                    } else if page == 5 {
                        "sgt-component-catalog-v000012-0123456789abcdef.sig".into()
                    } else {
                        format!("package-{page}-{index}.zip")
                    },
                    size: 64,
                    browser_download_url: String::new(),
                })
                .collect())
        })
        .unwrap();
        assert_eq!(pages, 5);
        assert_eq!(assets.len(), 2);
        assert!(assets[0].name.ends_with(".json"));
        assert!(assets[1].name.ends_with(".sig"));
    }

    fn asset(name: &str, size: u64) -> super::Asset {
        super::Asset {
            name: name.into(),
            size,
            browser_download_url: name.into(),
        }
    }

    fn catalog_pair(sequence: u64, body: &[u8]) -> [super::Asset; 2] {
        use sha2::Digest as _;
        let digest = format!("{:x}", sha2::Sha256::digest(body));
        let stem = format!("sgt-component-catalog-v{sequence:06}-{}", &digest[..16]);
        [
            asset(&format!("{stem}.json"), body.len() as u64),
            asset(&format!("{stem}.sig"), 64),
        ]
    }

    #[test]
    fn a_failed_or_incompatible_candidate_does_not_hide_an_older_compatible_one() {
        let assets = [
            catalog_pair(9, b"unreachable"),
            catalog_pair(8, b"other host"),
            catalog_pair(7, b"compatible"),
            catalog_pair(6, b"older"),
        ]
        .concat();
        let attempts = std::cell::RefCell::new(Vec::new());
        let mut download = |asset: &super::Asset, _maximum: u64| {
            attempts.borrow_mut().push(asset.name.clone());
            if asset.name.contains("v000009") && asset.name.ends_with(".json") {
                anyhow::bail!("transient network failure");
            }
            Ok(if asset.name.ends_with(".sig") {
                vec![0; 64]
            } else if asset.name.contains("v000008") {
                b"other host".to_vec()
            } else {
                b"compatible".to_vec()
            })
        };
        let verify = |catalog: &[u8], _signature: &[u8]| -> anyhow::Result<u64> {
            if catalog == b"compatible" {
                Ok(7)
            } else {
                anyhow::bail!("signed component catalog is not compatible with this host")
            }
        };
        let mut rejected = std::collections::HashSet::new();
        let selected =
            super::select_candidate(&assets, 0, &mut rejected, &mut download, &verify).unwrap();
        assert!(selected.name.contains("v000007"));
        assert!(rejected.iter().any(|name| name.contains("v000008")));
        assert!(!rejected.iter().any(|name| name.contains("v000009")));

        // The next round skips the immutable incompatible catalog entirely and
        // still retries the one whose download failed.
        attempts.borrow_mut().clear();
        super::select_candidate(&assets, 0, &mut rejected, &mut download, &verify).unwrap();
        let attempted = attempts.borrow();
        assert!(!attempted.iter().any(|name| name.contains("v000008")));
        assert!(attempted.iter().any(|name| name.contains("v000009")));
    }

    #[test]
    fn only_catalogs_at_or_above_the_minimum_are_downloaded() {
        let assets = catalog_pair(5, b"active").to_vec();
        let mut download = |_: &super::Asset, _: u64| -> anyhow::Result<Vec<u8>> {
            panic!("an already active catalog must not be downloaded again")
        };
        let verify = |_: &[u8], _: &[u8]| -> anyhow::Result<u64> { Ok(5) };
        let Err(error) = super::select_candidate(
            &assets,
            6,
            &mut std::collections::HashSet::new(),
            &mut download,
            &verify,
        ) else {
            panic!("an already active catalog is not a newer candidate");
        };
        assert!(error.to_string().contains("no newer compatible"));
    }

    #[test]
    fn failed_page_does_not_return_a_partial_catalog_listing() {
        assert!(super::catalog_assets(|_| anyhow::bail!("network failed")).is_err());
        assert!(super::read_bounded(std::io::Cursor::new(b"1234"), 3).is_err());
    }

    #[test]
    #[ignore = "fetches and verifies the published component catalog without activating it"]
    fn published_catalog_verifies_after_paginated_discovery() {
        let candidate = super::fetch_highest_compatible(0).unwrap();
        super::super::parse_verified(&candidate.catalog, &candidate.signature).unwrap();
        println!(
            "verified component catalog {} bytes={}",
            candidate.name,
            candidate.catalog.len()
        );
    }

    #[test]
    fn catalog_asset_identity_is_strict() {
        assert_eq!(
            parse_catalog_name("sgt-component-catalog-v000012-0123456789abcdef.json"),
            Some((12, "0123456789abcdef".to_string()))
        );
        for invalid in [
            "sgt-component-catalog-v12-0123456789abcdef.json",
            "sgt-component-catalog-v000012-0123456789abcdeg.json",
            "sgt-component-catalog-v000012-0123456789abcdef.sig",
            "prefix-sgt-component-catalog-v000012-0123456789abcdef.json",
        ] {
            assert_eq!(parse_catalog_name(invalid), None);
        }
    }
}
