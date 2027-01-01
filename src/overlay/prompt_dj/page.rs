//! What the window tells its page. The page's side is `promptdj-midi/src/host.ts`.

use serde_json::{Value, json};

pub(super) fn settings(lang: &str, theme: &str) -> Value {
    json!({ "type": "dj-settings", "lang": lang, "theme": theme })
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

/// Hands the settings to the page before it is drawn, once it listens.
pub(super) fn tell_at_start(settings: Value) -> String {
    format!(
        "addEventListener('DOMContentLoaded', () => {{ {} }});",
        tell(&[settings])
    )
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
    fn the_page_listens_to_every_message_of_the_window() {
        let page = include_str!("../../../promptdj-midi/src/host.ts");
        for message in [settings("en", "dark"), silence()] {
            let kind = message["type"].as_str().unwrap();
            assert!(page.contains(&format!("'{kind}'")), "{kind}");
        }
        for kind in ["dj-engine", "dj-music"] {
            assert!(page.contains(&format!("'{kind}'")), "{kind}");
        }
    }
}
