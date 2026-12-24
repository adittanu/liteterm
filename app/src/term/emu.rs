//! The emulator: alacritty's terminal, answering programs as xterm.js does,
//! with row numbers that stay put while the scrollback trims.

use crate::logic::osc52::osc52_text;
use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Row, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::vte::ansi::{
    Attr, CharsetIndex, ClearMode, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys, NamedPrivateMode, PrivateMode, Processor, Rgb,
    StandardCharset, TabulationClearMode,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

pub const SCROLLBACK: usize = 10_000;
/// Room above the scrollback limit, so lines that leave it can be counted
const SLACK: usize = 4096;
/// Input is parsed in pieces, each of which can scroll at most `SLACK` lines
/// the normal way
const PIECE: usize = 2048;

/// What a program on the screen asks of the app
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// An answer to send back
    Reply(String),
    Title(String),
    Bell,
    Copy(String),
}

#[derive(Clone, Default)]
struct Outbox(Rc<RefCell<Vec<Out>>>);

impl Outbox {
    fn push(&self, out: Out) {
        self.0.borrow_mut().push(out);
    }
    fn reply(&self, text: impl Into<String>) {
        self.push(Out::Reply(text.into()));
    }
}

impl EventListener for Outbox {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.reply(text),
            Event::Title(title) => self.push(Out::Title(title)),
            Event::Bell => self.push(Out::Bell),
            _ => {}
        }
    }
}

/// The colours a program is told when it asks: the 16 of the palette, then
/// text, background and cursor
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [u32; 16],
    pub fg: u32,
    pub bg: u32,
    pub cursor: u32,
    /// The character a block cursor covers
    pub cursor_accent: u32,
    pub dark: bool,
}

impl Palette {
    /// One of the 256 colours, or text (256), background (257), cursor (258)
    pub fn get(&self, i: usize) -> u32 {
        let level = |v: usize| if v == 0 { 0 } else { 55 + v as u32 * 40 };
        match i {
            0..=15 => self.ansi[i],
            16..=231 => {
                let n = i - 16;
                level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6)
            }
            232..=255 => (8 + (i as u32 - 232) * 10) * 0x01_01_01,
            256 => self.fg,
            257 => self.bg,
            _ => self.cursor,
        }
    }
}

pub fn pack(c: Rgb) -> u32 {
    u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
}
pub fn unpack(c: u32) -> Rgb {
    let [_, r, g, b] = c.to_be_bytes();
    Rgb { r, g, b }
}

/// What xterm.js knows and alacritty doesn't
#[derive(Default)]
struct Extra {
    out: Outbox,
    palette: Palette,
    /// Lines that left the scrollback so far
    trimmed: i64,
    /// The normal screen's scrollback while the other one shows
    normal_history: i64,
    /// DECSET 9: only button presses, as X10 had it
    x10_mouse: bool,
    sgr_pixels: bool,
    /// DECSET 2031: tell the program when the theme turns dark or light
    scheme_reports: bool,
}

struct Size {
    cols: usize,
    rows: usize,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct Emu {
    term: Term<Outbox>,
    vt: Processor,
    x: Extra,
}

impl Emu {
    pub fn new(cols: usize, rows: usize) -> Emu {
        let x = Extra::default();
        let config = Config {
            scrolling_history: SCROLLBACK + SLACK,
            default_cursor_style: CursorStyle { shape: CursorShape::Beam, blinking: true },
            kitty_keyboard: true,
            ..Config::default()
        };
        Emu { term: Term::new(config, &Size { cols, rows }, x.out.clone()), vt: Processor::new(), x }
    }

    /// Show what the session sent
    pub fn feed(&mut self, data: &[u8]) {
        for piece in data.chunks(PIECE) {
            self.vt.advance(&mut Screen { term: &mut self.term, x: &mut self.x }, piece);
            self.trim();
        }
    }

    /// A program holds its output back until the frame is whole (DECSET 2026);
    /// one that never says so is let through at this time
    pub fn held_until(&self) -> Option<Instant> {
        self.vt.sync_timeout().sync_timeout()
    }
    pub fn release(&mut self) {
        self.vt.stop_sync(&mut Screen { term: &mut self.term, x: &mut self.x });
        self.trim();
    }

