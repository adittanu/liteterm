//! Selecting text with the mouse. A position is a row (see `emu.rs`) and a
//! column; the end column is one past the last cell taken.

use super::emu::{Emu, text_of};
use crate::logic::platform::IS_WINDOWS;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};

/// Row, column
pub type Pos = (i64, usize);

/// What ends a word, besides blanks
const SEPARATORS: &str = " ()[]{}',\"`";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Cells,
    Words,
    Lines,
    /// A block of columns (Alt)
    Columns,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    start: Option<Pos>,
    /// Cells taken by the first click, which a drag back over keeps
    len: usize,
    end: Option<Pos>,
    all: bool,
    pub mode: Mode,
}

/// The cell this many cells after the start of `row`
fn after(emu: &Emu, (row, col): Pos, cells: usize) -> Pos {
    let (at, cols) = (col + cells, emu.cols());
    if at > cols {
        // An end at a row's edge stays on that row
        let (rows, rest) = (at / cols, at % cols);
        return if rest == 0 { (row + rows as i64 - 1, cols) } else { (row + rows as i64, rest) };
    }
    (row, at)
}

fn blank(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t')
}
fn separates(cell: &Cell) -> bool {
    !second_half(cell) && (SEPARATORS.contains(cell.c) || cell.c < ' ')
}
fn second_half(cell: &Cell) -> bool {
    cell.flags.contains(Flags::WIDE_CHAR_SPACER)
}

/// The word around a cell, or the run of blanks: its first cell and length.
/// A word goes on over the rows its line wraps to.
fn word_at(emu: &Emu, (row, col): Pos) -> Option<(Pos, usize)> {
    let line = emu.row(row)?;
    let cols = emu.cols();
    if col >= cols {
        return None;
    }
    if blank(&line[Column(col)]) {
        let is = |c: usize| blank(&line[Column(c)]);
        let from = (0..=col).rev().take_while(|c| is(*c)).last().unwrap_or(col);
        let to = (col..cols).take_while(|c| is(*c)).last().unwrap_or(col);
        return Some(((row, from), to + 1 - from));
    }
    let inside = |p: Option<Pos>| p.filter(|p| emu.cell(p.0, p.1).is_some_and(|c| !separates(c)));
    let before = |(r, c): Pos| if c > 0 { Some((r, c - 1)) } else { emu.wrapped(r).then(|| (r - 1, cols - 1)) };
    let next = |(r, c): Pos| if c + 1 < cols { Some((r, c + 1)) } else { emu.wrapped(r + 1).then_some((r + 1, 0)) };
    let mut from = (row, col);
    while let Some(p) = inside(before(from)) {
        from = p;
    }
    let (mut to, mut len) = (from, 1);
    while to < (row, col) || inside(next(to)).is_some() {
        match next(to) {
            Some(p) => to = p,
            None => break,
        }
        len += 1;
    }
    Some((from, len))
}

impl Selection {
    pub fn clear(&mut self) {
        *self = Selection::default();
    }
    pub fn select_all(&mut self) {
        self.all = true;
    }
    /// A run of cells: a search result, a link
    pub fn set(&mut self, start: Pos, len: usize) {
        *self = Selection { start: Some(start), len, ..Selection::default() };
    }

    /// A press. `at` is the boundary between cells nearest to the pointer;
    /// `link` the link under it, which a double click takes whole.
    pub fn press(&mut self, emu: &Emu, at: Pos, clicks: u32, columns: bool, link: Option<(Pos, usize)>) {
        match clicks {
            0 | 1 => {
                let at = past_half(emu, at);
                *self = Selection { start: Some(at), ..Selection::default() };
                self.mode = if columns { Mode::Columns } else { Mode::Cells };
            }
            2 => {
                if let Some((start, len)) = link.or_else(|| word_at(emu, at)) {
                    self.set(start, len);
                }
                self.mode = Mode::Words;
            }
            3 => {
                let (from, to) = emu.line_of(at.0);
                self.set((from, 0), (to - from) as usize * emu.cols());
                self.mode = Mode::Lines;
            }
            _ => {}
        }
    }

    /// Shift and a click: up to here
    pub fn extend(&mut self, at: Pos) {
        if self.start.is_some() {
            self.end = Some(at);
        }
    }

