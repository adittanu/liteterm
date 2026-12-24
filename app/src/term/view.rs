//! A pane: the terminal on screen, and what the mouse and the keyboard do there.

use super::draw::{Look, Metrics};
use super::keys::{Action, Kind as Stroke, Press, kitty_flags};
use super::links::{self, Link};
use super::mouse::{self, Button, Did};
use super::select::{Mode, Pos, move_cursor_to};
use super::{Pane, find, menu, palette, prompt};
use crate::logic::platform::{IS_MAC, IS_WINDOWS};
use crate::logic::shortcuts::action_for;
use crate::sessions::{Kind, Status};
use crate::state::State;
use crate::ui::{HAND, springs};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::CursorShape;
use rune::{
    Color, Cursor, Drag, El, Ime, ImePurpose, Key, KeyEvent, KeyFallback, Mods, Phase, PhysicalKeyCode, PointerButton,
    PointerEvent, Transition, Tx, WheelEvent, el, grid, text,
};
use std::time::{Duration, Instant};

/// Room around the text
const LEFT: f32 = 10.0;
pub const TOP: f32 = 8.0;
/// The scroll bar's width, which the columns leave free
pub const RIGHT: f32 = 14.0;

/// Points the browser reports for one notch of a wheel, and what it scrolls
const NOTCH: f32 = 100.0;
const NOTCH_SCROLLS: f32 = 50.0;
/// With Alt held (xterm.js: `fastScrollSensitivity`)
const FASTER: f32 = 5.0;

/// The scroll bar stays this long after the pointer left or a scroll ended
const BAR_FOR: Duration = Duration::from_millis(500);
const SLIDER_MIN: f32 = 20.0;

const DRAG_SCROLL_EVERY: Duration = Duration::from_millis(50);
/// Lines a drag scrolls at a time at most, when it is this far outside
const DRAG_SCROLL_LINES: f32 = 15.0;
const DRAG_SCROLL_REACH: f32 = 50.0;
/// A longer press with Alt held isn't a click
const CLICK: Duration = Duration::from_millis(500);

pub fn screen_key(id: u32) -> String {
    format!("term-{id}")
}

/// Who the button held down belongs to
#[derive(Clone, Copy, Default, PartialEq)]
enum Grip {
    #[default]
    Nobody,
    Selection,
    Program(Button),
}

#[derive(Default)]
struct Bar {
    shown: bool,
    hovered: bool,
    /// Something will hide it
    hiding: bool,
    /// Where the slider is held, from its top
    held: Option<f32>,
}

#[derive(Default)]
pub struct Pointer {
    /// The cell under it, where the program was last told it is
    over: Option<(usize, usize)>,
    told: Option<(usize, usize)>,
    pub link: Option<Link>,
    grip: Grip,
    pressed: Option<(Instant, Option<Link>)>,
    /// Wheel travel that didn't make a whole line yet
    lines: f32,
    /// How far the wheel is past the first row shown, in points
    pub scroll_rest: f32,
    bar: Bar,
}

