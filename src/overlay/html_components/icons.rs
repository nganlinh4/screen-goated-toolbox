//! Icons embedded in overlay HTML. An enum, so a misspelled icon fails to
//! compile instead of rendering an empty button.

/// Size every downloaded symbol carries (`1em`), replaced by an icon's
/// intrinsic pixel size where its surface has no CSS size of its own.
const CATALOG_SIZE: &str = r#"width="1em" height="1em""#;

/// Declares the catalog once: each icon's variant, downloaded symbol and
/// intrinsic pixel size (`None` keeps `1em`: it already used it, or its
/// surface's CSS sizes it). `shared` icons are also compiled by the recorder
/// worker; `app` icons exist only in the app, so the worker builds no unused
/// variants. `mobile/scripts/generate_preset_overlay_assets.py` reads the
/// `Self::Variant => include_str!(..)` entries.
macro_rules! overlay_icons {
    (
        shared { $(Self::$shared:ident => $shared_source:expr, $shared_size:expr;)* }
        app { $(Self::$app:ident => $app_source:expr, $app_size:expr;)* }
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum OverlayIcon {
            $($shared,)*
            $(#[cfg(not(feature = "recorder-worker"))] $app,)*
        }

        impl OverlayIcon {
            const fn source(self) -> &'static str {
                match self {
                    $(Self::$shared => $shared_source,)*
                    $(#[cfg(not(feature = "recorder-worker"))] Self::$app => $app_source,)*
                }
            }

            /// Pixel size these icons had before they used the shared catalog.
            #[cfg(not(feature = "recorder-worker"))]
            const fn intrinsic_size(self) -> Option<u32> {
                match self {
                    $(Self::$shared => $shared_size,)*
                    $(Self::$app => $app_size,)*
                }
            }
        }

        /// Every icon, for tests that check a page embeds only catalog symbols.
        #[cfg(all(test, feature = "recorder-worker"))]
        pub(crate) const ALL: &[OverlayIcon] = &[$(OverlayIcon::$shared,)*];

        /// Every icon, for tests that check a page embeds only catalog symbols.
        #[cfg(all(test, not(feature = "recorder-worker")))]
        pub(crate) const ALL: &[OverlayIcon] =
            &[$(OverlayIcon::$shared,)* $(OverlayIcon::$app,)*];
    };
}

#[rustfmt::skip]
overlay_icons! {
    // The auto-copy badge, which the recorder worker also compiles.
    shared {
        Self::ContentCopy => include_str!("../../../ui-shared/material-symbols/content_copy.svg"), Some(16);
        Self::Check => include_str!("../../../ui-shared/material-symbols/check.svg"), Some(16);
        Self::Image => include_str!("../../../ui-shared/material-symbols/image.svg"), None;
    }
    app {
        Self::Mic => include_str!("../../../ui-shared/material-symbols/mic.svg"), Some(24);
        Self::SpeakerGroup => include_str!("../../../ui-shared/material-symbols/speaker_group.svg"), Some(24);
        Self::VolumeUp => include_str!("../../../ui-shared/material-symbols/volume_up.svg"), Some(16);
        Self::Dictionary => include_str!("../../../ui-shared/material-symbols/dictionary.svg"), None;
        Self::Filter => include_str!("../../../ui-shared/material-symbols/filter.svg"), None;
        Self::Remove => include_str!("../../../ui-shared/material-symbols/remove.svg"), Some(24);
        Self::Add => include_str!("../../../ui-shared/material-symbols/add.svg"), None;
        Self::Subtitles => include_str!("../../../ui-shared/material-symbols/subtitles.svg"), Some(24);
        Self::Translate => include_str!("../../../ui-shared/material-symbols/translate.svg"), Some(24);
        Self::ExpandLess => include_str!("../../../ui-shared/material-symbols/expand_less.svg"), Some(24);
        Self::ResizeCorner => include_str!("../../../ui-shared/material-symbols/open_in_full.svg"), Some(24);
        Self::Apps => include_str!("../../../ui-shared/material-symbols/apps.svg"), Some(24);
        Self::PlayArrow => include_str!("../../../ui-shared/material-symbols/play_arrow.svg"), Some(40);
        Self::Close => include_str!("../../../ui-shared/material-symbols/close.svg"), None;
        Self::Pause => include_str!("../../../ui-shared/material-symbols/pause.svg"), Some(40);
        Self::Download => include_str!("../../../ui-shared/material-symbols/download.svg"), Some(16);
        Self::Send => include_str!("../../../ui-shared/material-symbols/send.svg"), Some(24);
        Self::ArrowBack => include_str!("../../../ui-shared/material-symbols/arrow_back.svg"), Some(16);
        Self::ArrowForward => include_str!("../../../ui-shared/material-symbols/arrow_forward.svg"), Some(16);
        Self::Undo => include_str!("../../../ui-shared/material-symbols/undo.svg"), Some(16);
        Self::Redo => include_str!("../../../ui-shared/material-symbols/redo.svg"), Some(16);
        Self::HourglassEmpty => include_str!("../../../ui-shared/material-symbols/hourglass_empty.svg"), Some(16);
        Self::Stop => include_str!("../../../ui-shared/material-symbols/stop.svg"), Some(16);
        Self::CleaningServices => include_str!("../../../ui-shared/material-symbols/cleaning_services.svg"), Some(16);
        Self::Opacity => include_str!("../../../ui-shared/material-symbols/opacity.svg"), Some(16);
        Self::GraphicEq => include_str!("../../../ui-shared/material-symbols/graphic_eq.svg"), None;
        Self::Keyboard => include_str!("../../../ui-shared/material-symbols/keyboard.svg"), None;
        Self::FormatItalic => include_str!("../../../ui-shared/material-symbols/format_italic.svg"), None;
        Self::AutoAwesome => include_str!("../../../ui-shared/material-symbols/auto_awesome.svg"), Some(14);
    }
}

impl OverlayIcon {
    /// The downloaded Material Symbol, sized for the surfaces that use it.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn svg(self) -> String {
        let source = self.source().trim();
        match self.intrinsic_size() {
            Some(px) => source.replacen(CATALOG_SIZE, &format!(r#"width="{px}" height="{px}""#), 1),
            None => source.to_owned(),
        }
    }

    /// The symbol at an explicit pixel size, for surfaces that size per use.
    pub fn svg_at(self, px: u32) -> String {
        self.source()
            .trim()
            .replacen(CATALOG_SIZE, &format!(r#"width="{px}" height="{px}""#), 1)
    }
}

/// Panics unless every SVG path in `html` (raw or inside a JS string) is the
/// path of a downloaded catalog symbol, so pasted icon geometry fails a test.
#[cfg(test)]
pub(crate) fn assert_only_catalog_icons(html: &str) {
    fn path_data(text: &str) -> Vec<&str> {
        let mut found = Vec::new();
        for (open, close) in [(" d=\"", "\""), (" d=\\\"", "\\\"")] {
            let mut rest = text;
            while let Some(at) = rest.find(open) {
                let value = &rest[at + open.len()..];
                let Some(len) = value.find(close) else { break };
                found.push(&value[..len]);
                rest = &value[len..];
            }
        }
        found
    }
    let catalog: Vec<&str> = ALL
        .iter()
        .flat_map(|icon| path_data(icon.source()))
        .collect();
    let paths = path_data(html);
    assert!(!paths.is_empty(), "the page shows no icon");
    for path in paths {
        assert!(catalog.contains(&path), "pasted icon path: {path}");
    }
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::{ALL, OverlayIcon};

    #[test]
    fn every_icon_is_one_current_color_svg() {
        for icon in ALL {
            for svg in [icon.svg(), icon.svg_at(16)] {
                assert_eq!(svg, svg.trim(), "{icon:?} has outer whitespace");
                assert!(!svg.contains(['\r', '\n']), "{icon:?} spans multiple lines");
                assert!(
                    svg.starts_with("<svg") && svg.ends_with("</svg>"),
                    "{icon:?}"
                );
                assert_eq!(svg.matches("<svg").count(), 1, "{icon:?}");
                assert!(svg.contains("currentColor"), "{icon:?}");
            }
        }
    }

    #[test]
    fn every_icon_is_a_downloaded_symbol_at_a_fixed_or_catalog_size() {
        for icon in ALL {
            // Downloaded symbols share one root; pasted path data would not.
            assert!(
                icon.source().starts_with(concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" "#,
                    r#"width="1em" height="1em" viewBox="0 0 24 24">"#
                )),
                "{icon:?}"
            );
            let svg = icon.svg();
            match icon.intrinsic_size() {
                Some(px) => {
                    let size = format!(r#"width="{px}" height="{px}""#);
                    assert!(svg.contains(&size), "{icon:?}");
                }
                None => assert!(svg.contains(super::CATALOG_SIZE), "{icon:?}"),
            }
        }
        assert!(OverlayIcon::PlayArrow.svg().contains(r#"width="40""#));
    }
}
