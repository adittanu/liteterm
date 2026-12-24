//! Links on the screen: addresses in the text, and the ones a program marks
//! itself (OSC 8).

use super::emu::Emu;
use super::select::Pos;
use alacritty_terminal::index::Column;
use regex::Regex;
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub start: Pos,
    pub cells: usize,
    pub uri: String,
    /// The text may say something else than where it leads: ask first
    pub marked: bool,
}

impl Link {
    /// The columns of this row the link covers
    pub fn on_row(&self, row: i64, cols: usize) -> Option<Range<usize>> {
        let from = (row - self.start.0) * cols as i64 - self.start.1 as i64;
        let start = (-from).clamp(0, cols as i64) as usize;
        let end = (self.cells as i64 - from).clamp(0, cols as i64) as usize;
        (start < end).then_some(start..end)
    }
    fn holds(&self, (row, col): Pos, cols: usize) -> bool {
        self.on_row(row, cols).is_some_and(|r| r.contains(&col))
    }
}

/// How far a wrapped line is followed looking for an address's ends
const FOLLOW: usize = 2048;

fn address() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r##"(https?|HTTPS?)://[^\s"'!*(){}|\\\^<>`]*[^\s"':,.!?{}|\\\^~\[\]`()<>]"##).expect("a valid pattern")
    })
}

/// It names a host, in letters an address may have
fn has_host(uri: &str) -> bool {
    let Some((_, rest)) = uri.split_once("://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (name, port) = match host.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((name, rest)) => (name, rest.strip_prefix(':').unwrap_or("")),
            None => return false,
        },
        None => host.split_once(':').unwrap_or((host, "")),
    };
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-._~:%".contains(c))
        && (port.is_empty() || port.parse::<u16>().is_ok())
}

fn is_web(uri: &str) -> bool {
    let scheme = uri.split_once("://").map(|(s, _)| s.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https")) && has_host(uri)
}

/// The link shown at this cell
pub fn link_at(emu: &Emu, at: Pos) -> Option<Link> {
    marked_at(emu, at).or_else(|| address_at(emu, at))
}

fn marked_at(emu: &Emu, at: Pos) -> Option<Link> {
    let link = emu.cell(at.0, at.1)?.hyperlink()?;
    if !is_web(link.uri()) {
        return None;
    }
    let cols = emu.cols();
    let same = |(r, c): Pos| emu.cell(r, c).and_then(|c| c.hyperlink()).is_some_and(|l| l == link);
    let mut start = at;
    loop {
        let before = match start {
            (r, 0) if emu.wrapped(r) => (r - 1, cols - 1),
            (_, 0) => break,
            (r, c) => (r, c - 1),
        };
        if !same(before) {
            break;
        }
        start = before;
    }
    let mut end = at;
    loop {
        let next = match end {
            (r, c) if c + 1 < cols => (r, c + 1),
            (r, _) if emu.wrapped(r + 1) => (r + 1, 0),
            _ => break,
        };
        if !same(next) {
            break;
        }
        end = next;
    }
    Some(Link { start, cells: emu.cells_between(start, end) + 1, uri: link.uri().to_string(), marked: true })
}

fn address_at(emu: &Emu, at: Pos) -> Option<Link> {
    // The rows of this line, up to the first with a blank on each side
    let blank = |r: i64| emu.row(r).is_none_or(|cells| cells[..].iter().any(|c| c.c == ' '));
    let starts_blank = |r: i64| emu.row(r).is_none_or(|cells| cells[Column(0)].c == ' ');
    let (mut from, mut to) = (at.0, at.0 + 1);
    let mut seen = 0;
    while emu.wrapped(from) && !starts_blank(from) && seen < FOLLOW {
        from -= 1;
        seen += emu.cols();
        if blank(from) {
            break;
        }
    }
    seen = 0;
    while to < emu.end() && emu.wrapped(to) && seen < FOLLOW {
        to += 1;
        seen += emu.cols();
        if blank(to - 1) {
            break;
        }
    }
    let text = emu.joined(from, to);
    address().find_iter(&text).filter(|m| has_host(m.as_str())).find_map(|m| {
        let start = emu.place(from, m.start());
        let cells = emu.cells_between(start, emu.place(from, m.end()));
        let link = Link { start, cells, uri: m.as_str().to_string(), marked: false };
        link.holds(at, emu.cols()).then_some(link)
    })
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    fn uri(e: &Emu, at: Pos) -> Option<String> {
        link_at(e, at).map(|l| l.uri)
    }

    #[test]
    fn addresses_are_links_without_what_follows_them() {
        let e = emu(80, 4, "see https://example.com/a?b=1, (http://x.dev:8080/y). http:// ftp://x.dev");
        assert_eq!(uri(&e, (0, 4)).as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(uri(&e, (0, 28)).as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(uri(&e, (0, 29)), None);
        assert_eq!(uri(&e, (0, 33)).as_deref(), Some("http://x.dev:8080/y"));
        assert_eq!(uri(&e, (0, 55)), None);
        assert_eq!(uri(&e, (0, 65)), None);
        assert_eq!(uri(&e, (0, 1)), None);
    }

    #[test]
    fn an_address_goes_on_over_wrapped_rows() {
        let e = emu(20, 5, "日 https://example.com/a/long/path end");
        let link = link_at(&e, (1, 3)).unwrap();
        assert_eq!((link.start, link.uri.as_str()), ((0, 3), "https://example.com/a/long/path"));
        assert_eq!(link.on_row(0, 20), Some(3..20));
        assert_eq!(link.on_row(1, 20), Some(0..14));
        assert_eq!(link.on_row(2, 20), None);
        assert_eq!(link_at(&e, (0, 5)).unwrap(), link);
    }

    #[test]
    fn marked_links_lead_where_the_program_says() {
        let e = emu(30, 4, "a \x1b]8;;https://example.com\x07here\x1b]8;;\x07 \x1b]8;;file:///etc\x07no\x1b]8;;\x07");
        let link = link_at(&e, (0, 3)).unwrap();
        assert_eq!((link.start, link.cells, link.marked), ((0, 2), 4, true));
        assert_eq!(link.uri, "https://example.com");
        assert_eq!(link_at(&e, (0, 8)), None);
    }
}