impl Pane {
    /// The cell at this point of the pane, if one is there
    fn cell_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let (col, row) = ((x - LEFT) / self.metrics.w(), (y - TOP) / self.metrics.h());
        (col >= 0.0 && row >= 0.0 && col < self.emu.cols() as f32 && row < self.emu.rows() as f32)
            .then_some((col as usize, row as usize))
    }
    fn nearest_cell(&self, x: f32, y: f32) -> (usize, usize) {
        let place = |at: f32, n: usize| at.floor().clamp(0.0, n as f32 - 1.0) as usize;
        (place((x - LEFT) / self.metrics.w(), self.emu.cols()), place((y - TOP) / self.metrics.h(), self.emu.rows()))
    }
    /// The boundary between cells nearest to this point, for selecting
    fn boundary(&self, x: f32, y: f32) -> Pos {
        let w = self.metrics.w();
        let col = ((x - LEFT + w / 2.0) / w).ceil() - 1.0;
        (self.emu.top() + self.nearest_cell(x, y).1 as i64, col.clamp(0.0, self.emu.cols() as f32) as usize)
    }
    fn link_at(&self, x: f32, y: f32) -> Option<Link> {
        let (col, row) = self.cell_at(x, y)?;
        links::link_at(&self.emu, (self.emu.top() + row as i64, col))
    }

    /// Scroll by points. True when other rows show now.
    fn scroll_by(&mut self, points: f32) -> bool {
        let h = self.metrics.h();
        let (first, top) = (self.emu.first(), self.emu.top());
        let end = (self.emu.base() - first) as f32 * h;
        let at = ((top - first) as f32 * h + self.pointer.scroll_rest + points).clamp(0.0, end);
        let row = (at / h).round();
        self.pointer.scroll_rest = at - row * h;
        self.emu.scroll_to(first + row as i64);
        self.emu.top() != top
    }
    fn scroll_lines(&mut self, lines: i64) {
        self.pointer.scroll_rest = 0.0;
        self.emu.scroll_to((self.emu.top() + lines).max(self.emu.first()));
    }

    /// The slider's top and height, when there is something to scroll
    fn slider(&self) -> Option<(f32, f32)> {
        let (rows, held) = (self.emu.rows() as f32, (self.emu.end() - self.emu.first()) as f32);
        if held <= rows {
            return None;
        }
        let track = rows * self.metrics.h();
        let size = (track * rows / held).floor().max(SLIDER_MIN);
        let part = (self.emu.top() - self.emu.first()) as f32 / (held - rows);
        Some((part * (track - size), size))
    }
}

// ---- the keyboard ----

fn key(s: &mut State, id: u32, e: &KeyEvent, tx: &mut Tx) -> bool {
    // Alt+F4 on Windows is not for the program
    if tx.key_fallback() == Some(KeyFallback::Close) {
        return false;
    }
    let (code, m) = (tx.physical_key(), e.mods);
    let Some(p) = s.terms.panes.get(&id) else { return false };
    let bare = !(m.shift || m.alt || m.ctrl || m.logo);

    // A suggestion on screen: → and End take it, Alt+→ or Ctrl+→ one word
    // (Option+→ and Cmd+→ on a Mac). With none shown they work as usual.
    if matches!(e.key, Key::Right | Key::End) {
        let right = e.key == Key::Right;
        let word = right && !m.shift && !m.logo && m.alt != m.ctrl;
        let all = bare || (IS_MAC && right && m.logo && !m.alt && !m.ctrl && !m.shift);
        if let Some((_, rest)) = p.ghost(s).filter(|_| word || all) {
            let taken = if word { prompt::next_word(rest) } else { rest }.to_string();
            s.type_into(id, taken);
            if let Some(p) = s.terms.panes.get_mut(&id) {
                p.ghost_taken = true;
            }
            return true;
        }
    }
    // Shift+Enter looks like Enter to a program unless it speaks kitty. The
    // agent CLIs read CSI 13;2u all the same, and a remote shell takes the
    // newline as harmless.
    if e.key == Key::Enter && m.shift && !m.ctrl && !m.alt && !m.logo && kitty_flags(p.emu.mode()) == 0 {
        s.type_into(id, if matches!(p.kind, Kind::Local | Kind::Herdr) { "\x1b[13;2u" } else { "\n" });
        return true;
    }
    // Without a selection Ctrl+C interrupts. On a Mac it always does, and
    // Cmd+C copies.
    let held = if IS_MAC { m.logo && !m.ctrl } else { m.ctrl && !m.logo } && !m.shift && !m.alt;
    let command = |c: char| held && matches!(&e.key, Key::Command(k) if k.eq_ignore_ascii_case(&c));
    if command('c') && (IS_MAC || p.has_selection()) {
        s.copy_selection(id, tx);
        return true;
    }
    if command('v') {
        s.paste_clipboard(id, tx);
        return true;
    }
    if !IS_MAC && e.key == Key::Insert && !m.alt && !m.logo && m.shift != m.ctrl {
        if m.shift { s.paste_clipboard(id, tx) } else { s.copy_selection(id, tx) }
        return true;
    }
    // Linux terminals copy and paste with Ctrl+Shift+C and V
    if !IS_WINDOWS && !IS_MAC && m.ctrl && m.shift && !m.alt && !m.logo {
        match code {
            Some(PhysicalKeyCode::KeyC) => {
                s.copy_selection(id, tx);
                return true;
            }
            Some(PhysicalKeyCode::KeyV) => {
                s.paste_clipboard(id, tx);
                return true;
            }
            _ => {}
        }
    }
    // The app's own shortcuts never reach the shell, not even held down
    if action_for(e, code, &s.settings).is_some() {
        return true;
    }

    let press = Press { e, code, alt_gr: tx.key_modifier_state().alt_graph() };
    match press.encode(p.emu.mode(), if tx.key_repeat() { Stroke::Repeat } else { Stroke::Press }) {
        Action::Send(text) => {
            if p.emu.at_bottom() && !p.has_selection() && !text.contains(['\r', '\n']) {
                // Only the echo will show
                tx.live_only();
            }
            s.type_into(id, text);
        }
        Action::Page(pages) => {
            if let Some(p) = s.terms.panes.get_mut(&id) {
                p.scroll_lines(pages * (p.emu.rows() as i64 - 1));
            }
            s.show_bar(id);
        }
        Action::SelectAll => {
            if let Some(p) = s.terms.panes.get_mut(&id) {
                p.selection.select_all();
            }
        }
        Action::None => return false,
    }
    true
}

