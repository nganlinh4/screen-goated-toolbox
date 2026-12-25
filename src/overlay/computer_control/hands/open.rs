//! Opening an app, a web page, a folder or a document by name.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, IDataObject};
use windows::Win32::UI::Shell::{
    ASSOC_FILTER_NONE, AssocIsDangerous, BHID_DataObject, BHID_EnumItems, FOLDERID_AppsFolder,
    IAssocHandler, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHAssocEnumHandlers,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use super::files;
use super::reins::Reins;
use super::showing::Before;
use super::{Trouble, answer};
use crate::com_scope::ComScope;
use crate::overlay::computer_control::eyes::{likeness, plain};
use crate::overlay::computer_control::trace;
use crate::win_raii::{CoTaskMemGuard, lock_unpoisoned};

/// Names further from an installed app than this are not guessed.
const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
const CLOSE_ENOUGH: f64 = 60.0;
const PAGE_SHOWS_WITHIN: Duration = Duration::from_secs(4);
const SCHEMES: [&str; 4] = ["http", "https", "mailto", "ms-settings"];

#[derive(Debug, PartialEq)]
enum Wanted {
    Link(String),
    Path(String),
    App(String),
}

/// Something that can be opened.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Found {
    /// What people call it.
    pub title: String,
    /// What Windows calls it.
    target: String,
}

pub(super) fn find(what: &str) -> Result<Found> {
    let has_ending = Path::new(what.trim()).extension().is_some();
    if has_ending && let Some(file) = files::called(what) {
        return known(understand(&file.to_string_lossy())?);
    }
    match understand(what)? {
        wanted @ (Wanted::Link(_) | Wanted::Path(_)) => known(wanted),
        Wanted::App(name) => {
            let known = lock_unpoisoned(&KNOWN).clone();
            if let Some(found) = known.and_then(|apps| app_called(&name, &apps)) {
                return Ok(found);
            }
            // It may have been installed a moment ago, or come with Windows
            // without an entry in the Start menu.
            app_called(&name, learn()?.as_ref())
                .or_else(|| command_called(&name))
                .map_or_else(|| file_called(&name), Ok)
        }
    }
}

fn known(wanted: Wanted) -> Result<Found> {
    let (Wanted::Link(target) | Wanted::Path(target) | Wanted::App(target)) = wanted;
    Ok(Found {
        title: target.clone(),
        target,
    })
}

fn file_called(name: &str) -> Result<Found> {
    let file = files::called(name).ok_or_else(|| {
        anyhow!("no installed app and no file of the user is called {name:?}; it may be a website")
    })?;
    known(understand(&file.to_string_lossy())?)
}

type Apps = Vec<(String, String)>;

/// Reading the list takes Windows most of a second, so it is kept.
static KNOWN: Mutex<Option<Arc<Apps>>> = Mutex::new(None);

fn learn() -> Result<Arc<Apps>> {
    let apps = Arc::new(in_shell(installed)?);
    *lock_unpoisoned(&KNOWN) = Some(Arc::clone(&apps));
    Ok(apps)
}

fn app_called(name: &str, apps: &Apps) -> Option<Found> {
    closest(apps, name).map(|(title, id)| Found {
        title: title.clone(),
        target: format!("shell:AppsFolder\\{id}"),
    })
}

impl Found {
    /// The address, when this is a web page.
    pub(super) fn page(&self) -> Option<&str> {
        let is_page = self.target.starts_with("http://") || self.target.starts_with("https://");
        is_page.then_some(self.target.as_str())
    }
}

pub(super) fn open(found: &Found) -> Result<()> {
    let target = found.target.clone();
    in_shell(move || run(&target))
}

