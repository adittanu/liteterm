//! Finding text in a terminal and its scrollback, and the bar to do it with.
//! It floats over the top right of the output, like Windows Terminal's.

use super::emu::Emu;
use super::select::{Pos, Selection};
use crate::icons::{self, Lucide};
use crate::logic::shortcuts::keys;
use crate::state::State;
use crate::theme::{ElTheme, R_LG, R_SM, SM, StyleExt, Theme, XS};
use crate::ui::{HOVER, InkExt, btn_icon, enabled};
use fancy_regex::{Regex, RegexBuilder};
use rune::{Color, El, Key, KeyEvent, LiveRegion, TextEdit, TextStyle, Tx, el, row, text, text_input};

/// Matches that are marked and counted; past this many it says "1000+"
const MARKED: usize = 1000;

/// The browser's own grey, in every theme
const PLACEHOLDER: u32 = 0x75_7575;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub start: Pos,
    pub cells: usize,
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub query: TextEdit,
    pub case: bool,
    pub regex: bool,
    pub invalid: bool,
    /// In order from the top
    hits: Vec<Hit>,
    current: Option<Hit>,
    /// The match in turn counted from the last, kept while rows are rewrapped
    place: Option<usize>,
    /// What was last looked for, until the marks are cleared
    searched: Option<String>,
}

impl Find {
    /// "3 of 12", or why there is no such count
    pub fn label(&self) -> String {
        if self.invalid {
            return "Invalid pattern".into();
        }
        if self.query.text.is_empty() || self.searched.is_none() {
            return String::new();
        }
        let total = match self.hits.len() {
            0 => return "No results".into(),
            n if n >= MARKED => format!("{MARKED}+"),
            n => n.to_string(),
        };
        match self.marked().iter().position(|h| Some(*h) == self.current) {
            Some(i) => format!("{} of {total}", i + 1),
            None => format!("{total} found"),
        }
    }

    fn marked(&self) -> &[Hit] {
        &self.hits[..self.hits.len().min(MARKED)]
    }

    /// The columns of a row to mark, and whether they are the match in turn
    pub fn on_row(&self, row: i64, cols: usize) -> impl Iterator<Item = (usize, usize, bool)> + '_ {
        let place = move |(r, c): Pos| (r - row) * cols as i64 + c as i64;
        let marks = self.marked();
        let from = marks.partition_point(|h| place(h.start) + h.cells as i64 <= 0);
        let in_turn = self.current.into_iter().map(|h| (h, true));
        marks[from..].iter().map(|h| (*h, false)).take_while(move |(h, _)| h.start.0 <= row).chain(in_turn).filter_map(
            move |(h, on)| {
                let at = place(h.start);
                let (a, b) = (at.max(0), (at + h.cells as i64).min(cols as i64));
                (a < b).then_some((a as usize, b as usize, on))
            },
        )
    }

    /// Take the marks away
    pub fn clear(&mut self) {
        self.hits.clear();
        self.current = None;
        self.searched = None;
    }

    fn pattern(&self) -> Option<Regex> {
        let text = &self.query.text;
        let text = if self.regex { from_js(text) } else { regex::escape(text) };
        RegexBuilder::new(&text).case_insensitive(!self.case).build().ok()
    }

    fn look(&mut self, emu: &Emu) -> bool {
        self.hits.clear();
        self.current = None;
        let Some(pattern) = self.pattern() else {
            self.clear();
            self.invalid = true;
            return false;
        };
        let mut row = emu.first();
        while row < emu.end() {
            let (_, next) = emu.line_of(row);
            let text = emu.joined(row, next);
            // A pattern that takes too long on a line finds nothing more there
            for m in pattern.find_iter(&text).map_while(Result::ok).filter(|m| m.start() < m.end()) {
                let start = emu.place(row, m.start());
                self.hits.push(Hit { start, cells: emu.cells_between(start, emu.place(row, m.end())) });
            }
            row = next;
        }
        true
    }

    /// Select the next match, or the one before, from the selection on. An
    /// unfinished regex like "foo(" says so instead.
    pub fn go(&mut self, emu: &mut Emu, sel: &mut Selection, next: bool) {
        self.invalid = false;
        if self.query.text.is_empty() {
            return self.clear();
        }
        // A changed query first looks at the match it stands on
        let same = self.searched.as_deref() == Some(self.query.text.as_str());
        if !self.look(emu) {
            return;
        }
        let from = sel.range(emu);
        let hit = match from {
            Some((start, end)) if next => {
                let from = if same { end } else { start };
                self.hits.iter().find(|h| h.start >= from).or(self.hits.first())
            }
            Some((start, _)) => {
                let before = |h: &&Hit| emu.cells_between(h.start, start) >= h.cells && h.start < start;
                self.hits.iter().rev().find(before).or(self.hits.last())
            }
            None if next => self.hits.first(),
            None => self.hits.last(),
        };
        self.take(hit.copied(), sel);
        if let Some(h) = self.current
            && !(emu.top()..emu.top() + emu.rows() as i64).contains(&h.start.0)
        {
            emu.scroll_to(h.start.0 - emu.rows() as i64 / 2);
        }
    }

    /// The rows are about to be rewrapped: the same matches in the same order,
    /// elsewhere
    pub fn keep_place(&mut self) {
        let i = self.hits.iter().position(|h| Some(*h) == self.current);
        self.place = i.map(|i| self.hits.len() - 1 - i).or(self.place);
    }

    /// The screen changed: mark what is there now, and stay where it was
    pub fn refresh(&mut self, emu: &Emu, sel: &mut Selection) {
        let place = self.place.take().unwrap_or(0);
        if self.searched.is_none() || !self.look(emu) {
            return;
        }
        let hit = match sel.range(emu) {
            Some((start, end)) => {
                let (_, line_end) = emu.line_of(start.0);
                self.hits
                    .iter()
                    .find(|h| h.start >= start && h.start.0 < line_end)
                    .or_else(|| self.hits.iter().rev().find(|h| h.start < end))
                    .or(self.hits.last())
            }
            None => self.hits.iter().nth_back(place).or(self.hits.last()),
        };
        self.take(hit.copied(), sel);
    }

    fn take(&mut self, hit: Option<Hit>, sel: &mut Selection) {
        self.searched = Some(self.query.text.clone());
        self.current = hit;
        match hit {
            Some(h) => sel.set(h.start, h.cells),
            None => sel.clear(),
        }
    }

    /// Something was looked for and is still marked
    pub fn marking(&self) -> bool {
        self.searched.is_some()
    }
}