/// Only a program that asked for it hears of a key let go
fn key_up(s: &mut State, id: u32, e: &KeyEvent, tx: &mut Tx) -> bool {
    tx.live_only();
    let Some(p) = s.terms.panes.get(&id) else { return false };
    let press = Press { e, code: tx.physical_key(), alt_gr: tx.key_modifier_state().alt_graph() };
    let Action::Send(text) = press.encode(p.emu.mode(), Stroke::Release) else { return false };
    s.type_into(id, text);
    true
}

impl State {
    /// The pane came on screen: its tab was opened, switched to or split
    fn terminal_shown(&mut self, id: u32, tx: &mut Tx) {
        let connected = self.sessions.tab(id).is_some_and(|t| t.status == Status::Connected);
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let again = std::mem::replace(&mut p.was_shown, true);
        let typing = again || (connected && !p.find.open);
        if typing && self.has_keyboard(id) {
            self.focus_terminal(id, tx);
        }
    }
    fn terminal_hidden(&mut self, id: u32) {
        self.terminal_focus(id, false);
        if let Some(p) = self.terms.panes.get_mut(&id) {
            p.menu = None;
            p.pointer = Pointer::default();
        }
    }

    /// An input method composes or types into the terminal with the keyboard
    pub fn terminal_ime(&mut self, ime: &Ime, _: &mut Tx) -> bool {
        let Some((&id, p)) = self.terms.panes.iter_mut().find(|(_, p)| p.focused) else { return false };
        match ime {
            Ime::Preedit(text, ..) => p.preedit.clone_from(text),
            Ime::Commit(text) => {
                p.preedit.clear();
                self.type_into(id, text.clone());
            }
            _ => return false,
        }
        true
    }

    // ---- the scroll bar ----

    /// Show it for a moment, or for as long as the pointer is over the pane
    fn show_bar(&mut self, id: u32) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let bar = &mut p.pointer.bar;
        bar.shown = true;
        if !bar.hovered && bar.held.is_none() && !std::mem::replace(&mut bar.hiding, true) {
            self.be.after(BAR_FOR, move |s, tx| {
                let Some(p) = s.terms.panes.get_mut(&id) else { return };
                let bar = &mut p.pointer.bar;
                bar.hiding = false;
                bar.shown = bar.hovered || bar.held.is_some();
                tx.animated();
            });
        }
    }

    // ---- the mouse ----

    /// Tell the program, if it listens. True when it was told.
    fn report_mouse(&mut self, id: u32, button: Button, did: Did, at: [f32; 2], mods: Mods) -> bool {
        let Some(p) = self.terms.panes.get_mut(&id) else { return false };
        let (col, row) = p.nearest_cell(at[0], at[1]);
        if p.pointer.told.replace((col, row)) == Some((col, row)) && did == Did::Move {
            return false;
        }
        let event = mouse::Event { button, did, col, row, x: at[0] - LEFT, y: at[1] - TOP, mods };
        let Some(text) = mouse::report(&p.emu, event) else { return false };
        self.type_into(id, text);
        true
    }

    fn open_link(&mut self, link: Link, tx: &mut Tx) {
        let open = |s: &mut State, uri: &str, tx: &mut Tx| {
            if tx.open_url(uri).is_err() {
                s.error("Could not open the link");
            }
        };
        if !link.marked {
            return open(self, &link.uri, tx);
        }
        tx.animated();
        let message = format!(
            "Do you want to navigate to {}?\n\nWARNING: This link could potentially be dangerous",
            link.uri
        );
        self.confirm("Open link", message, "OK", false, move |s, tx| open(s, &link.uri, tx));
    }
}