    fn reversed(&self) -> bool {
        matches!((self.start, self.end), (Some(s), Some(e)) if s > e)
    }

    /// The pointer moved with the button down; `beyond` when it is above (-1)
    /// or below (1) the screen
    pub fn drag(&mut self, emu: &Emu, at: Pos, beyond: i32) {
        let Some(start) = self.start else { return };
        let mut end = at;
        self.end = Some(at);
        match self.mode {
            Mode::Lines => end.1 = if at.0 < start.0 { 0 } else { emu.cols() },
            Mode::Words => {
                if let Some((from, len)) = word_at(emu, at) {
                    end = if self.reversed() { from } else { after(emu, from, len) };
                }
            }
            Mode::Cells | Mode::Columns => {}
        }
        if self.mode != Mode::Columns && beyond != 0 {
            end.1 = if beyond > 0 { emu.cols() } else { 0 };
        }
        self.end = Some(past_half(emu, end));
    }

    /// First and last position, in order
    pub fn range(&self, emu: &Emu) -> Option<(Pos, Pos)> {
        let first = (emu.first(), 0);
        if self.all {
            return Some((first, (emu.end() - 1, emu.cols())));
        }
        let start = self.start?;
        let own_end = after(emu, start, self.len);
        let (from, to) = match self.end {
            Some(end) if end < start => (end, own_end),
            Some(end) if self.len > 0 && end.0 == start.0 => (start, own_end.max(end)),
            Some(end) => (start, end),
            None => (start, own_end),
        };
        let from = from.max(first);
        (from < to || (self.mode == Mode::Columns && from.1 != to.1)).then_some((from, to))
    }

    /// The selected columns of this row
    pub fn on_row(&self, range: Option<(Pos, Pos)>, row: i64, cols: usize) -> Option<(usize, usize)> {
        let (from, to) = range?;
        if !(from.0..=to.0).contains(&row) {
            return None;
        }
        let (a, b) = if self.mode == Mode::Columns {
            (from.1.min(to.1), from.1.max(to.1))
        } else {
            (if row == from.0 { from.1 } else { 0 }, if row == to.0 { to.1 } else { cols })
        };
        (a < b).then_some((a, b))
    }

    pub fn text(&self, emu: &Emu) -> String {
        let range = self.range(emu);
        let Some((from, to)) = range else { return String::new() };
        let mut out = String::new();
        for row in from.0..=to.0 {
            let Some(cells) = emu.row(row) else { continue };
            let (a, b) = self.on_row(range, row, emu.cols()).unwrap_or((0, 0));
            let text = text_of(&cells[Column(a)..Column(b)]);
            let goes_on = self.mode != Mode::Columns && row < to.0 && emu.wrapped(row + 1);
            if row > from.0 && (self.mode == Mode::Columns || !emu.wrapped(row)) {
                out.push_str(if IS_WINDOWS { "\r\n" } else { "\n" });
            }
            // Only the empty rest of a row is left out, not a space before more text
            let more = cells[Column(b)..].iter().any(|c| !blank(c));
            out.push_str(if goes_on || more { &text } else { text.trim_end_matches(' ') });
        }
        out.replace('\u{a0}', " ")
    }
}

/// Between the halves of a wide character there is no place to start or stop
fn past_half(emu: &Emu, (row, col): Pos) -> Pos {
    match emu.cell(row, col) {
        Some(c) if second_half(c) => (row, col + 1),
        _ => (row, col),
    }
}

