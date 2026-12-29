//! Verified plug-and-play delivery for product fonts and result-rendering assets
//! (KaTeX + GridJS). Keeps ~2.6 MB of static font/JS/CSS payloads out of the
//! signed host executable while loading instantaneously from verified local
//! storage once installed.

use std::collections::HashMap;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use sha2::{Digest, Sha256};

use crate::component_registry::{OwnedComponentFile, ui_cache};

pub(crate) const SHELL_FONT_PATH: &str = "GoogleSansFlex-Shell.ttf";
pub(crate) const WEB_FONT_PATH: &str = "GoogleSansFlex-Web.woff2";
pub(crate) const KATEX_JS_PATH: &str = "katex/katex.min.js";
pub(crate) const KATEX_CSS_PATH: &str = "katex/katex.min.css";
pub(crate) const GRIDJS_JS_PATH: &str = "gridjs/gridjs.min.js";
pub(crate) const GRIDJS_CSS_PATH: &str = "gridjs/gridjs.min.css";

struct PackContract<'a> {
    id: &'static str,
    asset: &'static str,
    download_url: &'static str,
    size_bytes: u64,
    sha256: [u8; 32],
    cache_key: &'static str,
    unpacked_size_bytes: u64,
    files: &'a [PackFile],
}

struct PackFile {
    path: &'static str,
    size_bytes: u64,
    sha256: [u8; 32],
}

type PackBytes = HashMap<&'static str, Arc<[u8]>>;

struct PackState {
    loaded: OnceLock<PackBytes>,
    downloading: AtomicBool,
    retry_after: Mutex<Option<Instant>>,
}

impl PackState {
    fn new() -> Self {
        Self {
            loaded: OnceLock::new(),
            downloading: AtomicBool::new(false),
            retry_after: Mutex::new(None),
        }
    }
}

static FONTS_CONTRACT: PackContract<'static> =
    include!(concat!(env!("OUT_DIR"), "/fonts_delivery.rs"));
static RESULT_ASSETS_CONTRACT: PackContract<'static> =
    include!(concat!(env!("OUT_DIR"), "/result_assets_delivery.rs"));

static FONTS_STATE: LazyLock<PackState> = LazyLock::new(PackState::new);
static RESULT_STATE: LazyLock<PackState> = LazyLock::new(PackState::new);
static EGUI_REFRESH_CTX: LazyLock<Mutex<Option<eframe::egui::Context>>> =
    LazyLock::new(|| Mutex::new(None));

/// Register the egui context so fonts hot-swap immediately after first-run download.
pub(crate) fn register_egui_font_refresh(ctx: eframe::egui::Context) {
    if let Ok(mut slot) = EGUI_REFRESH_CTX.lock() {
        *slot = Some(ctx);
    }
}

/// Start background verified downloads for any UI asset packs not yet installed.
pub(crate) fn warm_in_background() {
    ensure_pack_background(&FONTS_CONTRACT, &FONTS_STATE, true);
    ensure_pack_background(&RESULT_ASSETS_CONTRACT, &RESULT_STATE, false);
}

pub(crate) fn shell_font_bytes() -> Option<Arc<[u8]>> {
    get_file(&FONTS_CONTRACT, &FONTS_STATE, SHELL_FONT_PATH, true)
}

pub(crate) fn web_font_bytes() -> Option<Arc<[u8]>> {
    get_file(&FONTS_CONTRACT, &FONTS_STATE, WEB_FONT_PATH, true)
}

/// The renderer heartbeat must never initiate a disk read or start a download.
pub(crate) fn web_font_loaded() -> bool {
    FONTS_STATE.loaded.get().is_some()
}

pub(crate) fn result_asset_bytes(relative_path: &str) -> Option<Arc<[u8]>> {
    get_file(&RESULT_ASSETS_CONTRACT, &RESULT_STATE, relative_path, false)
}

pub(crate) fn result_asset_text(relative_path: &str) -> Option<Arc<str>> {
    let bytes = result_asset_bytes(relative_path)?;
    std::str::from_utf8(&bytes).ok().map(Arc::<str>::from)
}