pub(in crate::overlay::computer_control) fn parse_url(
    args: &serde_json::Value,
) -> Result<String, String> {
    let raw = args
        .get("url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "url is missing".to_string())?;
    match understand(raw).map_err(|e| e.to_string())? {
        Wanted::Link(url) if url.starts_with("http://") || url.starts_with("https://") => Ok(url),
        _ => Err(format!("{raw:?} is not a valid http or https URL")),
    }
}

pub(super) fn execute_url(url: &str, reins: &Reins) -> serde_json::Value {
    if let Err(why) = reins.check() {
        return answer(0, 1, &[], Some(&Trouble::Stopped(why)));
    }
    let found = Found {
        title: url.to_string(),
        target: url.to_string(),
    };
    let before = Before::now();
    match open(&found) {
        Ok(()) => match before.wait_for_more(PAGE_SHOWS_WITHIN, reins) {
            Ok(is_shown) => {
                trace::event!("event=open_url status=done shown={is_shown}");
                let mut report = serde_json::json!({ "status": "done", "url": url });
                if !is_shown {
                    report["note"] = "Windows took the address, but nothing new came to the \
                        screen yet"
                        .into();
                }
                report
            }
            Err(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
        },
        Err(error) => {
            trace::event!("event=open_url status=problem");
            serde_json::json!({
                "status": "problem",
                "problem": format!("could not open URL: {error:#}"),
            })
        }
    }
}

/// Launch a trusted Windows URI such as `ms-settings:...`.
pub(super) fn launch_uri(uri: &str) -> Result<()> {
    let target = uri.to_string();
    in_shell(move || run(&target))
}

/// Open a file with the program called `app` instead of the usual one. Returns
/// whether Windows offers such a program for this kind of file.
pub(super) fn open_with(found: &Found, app: &str) -> Result<bool> {
    let file = Path::new(&found.target);
    let ending = match file.extension() {
        Some(ending) if file.is_file() => format!(".{}", ending.to_string_lossy()),
        _ => return Ok(false),
    };
    let (file, app) = (found.target.clone(), app.to_string());
    in_shell(move || {
        let programs = programs_for(&ending)?;
        let Some((title, program)) = closest(&programs, &app) else {
            return Ok(false);
        };
        unsafe {
            let file: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&file), None)?;
            let file: IDataObject = file.BindToHandler(None, &BHID_DataObject)?;
            program
                .Invoke(&file)
                .with_context(|| format!("open it with {title}"))?;
        }
        Ok(true)
    })
}

/// What "Open with" offers for files ending like that.
fn programs_for(ending: &str) -> Result<Vec<(String, IAssocHandler)>> {
    let mut programs = Vec::new();
    unsafe {
        let offered = SHAssocEnumHandlers(&HSTRING::from(ending), ASSOC_FILTER_NONE)?;
        loop {
            let mut next = [None];
            if offered.Next(&mut next, None).is_err() {
                break;
            }
            let Some(program) = next[0].take() else {
                break;
            };
            // Some entries are left over from programs that are gone.
            if let Ok(title) = program.GetUIName() {
                let _owned = CoTaskMemGuard::new(title.0.cast());
                programs.push((title.to_string()?, program));
            }
        }
    }
    Ok(programs)
}

/// The names of all installed programs, without links and documents.
#[cfg(test)]
pub(in crate::overlay::computer_control) fn app_names() -> Result<Vec<String>> {
    let mut names: Vec<String> = learn()?
        .iter()
        .filter(|(_, id)| is_program(id))
        .map(|(name, _)| name.clone())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// The Start menu also holds web links and text files. Programs are ids of
/// their own or paths to a file that runs.
#[cfg(test)]
fn is_program(id: &str) -> bool {
    !id.contains("://") && (!id.contains('\\') || is_dangerous(Path::new(id)))
}

/// The shell needs its own kind of COM thread.
fn in_shell<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    std::thread::spawn(move || {
        let _com = ComScope::enter(COINIT_APARTMENTTHREADED)?;
        work()
    })
    .join()
    .map_err(|_| anyhow!("the shell failed unexpectedly"))?
}

