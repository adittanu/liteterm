//! Text that may hold host names, addresses, logins or group names. With
//! privacy mode on, those parts show as stand-ins (dummy style) or blurred in
//! place (blur style).

use super::{Ink, InkExt};
use crate::logic::privacy::Segment;
use crate::state::State;
use rune::{Color, El, Span, TextStyle, rich, row, text};

/// `filter: blur(5px)`
const BLUR: f32 = 5.0;

/// One line, cut with "…" when there's no room
pub fn pv(s: &State, content: &str, style: TextStyle, ink: impl Into<Ink>) -> El {
    let ink = ink.into();
    let one = |t: String| text(t).font(style).ink(ink).shrink().truncate();
    if !s.privacy.blur() || !s.privacy.has(content) {
        return one(s.privacy.t(content));
    }
    // The last ones give way first, so that the line is cut at its end
    let give = |i: usize| 1e6_f32.powi(i.min(6) as i32);
    row().shrink().items_baseline().children(s.privacy.segments(content).into_iter().enumerate().map(|(i, p)| {
        let piece = one(p.text.replace(' ', "\u{a0}")).shrink_by(give(i));
        if p.secret { piece.blur(BLUR) } else { piece }
    }))
}

/// One line that is private as a whole: `shown` is already its stand-in in
/// dummy style
pub fn pv_whole(s: &State, shown: &str, style: TextStyle, ink: impl Into<Ink>) -> El {
    let one = text(shown.to_string()).font(style).ink(ink).shrink().truncate();
    if s.privacy.blur() && !shown.is_empty() { one.blur(BLUR) } else { one }
}

/// [`pv_whole`] with a port or the like after it, cut as one line
pub fn pv_whole_then(s: &State, shown: &str, rest: &str, style: TextStyle, ink: Color) -> El {
    if !s.privacy.blur() {
        return pv_whole(s, &format!("{shown}{rest}"), style, ink);
    }
    row().shrink().child(pv_whole(s, shown, style, ink)).child(text(rest.to_string()).font(style).color(ink))
}

/// Wrapped over as many lines as it takes
pub fn pv_lines(s: &State, content: &str, style: TextStyle, ink: impl Into<Ink>) -> El {
    let ink = ink.into();
    if !s.privacy.blur() || !s.privacy.has(content) {
        return text(s.privacy.t(content)).font(style).ink(ink).wrap();
    }
    row().flex_wrap().children(words(s.privacy.segments(content), style, ink))
}

/// A stretch of [`pv_rich`]
#[derive(Clone, Copy)]
pub struct Part<'a> {
    content: &'a str,
    ink: Color,
    mono: bool,
    private: bool,
}
impl<'a> Part<'a> {
    /// The app's own words: they stay, even when a host goes by one of them
    pub fn plain(content: &'a str, ink: Color) -> Part<'a> {
        Part { content, ink, mono: false, private: false }
    }
    pub fn pv(content: &'a str, ink: Color) -> Part<'a> {
        Part { private: true, ..Part::plain(content, ink) }
    }
    pub fn mono(self) -> Part<'a> {
        Part { mono: true, ..self }
    }
}

/// [`pv_lines`] in parts of different looks
pub fn pv_rich(s: &State, style: TextStyle, parts: &[Part]) -> El {
    if s.privacy.blur() && parts.iter().any(|p| p.private && s.privacy.has(p.content)) {
        return row().flex_wrap().children(parts.iter().flat_map(|p| {
            let style = if p.mono { style.mono() } else { style };
            let segments = if p.private {
                s.privacy.segments(p.content)
            } else {
                vec![Segment { text: p.content.into(), secret: false }]
            };
            words(segments, style, p.ink.into())
        }));
    }
    let (mut whole, mut spans) = (String::new(), vec![]);
    for p in parts {
        let start = whole.len();
        whole += &if p.private { s.privacy.t(p.content) } else { p.content.into() };
        let span = Span::new(start, whole.len()).color(p.ink);
        spans.push(if p.mono { span.mono() } else { span });
    }
    rich(whole, spans).font(style).wrap()
}

/// Word by word, so blurred lines still break where they would
fn words(segments: Vec<Segment>, style: TextStyle, ink: Ink) -> Vec<El> {
    let mut words = vec![];
    for p in segments {
        for w in p.text.split_inclusive(' ') {
            let word = text(w.replace(' ', "\u{a0}")).font(style).ink(ink);
            words.push(if p.secret { word.blur(BLUR) } else { word });
        }
    }
    words
}

/// `word-break: break-all` for code: every line is as full as `width` points
/// allow, whatever word that cuts. For a text with `wrap_anywhere`, which by
/// itself moves a long word to the next line first.
pub fn break_all(content: &str, style: TextStyle, width: f32) -> String {
    let measure = |s: &str| rune::text::measure(s, &[], style, None).0;
    let column = measure(&"0".repeat(64)) / 64.0;
    let mut out = String::with_capacity(content.len());
    let (mut line, mut used) = (0, 0.0);
    for c in content.chars() {
        if c == '\n' {
            out.push(c);
            (line, used) = (out.len(), 0.0);
            continue;
        }
        used += if c.is_ascii() { column } else { measure(c.encode_utf8(&mut [0; 4])) };
        // Spaces stay at the end of a line, past its edge
        if used > width + 0.01 && c != ' ' {
            let end = line_end(&out[line..], c);
            if end > 0 {
                out.insert(line + end, '\n');
                line += end + 1;
                used = measure(&out[line..]) + column;
            }
        }
        out.push(c);
    }
    out
}

/// [`pv_lines`] of one name or address, to select unless it is blurred
pub fn pv_select(s: &State, content: &str, style: TextStyle, ink: Color) -> El {
    let lines = |t: String| text(t).font(style).color(ink).wrap_anywhere();
    if s.privacy.blur() && s.privacy.has(content) {
        return lines(content.into()).blur(BLUR);
    }
    lines(s.privacy.t(content)).selectable(true)
}

/// Where a full `line` ends when `next` follows it: earlier if that would
/// leave a closing mark to start the next line or an opening one to end this.
/// 0: nowhere.
fn line_end(line: &str, mut next: char) -> usize {
    let mut end = line.len();
    for (at, c) in line.char_indices().rev() {
        if c == ' ' || !(r#"!"%'),./:;?]}"#.contains(next) || r#""$'([{\"#.contains(c)) {
            return end;
        }
        (next, end) = (c, at);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{SM, StyleExt};

    #[test]
    fn code_fills_its_lines_as_a_browser_does() {
        let code = SM.mono();
        let width = rune::text::measure("00000", &[], code, None).0 - 1.0;
        let lines = |content: &str| break_all(content, code, width).replace('\n', "|");
        for lines_there in [
            "abcd |efgh",
            "abcd   |efgh",
            "ab ) |cd",
            "abc|() x",
            "ab |'' c|d",
            "ab |\"x\" |cd e|f",
            "aaa|(((b|b|b)))",
        ] {
            assert_eq!(lines(&lines_there.replace('|', "")), lines_there);
        }
        assert_eq!(lines("ab\ncdefgh"), "ab|cdef|gh");
    }
}