pub(crate) fn result_assets_ready() -> bool {
    load_pack_cached(&RESULT_ASSETS_CONTRACT, &RESULT_STATE, false).is_some()
}

fn get_file(
    contract: &'static PackContract,
    state: &'static PackState,
    relative_path: &str,
    notify_egui: bool,
) -> Option<Arc<[u8]>> {
    let pack = load_pack_cached(contract, state, notify_egui)?;
    pack.get(relative_path).cloned()
}

fn load_pack_cached(
    contract: &'static PackContract,
    state: &'static PackState,
    notify_egui: bool,
) -> Option<&'static PackBytes> {
    if let Some(pack) = state.loaded.get() {
        return Some(pack);
    }
    if let Some(pack) = read_verified_from_disk(contract) {
        return Some(state.loaded.get_or_init(|| pack));
    }
    #[cfg(test)]
    if let Some(pack) = test_fixture_pack(contract) {
        return Some(state.loaded.get_or_init(|| pack));
    }
    ensure_pack_background(contract, state, notify_egui);
    None
}

fn ensure_pack_background(
    contract: &'static PackContract,
    state: &'static PackState,
    notify_egui: bool,
) {
    if state.loaded.get().is_some()
        || state
            .retry_after
            .lock()
            .unwrap()
            .is_some_and(|deadline| Instant::now() < deadline)
    {
        return;
    }
    if state
        .downloading
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    if crate::task_runtime::spawn(
        crate::task_runtime::TaskClass::Io,
        "ui-assets-install",
        move |_| {
            match install_once(contract) {
                Ok(pack) => {
                    state.loaded.get_or_init(|| pack);
                    if notify_egui {
                        // configure_fonts registers this context again.
                        let context = EGUI_REFRESH_CTX.lock().unwrap().clone();
                        if let Some(ctx) = context {
                            crate::gui::utils::configure_fonts(&ctx);
                            ctx.request_repaint();
                        }
                    }
                    crate::log_info!("[UIAssets] Installed verified pack {}", contract.id);
                }
                Err(error) => {
                    *state.retry_after.lock().unwrap() =
                        Some(Instant::now() + Duration::from_secs(10));
                    crate::log_info!(
                        "[UIAssets] Deferred pack {} unavailable: {error:#}",
                        contract.id
                    );
                }
            }
            state.downloading.store(false, Ordering::Release);
        },
    )
    .is_err()
    {
        state.downloading.store(false, Ordering::Release);
    }
}

fn install_once(contract: &PackContract) -> Result<PackBytes> {
    // The host and the renderer may start simultaneously on a clean install.
    let dir = pack_dir(contract);
    let _guard = ui_cache::lock_install(&dir)?;
    let pack = match read_verified_from_disk(contract) {
        Some(pack) => pack,
        None => download_and_install(contract)?,
    };
    let files = contract.files.iter().map(|file| OwnedComponentFile {
        path: PathBuf::from(file.path),
        size_bytes: file.size_bytes,
        sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(file.sha256)),
    });
    if let Err(error) = ui_cache::record_verified(&dir, contract.id, contract.cache_key, files) {
        crate::log_info!("[UIAssets] Cache maintenance deferred: {error:#}");
    }
    Ok(pack)
}

fn pack_dir(contract: &PackContract) -> PathBuf {
    crate::paths::app_runtime_local_data_dir()
        .join("ui-assets")
        .join(contract.id)
        .join(contract.cache_key)
}