/// A JavaScript pattern for Rust: there a brace that repeats nothing, and a
/// bracket within brackets, stand for themselves
fn from_js(pattern: &str) -> String {
    let mut out = String::new();
    let mut in_class = false;
    let mut chars = pattern.char_indices();
    while let Some((i, c)) = chars.next() {
        let itself = match c {
            '\\' => {
                out.push(c);
                // `\p{L}`, `\x{41}`: the brace belongs to it
                if let Some((_, escaped)) = chars.next() {
                    out.push(escaped);
                    if matches!(escaped, 'p' | 'P' | 'x' | 'u') && pattern[i + 2..].starts_with('{') {
                        out.extend(chars.next().map(|(_, brace)| brace));
                    }
                }
                continue;
            }
            '[' if in_class => true,
            '[' => {
                in_class = true;
                false
            }
            ']' => {
                in_class = false;
                false
            }
            '{' if !in_class => !repeats(&pattern[i + 1..]),
            _ => false,
        };
        if itself {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `n}`, `n,}` or `n,m}`: what may follow the brace of a repetition
fn repeats(rest: &str) -> bool {
    let Some((inside, _)) = rest.split_once('}') else { return false };
    let (least, most) = inside.split_once(',').unwrap_or((inside, "0"));
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    number(least) && (most.is_empty() || number(most))
}

fn input_key(id: u32) -> String {
    format!("term-find-{id}")
}

impl State {
    /// Open the find bar over a session's terminal
    pub fn terminal_find(&mut self, id: u32, tx: &mut Tx) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        // A selection within one line is the most likely thing to look for
        let picked = p.selection.text(&p.emu);
        if !picked.is_empty() && !picked.contains('\n') && picked.chars().count() <= 200 {
            p.find.query.replace_text(picked);
        }
        p.find.open = true;
        let end = p.find.query.text.len();
        p.find.query.set_selection(0, end);
        tx.focus_when_shown(input_key(id), false);
        if end > 0 {
            self.find_in_terminal(id, true);
        }
    }

    fn find_in_terminal(&mut self, id: u32, next: bool) {
        if let Some(p) = self.terms.panes.get_mut(&id) {
            p.find.go(&mut p.emu, &mut p.selection, next);
            p.pointer.scroll_rest = 0.0;
        }
    }

    pub(super) fn refresh_find(&mut self, id: u32) {
        if let Some(p) = self.terms.panes.get_mut(&id) {
            p.find_refresh = false;
            p.find.refresh(&p.emu, &mut p.selection);
        }
    }

    fn close_find(&mut self, id: u32, tx: &mut Tx) {
        if let Some(p) = self.terms.panes.get_mut(&id) {
            p.find.open = false;
            p.find.clear();
        }
        self.focus_terminal(id, tx);
    }
}

pub fn bar(s: &State, id: u32, find: &Find) -> El {
    let t = s.theme();
    let input = text_input(&find.query, SM.mono())
        .key(input_key(id))
        .single_line()
        .w(198.0)
        .px(8.0)
        .py(4.0)
        .placeholder("Find", Color::srgb(PLACEHOLDER))
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Find in terminal")
        .on_edit(move |s: &mut State| match s.terms.panes.get_mut(&id) {
            Some(p) => &mut p.find.query,
            None => &mut s.ui.spare_edit,
        })
        .on_input_change(move |s: &mut State, _: &mut Tx| s.find_in_terminal(id, true))
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            match e.key {
                Key::Enter => s.find_in_terminal(id, !e.mods.shift),
                Key::Escape => s.close_find(id, tx),
                _ => return false,
            }
            true
        });
    let edge = match (find.invalid, find.query.focused) {
        (true, _) => t.danger,
        (_, true) => t.accent,
        _ => Color::TRANSPARENT,
    };
    let field = row()
        .radius(R_SM)
        .fill(t.bg_input)
        .border(1.0, edge)
        .border_layout()
        .child(input);
    let count = row()
        .min_w(72.0)
        .px(6.0)
        .justify_end()
        .live_region(LiveRegion::Polite)
        .child(text(find.label()).font(XS.tnum()).color(t.text_3));

    let step = |icon, label: &str, help: &str, next: bool| {
        let b = small_button(t, icon, 14.0, label).help(help.to_string());
        let on = !find.query.text.is_empty();
        let b = b.on_press(move |s: &mut State, _: &mut Tx| s.find_in_terminal(id, next));
        if on { b } else { enabled(b, false).opacity(0.4) }
    };
    row()
        .key(format!("term-find-bar-{id}"))
        .pin(None, Some(8.0), Some(18.0), None)
        .items_center()
        .gap(2.0)
        .pl(6.0)
        .pr(4.0)
        .py(4.0)
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_strong)
        .border_layout()
        .elevation(t.shadow_pop)
        .role("search")
        .label("Find in terminal")
        .child(field)
        .child(count)
        .child(option(t, "Aa", "Match case", find.case, XS.w(600.0)).on_press(move |s: &mut State, _: &mut Tx| {
            s.toggle_find(id, |f| &mut f.case);
        }))
        .child(option(t, ".*", "Use regular expression", find.regex, XS.w(600.0).mono()).on_press(
            move |s: &mut State, _: &mut Tx| {
                s.toggle_find(id, |f| &mut f.regex);
            },
        ))
        .child(el().size(1.0, 16.0).mx(3.0).fill(t.border))
        .child(step(&icons::CHEVRON_UP, "Previous match", "Previous match (Shift+Enter)", false))
        .child(step(&icons::CHEVRON_DOWN, "Next match", "Next match (Enter)", true))
        .child(
            small_button(t, &icons::X, 13.0, "Close find")
                .help(format!("Close (Esc) — reopen with {}", keys("terminalFind", &s.settings)))
                .on_press(move |s: &mut State, tx: &mut Tx| s.close_find(id, tx)),
        )
}

