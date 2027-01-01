//! The settings window's fonts: the product font plus Windows' own fonts for
//! Vietnamese, Korean, code and emoji.

use std::collections::HashMap;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontTweak};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
};
use windows::core::{Owned, PCWSTR};

/// Downward nudge applied to the monospace face, as a fraction of font size.
///
/// eframe is built with `default-features = false`, so epaint's bundled fonts
/// are absent and `FontDefinitions::default()` starts empty: the monospace
/// family is Consolas alone. Consolas declares an hhea lineGap of 0.171 em,
/// which epaint adds to the galley height *below* the baseline while leaving
/// the baseline at the ascent. Centre-aligning that galley — what every
/// `Layout::*(Align::Center)` row does — therefore lifts the glyphs by half
/// the phantom gap, and monospace runs render ~2px above the proportional text
/// beside them (measured across every row of the usage table).
///
/// The baseline sits this far below the galley centre, per em:
///   Google Sans Flex: ascent 0.9660 - height 1.2520/2 = 0.3403
///   Consolas:         ascent 0.7427 - height 1.1709/2 = 0.1573
/// so shifting Consolas down by the 0.1830 em difference lands both families
/// on one baseline. The shift is purely visual (it does not touch layout) and
/// is absorbed by Consolas' own line gap, so descenders never clip.
const MONO_BASELINE_TWEAK: f32 = 0.183;

const PRODUCT: &str = "google_sans_flex";
const LATIN: &str = "segoe_ui";
const KOREAN: &str = "malgun_gothic";
const MONO: &str = "consolas";
const EMOJI: &str = "segoe_emoji";

pub fn configure_fonts(ctx: &egui::Context) {
    crate::ui_assets::register_egui_font_refresh(ctx.clone());
    ctx.set_fonts(definitions(
        crate::ui_assets::shell_font_bytes().map(|data| FontData::from_owned(data.to_vec())),
        |file| system_font(file).map(FontData::from_static),
    ));
}

/// Order matters: egui takes each character from the first font that has it.
fn definitions(
    product: Option<FontData>,
    system: impl Fn(&str) -> Option<FontData>,
) -> FontDefinitions {
    let mono_tweak = FontTweak {
        y_offset_factor: MONO_BASELINE_TWEAK,
        ..Default::default()
    };
    let latin = (LATIN, system("segoeui.ttf").or_else(|| system("arial.ttf")));
    let korean = (KOREAN, system("malgun.ttf"));
    let emoji = (EMOJI, system("seguiemj.ttf"));
    let proportional = if product.is_some() {
        [(PRODUCT, product), korean, latin, emoji]
    } else {
        [latin, korean, emoji, (PRODUCT, None)]
    };
    let mono = system("consola.ttf").map(|font| font.tweak(mono_tweak));

    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, font: Option<FontData>, family: FontFamily| {
        if let Some(font) = font {
            fonts.font_data.insert(name.to_owned(), Arc::new(font));
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_owned());
        }
    };
    for (name, font) in proportional {
        add(name, font, FontFamily::Proportional);
    }
    add(MONO, mono, FontFamily::Monospace);

    let first = fonts.families[&FontFamily::Proportional].first().cloned();
    let has_emoji = fonts.font_data.contains_key(EMOJI);
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    if has_emoji {
        monospace.push(EMOJI.to_owned());
    }
    if monospace.is_empty() {
        monospace.extend(first);
    }
    fonts
}

/// A Windows font file, mapped once and kept for the life of the app. The Korean and emoji fonts
/// are 13 MB each and egui looks at a few pages of them, so reading them whole would waste memory.
fn system_font(file: &str) -> Option<&'static [u8]> {
    static MAPPED: LazyLock<Mutex<HashMap<PathBuf, &'static [u8]>>> =
        LazyLock::new(Default::default);

    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let path = Path::new(&windows).join("Fonts").join(file);
    let mut mapped = MAPPED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(font) = mapped.get(&path) {
        return Some(font);
    }
    let font = map_file(&path).ok()?;
    mapped.insert(path, font);
    Some(font)
}

fn map_file(path: &Path) -> std::io::Result<&'static [u8]> {
    let file = std::fs::File::open(path)?;
    let length = usize::try_from(file.metadata()?.len()).map_err(std::io::Error::other)?;
    // SAFETY: the view is never unmapped, and it keeps the section alive after both handles
    // close. Windows refuses to shorten or overwrite a file while a view of it exists.
    unsafe {
        let mapping = Owned::new(CreateFileMappingW(
            HANDLE(file.as_raw_handle()),
            None,
            PAGE_READONLY,
            0,
            0,
            PCWSTR::null(),
        )?);
        let view = MapViewOfFile(*mapping, FILE_MAP_READ, 0, 0, length);
        if view.Value.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(std::slice::from_raw_parts(view.Value.cast(), length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_font_is_mapped_once_and_matches_the_file() {
        let font = system_font("segoeui.ttf").expect("Windows ships Segoe UI");
        assert_eq!(font.as_ptr(), system_font("segoeui.ttf").unwrap().as_ptr());
        let windows = std::env::var_os("WINDIR").unwrap();
        let file = Path::new(&windows).join("Fonts/segoeui.ttf");
        assert!(font == std::fs::read(file).unwrap());
        assert!(system_font("no-such-font.ttf").is_none());
    }

    #[test]
    fn fonts_keep_their_order_and_code_falls_back_when_consolas_is_missing() {
        let font = |_: &str| Some(FontData::from_static(b"font"));
        let all = definitions(font(""), font);
        assert_eq!(
            all.families[&FontFamily::Proportional],
            [PRODUCT, KOREAN, LATIN, EMOJI]
        );
        assert_eq!(
            definitions(None, font).families[&FontFamily::Proportional],
            [LATIN, KOREAN, EMOJI]
        );
        assert_eq!(all.families[&FontFamily::Monospace], [MONO, EMOJI]);

        let bare = definitions(None, |file| {
            (file == "arial.ttf").then(|| FontData::from_static(b"font"))
        });
        assert_eq!(bare.families[&FontFamily::Proportional], [LATIN]);
        assert_eq!(bare.families[&FontFamily::Monospace], [LATIN]);
    }
}