fn read_verified_from_disk(contract: &PackContract) -> Option<PackBytes> {
    let dir = pack_dir(contract);
    let mut loaded = HashMap::with_capacity(contract.files.len());
    for file in contract.files {
        let path = resolve_safe_path(&dir, file.path)?;
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() != file.size_bytes {
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        if bytes.len() as u64 != file.size_bytes || sha256(&bytes) != file.sha256 {
            return None;
        }
        loaded.insert(file.path, Arc::<[u8]>::from(bytes));
    }
    Some(loaded)
}

fn download_and_install(contract: &PackContract) -> Result<PackBytes> {
    let response = crate::api::client::UREQ_DOWNLOAD_AGENT
        .get(contract.download_url)
        .header("User-Agent", "ScreenGoatedToolbox-UIAssets")
        .call()
        .with_context(|| format!("download {}", contract.asset))?;
    let mut archive_bytes = Vec::with_capacity(contract.size_bytes as usize);
    response
        .into_body()
        .into_reader()
        .take(contract.size_bytes + 1)
        .read_to_end(&mut archive_bytes)
        .with_context(|| format!("read {}", contract.asset))?;
    if archive_bytes.len() as u64 != contract.size_bytes
        || sha256(&archive_bytes) != contract.sha256
    {
        bail!("{} failed archive integrity verification", contract.asset);
    }

    let extracted = extract_verified_zip(&archive_bytes, contract)?;
    let dir = pack_dir(contract);
    for file in contract.files {
        ui_cache::write_file(&dir, Path::new(file.path), &extracted[file.path])?;
    }
    Ok(extracted)
}

fn extract_verified_zip(archive_bytes: &[u8], contract: &PackContract) -> Result<PackBytes> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(archive_bytes)).context("open UI asset zip")?;
    if archive.len() != contract.files.len() {
        bail!("unexpected UI asset archive entry count");
    }
    let mut total = 0_u64;
    let mut out = HashMap::with_capacity(contract.files.len());

    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if entry.is_dir() || entry.is_symlink() {
            bail!("UI asset archive contains non-regular entry");
        }
        let name = entry.name()?;
        let spec = contract
            .files
            .iter()
            .find(|file| file.path == name)
            .ok_or_else(|| anyhow::anyhow!("undeclared UI asset entry {name}"))?;
        if out.contains_key(spec.path) {
            bail!("duplicate UI asset entry {name}");
        }
        let mut data = Vec::with_capacity(spec.size_bytes as usize);
        entry.take(spec.size_bytes + 1).read_to_end(&mut data)?;
        if data.len() as u64 != spec.size_bytes || sha256(&data) != spec.sha256 {
            bail!("UI asset entry {} failed checksum verification", spec.path);
        }
        total = total
            .checked_add(spec.size_bytes)
            .ok_or_else(|| anyhow::anyhow!("unpacked UI asset size overflow"))?;
        if total > contract.unpacked_size_bytes {
            bail!("UI asset archive exceeded declared unpacked size");
        }
        out.insert(spec.path, Arc::<[u8]>::from(data));
    }
    if out.len() != contract.files.len() || total != contract.unpacked_size_bytes {
        bail!("UI asset archive is incomplete");
    }
    Ok(out)
}

fn resolve_safe_path(root: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains('\\') {
        return None;
    }
    let mut out = root.to_path_buf();
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        out.push(segment);
    }
    Some(out)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Test-only hermetic loader verifying tracked repo source files against the