fn drag(s: &mut State, id: u32, d: &Drag, tx: &mut Tx) {
    let Some(p) = s.terms.panes.get_mut(&id) else { return };
    let at = [d.x, d.y];
    match d.phase {
        Phase::Down => {
            let mods = d.press_mods;
            let button = if tx.button() == PointerButton::Middle { Button::Middle } else { Button::Left };
            p.pointer.pressed = Some((Instant::now(), p.link_at(d.x, d.y).filter(|_| button == Button::Left)));
            p.pointer.grip = Grip::Nobody;
            // Shift selects even where the program takes the mouse
            let program = mouse::wanted(&p.emu);
            if program && (IS_MAC || !mods.shift) {
                p.pointer.grip = Grip::Program(button);
                s.report_mouse(id, button, Did::Down, at, mods);
            } else if button == Button::Middle {
                if cfg!(target_os = "linux") {
                    tx.read_primary_selection(move |s: &mut State, text, tx| {
                        if let Some(text) = text {
                            s.paste_text(id, &text, tx);
                        }
                    });
                }
            } else {
                p.pointer.grip = Grip::Selection;
                let to = p.boundary(d.x, d.y);
                if mods.shift && !program {
                    p.selection.extend(to);
                } else {
                    let link = p.pointer.pressed.as_ref().and_then(|(_, l)| l.as_ref()).map(|l| (l.start, l.cells));
                    p.selection.press(&p.emu, to, d.clicks, mods.alt, link);
                }
            }
        }
        Phase::Move => match p.pointer.grip {
            Grip::Program(button) => {
                tx.live_only();
                s.report_mouse(id, button, Did::Move, at, tx.mods());
            }
            Grip::Selection => {
                let foot = TOP + p.emu.rows() as f32 * p.metrics.h();
                let beyond = if d.y < TOP { d.y - TOP } else { (d.y - foot).max(0.0) };
                if beyond != 0.0 {
                    if tx.drag_repeat() {
                        let part = (beyond / DRAG_SCROLL_REACH).clamp(-1.0, 1.0);
                        p.scroll_lines((part.signum() + (part * (DRAG_SCROLL_LINES - 1.0)).round()) as i64);
                    }
                    tx.drag_repeat_after(DRAG_SCROLL_EVERY);
                }
                let to = p.boundary(d.x, d.y);
                let beyond = if beyond == 0.0 { 0 } else { beyond.signum() as i32 };
                p.selection.drag(&p.emu, to, beyond);
            }
            Grip::Nobody => tx.live_only(),
        },
        Phase::Up => {
            let (grip, pressed) = (std::mem::take(&mut p.pointer.grip), p.pointer.pressed.take());
            let Some((since, link)) = pressed else { return };
            let link = link.filter(|l| p.link_at(d.x, d.y).as_ref() == Some(l));
            match grip {
                Grip::Program(button) => {
                    s.report_mouse(id, button, Did::Up, at, tx.mods());
                }
                Grip::Selection => {
                    let text = p.selection.text(&p.emu);
                    // Alt and a click takes the shell's cursor there
                    if text.chars().count() <= 1 && since.elapsed() < CLICK && tx.mods().alt {
                        if p.emu.at_bottom()
                            && let Some((col, row)) = p.cell_at(d.x, d.y)
                        {
                            let keys = move_cursor_to(&p.emu, row, col);
                            if !keys.is_empty() {
                                s.type_into(id, keys);
                            }
                        }
                    } else if cfg!(target_os = "linux") && !text.is_empty() {
                        tx.offer_primary_selection(move |s: &State| s.terms.selected_text(id));
                    }
                }
                Grip::Nobody => {}
            }
            if let Some(link) = link {
                s.open_link(link, tx);
            }
        }
    }
}

