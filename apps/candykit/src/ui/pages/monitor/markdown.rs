//! Lightweight, zero-dependency GitHub Release Notes Markdown renderer
//! built on `cpui 0.4.x`'s native `Ui::rich_text`.
//!
//! Supports:
//! - Headings (`#`, `##`, `###`)
//! - Bullet (`-`, `*`, `+`) and numbered (`1.`) lists
//! - Blockquotes (`> `)
//! - Fenced code blocks (```` ``` ````)
//! - Horizontal rules (`---`, `***`)
//! - Inline `**bold**`, `*italic*`, `` `code` ``, `~~strike~~`, `[label](url)`,
//!   and auto-linked `https://...` URLs (with GitHub PR/issue/compare shortening)
//! - Strips HTML comments (`<!-- ... -->`) and common raw HTML tags cleanly.

use candykit_core::i18n::MsgKey;
use cpui::{RichTextUi, Sizing, Ui};

use crate::ui::tokens::{CandyPalette, FS_CTRL, FS_META, FS_SUB, R_CTRL};
use crate::ui::widgets::ContainerDynExt;

/// Renders GitHub Markdown release notes and returns a clicked link URL (if any).
pub fn render_markdown_notes(ui: &mut Ui<'_>, p: &CandyPalette, raw: &str) -> Option<String> {
    let cleaned = strip_html_comments(raw);
    let mut clicked_url: Option<String> = None;
    let mut in_code_fence = false;
    let mut code_lines: Vec<String> = Vec::new();
    let mut rendered_blocks = 0usize;
    let mut truncated = false;
    const MAX_BLOCKS: usize = 80;

    ui.column().w_fill().gap(5.0).body(|ui| {
        for raw_line in cleaned.lines() {
            if rendered_blocks >= MAX_BLOCKS {
                if raw_line.trim().is_empty() {
                    continue;
                }
                truncated = true;
                break;
            }
            let line = raw_line.trim_end_matches('\r');
            let trimmed = line.trim();

            // Fenced code blocks
            if trimmed.starts_with("```") {
                if in_code_fence {
                    if !code_lines.is_empty() {
                        render_code_block(ui, p, &code_lines.join("\n"));
                        code_lines.clear();
                        rendered_blocks += 1;
                    }
                    in_code_fence = false;
                } else {
                    in_code_fence = true;
                    code_lines.clear();
                }
                continue;
            }
            if in_code_fence {
                code_lines.push(line.to_string());
                continue;
            }

            if trimmed.is_empty() {
                continue;
            }

            // Skip pure HTML wrapper lines like <details>, </details>, <img ...>
            if is_skippable_html_line(trimmed) {
                continue;
            }

            // Horizontal rule
            if is_horizontal_rule(trimmed) {
                ui.separator();
                rendered_blocks += 1;
                continue;
            }

            // Headings
            if let Some((level, heading_text)) = parse_heading(trimmed) {
                let text = strip_inline_html(heading_text);
                if !text.is_empty() {
                    let size = match level {
                        1 => FS_CTRL + 1.0,
                        2 => FS_CTRL,
                        _ => FS_SUB,
                    };
                    let top_pad = if rendered_blocks > 0 { 4.0 } else { 0.0 };
                    ui.row().w_fill().pt(top_pad).body(|ui| {
                        if let Some(url) = render_inline_rich(ui, p, &text, size, p.text1, true) {
                            clicked_url = Some(url);
                        }
                    });
                    rendered_blocks += 1;
                }
                continue;
            }

            // Blockquote
            if let Some(quote_body) = trimmed.strip_prefix('>') {
                let text = strip_inline_html(quote_body.trim());
                if !text.is_empty() {
                    ui.row().w_fill().gap(8.0).pl(2.0).body(|ui| {
                        ui.container(
                            cpui::Style::default()
                                .w(2.0)
                                .h_fill()
                                .rounded(1.0)
                                .bg(p.outline),
                        );
                        if let Some(url) = render_inline_rich(ui, p, &text, FS_SUB, p.text3, false)
                        {
                            clicked_url = Some(url);
                        }
                    });
                    rendered_blocks += 1;
                }
                continue;
            }

            // Bullet list item (`- `, `* `, `+ `)
            if let Some((indent, item_body)) = parse_bullet_item(line) {
                let text = strip_inline_html(item_body);
                if !text.is_empty() {
                    let left_pad = (indent / 2).min(3) as f32 * 10.0;
                    ui.row().w_fill().pl(left_pad).gap(6.0).body(|ui| {
                        ui.text("•").text_size(FS_SUB).text_color(p.text3);
                        ui.column().w(Sizing::FILL).body(|ui| {
                            if let Some(url) =
                                render_inline_rich(ui, p, &text, FS_SUB, p.text2, false)
                            {
                                clicked_url = Some(url);
                            }
                        });
                    });
                    rendered_blocks += 1;
                }
                continue;
            }

            // Numbered list item (`1. `)
            if let Some((num_label, item_body)) = parse_numbered_item(trimmed) {
                let text = strip_inline_html(item_body);
                if !text.is_empty() {
                    ui.row().w_fill().gap(6.0).body(|ui| {
                        ui.text(num_label)
                            .text_size(FS_SUB)
                            .tabular_nums(true)
                            .text_color(p.text3);
                        ui.column().w(Sizing::FILL).body(|ui| {
                            if let Some(url) =
                                render_inline_rich(ui, p, &text, FS_SUB, p.text2, false)
                            {
                                clicked_url = Some(url);
                            }
                        });
                    });
                    rendered_blocks += 1;
                }
                continue;
            }

            // Regular paragraph line
            let text = strip_inline_html(trimmed);
            if !text.is_empty() {
                if let Some(url) = render_inline_rich(ui, p, &text, FS_SUB, p.text2, false) {
                    clicked_url = Some(url);
                }
                rendered_blocks += 1;
            }
        }

        // Flush unclosed code fence
        if in_code_fence && !code_lines.is_empty() {
            render_code_block(ui, p, &code_lines.join("\n"));
        }

        if truncated {
            ui.text(crate::t_pub(MsgKey::MonitorMdTruncated))
                .text_size(FS_META)
                .text_color(p.text3);
        }
    });

    clicked_url
}

