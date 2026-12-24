//! A note on screen: what the keyboard, the pointer and the clipboard do to it.

use super::caret::{self, Pressed};
use super::clip;
use super::doc::*;
use super::edit::*;
use super::pictures;
use super::tree::*;
use super::typing::Draft;
use crate::logic::platform::IS_MAC;
use crate::state::State;
use crate::ui::menu::Item;
use rune::el::{Drag, Phase};
use rune::{ClipboardContent, Ime, Key, KeyEvent, PhysicalKeyCode, PointerButton, PointerPress, TextHit, Tx};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The two places a note is edited in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Page,
    Quick,
}

impl Which {
    pub fn key(self) -> &'static str {
        match self {
            Which::Page => "note-body",
            Which::Quick => "quick-note-text",
        }
    }

    /// Names the caret, so that it can be scrolled to and measured
    pub fn caret(self) -> &'static str {
        match self {
            Which::Page => "note-caret",
            Which::Quick => "quick-note-caret",
        }
    }

    /// Names the text of the block these indexes lead to
    pub fn text(self, path: &[usize]) -> String {
        path.iter().fold(self.key().to_string(), |key, i| format!("{key}.{i}"))
    }

    /// The way back: a text's name as the path to its block
    fn path(self, key: &str) -> Option<Vec<usize>> {
        key.strip_prefix(self.key())?.strip_prefix('.')?.split('.').map(|i| i.parse().ok()).collect()
    }
}

/// Where the caret and the text it is in were last drawn, in the window
#[derive(Clone, Copy)]
pub struct Seen {
    pub caret: [f32; 4],
    pub text: [f32; 4],
}

/// What a press selected, which a drag then grows by
#[derive(Clone, Copy)]
struct Press {
    from: usize,
    to: usize,
    clicks: u32,
}

pub struct Body {
    pub draft: Draft,
    pub placeholder: &'static str,
    pub focused: bool,
    /// The caret at a line wrap is at the end of the line above
    pub upstream: bool,
    /// The caret shows; off half of the time
    pub lit: bool,
    lit_since: Instant,
    blinking: bool,
    /// Where Up and Down head for, while they go on
    goal: Option<f32>,
    press: Option<Press>,
    pub seen: Cell<Option<Seen>>,
    /// What an input method composes at the caret
    pub preedit: String,
    /// The code block that was just copied, and when
    pub copied: Option<(usize, Instant)>,
    /// The code block whose host is being connected
    pub running: Option<usize>,
    /// Tells this editor from the next: answers may come after its note is closed
    pub serial: u64,
}

const BLINK: Duration = Duration::from_millis(500);
/// Off to the side of any line
const FAR: f32 = 1.0e5;

/// What was copied last from a note, which pastes better than its HTML does
#[derive(Default)]
pub struct Clip(Option<(String, Slice)>);