/// compiled delivery contract's exact SHA-256 digests without touching network.
#[cfg(test)]
fn test_fixture_pack(contract: &PackContract) -> Option<PackBytes> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut loaded = HashMap::with_capacity(contract.files.len());
    for file in contract.files {
        let bytes = match (contract.id, file.path) {
            ("product-fonts-windows", SHELL_FONT_PATH) => {
                fs::read(manifest_dir.join("assets/GoogleSansFlex-Shell.ttf")).ok()?
            }
            ("product-fonts-windows", WEB_FONT_PATH) => {
                fs::read(manifest_dir.join("assets/GoogleSansFlex-Web.woff2")).ok()?
            }
            ("result-rendering-assets", KATEX_JS_PATH) => {
                let dir = manifest_dir.join("src/overlay/result/scene_compositor/vendor/katex");
                let lic = fs::read_to_string(dir.join("KATEX-LICENSE.txt")).ok()?;
                let js = fs::read_to_string(dir.join("katex-0.19.2.min.js")).ok()?;
                format!("/*\n{lic}\n*/\n{js}").into_bytes()
            }
            ("result-rendering-assets", KATEX_CSS_PATH) => {
                let raw =
                    fs::read_to_string(manifest_dir.join(
                        "src/overlay/result/scene_compositor/vendor/katex/katex-0.19.2.min.css",
                    ))
                    .ok()?;
                // Match package_ui_assets.py URL rewriting
                let mut out = String::with_capacity(raw.len());
                let mut rest = raw.as_str();
                while let Some(idx) = rest.find("src:url(fonts/") {
                    out.push_str(&rest[..idx]);
                    let after = &rest[idx + "src:url(fonts/".len()..];
                    let end_file = after.find(".woff2)")?;
                    let fname = &after[..end_file + ".woff2".len()];
                    let end_rule = after.find('}')?;
                    out.push_str(&format!("src:url('katex-fonts/{fname}') format('woff2')"));
                    rest = &after[end_rule..];
                }
                out.push_str(rest);
                out.into_bytes()
            }
            ("result-rendering-assets", GRIDJS_JS_PATH) => {
                let dir = manifest_dir.join("src/overlay/result/scene_compositor/vendor");
                let g = fs::read_to_string(dir.join("GRIDJS-LICENSE.txt")).ok()?;
                let p = fs::read_to_string(dir.join("PREACT-LICENSE.txt")).ok()?;
                let js = fs::read_to_string(dir.join("gridjs-6.2.0.min.js")).ok()?;
                format!("/*\n{g}\n{p}\n*/\n{js}").into_bytes()
            }
            ("result-rendering-assets", GRIDJS_CSS_PATH) => fs::read(
                manifest_dir
                    .join("src/overlay/result/scene_compositor/vendor/gridjs-6.2.0.min.css"),
            )
            .ok()?,
            ("result-rendering-assets", p) if p.starts_with("katex/fonts/") => {
                let name = p.strip_prefix("katex/fonts/")?;
                fs::read(
                    manifest_dir
                        .join("src/overlay/result/scene_compositor/vendor/katex/fonts")
                        .join(name),
                )
                .ok()?
            }
            _ => return None,
        };
        if bytes.len() as u64 != file.size_bytes || sha256(&bytes) != file.sha256 {
            return None;
        }
        loaded.insert(file.path, Arc::<[u8]>::from(bytes));
    }
    Some(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn compiled_ui_asset_contracts_match_tracked_sources() {
        assert!(shell_font_bytes().is_some());
        assert!(web_font_bytes().is_some());
        assert!(result_asset_text(KATEX_JS_PATH).is_some());
        assert!(result_asset_text(KATEX_CSS_PATH).is_some());
        assert!(result_asset_text(GRIDJS_JS_PATH).is_some());
        assert!(result_asset_text(GRIDJS_CSS_PATH).is_some());
        assert!(result_asset_bytes("katex/fonts/KaTeX_Main-Regular.woff2").is_some());
    }

    #[test]
    fn zip_extraction_verifies_exact_inventory_and_rejects_tampering() {
        let payload = b"hello font";
        let hash = sha256(payload);
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            zip.start_file("a.bin", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(payload).unwrap();
            zip.finish().unwrap();
        }
        let contract = PackContract {
            id: "test",
            asset: "test.zip",
            download_url: "https://example.invalid/test.zip",
            size_bytes: buf.len() as u64,
            sha256: sha256(&buf),
            unpacked_size_bytes: payload.len() as u64,
            cache_key: "test",
            files: &[PackFile {
                path: "a.bin",
                size_bytes: payload.len() as u64,
                sha256: hash,
            }],
        };
        let extracted = extract_verified_zip(&buf, &contract).unwrap();
        assert_eq!(extracted["a.bin"].as_ref(), payload);

        let bad = PackContract {
            files: &[PackFile {
                sha256: [0; 32],
                ..contract.files[0]
            }],
            ..contract
        };
        assert!(extract_verified_zip(&buf, &bad).is_err());
    }
}