fn render_code_block(ui: &mut Ui<'_>, p: &CandyPalette, code: &str) {
    ui.column()
        .w_fill()
        .bg(p.l2)
        .border(1.0, p.outline)
        .rounded(R_CTRL)
        .px(8.0)
        .py(6.0)
        .body(|ui| {
            ui.text(code)
                .w_fill()
                .mono()
                .text_size(FS_META)
                .text_color(p.text1)
                .selectable();
        });
}

fn render_inline_rich(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    text: &str,
    size: f32,
    color: cpui::Color,
    heading_bold: bool,
) -> Option<String> {
    let el = ui
        .rich_text::<String>(|t| {
            emit_inline_runs(t, text, heading_bold);
        })
        .text_size(size)
        .text_color(color)
        .w_fill()
        .selectable();
    let clicked = el.clicked_key();
    let _ = p;
    clicked
}

fn emit_inline_runs(t: &mut RichTextUi<'_, '_, String>, input: &str, force_bold: bool) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    let flush_plain = |t: &mut RichTextUi<'_, '_, String>, start: usize, end: usize| {
        if end > start {
            let slice = &input[start..end];
            if force_bold {
                t.bold(slice);
            } else {
                t.text(slice);
            }
        }
    };

    while i < len {
        // 1. Inline code: `...`
        if bytes[i] == b'`'
            && let Some(rel_end) = input[i + 1..].find('`')
            && rel_end > 0
        {
            flush_plain(t, plain_start, i);
            let code_txt = &input[i + 1..i + 1 + rel_end];
            t.code(code_txt);
            i += rel_end + 2;
            plain_start = i;
            continue;
        }

        // 2. Markdown image `![alt](url)` -> skip image URL, keep alt if non-empty
        if bytes[i] == b'!'
            && i + 1 < len
            && bytes[i + 1] == b'['
            && let Some((label, _url, consumed)) = parse_md_link(&input[i + 1..])
        {
            flush_plain(t, plain_start, i);
            if !label.is_empty() {
                t.text(format!("[{label}]"));
            }
            i += 1 + consumed;
            plain_start = i;
            continue;
        }

        // 3. Markdown link `[label](https://...)` (including nested image badges `[![alt](img)](url)`)
        if bytes[i] == b'['
            && let Some((raw_label, url, consumed)) = parse_md_link(&input[i..])
        {
            flush_plain(t, plain_start, i);
            let label = unwrap_badge_alt(raw_label);
            let display = if label.is_empty() {
                shorten_github_url(url)
            } else {
                label.to_string()
            };
            if is_http_url(url) {
                t.link(&display, url.to_string());
            } else if force_bold {
                t.bold(&display);
            } else {
                t.text(&display);
            }
            i += consumed;
            plain_start = i;
            continue;
        }

        // 4. Bold `**...**` or `__...__`
        if i + 3 < len
            && ((bytes[i] == b'*' && bytes[i + 1] == b'*')
                || (bytes[i] == b'_' && bytes[i + 1] == b'_'))
        {
            let delim = if bytes[i] == b'*' { "**" } else { "__" };
            if let Some(rel_end) = input[i + 2..].find(delim)
                && rel_end > 0
            {
                flush_plain(t, plain_start, i);
                t.bold(&input[i + 2..i + 2 + rel_end]);
                i += rel_end + 4;
                plain_start = i;
                continue;
            }
        }

        // 5. Strikethrough `~~...~~`
        if i + 3 < len
            && bytes[i] == b'~'
            && bytes[i + 1] == b'~'
            && let Some(rel_end) = input[i + 2..].find("~~")
            && rel_end > 0
        {
            flush_plain(t, plain_start, i);
            t.text(&input[i + 2..i + 2 + rel_end]).line_through();
            i += rel_end + 4;
            plain_start = i;
            continue;
        }

        // 6. Italic `*...*` (single asterisk, not followed by space)
        if bytes[i] == b'*'
            && i + 2 < len
            && bytes[i + 1] != b'*'
            && bytes[i + 1] != b' '
            && let Some(rel_end) = input[i + 1..].find('*')
            && rel_end > 0
        {
            flush_plain(t, plain_start, i);
            let inner = &input[i + 1..i + 1 + rel_end];
            if force_bold {
                t.bold(inner).italic();
            } else {
                t.italic(inner);
            }
            i += rel_end + 2;
            plain_start = i;
            continue;
        }

        // 7. Auto-link bare `https://` or `http://`
        if (input[i..].starts_with("https://") || input[i..].starts_with("http://"))
            && (i == 0
                || bytes[i - 1].is_ascii_whitespace()
                || matches!(bytes[i - 1], b'(' | b'<' | b':'))
        {
            let rest = &input[i..];
            let end_rel = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | '"' | '\'' | ']'))
                .unwrap_or(rest.len());
            let url = rest[..end_rel].trim_end_matches(['.', ',', ';']);
            if url.len() > 10 {
                flush_plain(t, plain_start, i);
                let label = shorten_github_url(url);
                t.link(&label, url.to_string());
                i += url.len();
                plain_start = i;
                continue;
            }
        }

        // Advance by one UTF-8 character
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    flush_plain(t, plain_start, len);
}

