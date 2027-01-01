//! The size a window was left with, in CSS pixels so it means the same on every display.

use std::io::Read;
use std::path::PathBuf;

use crate::overlay::display_placement::WorkArea;

/// No honest file is this long.
const MOST_BYTES: u64 = 4 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(super) struct SavedFrame {
    width: f64,
    height: f64,
    #[serde(default)]
    pub maximized: bool,
}

impl SavedFrame {
    pub fn new(width: i32, height: i32, scale: f64, maximized: bool) -> Self {
        Self {
            width: (f64::from(width) / scale).round(),
            height: (f64::from(height) / scale).round(),
            maximized,
        }
    }

    pub fn physical(&self, area: WorkArea, scale: f64) -> (i32, i32) {
        area.physical_size(self.width, self.height, scale)
    }

    pub fn read(file: &str) -> Option<Self> {
        Self::parse(std::fs::File::open(path(file)).ok()?)
    }

    fn parse(reader: impl Read) -> Option<Self> {
        let mut text = String::new();
        reader.take(MOST_BYTES).read_to_string(&mut text).ok()?;
        let saved: Self = serde_json::from_str(&text).ok()?;
        (saved.width >= 1.0 && saved.height >= 1.0).then_some(saved)
    }

    pub fn write(&self, file: &str) {
        let path = path(file);
        if let Some(folder) = path.parent()
            && std::fs::create_dir_all(folder).is_ok()
            && let Err(error) = crate::atomic_json::write_json_atomic(&path, self)
        {
            crate::log_info!("[AppWindow] could not remember {file}: {error}");
        }
    }
}

fn path(file: &str) -> PathBuf {
    crate::paths::app_runtime_local_data_dir().join(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: WorkArea = WorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };

    #[test]
    fn a_size_means_the_same_on_a_display_with_other_scaling() {
        let saved = SavedFrame::new(1500, 900, 1.5, true);
        let text = serde_json::to_string(&saved).unwrap();
        let read = SavedFrame::parse(text.as_bytes()).unwrap();
        assert_eq!(read, saved);
        assert_eq!(read.physical(SCREEN, 1.0), (1000, 600));
        assert_eq!(read.physical(SCREEN, 4.0), (1920, 1040));
    }

    #[test]
    fn a_damaged_file_is_ignored() {
        for text in [
            "",
            "{}",
            "[1]",
            r#"{"width":0,"height":5}"#,
            r#"{"width":-9,"height":5}"#,
        ] {
            assert_eq!(SavedFrame::parse(text.as_bytes()), None, "{text}");
        }
        assert_eq!(SavedFrame::parse(" ".repeat(9000).as_bytes()), None);
    }
}