fn moved(s: &mut State, id: u32, e: PointerEvent, tx: &mut Tx) {
    let Some(p) = s.terms.panes.get_mut(&id) else { return };
    if mouse::wants_moves(&p.emu) && p.pointer.grip == Grip::Nobody && p.cell_at(e.x, e.y).is_some() {
        let had = p.has_selection();
        s.report_mouse(id, Button::None, Did::Move, [e.x, e.y], tx.mods());
        if had {
            return;
        }
    }
    let Some(p) = s.terms.panes.get_mut(&id) else { return };
    let over = p.cell_at(e.x, e.y);
    if p.pointer.over == over {
        return tx.live_only();
    }
    p.pointer.over = over;
    let link = p.link_at(e.x, e.y);
    if link == p.pointer.link {
        tx.live_only();
    }
    p.pointer.link = link;
}

fn right_press(s: &mut State, id: u32, e: PointerEvent, tx: &mut Tx) {
    let mut at = [e.x, e.y];
    let mods = tx.mods();
    let Some(p) = s.terms.panes.get(&id) else { return };
    // The Menu key presses the lower left corner: no click for the program,
    // and the menu opens at the cursor
    let by_key = p.area.is_some_and(|[_, h]| e.x < 0.5 && e.y > h - 0.5);
    if by_key {
        let (row, col) = p.emu.cursor();
        let row = (row - p.emu.top()).clamp(0, p.emu.rows() as i64 - 1);
        at = [LEFT + col as f32 * p.metrics.w(), TOP + (row + 1) as f32 * p.metrics.h()];
    } else if mouse::wanted(&p.emu) && (IS_MAC || !mods.shift) {
        s.report_mouse(id, Button::Right, Did::Down, at, mods);
        s.report_mouse(id, Button::Right, Did::Up, at, mods);
    }
    // In a split, the pane clicked is the one in use from now on
    s.sessions.active = Some(id);
    s.open_terminal_menu(id, at, tx);
}

fn wheel(s: &mut State, id: u32, e: WheelEvent, tx: &mut Tx) -> bool {
    let Some(p) = s.terms.panes.get_mut(&id) else { return false };
    // As the browser counts: down is positive
    let delta = e.ticks.map_or(-e.dy, |t| -t * NOTCH);
    let to_program = p.emu.has(TermMode::MOUSE_MODE);
    let faster = |on: bool| if on { FASTER } else { 1.0 };
    if !to_program && !p.emu.alt() {
        let by = if e.ticks.is_some() { delta / NOTCH * NOTCH_SCROLLS } else { delta * 1.25 };
        let by = by * faster(e.mods.alt);
        if !p.scroll_by(by) {
            tx.live_only();
        }
        s.show_bar(id);
        return true;
    }
    tx.live_only();
    if delta == 0.0 || e.mods.shift {
        return true;
    }
    let slow = if delta.abs() < NOTCH / 2.0 { 0.3 } else { 1.0 };
    p.pointer.lines += delta / p.metrics.h() * slow * faster(e.mods.alt || e.mods.ctrl);
    if p.pointer.lines.abs() < 1.0 {
        return true;
    }
    p.pointer.lines %= 1.0;
    let up = delta < 0.0;
    if to_program {
        let button = if up { Button::WheelUp } else { Button::WheelDown };
        s.report_mouse(id, button, Did::Down, [e.x, e.y], e.mods);
    } else {
        // Less and man scroll with the arrow keys
        let keys = if p.emu.has(TermMode::APP_CURSOR) { "\x1bO" } else { "\x1b[" };
        s.type_into(id, format!("{keys}{}", if up { 'A' } else { 'B' }));
    }
    true
}

