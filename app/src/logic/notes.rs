//! Tags and one-line previews of notes.

use regex::Regex;
use rune::{Color, oklch};
use std::sync::LazyLock;

/// A tag always has the same hue, so its dot reads as the same "folder"
/// colour across list, cards and chips
pub fn tag_color(tag: &str) -> Color {
    let hue = tag.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c.into())) % 360;
    oklch(0.72, 0.15, hue as f32)
}

/// Tags live in the note body as `#word` (start of line or after a space).
/// Code is not scanned: `make #target` in it is a command, not a tag.
pub fn extract_tags(body: &str) -> Vec<String> {
    static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*?```").unwrap());
    static SPAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`[^`\n]*`").unwrap());
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)(?:^|\s)#([A-Za-z0-9][A-Za-z0-9_-]*)").unwrap());
    let text = FENCE.replace_all(body, " ");
    let text = SPAN.replace_all(&text, " ");
    let mut out: Vec<String> = Vec::new();
    for m in TAG.captures_iter(&text) {
        if !out.iter().any(|t| *t == m[1]) {
            out.push(m[1].to_string());
        }
    }
    out
}

/// One line of plain text from a note body (markdown markers stripped)
pub fn preview_of(body: &str) -> String {
    static MARKER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(#{1,6} |[-*] \[[xX ]\] |[-*] |\d+\. |>\s?)").unwrap());
    static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\|?[-:\s|]+\|?\s*$").unwrap());
    static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap());
    static INLINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*\*|~~|\*|`|\|").unwrap());
    let lines = body
        .lines()
        .filter(|l| !l.trim().is_empty() && !RULE.is_match(l) && !l.trim_start().starts_with("```"))
        .map(|l| {
            let l = IMAGE.replace_all(l, " Image ");
            let l = MARKER.replace(&l, "").into_owned();
            INLINE.replace_all(&l, "").into_owned()
        })
        .collect::<Vec<_>>()
        .join(" ");
    lines.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_come_from_text_not_code() {
        let body = "#ops start #web-01 again #ops\n`#nope` x#y\n```\n#also-nope\n```\n#end";
        assert_eq!(extract_tags(body), ["ops", "web-01", "end"]);
    }

    #[test]
    fn a_preview_has_no_markup() {
        let body = "# Title\n\n- [x] done **now**\n| a | b |\n|---|---|\n![x](y.png)\n```sh\nls\n```";
        assert_eq!(preview_of(body), "Title done now a b Image ls");
    }
}