    /// Forget lines beyond the scrollback, counting them
    fn trim(&mut self) {
        if self.alt() {
            return;
        }
        let grid = self.term.grid_mut();
        let history = grid.history_size();
        if history <= SCROLLBACK {
            return;
        }
        let over = history - SCROLLBACK;
        grid.update_history(SCROLLBACK);
        grid.update_history(SCROLLBACK + SLACK);
        self.x.trimmed += over as i64;
        if over >= SLACK {
            // More went by than could be counted: no old row number holds
            self.x.trimmed += (SCROLLBACK + SLACK) as i64;
        }
    }

    pub fn take_out(&self) -> Vec<Out> {
        std::mem::take(&mut *self.x.out.0.borrow_mut())
    }

    pub fn set_palette(&mut self, palette: Palette) {
        let turned = self.x.palette.dark != palette.dark;
        self.x.palette = palette;
        if turned && self.x.scheme_reports {
            self.x.out.reply(scheme(palette.dark));
        }
    }

    /// The colour the program gave a palette entry (OSC 4, 10, 11, 12)
    pub fn changed_color(&self, i: usize) -> Option<u32> {
        self.term.colors()[i].map(pack)
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.term.resize(Size { cols, rows });
        if !self.alt() {
            // Rows were rewrapped: none keeps its number
            self.x.trimmed += (SCROLLBACK + SLACK + rows) as i64;
            self.trim();
        }
    }

    // ---- what is where ----
    //
    // A row's number counts from the first line of the session, so it stays
    // the same as the row scrolls up and older ones are forgotten.

    pub fn cols(&self) -> usize {
        self.term.columns()
    }
    pub fn rows(&self) -> usize {
        self.term.screen_lines()
    }
    pub fn alt(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }
    pub fn has(&self, mode: TermMode) -> bool {
        self.term.mode().intersects(mode)
    }
    pub fn x10_mouse(&self) -> bool {
        self.x.x10_mouse
    }
    pub fn sgr_pixels(&self) -> bool {
        self.x.sgr_pixels
    }
    /// The screen's first row, scrolled all the way down
    pub fn base(&self) -> i64 {
        if self.alt() { 0 } else { self.x.trimmed + self.term.history_size() as i64 }
    }
    /// The oldest row still held
    pub fn first(&self) -> i64 {
        self.base() - self.term.history_size() as i64
    }
    /// One past the last row
    pub fn end(&self) -> i64 {
        self.base() + self.rows() as i64
    }
    /// The first row on screen
    pub fn top(&self) -> i64 {
        self.base() - self.term.grid().display_offset() as i64
    }
    pub fn at_bottom(&self) -> bool {
        self.term.grid().display_offset() == 0
    }
    /// Show this row first, as far as there are rows
    pub fn scroll_to(&mut self, top: i64) {
        let by = self.top() - top;
        self.term.grid_mut().scroll_display(Scroll::Delta(by.clamp(-1_000_000, 1_000_000) as i32));
    }
    pub fn scroll_to_bottom(&mut self) {
        self.term.grid_mut().scroll_display(Scroll::Bottom);
    }

    pub fn row(&self, row: i64) -> Option<&Row<Cell>> {
        (self.first()..self.end()).contains(&row).then(|| &self.term.grid()[Line((row - self.base()) as i32)])
    }
    pub fn cell(&self, row: i64, col: usize) -> Option<&Cell> {
        (col < self.cols()).then(|| self.row(row).map(|r| &r[Column(col)])).flatten()
    }
    /// This row continues the one above it
    pub fn wrapped(&self, row: i64) -> bool {
        let last = self.cols() - 1;
        self.cell(row - 1, last).is_some_and(|c| c.flags.contains(Flags::WRAPLINE))
    }
    /// The first row of the line this row is part of, and one past its last
    pub fn line_of(&self, row: i64) -> (i64, i64) {
        let (mut from, mut to) = (row, row + 1);
        while self.wrapped(from) {
            from -= 1;
        }
        while to < self.end() && self.wrapped(to) {
            to += 1;
        }
        (from, to)
    }