fn drag_bar(s: &mut State, id: u32, d: &Drag) {
    let Some(p) = s.terms.panes.get_mut(&id) else { return };
    let Some((top, size)) = p.slider() else { return };
    let track = p.emu.rows() as f32 * p.metrics.h();
    match d.phase {
        // Beside the slider: it comes to the pointer
        Phase::Down => p.pointer.bar.held = Some(if (top..top + size).contains(&d.y) { d.y - top } else { size / 2.0 }),
        Phase::Move => {}
        Phase::Up => p.pointer.bar.held = None,
    }
    match p.pointer.bar.held {
        Some(held) => {
            let part = ((d.y - held) / (track - size)).clamp(0.0, 1.0);
            let rows = (p.emu.base() - p.emu.first()) as f32;
            p.pointer.scroll_rest = 0.0;
            p.emu.scroll_to(p.emu.first() + (part * rows).round() as i64);
        }
        None => s.show_bar(id),
    }
}

// ---- what it looks like ----

pub(super) fn look<'a>(s: &'a State, p: &'a Pane) -> Look<'a> {
    Look {
        emu: &p.emu,
        theme: s.theme(),
        palette: palette(s.theme()),
        metrics: p.metrics,
        real_bold: s.real_bold(),
        selection: &p.selection,
        find: &p.find,
        link: p.pointer.link.as_ref(),
        ghost: p.ghost(s).map(|(ghost, _)| ghost),
    }
}

/// The cursor, unless it is hidden or scrolled out of sight
fn cursor(p: &Pane, look: &Look, lit: bool) -> Option<El> {
    let emu = &p.emu;
    let (row, col) = emu.cursor();
    let (row, col) = ((row - emu.top()) as usize, col.min(emu.cols() - 1));
    if !p.was_focused || !emu.has(TermMode::SHOW_CURSOR) || row >= emu.rows() {
        return None;
    }
    let cell = emu.cell(emu.cursor().0, col)?;
    let wide = if cell.flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
    let (w, h) = (p.metrics.w(), p.metrics.h());
    let ink = Color::srgb(look.entry(258));
    let shape = if lit { emu.cursor_style().shape } else { CursorShape::HollowBlock };
    let mark = match shape {
        CursorShape::Hidden => return None,
        CursorShape::Beam => el().size(1.0, h).fill(ink),
        CursorShape::Underline => el().size(w * wide, h).child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(ink)),
        CursorShape::HollowBlock => el().size(w * wide, h).border(1.0, ink),
        CursorShape::Block => {
            let under = p.cache.borrow_mut().covered(look, cell, look.palette.cursor_accent);
            el().size(w * wide, h).fill(ink).child(grid(wide as u16, w, h, vec![under]))
        }
    };
    Some(mark.absolute(LEFT + col as f32 * w, TOP + row as f32 * h).live_opacity(&p.blink.shown))
}

/// What an input method composes, at the cursor, which its window follows too
fn composing(p: &Pane) -> El {
    let (row, col) = p.emu.cursor();
    let Metrics { style, .. } = p.metrics;
    let (w, h) = (p.metrics.w(), p.metrics.h());
    let row = (row - p.emu.top()).clamp(0, p.emu.rows() as i64 - 1);
    let at = el()
        .absolute(LEFT + col.min(p.emu.cols() - 1) as f32 * w, TOP + row as f32 * h)
        .h(h)
        .min_w(w)
        .ime_cursor()
        .ime_purpose(ImePurpose::Terminal)
        .inert();
    if p.preedit.is_empty() {
        return at;
    }
    at.fill(Color::BLACK).child(text(p.preedit.clone()).font(style).color(Color::WHITE))
}

fn scroll_bar(s: &State, p: &Pane, id: u32) -> Option<El> {
    let (top, size) = p.slider().filter(|_| p.pointer.bar.shown)?;
    let fg = s.theme().terminal.fg;
    let at = |part: f32| Color::srgb(fg >> 8).alpha(part);
    let slider = el()
        .absolute(0.0, top)
        .size(RIGHT, size)
        .fill(at(if p.pointer.bar.held.is_some() { 0.5 } else { 0.2 }))
        .hover_fill(at(if p.pointer.bar.held.is_some() { 0.5 } else { 0.4 }));
    Some(
        el().key(format!("term-bar-{id}"))
            .pin(None, Some(TOP), Some(0.0), None)
            .size(RIGHT, p.emu.rows() as f32 * p.metrics.h())
            .cursor(Cursor::Default)
            .animated_changes()
            .transition(Transition::opacity().springs(springs(0.1, 0.8)))
            .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| drag_bar(s, id, d))
            .child(slider),
    )
}