/// The arrow keys that take the shell's cursor to a cell of the screen
/// (Alt and a click)
pub fn move_cursor_to(emu: &Emu, row: usize, col: usize) -> String {
    let (at_row, at_col) = emu.cursor();
    let (at_row, at_col) = (at_row - emu.base(), at_col as i64);
    let (row, col, cols) = (row as i64, col as i64, emu.cols() as i64);
    let step = if emu.has(TermMode::APP_CURSOR) { "\x1bO" } else { "\x1b[" };
    let go = |n: i64, less: char, more: char| {
        format!("{step}{}", if n < 0 { less } else { more }).repeat(n.unsigned_abs() as usize)
    };
    if emu.alt() {
        return go(row - at_row, 'A', 'B') + &go(col - at_col, 'D', 'C');
    }
    if row == at_row {
        return go(col - at_col, 'D', 'C');
    }
    // A shell's line editor wraps: rows are crossed sideways
    let (from, to) = if at_row > row { (col, at_col) } else { (at_col, col) };
    let cells = cols - from + ((at_row - row).abs() - 1) * cols + 1 + to - 1;
    go(if at_row > row { -cells } else { cells }, 'D', 'C')
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    fn pick(e: &Emu, from: Pos, to: Pos, clicks: u32, columns: bool) -> String {
        let mut s = Selection::default();
        s.press(e, from, clicks, columns, None);
        if from != to {
            s.drag(e, to, 0);
        }
        s.text(e).replace("\r\n", "\n")
    }

    #[test]
    fn dragging_takes_what_is_between() {
        let e = emu(20, 5, "hello world\r\nsecond line\r\nthird");
        assert_eq!(pick(&e, (0, 6), (0, 11), 1, false), "world");
        assert_eq!(pick(&e, (0, 11), (0, 6), 1, false), "world");
        assert_eq!(pick(&e, (0, 6), (2, 3), 1, false), "world\nsecond line\nthi");
        assert_eq!(pick(&e, (0, 0), (2, 3), 1, true), "hel\nsec\nthi");
        assert_eq!(pick(&e, (0, 3), (0, 3), 1, false), "");
        // A space before more text is part of it
        assert_eq!(pick(&e, (0, 0), (0, 6), 1, false), "hello ");
        assert_eq!(pick(&e, (0, 0), (0, 15), 1, false), "hello world");
    }

    #[test]
    fn a_wrapped_line_is_one_line() {
        let e = emu(10, 5, "0123456789abcde fgh\r\nnext");
        assert_eq!(pick(&e, (0, 8), (1, 3), 1, false), "89abc");
        assert_eq!(pick(&e, (1, 2), (1, 2), 2, false), "0123456789abcde");
        assert_eq!(pick(&e, (0, 2), (0, 2), 3, false), "0123456789abcde fgh");
        assert_eq!(pick(&e, (0, 2), (2, 1), 3, false), "0123456789abcde fgh\nnext");
    }

    #[test]
    fn a_double_click_takes_a_word_and_a_drag_whole_ones() {
        let e = emu(40, 5, "ls (src/main.rs)  done, bye");
        assert_eq!(pick(&e, (0, 8), (0, 8), 2, false), "src/main.rs");
        assert_eq!(pick(&e, (0, 8), (0, 20), 2, false), "src/main.rs)  done");
        assert_eq!(pick(&e, (0, 20), (0, 5), 2, false), "src/main.rs)  done");
        assert_eq!(pick(&e, (0, 16), (0, 16), 2, false), "  ");
        let mut s = Selection::default();
        s.press(&e, (0, 16), 2, false, None);
        assert_eq!(s.range(&e), Some(((0, 16), (0, 18))));
    }

    #[test]
    fn wide_characters_are_taken_whole() {
        let e = emu(20, 5, "a日本b");
        assert_eq!(pick(&e, (0, 0), (0, 2), 1, false), "a日");
        assert_eq!(pick(&e, (0, 2), (0, 5), 1, false), "本");
        assert_eq!(pick(&e, (0, 3), (0, 3), 2, false), "a日本b");
    }

    #[test]
    fn everything_includes_the_scrollback() {
        let mut e = emu(10, 2, "one\r\ntwo\r\nthree");
        let mut s = Selection::default();
        s.select_all();
        assert_eq!(s.text(&e).replace("\r\n", "\n"), "one\ntwo\nthree");
        // Rows that are gone are no longer part of it
        s.set((0, 0), 13);
        assert_eq!(s.text(&e).replace("\r\n", "\n"), "one\ntwo");
        e.feed(b"\x1b[3J");
        assert_eq!(s.text(&e), "two");
    }

    #[test]
    fn alt_click_walks_the_cursor() {
        let e = emu(10, 5, "$ echo hi");
        assert_eq!(move_cursor_to(&e, 0, 7), "\x1b[D\x1b[D");
        let wrapped = emu(10, 5, "$ echo hi there");
        assert_eq!(move_cursor_to(&wrapped, 0, 8), "\x1b[D".repeat(7));
        let program = emu(10, 5, "\x1b[?1049h\x1b[?1h");
        assert_eq!(move_cursor_to(&program, 2, 1), "\x1bOB\x1bOB\x1bOC");
    }
}