    /// The rows `from..to` of one line as one string, without the blanks at its end
    pub fn joined(&self, from: i64, to: i64) -> String {
        let mut out = String::with_capacity(self.cols() * (to - from) as usize);
        for row in from..to {
            out.extend(self.row(row).into_iter().flat_map(|r| &r[..]).flat_map(chars));
        }
        out.truncate(out.trim_end_matches(' ').len());
        out
    }
    /// The cell that shows byte `i` of the string `joined` makes of the rows
    /// from `row` on
    pub fn place(&self, mut row: i64, mut i: usize) -> (i64, usize) {
        while let Some(cells) = self.row(row) {
            for (col, cell) in cells[..].iter().enumerate() {
                let len: usize = chars(cell).map(char::len_utf8).sum();
                if i < len {
                    return (row, col);
                }
                i -= len;
            }
            row += 1;
        }
        (row, 0)
    }
    /// How many cells lie between two places
    pub fn cells_between(&self, from: (i64, usize), to: (i64, usize)) -> usize {
        ((to.0 - from.0) * self.cols() as i64 + to.1 as i64 - from.1 as i64).max(0) as usize
    }

    /// The cursor's row and column. Past the last column (a line just filled)
    /// the column is the row's length.
    pub fn cursor(&self) -> (i64, usize) {
        let c = &self.term.grid().cursor;
        let col = if c.input_needs_wrap { self.cols() } else { c.point.column.0 };
        (self.base() + i64::from(c.point.line.0), col)
    }
    pub fn cursor_style(&self) -> CursorStyle {
        self.term.cursor_style()
    }
}

/// A cell's characters: none for the second half of a wide one
pub fn chars(cell: &Cell) -> impl Iterator<Item = char> + '_ {
    let shown = !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
    let c = if cell.c < ' ' { ' ' } else { cell.c };
    shown.then_some(c).into_iter().chain(cell.zerowidth().into_iter().flatten().copied().filter(move |_| shown))
}

/// The text of these cells, blanks included
pub fn text_of(cells: &[Cell]) -> String {
    cells.iter().flat_map(chars).collect()
}

fn scheme(dark: bool) -> &'static str {
    if dark { "\x1b[?997;1n" } else { "\x1b[?997;2n" }
}

/// What the parser drives: alacritty's terminal, except where xterm.js
/// answers or acts differently
struct Screen<'a> {
    term: &'a mut Term<Outbox>,
    x: &'a mut Extra,
}

impl Screen<'_> {
    fn alt(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    /// Lines are about to be dropped from the scrollback
    fn drop_history(&mut self) {
        self.x.trimmed += if self.alt() { self.x.normal_history } else { self.term.history_size() as i64 };
    }
    fn alt_screen(&mut self, on: bool) {
        if self.alt() != on {
            if on {
                self.x.normal_history = self.term.history_size() as i64;
            }
            self.term.swap_alt();
        }
    }
    fn mouse_mode(&mut self, mode: &PrivateMode, on: bool) {
        use NamedPrivateMode::*;
        match mode {
            PrivateMode::Named(ReportMouseClicks | ReportCellMouseMotion | ReportAllMouseMotion) => {
                self.x.x10_mouse = false;
            }
            PrivateMode::Named(SgrMouse) => self.x.sgr_pixels = false,
            PrivateMode::Unknown(9) => {
                if on {
                    for m in [ReportMouseClicks, ReportCellMouseMotion, ReportAllMouseMotion] {
                        self.term.unset_private_mode(PrivateMode::Named(m));
                    }
                }
                self.x.x10_mouse = on;
            }
            PrivateMode::Unknown(1016) => {
                self.term.unset_private_mode(PrivateMode::Named(SgrMouse));
                self.x.sgr_pixels = on;
            }
            _ => {}
        }
    }
    fn private_mode(&mut self, mode: PrivateMode, on: bool) {
        self.mouse_mode(&mode, on);
        match mode {
            PrivateMode::Unknown(47 | 1047) => self.alt_screen(on),
            PrivateMode::Unknown(1048) if on => self.term.save_cursor_position(),
            PrivateMode::Unknown(1048) => self.term.restore_cursor_position(),
            PrivateMode::Unknown(2031) => self.x.scheme_reports = on,
            PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor) => {
                if on && !self.alt() {
                    self.x.normal_history = self.term.history_size() as i64;
                }
                if on { self.term.set_private_mode(mode) } else { self.term.unset_private_mode(mode) }
            }
            // xterm.js leaves the blink to its own setting
            PrivateMode::Named(NamedPrivateMode::BlinkingCursor) => {}
            _ if on => self.term.set_private_mode(mode),
            _ => self.term.unset_private_mode(mode),
        }
    }
}

