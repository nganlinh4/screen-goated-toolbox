//! Opening a page in the browser the user is looking at.
//!
//! Windows hands every link to the default browser, which may be another one,
//! another profile or a window on another desktop.

use std::path::Path;
use std::sync::LazyLock;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::overlay::computer_control::eyes::Window;

/// Where every browser registers itself.
const BROWSERS: &str = r"SOFTWARE\Clients\StartMenuInternet";

static INSTALLED: LazyLock<Vec<String>> = LazyLock::new(|| {
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .filter_map(|hive| RegKey::predef(hive).open_subkey(BROWSERS).ok())
        .flat_map(|browsers| {
            browsers
                .enum_keys()
                .flatten()
                .filter_map(|name| {
                    let command = browsers.open_subkey(format!(r"{name}\shell\open\command"));
                    program_of(&command.ok()?.get_value::<String, _>("").ok()?)
                })
                .collect::<Vec<_>>()
        })
        .collect()
});

pub(super) fn is_browser(window: &Window) -> bool {
    window
        .program()
        .and_then(|path| program_of(&path))
        .is_some_and(|program| INSTALLED.contains(&program))
}

/// The file name in a command line, in small letters.
fn program_of(command: &str) -> Option<String> {
    let command = command.trim();
    let path = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => command,
    };
    let name = Path::new(path).file_name()?.to_str()?.to_lowercase();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_known_by_its_file() {
        let plain = r"C:\Program Files\Some Browser\browse.exe";
        assert_eq!(program_of(plain).as_deref(), Some("browse.exe"));
        let quoted = r#""C:\Some Browser\Browse.exe" --flag C:\x.exe"#;
        assert_eq!(program_of(quoted).as_deref(), Some("browse.exe"));
        assert_eq!(program_of(""), None);
    }
}
