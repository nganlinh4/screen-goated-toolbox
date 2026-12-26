//! Incremental Markdown rendering for streamed result text.
//!
//! A streamed answer only grows at its end, so blocks before the last stable
//! block boundary render once and are reused. A boundary is the start of a
//! line that follows a blank line, outside fenced code, open display math, and
//! multi-line HTML, and that cannot continue the previous block. Uses the same
//! `math_container` container/fence/table classifier as full rendering so
//! streamed prefixes match full renders identically.

use super::conversion::{
    CompositorRender, render_for_compositor, render_markdown_segment,
    should_enable_interactive_word_wrap,
};
use super::html_utils::normalize_html_content;
use super::math_container::{
    Container, is_fence_closer, is_table_separator_line, match_containers, open_containers,
    parse_fence_opener,
};

#[derive(Default)]
pub struct IncrementalMarkdown {
    /// Source through the last classified line; later text must extend it.
    scanned: String,
    /// `scanned[..committed_len]` ends at a stable boundary.
    committed_len: usize,
    committed_html: String,
    word_wrap: bool,
    scan: LineScan,
    #[cfg(test)]
    parsed_bytes: usize,
}

#[derive(Clone, Copy)]
struct ScanFence {
    marker: u8,
    length: usize,
    container_depth: usize,
}

struct ScanMathBlock {
    end: &'static str,
    opener_containers: Vec<Container>,
    scan_containers: Vec<Container>,
}

#[derive(Default)]
struct LineScan {
    previous_blank: bool,
    containers: Vec<Container>,
    fence: Option<ScanFence>,
    math_block: Option<ScanMathBlock>,
    in_table_block: bool,
    html_end: Option<&'static str>,
    has_reference_definition: bool,
    boundary: Option<usize>,
}

impl IncrementalMarkdown {
    pub fn render(&mut self, markdown: &str) -> CompositorRender {
        if normalize_html_content(markdown).is_some() {
            *self = Self::default();
            return render_for_compositor(markdown);
        }
        CompositorRender {
            body: self.render_markdown(markdown),
            isolated_document: None,
        }
    }

    fn render_markdown(&mut self, markdown: &str) -> String {
        let word_wrap = should_enable_interactive_word_wrap(markdown);
        if word_wrap != self.word_wrap || !markdown.starts_with(self.scanned.as_str()) {
            *self = Self {
                word_wrap,
                #[cfg(test)]
                parsed_bytes: self.parsed_bytes,
                ..Self::default()
            };
        }
        let from = self.scanned.len();
        let classified = self.scan.advance(markdown, from);
        self.scanned.push_str(&markdown[from..classified]);
        let open_line = &markdown[classified..];
        if self.scan.has_reference_definition
            || (self.scan.fence.is_none() && open_line.contains("]:"))
        {
            return self.parse(markdown);
        }
        if let Some(boundary) = self.scan.boundary.take() {
            let html = self.parse(&markdown[self.committed_len..boundary]);
            self.committed_html.push_str(&html);
            self.committed_len = boundary;
        }
        let tail = self.parse(&markdown[self.committed_len..]);
        let mut body = String::with_capacity(self.committed_html.len() + tail.len());
        body.push_str(&self.committed_html);
        body.push_str(&tail);
        body
    }

    fn parse(&mut self, markdown: &str) -> String {
        #[cfg(test)]
        {
            self.parsed_bytes += markdown.len();
        }
        render_markdown_segment(markdown, self.word_wrap)
    }
}

const HTML_BLOCKS_SPANNING_BLANK_LINES: [(&str, &str); 8] = [
    ("<script", "</script>"),
    ("<pre", "</pre>"),
    ("<style", "</style>"),
    ("<textarea", "</textarea>"),
    ("<!--", "-->"),
    ("<?", "?>"),
    ("<![cdata[", "]]>"),
    ("<!", ">"),
];

impl LineScan {
    /// Classify complete lines from `offset`; returns the end of the last one.
    fn advance(&mut self, markdown: &str, mut offset: usize) -> usize {
        while let Some(length) = markdown[offset..].find('\n') {
            self.classify(offset, &markdown[offset..offset + length]);
            offset += length + 1;
        }
        offset
    }