impl Body {
    pub fn new(markdown: &str, placeholder: &'static str) -> Body {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Body {
            draft: Draft::new(super::parse::parse(markdown)),
            placeholder,
            focused: false,
            upstream: false,
            lit: true,
            lit_since: Instant::now(),
            blinking: false,
            goal: None,
            press: None,
            seen: Cell::new(None),
            preedit: String::new(),
            copied: None,
            running: None,
            serial: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn markdown(&self) -> String {
        super::write::write(&self.draft.doc())
    }

    /// Another text takes the place of this one, which can't be undone. The caret
    /// stays about where it was.
    pub fn replace(&mut self, markdown: &str) {
        let head = self.draft.sel.head(&self.draft.root);
        let new = Body::new(markdown, self.placeholder);
        *self = Body { focused: self.focused, blinking: self.blinking, lit_since: self.lit_since, ..new };
        let mut at = Place::new(&self.draft.root, head);
        while at.in_text() && !at.parent().text.is_char_boundary(at.offset()) {
            at = Place::new(&self.draft.root, at.pos - 1);
        }
        let caret = Sel::near(&self.draft.root, at.pos, false);
        self.draft.select(caret);
    }

    /// Text is being selected with the pointer
    pub fn is_selecting(&self) -> bool {
        self.press.is_some()
    }

    fn at(&self, hit: &TextHit, which: Which) -> Option<usize> {
        let mut pos = 0;
        let mut block = self.draft.root.clone();
        for i in which.path(hit.key()?)? {
            let kid = block.kids.get(i)?.clone();
            pos += block.kids[..i].iter().map(|b| b.size()).sum::<usize>() + 1;
            block = kid;
        }
        block.kind.is_text().then(|| pos + hit.offset().min(block.text.len()))
    }
}

/// The start of a table or code block has no text above it, nor has its end below
fn gap_beside(root: &Rc<Block>, pos: usize, rect: [f32; 4], y: f32) -> Option<usize> {
    let at = Place::new(root, pos);
    if at.depth() < 1 {
        return None;
    }
    let beside = if y > rect[1] + rect[3] + EDGE {
        at.after(1)
    } else if y < rect[1] - EDGE {
        at.before(1)
    } else {
        return None;
    };
    is_gap(&Place::new(root, beside)).then_some(beside)
}
/// As far from its text as the frame of a code block reaches
const EDGE: f32 = 12.0;

/// The word at a place in a text, or whatever else stands together there
fn word_at(text: &str, i: usize) -> (usize, usize) {
    let sort = |c: char| if c.is_alphanumeric() || c == '_' { 2 } else if c.is_whitespace() { 0 } else { 1 };
    let next = text[i..].chars().next().map(sort);
    let last = text[..i].chars().next_back().map(sort);
    let Some(it) = next.max(last) else { return (i, i) };
    let from = text[..i].char_indices().rev().take_while(|(_, c)| sort(*c) == it).last().map_or(i, |(at, _)| at);
    let to = text[i..].find(|c| sort(c) != it).map_or(text.len(), |n| i + n);
    (from, to)
}

/// The letter or digit a key has on a US keyboard
fn letter(code: PhysicalKeyCode) -> Option<char> {
    let name = format!("{code:?}");
    let mut it = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit"))?.chars();
    it.next().filter(|_| it.next().is_none()).map(|c| c.to_ascii_lowercase())
}

impl State {
    /// A team's note this account only views: it can be read and copied
    pub fn is_read_only(&self, which: Which) -> bool {
        match which {
            Which::Page => {
                let note = self.notes.open.as_ref().and_then(|open| self.data.note(open.id));
                note.is_some_and(|note| !self.can_edit(note.team_id.as_deref()))
            }
            Which::Quick => false,
        }
    }

    pub fn body(&self, which: Which) -> Option<&Body> {
        match which {
            Which::Page => self.notes.open.as_ref().map(|open| &open.body),
            Which::Quick => self.dialogs.quick_note.as_ref().map(|q| &q.body),
        }
    }

    pub fn body_mut(&mut self, which: Which) -> Option<&mut Body> {
        match which {
            Which::Page => self.notes.open.as_mut().map(|open| &mut open.body),
            Which::Quick => self.dialogs.quick_note.as_mut().map(|q| &mut q.body),
        }
    }

    /// Does something to the note. The caret comes into view if it moved, and a
    /// text that changed is saved.
    pub fn act<R>(&mut self, which: Which, tx: &mut Tx, act: impl FnOnce(&mut Draft) -> R) -> Option<R> {
        let body = self.body_mut(which)?;
        let (root, sel) = (body.draft.root.clone(), body.draft.sel);
        let out = act(&mut body.draft);
        let changed = !Rc::ptr_eq(&root, &body.draft.root);
        if changed || sel != body.draft.sel {
            (body.goal, body.upstream) = (None, false);
            tx.scroll_into_view(match body.draft.sel {
                Sel::Block(pos) => {
                    let at = body.draft.place(pos);
                    let path = [path_of(&at), vec![at.index(at.depth())]].concat();
                    format!("{}-block", which.text(&path))
                }
                _ => which.caret().into(),
            });
            self.relight_caret(which);
        }
        if changed {
            pictures::wanted(self, which);
            match which {
                Which::Page => self.note_edited(),
                Which::Quick => self.quick_note_edited(),
            }
        }
        Some(out)
    }