/// Hand these calls on unchanged
macro_rules! same {
    ($($name:ident($($arg:ident: $ty:ty),*);)*) => {
        $(#[inline] fn $name(&mut self, $($arg: $ty),*) { self.term.$name($($arg),*) })*
    };
}

impl Handler for Screen<'_> {
    same! {
        set_title(t: Option<String>);
        set_cursor_style(s: Option<CursorStyle>);
        set_cursor_shape(s: CursorShape);
        input(c: char);
        goto(line: i32, col: usize);
        goto_line(line: i32);
        goto_col(col: usize);
        insert_blank(n: usize);
        move_up(n: usize);
        move_down(n: usize);
        device_status(n: usize);
        move_forward(n: usize);
        move_backward(n: usize);
        move_down_and_cr(n: usize);
        move_up_and_cr(n: usize);
        put_tab(n: u16);
        backspace();
        carriage_return();
        linefeed();
        bell();
        substitute();
        newline();
        set_horizontal_tabstop();
        scroll_up(n: usize);
        scroll_down(n: usize);
        insert_blank_lines(n: usize);
        delete_lines(n: usize);
        erase_chars(n: usize);
        delete_chars(n: usize);
        move_backward_tabs(n: u16);
        move_forward_tabs(n: u16);
        save_cursor_position();
        restore_cursor_position();
        clear_line(mode: LineClearMode);
        clear_tabs(mode: TabulationClearMode);
        set_tabs(n: u16);
        reverse_index();
        set_mode(mode: Mode);
        unset_mode(mode: Mode);
        report_mode(mode: Mode);
        set_scrolling_region(top: usize, bottom: Option<usize>);
        set_keypad_application_mode();
        unset_keypad_application_mode();
        set_active_charset(i: CharsetIndex);
        configure_charset(i: CharsetIndex, c: StandardCharset);
        set_color(i: usize, c: Rgb);
        reset_color(i: usize);
        decaln();
        set_hyperlink(link: Option<Hyperlink>);
        report_keyboard_mode();
        push_keyboard_mode(mode: KeyboardModes);
        pop_keyboard_modes(n: u16);
        set_keyboard_mode(mode: KeyboardModes, how: KeyboardModesApplyBehavior);
        set_modify_other_keys(mode: ModifyOtherKeys);
        report_modify_other_keys();
    }

    fn terminal_attribute(&mut self, attr: Attr) {
        self.term.terminal_attribute(match attr {
            // SGR 21. Only the Linux console takes it for "not bold".
            Attr::CancelBold => Attr::DoubleUnderline,
            attr => attr,
        });
    }

    fn clear_screen(&mut self, mode: ClearMode) {
        match mode {
            // In place: the scrollback gets no copy of what was there
            ClearMode::All => self.term.grid_mut().reset_region(..),
            ClearMode::Saved => {
                if !self.alt() {
                    self.drop_history();
                }
                self.term.clear_screen(mode);
            }
            _ => self.term.clear_screen(mode),
        }
    }

    fn reset_state(&mut self) {
        self.drop_history();
        self.term.reset_state();
        (self.x.x10_mouse, self.x.sgr_pixels, self.x.scheme_reports) = (false, false, false);
    }

    fn set_private_mode(&mut self, mode: PrivateMode) {
        self.private_mode(mode, true);
    }
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        self.private_mode(mode, false);
    }
    fn report_private_mode(&mut self, mode: PrivateMode) {
        let on = match mode {
            PrivateMode::Unknown(9) => self.x.x10_mouse,
            PrivateMode::Unknown(47 | 1047) => self.alt(),
            PrivateMode::Unknown(1016) => self.x.sgr_pixels,
            PrivateMode::Unknown(2031) => self.x.scheme_reports,
            _ => return self.term.report_private_mode(mode),
        };
        self.x.out.reply(format!("\x1b[?{};{}$y", mode.raw(), if on { 1 } else { 2 }));
    }

    fn identify_terminal(&mut self, kind: Option<char>) {
        match kind {
            None => self.x.out.reply("\x1b[?1;2c"),
            Some('>') => self.x.out.reply("\x1b[>0;276;0c"),
            _ => {}
        }
    }

    fn dynamic_color_sequence(&mut self, prefix: String, i: usize, end: &str) {
        let c = self.term.colors()[i].map_or_else(|| self.x.palette.get(i), pack);
        let [_, r, g, b] = c.to_be_bytes();
        self.x.out.reply(format!("\x1b]{prefix};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}"));
    }

    fn clipboard_store(&mut self, which: u8, data: &[u8]) {
        let data = format!("{};{}", char::from(which), String::from_utf8_lossy(data));
        if let Some(text) = osc52_text(&data) {
            self.x.out.push(Out::Copy(text));
        }
    }

    // Reading the clipboard, the window's size in pixels and the title stack
    // stay unanswered, as before: `Handler`'s own versions do nothing.
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn emu(cols: usize, rows: usize, input: &str) -> Emu {
        let mut e = Emu::new(cols, rows);
        e.feed(input.as_bytes());
        e
    }
    pub fn line(e: &Emu, row: i64) -> String {
        e.row(row).map(|r| text_of(&r[..]).trim_end().to_string()).unwrap_or_default()
    }

    #[test]
    fn rows_keep_their_number_as_the_scrollback_trims() {
        let mut e = emu(20, 5, "");
        for i in 0..(SCROLLBACK + 2 * SLACK) {
            e.feed(format!("line {i}\r\n").as_bytes());
        }
        assert_eq!(e.end() - e.first(), (SCROLLBACK + 5) as i64);
        assert_eq!(line(&e, 15_000), "line 15000");
        e.scroll_to(12_345);
        assert_eq!(e.top(), 12_345);
        // Scrolled back, the rows on screen stay while more arrive
        e.feed(b"more\r\nand more\r\n");
        assert_eq!(e.top(), 12_345);
        assert_eq!(line(&e, 12_345), "line 12345");
    }

    #[test]
    fn a_flood_in_one_chunk_trims_too() {
        let mut e = emu(20, 5, &"x\n".repeat(60_000));
        assert_eq!(e.end() - e.first(), (SCROLLBACK + 5) as i64);
        // Too many to count: old numbers must not point at new rows
        let before = e.base();
        e.feed("\x1b[5S".repeat(9_000).as_bytes());
        assert!(e.first() > before);
    }

    #[test]
    fn clearing_the_screen_leaves_no_copy_behind() {
        let mut e = emu(20, 5, "one\r\ntwo\r\n");
        e.feed(b"\x1b[H\x1b[2J");
        assert_eq!((e.base(), line(&e, 0)), (0, String::new()));
        e.feed("x\r\n".repeat(20).as_bytes());
        let base = e.base();
        assert!(base > 0);
        e.feed(b"\x1b[3J");
        assert_eq!((e.first(), e.base()), (base, base));
    }

    #[test]
    fn programs_get_the_answers_xterm_gives() {
        let mut e = emu(20, 5, "");
        let palette = Palette { fg: 0x112233, dark: true, ..Palette::default() };
        e.set_palette(palette);
        e.feed(b"\x1b[c\x1b[>c\x1b]10;?\x07\x1b[?2031h\x1b[?2031$p\x1b[18t");
        let replies = ["\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b]10;rgb:1111/2222/3333\x07", "\x1b[?2031;1$y"];
        assert_eq!(e.take_out(), replies.map(|r| Out::Reply(r.into())));
        e.set_palette(Palette { dark: false, ..palette });
        assert_eq!(e.take_out(), [Out::Reply("\x1b[?997;2n".into())]);
    }

    #[test]
    fn titles_bells_and_copies_are_handed_out() {
        let e = emu(20, 5, "\x1b]0;~/app\x07\x07\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07");
        assert_eq!(e.take_out(), [Out::Title("~/app".into()), Out::Bell, Out::Copy("hello".into())]);
    }

    #[test]
    fn the_older_alternate_screens_work() {
        let mut e = emu(20, 5, "shell\x1b[?1048h\x1b[?1047hprogram");
        assert!(e.alt());
        e.feed(b"\x1b[?1047l\x1b[?1048l");
        assert!(!e.alt());
        assert_eq!(line(&e, 0), "shell");
        assert_eq!(e.cursor(), (0, 5));
    }
}