    fn classify(&mut self, start: usize, line: &str) {
        let line = line.strip_suffix('\r').unwrap_or(line);

        if let Some(open) = self.fence {
            let (matched, after_matched) = match_containers(line, &self.containers);
            if matched < open.container_depth {
                self.fence = None;
                self.containers.truncate(matched);
            } else {
                if matched == open.container_depth
                    && after_matched.leading_indent() <= 3
                    && is_fence_closer(after_matched.content(), open.marker, open.length)
                {
                    self.fence = None;
                }
                self.previous_blank = false;
                return;
            }
        }

        if let Some(mut open_math) = self.math_block.take() {
            let opener_depth = open_math.opener_containers.len();
            let (opener_matched, opener_cur) = match_containers(line, &open_math.opener_containers);
            if opener_matched < opener_depth {
                // Container exited; fall through to classify this line normally.
            } else {
                let (matched, after_matched) = match_containers(line, &open_math.scan_containers);
                open_math
                    .scan_containers
                    .truncate(matched.max(opener_depth));
                if after_matched.content().is_empty() {
                    self.math_block = Some(open_math);
                    self.previous_blank = false;
                    return;
                }
                let (opened, inner_cur) = open_containers(after_matched);
                let effective_depth = open_math.scan_containers.len() + opened.len();
                let starts_fence = inner_cur.leading_indent() <= 3
                    && parse_fence_opener(inner_cur.content()).is_some();
                let is_table_sep = is_table_separator_line(inner_cur.slice);
                if starts_fence || is_table_sep {
                    // Nested fence or table separator aborts the tentative math block;
                    // fall through to classify this line normally.
                } else if effective_depth == opener_depth {
                    let trimmed = opener_cur.slice.trim_end();
                    let closed_or_aborted = if open_math.end == "$$" {
                        if trimmed.ends_with("$$") && !trimmed.ends_with("$$$") {
                            true
                        } else {
                            // Mid-line exact $$ aborts.
                            has_midline_double_dollar(opener_cur.slice)
                        }
                    } else {
                        opener_cur.slice.contains("\\]") || opener_cur.slice.contains("\\[")
                    };
                    if !closed_or_aborted {
                        self.math_block = Some(open_math);
                    }
                    self.previous_blank = false;
                    return;
                } else {
                    open_math.scan_containers.extend(opened);
                    self.math_block = Some(open_math);
                    self.previous_blank = false;
                    return;
                }
            }
        }

        if let Some(end) = self.html_end {
            if line.to_ascii_lowercase().contains(end) {
                self.html_end = None;
            }
            self.previous_blank = false;
            return;
        }

        let (matched, after_matched) = match_containers(line, &self.containers);
        if after_matched.content().is_empty() {
            self.containers.truncate(matched);
            self.in_table_block = false;
            self.previous_blank = true;
            return;
        }

        if self.previous_blank && starts_independent_block(line) {
            self.boundary = Some(start);
        }
        self.previous_blank = false;

        if line.contains("]:") {
            self.has_reference_definition = true;
        }

        self.containers.truncate(matched);
        if after_matched.leading_indent() > 3 {
            return;
        }

        let (opened, inner_cur) = open_containers(after_matched);
        self.containers.extend(opened);
        let inner_vis = inner_cur.leading_indent();
        let content = inner_cur.content();

        if inner_vis <= 3
            && let Some((marker, run)) = parse_fence_opener(content)
        {
            self.fence = Some(ScanFence {
                marker,
                length: run,
                container_depth: self.containers.len(),
            });
            self.in_table_block = false;
            return;
        }

        if self.containers.is_empty() && inner_vis <= 3 {
            let lower = content.to_ascii_lowercase();
            if let Some((_, end)) = HTML_BLOCKS_SPANNING_BLANK_LINES
                .iter()
                .find(|(open, _)| lower.starts_with(open))
                && !lower[1..].contains(end)
            {
                self.html_end = Some(end);
                self.in_table_block = false;
                return;
            }
        }

        if is_table_separator_line(inner_cur.slice) {
            self.in_table_block = true;
            return;
        } else if !inner_cur.slice.contains('|') {
            self.in_table_block = false;
        }

        let line_is_table = self.in_table_block || content.starts_with('|');

        // Defer committing a boundary whenever a non-table line starts with an
        // unclosed $$ or \[ display opener (including equations containing `|`).
        // If the next line turns out to be a table separator, math_block aborts
        // cleanly without ever prematurely committing a split paragraph.
        if !line_is_table && inner_vis <= 3 {
            if let Some(after) = content.strip_prefix("$$")
                && !after.starts_with('$')
                && !after.contains("$$")
            {
                self.math_block = Some(ScanMathBlock {
                    end: "$$",
                    opener_containers: self.containers.clone(),
                    scan_containers: self.containers.clone(),
                });
            } else if let Some(after) = content.strip_prefix("\\[")
                && !after.contains("\\]")
            {
                self.math_block = Some(ScanMathBlock {
                    end: "\\]",
                    opener_containers: self.containers.clone(),
                    scan_containers: self.containers.clone(),
                });
            }
        }
    }
}

fn has_midline_double_dollar(slice: &str) -> bool {
    let bytes = slice.as_bytes();
    let mut i = 0usize;
    while i + 2 <= bytes.len() {
        if bytes[i] == b'$' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'$').count();
            if run == 2 {
                let tail = &slice[i + 2..];
                if !tail.bytes().all(|b| matches!(b, b' ' | b'\t')) {
                    return true;
                }
            }
            i += run;
        } else {
            i += 1;
        }
    }
    false
}

/// Whether a line after a blank line always starts a new top-level block.
fn starts_independent_block(line: &str) -> bool {
    line.bytes().next().is_some_and(|first| {
        !first.is_ascii_whitespace()
            && !first.is_ascii_digit()
            && !matches!(first, b'-' | b'+' | b'*' | b'>' | b'<' | b'|' | b'[')
    })
}

#[cfg(test)]
#[path = "incremental_tests.rs"]
mod tests;
