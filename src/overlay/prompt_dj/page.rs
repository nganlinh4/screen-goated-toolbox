//! What the window tells its page. The page's side is `promptdj-midi/src/host.ts`.

use serde_json::{Value, json};
use windows::Win32::Foundation::RECT;

use crate::overlay::app_window_host::Standing;

pub(super) fn settings(lang: &str, theme: &str) -> Value {
    json!({ "type": "dj-settings", "lang": lang, "theme": theme })
}

/// How the window stands, for its buttons.
pub(super) fn standing(now: Standing) -> Value {
    json!({ "type": "dj-window", "maximized": now.maximized, "full": now.full, "over": now.over })
}

/// The window is closing.
pub(super) fn silence() -> Value {
    json!({ "type": "dj-silence" })
}

/// Hands messages to the page that is open.
pub(super) fn tell(news: &[Value]) -> String {
    let news = Value::from(news);
    format!("for (const news of {news}) window.postMessage(news, location.origin);")
}

/// Hands messages to the page before it is drawn, once it listens.
pub(super) fn tell_at_start(news: &[Value]) -> String {
    format!(
        "addEventListener('DOMContentLoaded', () => {{ {} }});",
        tell(news)
    )
}

/// Reads where the page drew its maximize button: `maximize_at x y width height`.
pub(super) fn maximize_button(order: &str) -> Option<RECT> {
    let mut numbers = order
        .strip_prefix("maximize_at ")?
        .split(' ')
        .map(|number| {
            let number = number.parse::<i32>().ok()?;
            (0..=1 << 16).contains(&number).then_some(number)
        });
    let mut next = || numbers.next().flatten();
    let (left, top, width, height) = (next()?, next()?, next()?, next()?);
    numbers.next().is_none().then_some(RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_stay_data_and_reach_only_the_app_page() {
        let script = tell(&[settings("en\"); alert(1); (\"", "dark"), silence()]);
        assert!(script.contains(r#"en\"); alert(1); (\""#));
        assert!(script.ends_with("window.postMessage(news, location.origin);"));
    }

    #[test]
    fn the_maximize_button_is_read_or_refused() {
        let place = maximize_button("maximize_at 1809 13 36 40").unwrap();
        assert_eq!((place.left, place.top), (1809, 13));
        assert_eq!((place.right, place.bottom), (1845, 53));
        for order in [
            "maximize_at",
            "maximize_at 1 2 3",
            "maximize_at 1 2 3 4 5",
            "maximize_at 1 2 -3 4",
            "maximize_at 1 2 3 2147483647",
            "maximize_at 1.5 2 3 4",
        ] {
            assert!(maximize_button(order).is_none(), "{order}");
        }
    }

    #[test]
    fn the_page_listens_to_every_message_of_the_window() {
        let page = include_str!("../../../promptdj-midi/src/host.ts");
        for message in [
            settings("en", "dark"),
            standing(Standing::default()),
            silence(),
        ] {
            let kind = message["type"].as_str().unwrap();
            assert!(page.contains(&format!("'{kind}'")), "{kind}");
        }
        for kind in ["dj-engine", "dj-music"] {
            assert!(page.contains(&format!("'{kind}'")), "{kind}");
        }
    }
}
