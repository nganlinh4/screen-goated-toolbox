//! Cache requests survive a restart. Only the WebView2 owner can evict its
//! disk cache. The application never walks a profile to delete browser files.
use super::storage_files::{guard_ancestors, mark_for_deletion};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use webview2_com::{
    ClearBrowsingDataCompletedHandler, CoTaskMemPWSTR,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, ICoreWebView2, ICoreWebView2_13,
        ICoreWebView2Profile2,
    },
};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
};
use windows::core::{Interface, PWSTR};

const REQUEST: &str = "sgt-disk-cache.pending";
const CONTENT: &[u8] = b"SGT WebView2 disk cache v1\n";

fn supported(name: &str) -> bool {
    use super::webview_runtime::Profile;
    let is_one_of = |profiles: &[Profile], name: &str| {
        profiles.iter().any(|profile| name == profile.directory())
    };
    #[cfg(feature = "recorder-worker")]
    {
        is_one_of(&[Profile::Common, Profile::Recorder], name)
    }
    #[cfg(not(feature = "recorder-worker"))]
    {
        let base = name
            .rsplit_once('-')
            .and_then(|(base, suffix)| {
                suffix
                    .parse::<usize>()
                    .ok()
                    .filter(|slot| {
                        (1..super::renderer_supervisor::PROFILE_SLOTS).contains(slot)
                            && suffix == slot.to_string()
                    })
                    .map(|_| base)
            })
            .unwrap_or(name);
        is_one_of(
            &[
                Profile::Common,
                Profile::Recorder,
                Profile::ResultNavigation,
                Profile::ComputerControlOrb,
                Profile::CreationDebug,
            ],
            name,
        ) || is_one_of(
            &[
                Profile::ResultCompositor,
                Profile::StatusCompositor,
                Profile::RealtimeCompositor,
            ],
            base,
        ) || matches!(
            base,
            "result-compositor-software" | "status-compositor-software"
        )
    }
}

/// Only accept an exact managed default profile. Environment redirects and
/// private browser profiles must never become targets of a settings action.
fn request_path(root: &Path, profile: &Path) -> Option<PathBuf> {
    let folder = profile.parent()?.parent()?;
    let name = folder.file_name()?.to_str()?;
    if folder.parent()? != root || !supported(name) || profile != folder.join("EBWebView/Default") {
        return None;
    }
    Some(folder.join(REQUEST))
}

fn claim(path: &Path) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let metadata = file.metadata()?;
    let mut contents = [0; CONTENT.len()];
    if !metadata.is_file()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || metadata.len() != CONTENT.len() as u64
        || file.read_exact(&mut contents).is_err()
        || contents != CONTENT
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unknown browser cache request",
        ));
    }
    Ok(file)
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn can_clear(name: &str) -> bool {
    supported(name)
        && std::env::var_os("SGT_CREATION_WEBVIEW2_DATA_DIR").is_none()
        && std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none()
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn pending(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder.join(REQUEST)).is_ok_and(|meta| {
        meta.is_file()
            && meta.len() == CONTENT.len() as u64
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
    })
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn queue(root: &Path, name: &str) -> io::Result<()> {
    use std::io::Write;
    if !can_clear(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "External browser profile",
        ));
    }
    let profile = root.join(name).join("EBWebView/Default");
    let _guards = guard_ancestors(&profile)?.ok_or(io::ErrorKind::NotFound)?;
    let path = request_path(root, &profile).ok_or(io::ErrorKind::InvalidInput)?;
    match File::create_new(&path) {
        Ok(mut file) => file.write_all(CONTENT),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => claim(&path).map(drop),
        Err(error) => Err(error),
    }
}

pub(crate) fn on_open(core: &ICoreWebView2) {
    // This runs on the owning apartment. No wait, extra browser, or cross-thread COM.
    if std::env::var_os("SGT_CREATION_WEBVIEW2_DATA_DIR").is_some()
        || std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some()
    {
        return;
    }
    let root = crate::paths::app_sgt_dir().join("webview_data");
    if let Err(error) = dispatch(core, &root) {
        crate::log_info!("[Storage] WebView disk cache request deferred: {error}");
    }
}

fn dispatch(core: &ICoreWebView2, root: &Path) -> anyhow::Result<()> {
    let profile = unsafe { core.cast::<ICoreWebView2_13>()?.Profile()? };
    let mut path = PWSTR::null();
    unsafe { profile.ProfilePath(&mut path)? };
    if path.is_null() {
        return Ok(());
    }
    let path = PathBuf::from(CoTaskMemPWSTR::from(path).to_string());
    let Some(request) = request_path(root, &path) else {
        return Ok(());
    };
    if !request.try_exists()? {
        return Ok(());
    }
    let Some(_guards) = guard_ancestors(&path)? else {
        return Ok(());
    };
    let file = claim(&request)?;
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        if result.is_ok() {
            if let Err(error) = mark_for_deletion(&file) {
                crate::log_info!("[Storage] Could not finish disk cache request: {error}");
            }
        } else {
            crate::log_info!("[Storage] WebView disk cache request will retry");
        }
        Ok(())
    }));
    unsafe {
        profile
            .cast::<ICoreWebView2Profile2>()?
            .ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, &handler)?;
    }
    Ok(())
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "webview_cache_smoke_tests.rs"]
mod smoke;

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_known_profiles_and_bounded_compositor_slots_can_request_eviction() {
        let root = Path::new(r"C:\app\webview_data");
        for name in [
            "common",
            "result-navigation",
            "screen-recorder-worker",
            "status-compositor-2",
            "result-compositor-software-1",
            "realtime-compositor",
            "cc-orb",
        ] {
            let folder = root.join(name);
            assert_eq!(
                request_path(root, &folder.join("EBWebView/Default")),
                Some(folder.join(REQUEST))
            );
        }
        for name in [
            "unknown",
            "common-1",
            "status-compositor-3",
            "common/../common",
            "cc-orb-1",
        ] {
            assert!(request_path(root, &root.join(name).join("EBWebView/Default")).is_none());
        }
        assert!(request_path(root, &root.join("common/EBWebView/Profile 1")).is_none());
        assert!(request_path(root, Path::new(r"D:\common\EBWebView\Default")).is_none());
    }

    #[test]
    fn pending_request_survives_failure_and_only_its_handle_is_removed_on_success() {
        let temp = crate::paths::TestTempDir::new("browser-cache");
        let root = temp.path();
        let folder = root.join("common");
        let profile = folder.join("EBWebView/Default");
        fs::create_dir_all(profile.join("Cache")).unwrap();
        fs::write(profile.join("IndexedDB"), b"projects").unwrap();
        let request = folder.join(REQUEST);
        queue(root, "common").unwrap();
        queue(root, "common").unwrap();
        let first = claim(&request).unwrap();
        assert!(claim(&request).is_err());
        drop(first);
        assert!(pending(&folder));
        mark_for_deletion(&claim(&request).unwrap()).unwrap();
        assert!(!pending(&folder));
        assert_eq!(fs::read(profile.join("IndexedDB")).unwrap(), b"projects");
        fs::write(&request, b"unexpected").unwrap();
        assert!(queue(root, "common").is_err());
        assert!(claim(&request).is_err());
        assert_eq!(fs::read(&request).unwrap(), b"unexpected");
    }
}
