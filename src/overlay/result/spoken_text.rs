//! What is read aloud from an answer. Answers are Markdown, and a voice that gets
//! them as they are reads out stars, table bars and whole link addresses.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::markdown_view::math::{parse_placeholder_at, protect_math, spoken_math};

/// The words of a Markdown text, one block on a line.
pub(crate) fn spoken_text(markdown: &str) -> String {
    let protected = protect_math(markdown);
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut spoken = String::with_capacity(markdown.len());
    let mut link: Option<String> = None;
    let mut numbers: Vec<Option<u64>> = Vec::new();
    for event in Parser::new_ext(&protected.text, options) {
        let target = link.as_mut().unwrap_or(&mut spoken);
        match event {
            Event::Text(text) => push_text_with_spoken_math(target, &text, &protected),
            Event::Code(text) => target.push_str(&text),
            Event::SoftBreak | Event::HardBreak => target.push('\n'),
            Event::Start(Tag::Link { .. }) => link = Some(String::new()),
            Event::End(TagEnd::Link) => {
                let label = link.take().unwrap_or_default();
                if !is_footnote(&label) {
                    spoken.push_str(&label);
                }
            }
            Event::Start(Tag::List(first)) => {
                spoken.push('\n');
                numbers.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                spoken.push('\n');
                numbers.pop();
            }
            Event::Start(Tag::Item) => {
                spoken.push('\n');
                if let Some(Some(number)) = numbers.last_mut() {
                    spoken.push_str(&format!("{number}. "));
                    *number += 1;
                }
            }
            Event::End(TagEnd::TableCell) => spoken.push_str(", "),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::TableHead
                | TagEnd::TableRow,
            ) => spoken.push('\n'),
            _ => {}
        }
    }
    let lines: Vec<String> = spoken
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|line| line.trim_end_matches(',').to_string())
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .collect();
    if lines.is_empty() {
        return markdown.to_string();
    }
    lines.join("\n")
}

/// `¹`, or `¹ site.example` in the list of sources.
fn is_footnote(label: &str) -> bool {
    label.starts_with(['¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'])
}

fn push_text_with_spoken_math(
    target: &mut String,
    text: &str,
    protected: &super::markdown_view::math::ProtectedMath,
) {
    if protected.is_empty() || !text.contains(&protected.prefix) {
        target.push_str(text);
        return;
    }
    let mut rest = text;
    while let Some(pos) = rest.find(&protected.prefix) {
        target.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some((index, token_len)) = parse_placeholder_at(after, &protected.prefix)
            && let Some(span) = protected.spans.get(index)
        {
            target.push_str(&spoken_math(&span.tex));
            rest = &after[token_len..];
            continue;
        }
        let step = protected.prefix.len();
        target.push_str(&after[..step]);
        rest = &after[step..];
    }
    target.push_str(rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_gets_the_words_of_an_answer() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/preset-system/spoken-text.json"
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let spoken = spoken_text(case["markdown"].as_str().unwrap());
            assert_eq!(spoken, case["spoken"], "{}", case["name"]);
        }
    }
}