fn understand(what: &str) -> Result<Wanted> {
    let what = what.trim().trim_matches('"');
    anyhow::ensure!(!what.is_empty(), "nothing to open was named");
    let path = Path::new(what);
    if path.is_absolute() {
        anyhow::ensure!(path.exists(), "{what} does not exist");
        anyhow::ensure!(
            path.is_dir() || !is_dangerous(path),
            "{what} is a program file; open installed apps by their name"
        );
        return Ok(Wanted::Path(what.to_string()));
    }
    if let Some(name) = program_name(what) {
        return Ok(Wanted::App(name));
    }
    if let Ok(link) = url::Url::parse(what) {
        if SCHEMES.contains(&link.scheme()) {
            return Ok(Wanted::Link(link.to_string()));
        }
        // `localhost:3000` parses as a scheme; real other schemes are refused.
        anyhow::ensure!(
            link.path()
                .starts_with(|first: char| first.is_ascii_digit()),
            "links of the kind {:?} are not opened",
            link.scheme()
        );
        return Ok(Wanted::Link(format!("http://{what}")));
    }
    let looks_like_a_site = !what.contains([' ', '\\'])
        && what
            .split('/')
            .next()
            .and_then(|host| host.rsplit_once('.'))
            .is_some_and(|(name, ending)| {
                !name.is_empty() && ending.len() >= 2 && ending.chars().all(char::is_alphabetic)
            });
    if looks_like_a_site && let Ok(link) = url::Url::parse(&format!("https://{what}")) {
        return Ok(Wanted::Link(link.to_string()));
    }
    Ok(Wanted::App(what.to_string()))
}

/// Executable extensions identify program names.
fn program_name(what: &str) -> Option<String> {
    let path = Path::new(what);
    let is_program = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("exe"));
    (is_program && path.file_name()?.len() == what.len())
        .then(|| path.file_stem()?.to_str().map(str::to_string))
        .flatten()
}

/// A program that can be started by its name from anywhere.
fn command_called(name: &str) -> Option<Found> {
    if name.contains(['/', '\\', ':']) {
        return None;
    }
    let file = format!("{name}.exe");
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&file))
        .chain(registered(&file))
        .find(|path| path.is_file())
        .map(|path| Found {
            title: name.to_string(),
            target: path.display().to_string(),
        })
}

/// Where a program says it is, when its folder is not searched.
fn registered(file: &str) -> Vec<PathBuf> {
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|hive| {
            let key = RegKey::predef(hive).open_subkey(format!(r"{APP_PATHS}\{file}"));
            let path: String = key.ok()?.get_value("").ok()?;
            Some(PathBuf::from(path.trim_matches('"')))
        })
        .collect()
}

/// Windows' own list of file types that run code.
fn is_dangerous(path: &Path) -> bool {
    path.extension().is_none_or(|extension| {
        let extension = HSTRING::from(format!(".{}", extension.to_string_lossy()));
        unsafe { AssocIsDangerous(&extension) }.as_bool()
    })
}

fn run(target: &str) -> Result<()> {
    let result = unsafe {
        ShellExecuteW(
            Some(HWND::default()),
            w!("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are error codes, by the API's contract.
    anyhow::ensure!(result.0 as usize > 32, "Windows could not open {target}");
    Ok(())
}

/// Every app in the Start menu as (shown name, id), desktop and Store alike.
fn installed() -> Result<Apps> {
    let mut apps = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
            .context("list the installed apps")?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut count = 0;
            if items.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                break;
            }
            if let Some(item) = next[0].take()
                && let (Ok(title), Ok(id)) = (
                    text(&item, SIGDN_NORMALDISPLAY),
                    text(&item, SIGDN_PARENTRELATIVEPARSING),
                )
            {
                apps.push((title, id));
            }
        }
    }
    Ok(apps)
}

unsafe fn text(item: &IShellItem, form: SIGDN) -> Result<String> {
    unsafe {
        let raw = item.GetDisplayName(form)?;
        let _owned = CoTaskMemGuard::new(raw.0.cast());
        Ok(raw.to_string()?)
    }
}