    /// A button of the toolbar: the note has the keyboard again afterwards
    pub fn command(&mut self, which: Which, tx: &mut Tx, command: impl FnOnce(&mut Tr) -> bool) {
        self.act(which, tx, |draft| draft.run(command));
        tx.focus(which.key(), false);
    }

    /// The caret behind the last word
    pub fn focus_end(&mut self, which: Which, tx: &mut Tx) {
        self.act(which, tx, |draft| {
            let end = Sel::near(&draft.root, draft.root.inner(), false);
            draft.select(end);
        });
        tx.focus(which.key(), false);
        tx.scroll_into_view(which.caret());
    }

    fn relight_caret(&mut self, which: Which) {
        let Some(body) = self.body_mut(which) else { return };
        (body.lit, body.lit_since) = (true, Instant::now());
        if body.focused && !std::mem::replace(&mut body.blinking, true) {
            self.be.after(BLINK, move |s, _| s.blink_caret(which));
        }
    }

    fn blink_caret(&mut self, which: Which) {
        let on = self.ui.window_focused;
        let Some(body) = self.body_mut(which) else { return };
        body.blinking = on && body.focused;
        if !body.blinking {
            body.lit = true;
            return;
        }
        let still = body.lit_since.elapsed();
        let turns = still.as_millis() as u32 / BLINK.as_millis() as u32;
        body.lit = turns.is_multiple_of(2);
        self.be.after(BLINK * (turns + 1) - still, move |s, _| s.blink_caret(which));
    }
}

pub fn focus_changed(s: &mut State, which: Which, on: bool) {
    let Some(body) = s.body_mut(which) else { return };
    body.focused = on;
    if !on {
        body.preedit.clear();
        body.press = None;
    }
    s.relight_caret(which);
}

/// An input method composes or types into the note with the keyboard
pub fn on_ime(s: &mut State, ime: &Ime, tx: &mut Tx) -> bool {
    let has_keyboard = |which: &Which| s.body(*which).is_some_and(|b| b.focused) && !s.is_read_only(*which);
    let Some(which) = [Which::Quick, Which::Page].into_iter().find(has_keyboard) else { return false };
    match ime {
        Ime::Preedit(text, ..) => {
            if let Some(body) = s.body_mut(which) {
                body.preedit.clone_from(text);
            }
        }
        Ime::Commit(text) => {
            if let Some(body) = s.body_mut(which) {
                body.preedit.clear();
            }
            s.act(which, tx, |draft| draft.type_text(text));
        }
        _ => return false,
    }
    true
}

// --- Keys ---

pub fn on_key(s: &mut State, which: Which, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(goal) = s.body(which).map(|b| b.goal) else { return false };
    let (m, read_only) = (e.mods, s.is_read_only(which));
    let alt_gr = tx.key_modifier_state().alt_graph();
    let code = tx.physical_key().and_then(letter);
    let command = !alt_gr && !m.alt && if IS_MAC { m.logo } else { m.ctrl };
    let typed = match &e.key {
        Key::Command(c) => Some(c.to_ascii_lowercase()),
        Key::Text(t) => t.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    };
    let held = |c: char| command && typed.filter(char::is_ascii_lowercase).or(code) == Some(c);

    if held('v') || (!IS_MAC && e.key == Key::Insert && m.shift && !m.ctrl) {
        if !read_only {
            paste(s, which, m.shift && e.key != Key::Insert, tx);
        }
        return !read_only;
    }
    if !IS_MAC && e.key == Key::Insert && m.ctrl {
        copy(s, which, false, tx);
        return true;
    }
    if !IS_MAC && e.key == Key::Delete && m.shift && !m.ctrl && !read_only {
        copy(s, which, true, tx);
        return true;
    }
    if read_only {
        if held('a') {
            s.act(which, tx, |draft| draft.select(Sel::All));
        } else if held('c') {
            copy(s, which, false, tx);
        }
        return held('a') || held('c');
    }
    if let Key::Text(text) = &e.key
        && (alt_gr || (!m.ctrl && !m.logo && (IS_MAC || !m.alt)))
    {
        s.act(which, tx, |draft| draft.type_text(text));
        return true;
    }
    let pressed = s.act(which, tx, |draft| caret::press(draft, &e.key, m, code, IS_MAC));
    match pressed {
        None | Some(Pressed::Not) => return false,
        Some(Pressed::Done) => {}
        Some(Pressed::Copy) => copy(s, which, false, tx),
        Some(Pressed::Cut) => copy(s, which, true, tx),
        Some(Pressed::Edge { end, extend }) => to_edge(s, which, end, extend, tx),
        Some(Pressed::Up { lines, extend }) => up_or_down(s, which, lines < 0, extend, goal, tx),
    }
    true
}

/// A line of a block's text, for the caret to go to
enum Line {
    /// The one at this height in the window
    At(f32),
    /// The first (`true`) or last
    Edge(bool),
}

/// Asks where on a line `x` is, and moves the caret there
fn go_to(
    s: &mut State,
    which: Which,
    pos: usize,
    line: Line,
    x: f32,
    extend: bool,
    goal: Option<f32>,
    tx: &mut Tx,
) {
    let Some(body) = s.body_mut(which) else { return };
    let at = body.draft.place(pos);
    let (key, start) = (which.text(&path_of(&at)), at.start(at.depth()));
    // The end of the line comes first: only there can the caret be at a wrap
    let end = Rc::new(Cell::new(None));
    let seen = end.clone();
    let ends = move |_: &mut State, at: Option<usize>, _: &mut Tx| end.set(at);
    let there = move |s: &mut State, to: Option<usize>, tx: &mut Tx| {
        let Some(to) = to else { return };
        let len = at.parent().text.len();
        s.act(which, tx, |draft| draft.move_to(start + to.min(len), extend));
        if let Some(body) = s.body_mut(which) {
            body.goal = goal;
            body.upstream = seen.get() == Some(to) && to < len && !at.parent().text[to..].starts_with('\n');
        }
    };
    match line {
        Line::At(y) => {
            tx.text_offset_at(key.clone(), FAR, y, ends);
            tx.text_offset_at(key, x, y, there);
        }
        Line::Edge(first) => {
            tx.text_offset_on_edge_line(key.clone(), first, FAR, ends);
            tx.text_offset_on_edge_line(key, first, x, there);
        }
    }
}

/// The caret's line in its text, and how high each of the lines is
fn line_of(seen: Seen, kind: &Kind) -> (usize, usize, f32) {
    let height = super::draw::line_height(kind);
    let count = (seen.text[3] / height).round().max(1.0) as usize;
    let line = (seen.caret[1] + seen.caret[3] / 2.0 - seen.text[1]) / height;
    ((line.max(0.0) as usize).min(count - 1), count, height)
}

fn to_edge(s: &mut State, which: Which, end: bool, extend: bool, tx: &mut Tx) {
    let Some(body) = s.body_mut(which) else { return };
    let (sel, seen) = (body.draft.sel, body.seen.get());
    let at = body.draft.place(sel.head(&body.draft.root));
    if !matches!(sel, Sel::Text { .. }) || !at.in_text() {
        return;
    }
    let x = if end { FAR } else { -FAR };
    match seen {
        Some(seen) => {
            let (line, _, height) = line_of(seen, &at.parent().kind);
            let y = seen.text[1] + (line as f32 + 0.5) * height;
            go_to(s, which, at.pos, Line::At(y), x, extend, None, tx);
        }
        None => go_to(s, which, at.pos, Line::Edge(!end), x, extend, None, tx),
    }
}

fn up_or_down(s: &mut State, which: Which, down: bool, extend: bool, goal: Option<f32>, tx: &mut Tx) {
    let Some(body) = s.body_mut(which) else { return };
    let draft = &body.draft;
    let seen = body.seen.get();
    let at = draft.place(draft.sel.head(&draft.root));
    let in_text = at.in_text() && matches!(draft.sel, Sel::Text { .. });
    let x = goal.or(seen.map(|s| s.caret[0])).unwrap_or(0.0);
    if in_text && let Some(seen) = seen {
        let (line, count, height) = line_of(seen, &at.parent().kind);
        let next = if down { Some(line + 1).filter(|n| *n < count) } else { line.checked_sub(1) };
        if let Some(next) = next {
            let y = seen.text[1] + (next as f32 + 0.5) * height;
            return go_to(s, which, at.pos, Line::At(y), x, extend, Some(x), tx);
        }
    }
    if s.act(which, tx, |draft| draft.leave_block(down, extend)) != Some(false) || !in_text {
        return;
    }
    let Some(body) = s.body_mut(which) else { return };
    let from = body.draft.place(if down { at.after(at.depth()) } else { at.before(at.depth()) });
    match Sel::find(&from, down, true) {
        Some(next) => {
            let pos = next.head(&body.draft.root);
            go_to(s, which, pos, Line::Edge(down), x, extend, Some(x), tx);
        }
        // No line further: to the end of this one
        None => {
            let to = if down { at.end(at.depth()) } else { at.start(at.depth()) };
            s.act(which, tx, |draft| draft.move_to(to, extend));
        }
    }
}

// --- The clipboard ---

fn copy(s: &mut State, which: Which, cut: bool, tx: &mut Tx) {
    let Some((text, slice)) = s.body(which).and_then(|b| b.draft.copied()) else { return };
    tx.copy_rich(ClipboardContent::new(text.clone()).with_html(clip::to_html(&slice.content)));
    s.notes.clip = Clip(Some((text, slice)));
    if cut {
        s.act(which, tx, |draft| draft.run(Tr::delete_selection));
    }
}

fn paste(s: &mut State, which: Which, plain: bool, tx: &mut Tx) {
    let Some(serial) = s.body(which).map(|b| b.serial) else { return };
    tx.read_clipboard(move |s: &mut State, content: &ClipboardContent, tx| {
        if s.body(which).is_none_or(|b| b.serial != serial) {
            return;
        }
        let pictures = pictures::on_clipboard(content);
        if !plain && !pictures.is_empty() {
            return pictures::add(s, which, pictures);
        }
        pasted(s, which, content.html(), content.text(), plain, tx);
    });
}

pub fn pasted(s: &mut State, which: Which, html: Option<&str>, text: &str, plain: bool, tx: &mut Tx) {
    let own = s.notes.clip.0.as_ref().filter(|(copied, _)| !plain && copied == text).map(|(_, slice)| slice.clone());
    if own.is_none() && html.is_none() && text.is_empty() {
        return;
    }
    s.act(which, tx, |draft| match own {
        Some(slice) if !draft.place(draft.sel.from(&draft.root)).parent().kind.is_code() => draft.paste(&slice, false),
        _ => draft.paste_from(html, text, plain),
    });
}

pub fn menu(s: &mut State, which: Which, at: PointerPress, tx: &mut Tx) {
    let Some(body) = s.body(which) else { return };
    let (read_only, nothing) = (s.is_read_only(which), body.draft.sel.is_empty());
    let refocus = move |tx: &mut Tx| tx.focus(which.key(), false);
    let items = vec![
        Item::plain("Cut", move |s, tx| {
            copy(s, which, true, tx);
            refocus(tx);
        })
        .disabled(nothing || read_only),
        Item::plain("Copy", move |s, tx| {
            copy(s, which, false, tx);
            refocus(tx);
        })
        .disabled(nothing),
        Item::plain("Paste", move |s, tx| {
            paste(s, which, false, tx);
            refocus(tx);
        })
        .disabled(read_only),
        Item::plain("Select All", move |s, tx| {
            s.act(which, tx, |draft| draft.select(Sel::All));
            refocus(tx);
        }),
    ];
    s.open_menu(at.into(), items, tx);
}

// --- The pointer ---

/// The right button: the caret goes there unless it is on the selection
pub fn right_press(which: Which, press: PointerPress, tx: &mut Tx) {
    tx.focus(which.key(), false);
    tx.text_at_in(which.key(), press.x, press.y, true, move |s: &mut State, hit: Option<TextHit>, tx| {
        let pos = hit.as_ref().and_then(|hit| s.body(which)?.at(hit, which));
        if let Some(pos) = pos {
            s.act(which, tx, |draft| {
                if !draft.sel.ranges(&draft.root).iter().any(|r| (r.0..=r.1).contains(&pos)) {
                    draft.select(Sel::at(pos));
                }
            });
        }
        menu(s, which, press, tx);
    });
}

pub fn drag(s: &mut State, which: Which, d: &Drag, tx: &mut Tx) {
    let [x, y] = d.window_point();
    let (clicks, extend) = (d.clicks, d.press_mods.shift);
    match d.phase {
        Phase::Down if tx.button() == PointerButton::Middle => {
            if cfg!(target_os = "linux") && !s.is_read_only(which) {
                paste_primary(which, [x, y], tx);
            }
        }
        Phase::Down => {
            tx.focus(which.key(), false);
            tx.text_at_in(which.key(), x, y, true, move |s: &mut State, hit: Option<TextHit>, tx| {
                pressed(s, which, hit, y, clicks, extend, tx);
            });
        }
        Phase::Move => {
            let Some(body) = s.body(which) else { return };
            if body.press.is_none() {
                return tx.live_only();
            }
            // The page may scroll under a hand that is still
            tx.drag_repeat_after(Duration::from_millis(50));
            tx.text_at_in(which.key(), x, y, true, move |s: &mut State, hit: Option<TextHit>, _| {
                dragged(s, which, hit);
            });
        }
        Phase::Up => {
            let Some(body) = s.body_mut(which) else { return };
            if body.press.take().is_some() && cfg!(target_os = "linux") && !body.draft.sel.is_empty() {
                tx.offer_primary_selection(move |s: &State| {
                    s.body(which).and_then(|b| b.draft.copied()).map(|(text, _)| text).unwrap_or_default()
                });
            }
        }
    }
}

fn pressed(s: &mut State, which: Which, hit: Option<TextHit>, y: f32, clicks: u32, extend: bool, tx: &mut Tx) {
    let Some(body) = s.body_mut(which) else { return };
    let Some(hit) = hit else { return };
    let Some(pos) = body.at(&hit, which) else { return };
    let at = body.draft.place(pos);
    if let Some(gap) = gap_beside(&body.draft.root, pos, hit.rect(), y) {
        s.act(which, tx, |draft| draft.select(Sel::Gap(gap)));
        return;
    }
    let start = at.start(at.depth());
    let cell = cell_around(&at);
    let (from, to) = match clicks % 3 {
        1 => (pos, pos),
        2 => {
            let (from, to) = word_at(&at.parent().text, at.offset());
            (start + from, start + to)
        }
        _ => (start, start + at.parent().text.len()),
    };
    body.press = Some(Press { from, to, clicks });
    s.act(which, tx, |draft| {
        if extend && let Sel::Text { anchor, .. } = draft.sel {
            draft.select(Sel::between(&draft.root, anchor, pos));
        } else if clicks.is_multiple_of(3) && let Some(cell) = cell {
            draft.select(Sel::Cells { anchor: cell, head: cell });
        } else {
            draft.select(Sel::Text { anchor: from, head: to });
        }
    });
    if let Some(body) = s.body_mut(which) {
        if extend && let Sel::Text { anchor, .. } = body.draft.sel {
            body.press = Some(Press { from: anchor, to: anchor, clicks: 1 });
        }
        body.upstream = false;
    }
    s.relight_caret(which);
    // At a line wrap the caret stays on the line that was pressed
    let (rect, text) = (hit.rect(), at.parent().text.clone());
    if clicks == 1 && at.offset() > 0 && at.offset() < text.len() && !text[at.offset()..].starts_with('\n') {
        let offset = at.offset();
        tx.text_offset_at(which.text(&path_of(&at)), rect[0] + rect[2] + 1.0, y, move |s: &mut State, end, _| {
            if let Some(body) = s.body_mut(which)
                && body.draft.sel == Sel::at(pos)
            {
                body.upstream = end == Some(offset);
            }
        });
    }
}

/// The path to the block a place is in
fn path_of(at: &Place) -> Vec<usize> {
    (0..at.depth()).map(|d| at.index(d)).collect()
}

fn dragged(s: &mut State, which: Which, hit: Option<TextHit>) {
    let Some(body) = s.body(which) else { return };
    let (Some(press), Some(pos)) = (body.press, hit.and_then(|hit| body.at(&hit, which))) else { return };
    let (first, at) = (body.draft.place(press.from), body.draft.place(pos));
    let root = body.draft.root.clone();
    let cells = matches!(body.draft.sel, Sel::Cells { .. });
    let sel = match (cell_around(&first), cell_around(&at)) {
        (Some(a), Some(b)) if a == b && !cells => None,
        (Some(a), Some(b)) if Area::of(&root, a, b).is_some() => Some(Sel::Cells { anchor: a, head: b }),
        (Some(_), _) if cells => return,
        (Some(a), _) => Some(Sel::Cells { anchor: a, head: a }),
        (None, _) => None,
    };
    let sel = sel.unwrap_or_else(|| {
        let start = at.start(at.depth());
        let (from, to) = match press.clicks % 3 {
            1 => (pos, pos),
            2 => {
                let (from, to) = word_at(&at.parent().text, at.offset());
                (start + from, start + to)
            }
            _ => (start, start + at.parent().text.len()),
        };
        let (anchor, head) = if from < press.from { (press.to, from) } else { (press.from, to.max(press.to)) };
        if anchor == head { Sel::at(head) } else { Sel::between(&root, anchor, head) }
    });
    if sel == body.draft.sel {
        return;
    }
    if let Some(body) = s.body_mut(which) {
        body.draft.select(sel);
        (body.goal, body.upstream) = (None, false);
    }
    s.relight_caret(which);
}

/// A middle click pastes what is selected elsewhere
fn paste_primary(which: Which, [x, y]: [f32; 2], tx: &mut Tx) {
    tx.focus(which.key(), false);
    tx.text_at_in(which.key(), x, y, true, move |s: &mut State, hit: Option<TextHit>, tx| {
        let Some(pos) = hit.and_then(|hit| s.body(which)?.at(&hit, which)) else { return };
        s.act(which, tx, |draft| draft.select(Sel::at(pos)));
        tx.read_primary_selection(move |s: &mut State, text: Option<String>, tx| {
            if let Some(text) = text {
                pasted(s, which, None, &text, false, tx);
            }
        });
    });
}

/// A picture or a rule was pressed
pub fn pick_block(s: &mut State, which: Which, pos: usize, tx: &mut Tx) {
    s.act(which, tx, |draft| draft.select(Sel::Block(pos)));
    tx.focus(which.key(), false);
}

pub fn tick(s: &mut State, which: Which, pos: usize, tx: &mut Tx) {
    if s.is_read_only(which) {
        return;
    }
    s.command(which, tx, |tr| match block_at(&tr.root, pos).map(|b| b.kind.clone()) {
        Some(Kind::Task(done)) => {
            tr.set_kind(pos, &Kind::Task(!done));
            true
        }
        _ => false,
    });
}

/// Files from another program: the pictures among them go where they were dropped
pub fn drop_files(s: &mut State, which: Which, files: &[std::path::PathBuf], tx: &mut Tx) {
    let pictures = pictures::among(files);
    if pictures.is_empty() || s.is_read_only(which) {
        return;
    }
    let Some(at) = tx.drop_point() else { return pictures::add(s, which, pictures) };
    tx.text_at_in(which.key(), at.window_x, at.window_y, true, move |s: &mut State, hit: Option<TextHit>, tx| {
        if let Some(pos) = hit.and_then(|hit| s.body(which)?.at(&hit, which)) {
            s.act(which, tx, |draft| draft.select(Sel::at(pos)));
        }
        tx.focus(which.key(), false);
        pictures::add(s, which, pictures);
    });
}
