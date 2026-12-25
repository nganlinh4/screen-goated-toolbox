//! The pages that a web search used arrive next to its answer, not in it. In the
//! answer, models leave marks that mean nothing to a reader (`[1.4, 1.7]`,
//! `【7†L8】`), and links that they write themselves are often made up. This puts
//! footnotes with the real pages in place of the marks. The addresses stand at the
//! end, once each: they can be very long, and the text gets copied.

use serde_json::Value;

use super::output_normalization::without_whole_fence;

/// More would bury the answer.
const PAGES_PER_PLACE: usize = 2;
const PAGES_WITHOUT_PLACE: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    site: String,
    url: String,
}

/// Up to this byte of the answer, these pages support it.
struct Support {
    end: usize,
    pages: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct SearchSources {
    searched: bool,
    pages: Vec<Page>,
    supports: Vec<Support>,
}

impl SearchSources {
    /// Notes the sources in a provider event, or in a whole response.
    pub(crate) fn observe(&mut self, event: &Value) {
        if let Some(metadata) = event.pointer("/candidates/0/groundingMetadata") {
            self.observe_gemini(metadata);
        }
        for path in [
            "/choices/0/delta/executed_tools",
            "/choices/0/message/executed_tools",
        ] {
            for tool in event
                .pointer(path)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                self.observe_groq(tool);
            }
        }
    }

    fn observe_gemini(&mut self, metadata: &Value) {
        let list = |name| metadata.get(name).and_then(Value::as_array);
        let Some(chunks) = list("groundingChunks") else {
            return;
        };
        self.searched = true;
        self.pages = chunks
            .iter()
            .map(|chunk| Page {
                site: text(chunk, "/web/title"),
                url: text(chunk, "/web/uri"),
            })
            .collect();
        self.supports = list("groundingSupports")
            .into_iter()
            .flatten()
            .filter_map(|support| {
                let pages = support.get("groundingChunkIndices")?.as_array()?;
                Some(Support {
                    end: support.pointer("/segment/endIndex")?.as_u64()? as usize,
                    pages: pages
                        .iter()
                        .filter_map(|index| Some(index.as_u64()? as usize))
                        .filter(|&index| self.pages.get(index).is_some_and(Page::is_usable))
                        .take(PAGES_PER_PLACE)
                        .collect(),
                })
            })
            .collect();
        self.supports.sort_by_key(|support| support.end);
    }

    /// Groq's marks count pages in a way that its events do not explain, so only
    /// the pages that the model opened are named.
    fn observe_groq(&mut self, tool: &Value) {
        self.searched = true;
        if tool.get("type").and_then(Value::as_str) != Some("browser.open") {
            return;
        }
        let output = tool.get("output").and_then(Value::as_str).unwrap_or("");
        if let Some(page) = opened_page(output)
            && !self.pages.contains(&page)
        {
            self.pages.push(page);
        }
    }

    pub(crate) fn apply(&self, answer: String) -> String {
        if !self.searched {
            return answer;
        }
        let mut numbered: Vec<usize> = Vec::new();
        let mut cited = String::with_capacity(answer.len());
        let mut done = 0;
        for support in &self.supports {
            let Some(part) = answer.get(done..support.end) else {
                continue;
            };
            cited.push_str(&without_marks(part));
            done = support.end;
            for &page in &support.pages {
                if !numbered.contains(&page) {
                    numbered.push(page);
                }
                let number = numbered.iter().position(|&known| known == page);
                cited.push_str(&format!(" [{}]", footnote(number.unwrap_or_default() + 1)));
            }
            // Directly after a footnote, these would make it another kind of link.
            if !support.pages.is_empty() && answer[done..].starts_with(['(', '[', ':']) {
                cited.push(' ');
            }
        }
        cited.push_str(&without_marks(&answer[done..]));

        if numbered.is_empty() {
            let usable = (0..self.pages.len()).filter(|&page| self.pages[page].is_usable());
            numbered.extend(usable.take(PAGES_WITHOUT_PLACE));
        }
        if numbered.is_empty() {
            return cited;
        }
        let listed = numbered.iter().enumerate().map(|(index, &page)| {
            let number = footnote(index + 1);
            let Page { site, url } = &self.pages[page];
            (
                format!("[{number} {site}][{number}]"),
                format!("[{number}]: {url}"),
            )
        });
        let (names, addresses): (Vec<_>, Vec<_>) = listed.unzip();
        format!(
            "{}\n\n---\n\n{}\n\n{}",
            without_whole_fence(&cited).unwrap_or(&cited).trim_end(),
            names.join(" · "),
            addresses.join("\n")
        )
    }
}