fn closest<'a, T>(apps: &'a [(String, T)], name: &str) -> Option<&'a (String, T)> {
    let wanted = plain(name);
    let named = apps
        .iter()
        .map(|app| (likeness(&wanted, &plain(&app.0)), app))
        .filter(|(score, _)| *score >= CLOSE_ENOUGH)
        .max_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| b.1.0.len().cmp(&a.1.0.len()))
        })
        .map(|(_, app)| app);
    named.or_else(|| {
        // A short form is fine while only one app can be meant.
        let mut begun = apps
            .iter()
            .filter(|app| wanted.chars().count() >= 3 && plain(&app.0).starts_with(&wanted));
        begun.next().filter(|_| begun.next().is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_links_and_apps_are_told_apart() {
        let link = |text: &str| Wanted::Link(text.to_string());
        assert_eq!(
            understand("https://a.com/b?c=1").unwrap(),
            link("https://a.com/b?c=1")
        );
        assert_eq!(
            understand("youtube.com").unwrap(),
            link("https://youtube.com/")
        );
        assert_eq!(
            understand("localhost:3000").unwrap(),
            link("http://localhost:3000")
        );
        assert_eq!(
            understand("ms-settings:display").unwrap(),
            link("ms-settings:display")
        );
        assert_eq!(
            understand("Paint").unwrap(),
            Wanted::App("Paint".to_string())
        );
        assert_eq!(
            understand("Visual Studio Code").unwrap(),
            Wanted::App("Visual Studio Code".to_string())
        );
    }

    #[test]
    fn a_program_file_is_no_website() {
        let app = |name: &str| Wanted::App(name.to_string());
        assert_eq!(understand("notepad.exe").unwrap(), app("notepad"));
        assert_eq!(understand("CMD.EXE").unwrap(), app("CMD"));
        assert!(command_called("cmd").is_some());
        assert!(command_called("..\\cmd").is_none());
        assert!(command_called("no such command").is_none());
    }

    #[test]
    fn other_link_kinds_and_program_files_are_refused() {
        assert!(understand("javascript:alert(1)").is_err());
        assert!(understand("search-ms:query=x").is_err());
        assert!(understand("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(understand("C:\\Windows\\System32\\cmd.exe").is_err());
        assert!(understand("C:\\does\\not\\exist.txt").is_err());
        assert!(understand("  ").is_err());
        assert_eq!(
            understand("C:\\Windows").unwrap(),
            Wanted::Path("C:\\Windows".to_string())
        );
    }

    #[test]
    fn the_closest_app_wins_and_strangers_are_not_guessed() {
        let apps: Vec<(String, String)> =
            ["Paint 3D", "Paint", "Uninstall VLC", "VLC media player"]
                .iter()
                .map(|name| (name.to_string(), format!("id-{name}")))
                .collect();
        assert_eq!(closest(&apps, "paint").unwrap().0, "Paint");
        assert_eq!(closest(&apps, "vlc").unwrap().0, "VLC media player");
        assert!(closest(&apps, "photoshop").is_none());
        assert_eq!(closest(&apps, "unin").unwrap().0, "Uninstall VLC");
    }

    #[test]
    fn links_and_documents_are_no_programs() {
        assert!(is_program("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(is_program(
            "{6D809377-6AF0-444B-8957-A3773F02200E}\\App\\app.exe"
        ));
        assert!(!is_program("https://example.com/help"));
        assert!(!is_program(
            "{6D809377-6AF0-444B-8957-A3773F02200E}\\App\\readme.txt"
        ));
    }

    #[test]
    fn windows_lists_its_installed_apps() {
        assert!(!app_names().unwrap().is_empty());
    }

    #[test]
    fn windows_offers_programs_for_a_text_file() {
        let titles = in_shell(|| {
            let programs = programs_for(".txt")?;
            Ok(programs.into_iter().map(|it| it.0).collect::<Vec<_>>())
        });
        assert!(titles.unwrap().iter().any(|title| title == "Notepad"));
    }
}