/// The terminal of this session, as large as its container. `cover` hides
/// it while there is nothing to type into; `banner` floats over its top.
pub fn pane(s: &State, id: u32, cover: Option<El>, banner: Option<El>) -> El {
    let root = el().key(format!("pane-{id}")).w_full().h_full().fill(Color::srgb(s.theme().terminal.bg >> 8));
    let (Some(p), Some(tab)) = (s.terms.panes.get(&id), s.sessions.tab(id)) else { return root };
    let covered = cover.is_some();
    let look = look(s, p);
    let lit = p.focused && s.ui.window_focused;

    let mut screen = el()
        .key(screen_key(id))
        .w_full()
        .h_full()
        .clip_soft(0.0)
        .focusable(true)
        .no_focus_ring()
        .label(s.pv(&format!("Terminal for {}", tab.label)))
        .cursor(if p.pointer.link.is_some() {
            HAND
        } else if mouse::wanted(&p.emu) {
            Cursor::Default
        } else if p.pointer.grip == Grip::Selection && p.selection.mode == Mode::Columns {
            Cursor::Crosshair
        } else {
            Cursor::Text
        })
        .on_mount(move |s: &mut State, tx: &mut Tx| s.terminal_shown(id, tx))
        .on_unmount(move |s: &mut State, _: &mut Tx| s.terminal_hidden(id))
        .on_layout_tx(move |s: &mut State, [_, _, w, h], tx: &mut Tx| s.terminal_laid_out(id, [w, h], tx))
        .on_focus_change(move |s: &mut State, on, _: &mut Tx| s.terminal_focus(id, on))
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| key(s, id, e, tx))
        .on_key_up(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| key_up(s, id, e, tx))
        .pointer_buttons([PointerButton::Middle])
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| drag(s, id, d, tx))
        .on_pointer_move_local(move |s: &mut State, e, tx: &mut Tx| moved(s, id, e, tx))
        .on_secondary_press_local(move |s: &mut State, e, tx: &mut Tx| right_press(s, id, e, tx))
        .on_wheel(move |s: &mut State, e, tx: &mut Tx| wheel(s, id, e, tx));
    if p.area.is_some() {
        let (w, h) = (p.metrics.w(), p.metrics.h());
        let rows = p.cache.borrow_mut().rows(&look);
        let mut cells = grid(p.emu.cols() as u16, w, h, rows).absolute(LEFT, TOP);
        let (row, col) = p.emu.cursor();
        if let Ok(row) = u16::try_from(row - p.emu.top())
            && usize::from(row) < p.emu.rows()
        {
            cells = cells.grid_caret(col.min(p.emu.cols() - 1) as u16, row);
        }
        screen = screen.child(cells);
        if let Some(cursor) = cursor(p, &look, lit) {
            screen = screen.child(cursor.inert());
        }
        if lit {
            screen = screen.child(composing(p));
        }
    }

    let mut root = root
        .on_hover_change(move |s: &mut State, on, tx: &mut Tx| {
            let Some(p) = s.terms.panes.get_mut(&id) else { return };
            p.pointer.bar.hovered = on;
            p.pointer.over = None;
            if !on {
                p.pointer.link = None;
            }
            tx.animated();
            s.show_bar(id);
        })
        .child(if covered { screen.inert() } else { screen });
    if let Some(bar) = scroll_bar(s, p, id).filter(|_| !covered) {
        root = root.child(bar);
    }
    if let Some(cover) = cover {
        root = root.child(cover.key("cover"));
    }
    if p.find.open {
        root = root.child(find::bar(s, id, &p.find));
    }
    // Always there, so it can fade out
    root = root.child(el().key("banner").pin(Some(0.0), Some(0.0), Some(0.0), None).animated_changes().children(banner));
    if let Some(menu) = &p.menu {
        root = root.child(menu::view(s, id, menu, p.area.unwrap_or_default()));
    }
    root
}