/// Parses `[label](url)` with balanced `[...]` brackets so nested image badges
/// like `[![Download](https://img.shields.io/...)](https://...)` parse cleanly.
fn parse_md_link(s: &str) -> Option<(&str, &str, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut close_bracket = None;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_bracket = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_bracket = close_bracket?;
    if !s[close_bracket..].starts_with("](") {
        return None;
    }
    let label = &s[1..close_bracket];
    let after_open = &s[close_bracket + 2..];
    let mut paren_depth = 1usize;
    let mut close_paren = None;
    for (idx, &b) in after_open.as_bytes().iter().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    close_paren = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_paren = close_paren?;
    let url = after_open[..close_paren].trim();
    Some((label, url, close_bracket + 2 + close_paren + 1))
}

/// Extracts `alt` text when a link label is itself a Markdown image `![alt](img_url)`.
fn unwrap_badge_alt(raw_label: &str) -> &str {
    let trimmed = raw_label.trim();
    if let Some(rest) = trimmed.strip_prefix('!')
        && let Some((alt, _, consumed)) = parse_md_link(rest)
        && consumed == rest.len()
    {
        return alt.trim();
    }
    trimmed
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn shorten_github_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        let segs: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 4 && matches!(segs[2], "pull" | "issues") {
            return format!("#{}", segs[3]);
        }
        if segs.len() >= 4 && segs[2] == "compare" {
            return segs[3].to_string();
        }
        if segs.len() >= 4 && segs[2] == "commit" {
            let sha = segs[3];
            return sha[..sha.len().min(7)].to_string();
        }
        if segs.len() >= 6 && segs[2] == "releases" && segs[3] == "download" {
            return segs[segs.len() - 1].to_string();
        }
    }
    url.to_string()
}

fn strip_html_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn is_skippable_html_line(trimmed: &str) -> bool {
    let low = trimmed.to_ascii_lowercase();
    low.starts_with("<details")
        || low.starts_with("</details")
        || low.starts_with("<img ")
        || low == "<br>"
        || low == "<br/>"
        || low == "<br />"
}

fn strip_inline_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_html_entities(&out).trim().to_string()
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    trimmed.len() >= 3
        && (trimmed.bytes().all(|b| b == b'-' || b == b' ')
            || trimmed.bytes().all(|b| b == b'*' || b == b' ')
            || trimmed.bytes().all(|b| b == b'_' || b == b' '))
        && trimmed.bytes().filter(|&b| b != b' ').count() >= 3
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = trimmed[hashes..].trim();
        if !rest.is_empty() {
            return Some((hashes, rest.trim_end_matches('#').trim()));
        }
    }
    None
}

fn parse_bullet_item(line: &str) -> Option<(usize, &str)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    let rest = &line[indent..];
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        return Some((indent, after.trim()));
    }
    None
}

fn parse_numbered_item(trimmed: &str) -> Option<(String, &str)> {
    let dot = trimmed.find(". ")?;
    if dot == 0 || dot > 3 {
        return None;
    }
    let digits = &trimmed[..dot];
    if digits.bytes().all(|b| b.is_ascii_digit()) {
        Some((format!("{digits}."), trimmed[dot + 2..].trim()))
    } else {
        None
    }
}