fn footnote(number: usize) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let digits = number.to_string().into_bytes().into_iter();
    digits
        .map(|digit| DIGITS[usize::from(digit - b'0')])
        .collect()
}

impl Page {
    fn is_usable(&self) -> bool {
        self.url.starts_with("http") && !self.site.is_empty()
    }
}

fn text(value: &Value, path: &str) -> String {
    let text = value.pointer(path).and_then(Value::as_str);
    text.unwrap_or_default().to_string()
}

/// The browser shows a page as numbered lines, the address first: `L1: URL: https://…`,
/// with a long address on the line after.
fn opened_page(output: &str) -> Option<Page> {
    let (_, after) = output.split_once("URL:")?;
    let url = after
        .split_whitespace()
        .take(2)
        .find(|word| word.starts_with("http"))?;
    let host = url.split("://").nth(1)?.split('/').next()?;
    Some(Page {
        site: host.trim_start_matches("www.").to_string(),
        url: url.to_string(),
    })
}

/// Removes `[1.4, 1.7]` and `【7†L8-L10】` with the space before them.
fn without_marks(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(['[', '【']) {
        let (before, mark) = rest.split_at(start);
        kept.push_str(before);
        match mark_length(mark) {
            Some(length) => {
                kept.truncate(kept.trim_end_matches(' ').len());
                rest = &mark[length..];
            }
            None => {
                let bracket = mark.chars().next().map_or(0, char::len_utf8);
                kept.push_str(&mark[..bracket]);
                rest = &mark[bracket..];
            }
        }
    }
    kept.push_str(rest);
    kept
}

fn mark_length(mark: &str) -> Option<usize> {
    if let Some(inner) = mark.strip_prefix('【') {
        let end = inner.find('】')?;
        let digits = inner.find('†')?;
        let numbered = digits < end && inner[..digits].bytes().all(|byte| byte.is_ascii_digit());
        return numbered.then_some('【'.len_utf8() + end + '】'.len_utf8());
    }
    let end = mark.find(']')?;
    let is_step = |part: &str| {
        part.trim().split_once('.').is_some_and(|(query, result)| {
            [query, result].iter().all(|number| {
                (1..=3).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
    };
    mark[1..end].split(',').all(is_step).then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_of_a_search_become_footnotes_in_its_answer() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../parity-fixtures/preset-system/search-sources.json"
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let event = &case["event"];
            let mut sources = SearchSources::default();
            sources.observe(event);
            let answer = event
                .pointer("/candidates/0/content/parts/0/text")
                .or_else(|| event.pointer("/choices/0/delta/content"));
            let answer = answer.and_then(Value::as_str).unwrap();
            assert_eq!(
                sources.apply(answer.to_string()),
                case["expected"],
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn a_place_outside_the_answer_is_ignored() {
        let mut sources = SearchSources::default();
        sources.observe(&serde_json::json!({"candidates": [{"groundingMetadata": {
            "groundingChunks": [{"web": {"uri": "https://a.example", "title": "a.example"}}],
            "groundingSupports": [
                {"segment": {"endIndex": 2}, "groundingChunkIndices": [0]},
                {"segment": {"endIndex": 900}, "groundingChunkIndices": [0, 7]},
            ],
        }}]}));
        // Byte 2 is in the middle of the first letter.
        let answer = sources.apply("ế thì sao?".to_string());
        assert_eq!(
            answer,
            "ế thì sao?\n\n---\n\n[¹ a.example][¹]\n\n[¹]: https://a.example"
        );
    }
}