impl State {
    fn toggle_find(&mut self, id: u32, which: fn(&mut Find) -> &mut bool) {
        if let Some(p) = self.terms.panes.get_mut(&id) {
            let on = which(&mut p.find);
            *on = !*on;
        }
        self.find_in_terminal(id, true);
    }
}

fn small_button(t: &Theme, icon: &'static Lucide, size: f32, label: &str) -> El {
    btn_icon(t, icon, size, 1.75, label).size(24.0, 24.0)
}

fn option(t: &Theme, content: &str, label: &str, on: bool, font: TextStyle) -> El {
    let b = row()
        .h(24.0)
        .min_w(26.0)
        .px(5.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label.to_string())
        .checked(on)
        .help(label.to_string())
        .focusable(true);
    if on {
        b.fill(t.accent_bg).child(text(content.to_string()).font(font).color(t.accent))
    } else {
        b.fill(Color::TRANSPARENT)
            .hover_fill(t.bg_hover)
            .child(text(content.to_string()).font(font).ink((t.text_3, t.text_1)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    fn find(query: &str) -> Find {
        Find { query: TextEdit::new(query), ..Find::default() }
    }

    #[test]
    fn matches_are_walked_in_order_and_around() {
        let mut e = emu(20, 3, "an error\r\nfine\r\nError: errors\r\nend");
        let (mut f, mut s) = (find("error"), Selection::default());
        f.go(&mut e, &mut s, true);
        assert_eq!((f.label().as_str(), s.text(&e).as_str()), ("1 of 3", "error"));
        // The first match had scrolled away
        assert_eq!(e.top(), 0);
        f.go(&mut e, &mut s, true);
        assert_eq!((f.label().as_str(), s.text(&e).as_str()), ("2 of 3", "Error"));
        f.go(&mut e, &mut s, false);
        f.go(&mut e, &mut s, false);
        assert_eq!(f.label(), "3 of 3");
        f.go(&mut e, &mut s, true);
        assert_eq!(f.label(), "1 of 3");
        f.case = true;
        f.go(&mut e, &mut s, true);
        assert_eq!(f.label(), "2 of 2");
    }

    #[test]
    fn a_new_width_keeps_the_match_in_turn() {
        let mut e = emu(20, 3, "one error, two errors\r\nerror\r\nerror");
        let (mut f, mut s) = (find("error"), Selection::default());
        f.go(&mut e, &mut s, true);
        f.go(&mut e, &mut s, true);
        assert_eq!(f.label(), "2 of 4");
        // Twice before it looks again, as when an edge is dragged
        for cols in [12, 9] {
            f.keep_place();
            e.resize(cols, 3);
            s.clear();
        }
        f.refresh(&e, &mut s);
        assert_eq!((f.label().as_str(), s.text(&e).as_str()), ("2 of 4", "error"));
    }

    #[test]
    fn typing_on_keeps_the_match_it_stands_on() {
        let mut e = emu(40, 3, "status start stop");
        let (mut f, mut s) = (find("st"), Selection::default());
        f.go(&mut e, &mut s, true);
        for (query, label) in [("sta", "1 of 2"), ("star", "1 of 1"), ("starx", "No results"), ("", "")] {
            f.query = TextEdit::new(query);
            f.go(&mut e, &mut s, true);
            assert_eq!(f.label(), label, "{query}");
        }
    }

    #[test]
    fn patterns_and_wrapped_lines() {
        let mut e = emu(10, 4, "日 xx foo-12345 bar-7");
        let (mut f, mut s) = (find(r"\w+-\d+"), Selection::default());
        f.regex = true;
        f.go(&mut e, &mut s, true);
        assert_eq!((f.label().as_str(), s.text(&e).as_str()), ("1 of 2", "foo-12345"));
        assert_eq!(f.on_row(0, 10).collect::<Vec<_>>(), [(6, 10, false), (6, 10, true)]);
        assert_eq!(f.on_row(1, 10).next(), Some((0, 5, false)));
        f.query = TextEdit::new("foo(");
        f.go(&mut e, &mut s, true);
        assert_eq!(f.label(), "Invalid pattern");
    }

    #[test]
    fn patterns_are_those_of_javascript() {
        let mut e = emu(60, 4, "errors error the the {\"id\": [1]} aaa");
        let mut found = |pattern: &str| {
            let (mut f, mut s) = (find(pattern), Selection::default());
            f.regex = true;
            f.go(&mut e, &mut s, true);
            (f.label(), s.text(&e))
        };
        for (pattern, text) in [
            (r"error(?!s)", "error"),
            (r"(\w+) \1", "the the"),
            (r#"{"id""#, r#"{"id""#),
            (r"[[\d]+", "[1"),
            (r"a{2,}", "aaa"),
            (r"\{.+\}", r#"{"id": [1]}"#),
        ] {
            assert_eq!(found(pattern), ("1 of 1".into(), text.into()), "{pattern}");
        }
        assert_eq!(found("(a+)+$x").0, "No results");
    }

    #[test]
    fn new_output_is_counted_without_moving_on() {
        let mut e = emu(20, 3, "one\r\n");
        let (mut f, mut s) = (find("one"), Selection::default());
        f.go(&mut e, &mut s, true);
        e.feed(b"one\r\none\r\n");
        f.refresh(&e, &mut s);
        assert_eq!(f.label(), "1 of 3");
        e.feed("one\r\n".repeat(1200).as_bytes());
        f.refresh(&e, &mut s);
        assert_eq!(f.label(), "1 of 1000+");
    }
}
