//! Notes: a list with the picked one beside it, or a gallery of cards that open
//! over it.

mod drag;
mod note;
#[cfg(test)]
mod tests;

use crate::editor::body::Clip;
use crate::editor::pictures::Pictures;
use crate::icons;
use crate::icons::Lucide;
use crate::logic::notes::{preview_of, tag_color};
use crate::logic::when::{clock, day_label, long_date, parse_sql_date, short_date};
use crate::logic::{by_name, by_name_numeric};
use crate::state::{State, ToastKind, View, act};
use crate::theme::{BASE, ElTheme, R_LG, R_MD, R_SM, S2, S3, S4, SM, StyleExt, Theme, XS, fade, type_};
use crate::ui::menu::{At, Item};
use crate::ui::page::{HERO_TITLE, section_label, vault_chip};
use crate::ui::{BTN_FONT, Btn, EASE_OUT, HOVER, Ink, InkExt, btn, icon_button, lucide, scroll};
use drag::{Flight, Hold};
use liteterm_core::store::models::Note;
use note::Open;
use rune::el::{Drag, DragAutoScroll, Phase};
use rune::{
    Align, Anim, Color, Cursor, Curve, Cx, Easing, El, Key, KeyEvent, LocalTime, PointerPress, Span, TextEdit, Transition,
    Tx, Vec2, col, el, rich, row, text, text_input,
};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
pub struct Notes {
    /// A note to show, asked for by another page
    pub request: Option<i64>,
    query: TextEdit,
    tag: Option<String>,
    /// The Archive is a folder of its own: All Notes leaves its notes out
    archive: bool,
    /// The note picked in the list; the gallery leaves it for when the list is back
    selected: Option<i64>,
    /// The note in the editor: the picked one, or a card's
    pub open: Option<Open>,
    /// The page has shown what it opens with
    started: bool,
    /// The list has the keyboard
    in_list: bool,
    hovered: Option<i64>,
    hold: Option<Hold>,
    flight: Option<Flight>,
    /// Where in the gallery the note's page comes from and goes back to
    origin: Option<(f32, f32)>,
    pub clip: Clip,
    pub pictures: Pictures,
}

/// It starts over each time the page opens
pub fn entered(s: &mut State) {
    let old = std::mem::take(&mut s.notes);
    s.notes = Notes { request: old.request, clip: old.clip, pictures: old.pictures, ..Notes::default() };
    if !s.data.notes_loaded {
        s.load_notes();
    }
    s.notes_changed();
}

impl State {
    /// The notes were read, at the start or after a sync: the page follows
    pub fn notes_changed(&mut self) {
        if self.ui.view != View::Notes || !self.data.notes_loaded {
            return;
        }
        let started = std::mem::replace(&mut self.notes.started, true);
        let asked = self.notes.request.take().filter(|id| self.data.note(*id).is_some());
        if let Some(id) = asked {
            self.notes.query.replace_text("");
            self.notes.tag = None;
            show(self, id);
        } else if !started && !in_gallery(self) {
            let first = matches(self).first().map(|n| n.id);
            select(self, first);
        }
        note::reload(self);
        self.forget_empty_tag();
    }

    /// A tag whose last note lost it would hide every note, with nothing left
    /// to press to see them again
    fn forget_empty_tag(&mut self) {
        let gone = |tag: &String| !self.data.notes.iter().any(|n| !n.archived && n.tags.contains(tag));
        if self.notes.tag.as_ref().is_some_and(gone) {
            self.notes.tag = None;
        }
    }
}

// ---- what's listed ----

fn in_gallery(s: &State) -> bool {
    s.prefs.is("notes.layout", "gallery")
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Edited,
    Created,
    Title,
    Manual,
}
impl Sort {
    const ALL: [Sort; 4] = [Sort::Edited, Sort::Created, Sort::Title, Sort::Manual];

    fn id(self) -> &'static str {
        match self {
            Sort::Edited => "edited",
            Sort::Created => "created",
            Sort::Title => "title",
            Sort::Manual => "manual",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Edited => "Date edited",
            Sort::Created => "Date created",
            Sort::Title => "Title",
            Sort::Manual => "Manual order",
        }
    }

    fn of(s: &State) -> Sort {
        Sort::ALL.into_iter().find(|sort| s.prefs.is("notes.sort", sort.id())).unwrap_or(Sort::Edited)
    }
}

fn title_of(n: &Note) -> &str {
    if n.title.is_empty() { "New Note" } else { &n.title }
}

/// Pinned notes always lead; what the order leaves open goes by the last edit
fn sorted(s: &State) -> Vec<&Note> {
    let sort = Sort::of(s);
    let mut notes: Vec<&Note> = s.data.notes.iter().collect();
    notes.sort_by(|a, b| {
        let chosen = match sort {
            Sort::Edited => std::cmp::Ordering::Equal,
            Sort::Created => b.created_at.cmp(&a.created_at),
            Sort::Title => by_name_numeric(title_of(a), title_of(b)),
            Sort::Manual => a.sort.cmp(&b.sort),
        };
        let recent = || b.updated_at.cmp(&a.updated_at).then_with(|| b.id.cmp(&a.id));
        b.pinned.cmp(&a.pinned).then(chosen).then_with(recent)
    });
    notes
}

fn searching(s: &State) -> bool {
    !s.notes.query.text.trim().is_empty()
}

/// Every listed note, in the order shown
fn matches(s: &State) -> Vec<&Note> {
    let q = s.notes.query.text.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&q);
    let mut notes = sorted(s);
    notes.retain(|n| {
        n.archived == s.notes.archive
            && s.notes.tag.as_ref().is_none_or(|tag| n.tags.contains(tag))
            && (q.is_empty() || has(&n.title) || has(&n.body) || n.tags.iter().any(|t| has(t)))
    });
    notes
}

/// Pinned and other notes apart, which only All Notes shows: a search, a tag
/// or the Archive reads better as one list
fn sectioned(s: &State) -> bool {
    !searching(s) && s.notes.tag.is_none() && !s.notes.archive
}

/// The tags in use, with how many notes have them, the busiest first
fn tags(s: &State) -> Vec<(&str, usize)> {
    let mut counts: Vec<(&str, usize)> = vec![];
    for tag in s.data.notes.iter().filter(|n| !n.archived).flat_map(|n| &n.tags) {
        match counts.iter_mut().find(|(name, _)| name == tag) {
            Some((_, count)) => *count += 1,
            None => counts.push((tag, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| by_name(a.0, b.0)));
    counts
}

// ---- actions ----

/// Rows and cards alike
fn key_of(id: i64) -> String {
    format!("note-{id}")
}

/// How rows and cards go to a new place: `--ease-move`
const GLIDE: Curve = Curve::tween(0.28, Easing::cubic(0.77, 0.0, 0.175, 1.0));

/// The data moves the notes, not a filter: they glide there
pub fn glide(tx: &mut Tx) {
    tx.animated();
    tx.motion_curve(GLIDE);
}

/// A note in the editor of the list
fn select(s: &mut State, id: Option<i64>) {
    s.notes.selected = id;
    if s.notes.open.as_ref().map(|open| open.id) != id {
        note::open(s, id);
    }
}

/// Wherever the layout shows a note
fn show(s: &mut State, id: i64) {
    if in_gallery(s) { note::open(s, Some(id)) } else { select(s, Some(id)) }
}

/// The page opened from the gallery starts at, or goes back to, a control
fn grow_from(key: String, tx: &mut Tx) {
    let gallery = Rc::new(Cell::new(None));
    let measured = gallery.clone();
    tx.read_layout("notes-gallery", move |_: &mut State, rect, _| measured.set(rect));
    tx.read_layout(key, move |s: &mut State, control, _| {
        s.notes.origin = gallery.get().zip(control).map(|([left, top, w, h], [x, y, cw, ch])| {
            (((x + cw / 2.0 - left) / w).clamp(0.0, 1.0), ((y + ch / 2.0 - top) / h).clamp(0.0, 1.0))
        });
    });
}

fn open_card(s: &mut State, id: i64, tx: &mut Tx) {
    grow_from(key_of(id), tx);
    note::open(s, Some(id));
}

/// Back to the gallery. From the keyboard at once, without the page shrinking.
fn close_card(s: &mut State, at_once: bool, tx: &mut Tx) {
    let Some(open) = s.notes.open.take() else { return };
    let key = key_of(open.id);
    if at_once {
        tx.instant();
    } else {
        tx.animated();
        // It may have moved while it was edited
        grow_from(key.clone(), tx);
    }
    tx.scroll_into_view(key.clone());
    tx.focus(key, at_once);
}

/// Other notes are listed now: at once, whatever they do
fn filter(s: &mut State, tx: &mut Tx, change: impl FnOnce(&mut Notes)) {
    change(&mut s.notes);
    tx.instant();
}

fn toggle_tag(s: &mut State, tag: &str, tx: &mut Tx) {
    filter(s, tx, |n| {
        n.archive = false;
        n.tag = if n.tag.as_deref() == Some(tag) { None } else { Some(tag.to_string()) };
    });
}

fn show_all(s: &mut State, tx: &mut Tx) {
    filter(s, tx, |n| (n.archive, n.tag) = (false, None));
}

fn open_archive(s: &mut State, tx: &mut Tx) {
    filter(s, tx, |n| (n.archive, n.tag) = (!n.archive, None));
}

fn set_layout(s: &mut State, layout: &'static str, tx: &mut Tx) {
    if s.prefs.get("notes.layout").unwrap_or("split") == layout {
        return;
    }
    tx.animated();
    s.prefs.set("notes.layout", layout);
    s.notes.in_list = false;
    let id = if in_gallery(s) { None } else { s.notes.selected };
    note::open(s, id);
}

/// The arrow keys walk the list, and the editor follows
fn step(s: &mut State, by: isize, tx: &mut Tx) {
    let ids: Vec<i64> = matches(s).iter().map(|n| n.id).collect();
    let Some(last) = ids.len().checked_sub(1) else { return };
    let at = ids.iter().position(|id| Some(*id) == s.notes.selected);
    let next = ids[at.map_or(0, |i| i.saturating_add_signed(by).min(last))];
    select(s, Some(next));
    tx.instant();
    tx.focus(key_of(next), true);
    tx.scroll_into_view(key_of(next));
}

fn row_keys(s: &mut State, id: i64, e: &KeyEvent, tx: &mut Tx) -> bool {
    let by = match e.key {
        Key::Down => 1,
        Key::Up => -1,
        _ => return false,
    };
    if e.mods.alt { drag::move_by(s, id, by, tx) } else { step(s, by, tx) }
    true
}

/// `from`: the control that asked, for the gallery
fn create(s: &mut State, from: &'static str) {
    s.create_note(String::new(), String::new(), None, move |s, result, tx| {
        glide(tx);
        match result {
            Ok(note) => {
                if in_gallery(s) {
                    grow_from(from.into(), tx);
                }
                show(s, note.id);
                tx.focus_when_shown(note::TITLE, false);
            }
            Err(e) => s.error(format!("Could not create note: {e}")),
        }
    });
}

/// The note under (or else over) this one, for when it goes
fn beside(s: &State, id: i64) -> Option<i64> {
    let list = matches(s);
    let at = list.iter().position(|n| n.id == id);
    // Not listed, so the first is next
    let next = at.map_or(0, |i| i + 1);
    list.get(next).or_else(|| list.get(at?.checked_sub(1)?)).map(|n| n.id)
}

/// The note left the list. An editor that shows another one stays as it is.
fn left(s: &mut State, id: i64, next: Option<i64>, tx: &mut Tx) {
    if in_gallery(s) {
        if s.notes.open.as_ref().is_some_and(|open| open.id == id) {
            close_card(s, false, tx);
        }
    } else if s.notes.selected == Some(id) {
        select(s, next);
        // Or else the keyboard would go to a note of the list
        tx.blur();
    }
    s.forget_empty_tag();
}

/// Gone at once; Undo puts it back
fn remove(s: &mut State, id: i64) {
    let next = beside(s, id);
    s.remove_note(id, move |s, result, tx| {
        glide(tx);
        match result {
            Ok(note) => {
                let undo = act(move |s, _| s.restore_note(note.clone(), |_, _, tx| glide(tx)));
                s.toast_with(ToastKind::Info, "Note deleted", Some(("Undo", undo)), 6000);
                left(s, id, next, tx);
            }
            Err(e) => s.error(format!("Could not delete note: {e}")),
        }
    });
}

fn archive(s: &mut State, id: i64, archived: bool, tx: &mut Tx) {
    let next = beside(s, id);
    glide(tx);
    s.archive_note(id, archived, move |s, result, tx| {
        glide(tx);
        if let Err(e) = result {
            let what = if archived { "archive" } else { "unarchive" };
            return s.error(format!("Could not {what} note: {e}"));
        }
        let undo = act(move |s, tx| {
            glide(tx);
            s.archive_note(id, !archived, |s, result, tx| {
                if let Err(e) = result {
                    tx.animated();
                    s.error(e);
                }
            });
        });
        let said = if archived { "Note archived" } else { "Note unarchived" };
        s.toast_with(ToastKind::Info, said, Some(("Undo", undo)), 6000);
        left(s, id, next, tx);
    });
}

fn toggle_pin(s: &mut State, id: i64, tx: &mut Tx) {
    let Some(pinned) = s.data.note(id).map(|n| n.pinned) else { return };
    glide(tx);
    s.pin_note(id, !pinned, |s, result, tx| {
        if let Err(e) = result {
            tx.animated();
            s.error(format!("Could not update note: {e}"));
        }
    });
}

fn menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
    let Some(n) = s.data.note(id) else { return };
    let read_only = !s.can_edit(n.team_id.as_deref());
    let (pinned, archived) = (n.pinned, n.archived);
    let words = [&*n.title, &*n.body].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n");
    let (pin, pin_icon) = if pinned { ("Unpin", &icons::PIN_OFF) } else { ("Pin", &icons::PIN) };
    let (put, put_icon) =
        if archived { ("Unarchive", &icons::ARCHIVE_RESTORE) } else { ("Archive", &icons::ARCHIVE) };
    let items = vec![
        Item::new(pin, pin_icon, move |s, tx| toggle_pin(s, id, tx)).disabled(read_only),
        Item::new("Copy", &icons::COPY, move |s, tx| s.copy(tx, words.clone(), "Note copied")),
        Item::new(put, put_icon, move |s, tx| archive(s, id, !archived, tx)).disabled(read_only),
        Item::new("Delete", &icons::TRASH_2, move |s, _| remove(s, id)).danger().disabled(read_only),
    ];
    s.open_menu(at, items, tx);
}

fn sort_menu(_: &mut State, tx: &mut Tx) {
    tx.read_layout(SORT, |s: &mut State, rect, tx| {
        let Some([x, y, w, h]) = rect else { return };
        let now = Sort::of(s);
        let items = Sort::ALL.map(|sort| {
            Item::plain(sort.label(), move |s, tx| {
                glide(tx);
                s.prefs.set("notes.sort", sort.id());
            })
            .checked(sort == now)
        });
        s.open_menu(At::Point(x + w - 180.0, y + h + 6.0), items.into(), tx);
    });
}

fn search_keys(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    match e.key {
        Key::Escape if !s.notes.query.text.is_empty() => s.notes.query.replace_text(""),
        Key::Down if !in_gallery(s) => step(s, 0, tx),
        _ => return false,
    }
    true
}

/// Escape closes the note over the gallery
pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let closes = e.key == Key::Escape && in_gallery(s) && s.notes.open.is_some();
    if closes {
        close_card(s, true, tx);
    }
    closes
}

// ---- drawing ----

/// "09:41 AM" today, "Yesterday", "Dec 3", or with its year when that is another
fn list_date(saved: &str, now: i64) -> String {
    let Some(ms) = parse_sql_date(saved, false) else { return String::new() };
    let day = day_label(ms, now);
    match &*day {
        "Today" => clock(ms),
        "Yesterday" => day,
        _ if LocalTime::at(ms).year == LocalTime::at(now).year => short_date(ms),
        _ => long_date(ms),
    }
}

/// The beginning of the text. Four lines show at most, so not all of a long
/// note has to be read.
fn preview(n: &Note) -> String {
    let end = n.body.match_indices('\n').map(|(at, _)| at).find(|at| *at > 2000).unwrap_or(n.body.len());
    let mut words = preview_of(&n.body[..end]);
    if let Some((cut, _)) = words.char_indices().nth(400) {
        words.truncate(cut);
    }
    if words.is_empty() { "No additional text".into() } else { words }
}

/// The two layouts change places one after the other
const SWAP: f32 = 0.13;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.notes.hold.as_ref().is_some_and(Hold::is_lifted) {
        cx.press_cursor(Cursor::Grabbing);
    }
    let fade = Curve::tween(SWAP, Easing::EASE);
    let root = |key: &str, content: El| {
        col()
            .key(key)
            .w_full()
            .h_full()
            .animated_changes()
            .transition(Transition::opacity())
            .transition_motion(fade, fade)
            .enter_delay(SWAP)
            .child(content.w_full().h_full().instant_changes())
    };
    let shown = if in_gallery(s) { root("notes-cards", gallery(s, cx)) } else { root("notes-split", split(s, cx)) };
    col().w_full().h_full().min_h(0.0).child(shown)
}

const SEARCH: &str = "notes-search";
const SORT: &str = "notes-sort";
const NEW: &str = "notes-new";

fn search_box(s: &State) -> El {
    let t = s.theme();
    let edit = &s.notes.query;
    let input = text_input(edit, SM)
        .key(SEARCH)
        .single_line()
        .grow(1.0)
        // What Chrome gives an <input>
        .px(2.0)
        .py(1.0)
        .placeholder("Search", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Search notes")
        .on_edit(|s: &mut State| &mut s.notes.query)
        .on_input_change(|_: &mut State, tx: &mut Tx| tx.instant())
        .on_input_key(search_keys);
    let mut b = row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .px(9.0)
        .py(5.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, if edit.focused { t.accent } else { t.border })
        .border_layout()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Text)
        .child(lucide(&icons::SEARCH, 13.0, 1.5).color(t.text_3))
        .child(input);
    b = if edit.focused { b.outline(3.0, 0.0, t.accent_bg) } else { b.hover_border(t.border_strong) };
    if !edit.text.is_empty() {
        let clear = row()
            .key("clear")
            .size(16.0, 16.0)
            .items_center()
            .justify_center()
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.bg_hover)
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Clear search")
            .focusable(true)
            .on_press(|s: &mut State, tx: &mut Tx| filter(s, tx, |n| n.query.replace_text("")))
            .child(lucide(&icons::X, 11.0, 2.0).ink((t.text_4, t.text_1)));
        b = b.child(clear);
    }
    b
}

/// Sort, layout and New note: the end of either toolbar
fn tools(s: &State) -> [El; 3] {
    let t = s.theme();
    let sort = icon_button(t, &icons::ARROW_UP_DOWN, 14.0, 1.5, "Sort notes", (t.text_3, t.text_1).into(), t.bg_hover)
        .key(SORT)
        .help(format!("Sort: {}", Sort::of(s).label()))
        .on_press(sort_menu);
    let gallery = in_gallery(s);
    let layout = |icon: &'static Lucide, label: &'static str, on: bool, value: &'static str| {
        let ink: Ink = if on { t.accent.into() } else { (t.text_3, t.text_1).into() };
        let b = row()
            .size(28.0, 27.0)
            .items_center()
            .justify_center()
            .fill(if on { t.accent_bg } else { Color::TRANSPARENT })
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .role("button")
            .label(label)
            .help(label)
            .focusable(true)
            .on_press(move |s: &mut State, tx: &mut Tx| set_layout(s, value, tx))
            .child(lucide(icon, 13.0, 1.75).ink(ink));
        if on { b } else { b.hover_fill(t.bg_hover) }
    };
    let toggle = row()
        .radius(R_MD)
        .border(1.0, t.border)
        .border_layout()
        .clip_rounded(R_MD)
        .role("group")
        .label("Notes layout")
        .child(layout(&icons::ROWS_3, "List layout", !gallery, "split"))
        .child(
            layout(&icons::LAYOUT_GRID, "Gallery layout", gallery, "gallery")
                .border_sides([0.0, 0.0, 0.0, 1.0], t.border)
                .border_layout(),
        );
    let new = icon_button(t, &icons::SQUARE_PEN, 15.0, 1.5, "New note", (t.text_2, t.text_1).into(), t.bg_hover)
        .key(NEW)
        .help("New note")
        .on_press(|s: &mut State, _: &mut Tx| create(s, NEW));
    [sort, toggle, new]
}

fn tag_dot(tag: &str) -> El {
    el().size(6.0, 6.0).radius(3.0).fill(tag_color(tag))
}

/// Why nothing is listed, when a filter is why
fn nothing_found(s: &State) -> Option<String> {
    if searching(s) {
        Some(format!("No notes match “{}”", s.notes.query.text.trim()))
    } else if s.notes.archive {
        Some("No archived notes".into())
    } else {
        s.notes.tag.as_ref().map(|_| "No notes with this tag".into())
    }
}

fn list_empty(t: &Theme, words: impl Into<String>) -> El {
    text(words.into()).font(SM).color(t.text_4).align(Align::Center).wrap().w_full()
}

/// There is no note yet: what they are for, and a way to start
fn no_notes(t: &Theme, ink: Color) -> [El; 4] {
    let key = "notes-first";
    let new = btn(t, Btn::Primary)
        .key(key)
        .label("New note")
        .on_press(move |s: &mut State, _: &mut Tx| create(s, key))
        .child(lucide(&icons::SQUARE_PEN, 13.0, 2.0).ink(Btn::Primary.ink(t)))
        .child(text("New note").font(BTN_FONT).ink(Btn::Primary.ink(t)));
    [
        lucide(&icons::STICKY_NOTE, 26.0, 1.5).color(ink),
        text("No Notes").font(HERO_TITLE).color(t.text_2),
        text("Keep commands, server details and anything worth remembering.")
            .font(SM)
            .color(ink)
            .align(Align::Center)
            .wrap()
            // 36ch of 12 points
            .max_w(36.0 * 6.75),
        new,
    ]
}

/// `.archive-zone`: over the end of the list while a note is held
fn archive_zone(s: &State) -> El {
    let t = s.theme();
    let lifted = s.notes.hold.as_ref().is_some_and(Hold::is_lifted);
    let over = s.notes.hold.as_ref().is_some_and(Hold::is_over_archive);
    let ink = if over { t.accent } else { t.text_2 };
    let mut zone = row()
        .key(drag::ZONE)
        .h(52.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .radius(R_LG)
        .fill(if over { t.accent_bg } else { t.bg_surface })
        .border(1.0, if over { t.accent } else { t.border_strong })
        .border_layout()
        .elevation(t.shadow_2)
        .shadow_outside()
        .animated_changes()
        .opacity(if lifted { 1.0 } else { 0.0 })
        .opacity_motion(Curve::tween(0.16, EASE_OUT))
        .offset(0.0, if lifted { 0.0 } else { 12.0 })
        .offset_motion(Curve::tween(0.2, EASE_OUT))
        .inert();
    if !over {
        zone = zone.border_dash(3.0, 3.0);
    }
    zone.child(lucide(&icons::ARCHIVE, 14.0, 1.75).color(ink))
        .child(text(if over { "Release to archive" } else { "Drop here to archive" }).font(SM).color(ink))
}

/// Scrolls while a note is held near an edge, not when it is over the Archive
fn follows_drag(s: &State, list: El) -> El {
    match &s.notes.hold {
        Some(hold) if hold.is_lifted() && !hold.is_over_archive() => {
            list.scroll_drag_auto_scroll(DragAutoScroll::new(40.0, 500.0).min_speed(500.0).on_pointer_drag(true))
        }
        _ => list,
    }
}

// ---- the list ----

fn split(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let [sort, layout, new] = tools(s);
    let toolbar = row()
        .w_full()
        .items_center()
        .gap(4.0)
        .px(S2)
        .pt(S3)
        .pb(S2)
        .child(search_box(s))
        .children([sort, layout, new]);
    let side = col()
        .key("notes-side")
        .w(264.0)
        .h_full()
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(toolbar)
        .child(follows_drag(s, scroll(t, "notes-scroll", list(s))))
        .child(archive_zone(s).pin(Some(10.0), None, Some(10.0), Some(10.0)));
    row().items_stretch().child(side).child(beside_list(s, cx).grow(1.0).min_w(0.0).h_full())
}

/// The picked note, or what to do without one
fn beside_list(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    if let Some(open) = &s.notes.open {
        return note::view(s, cx, open, false);
    }
    let empty = col().key("no-note").items_center().justify_center().gap(S3);
    if s.data.notes.is_empty() {
        return empty.children(no_notes(t, t.text_3));
    }
    empty
        .child(lucide(&icons::STICKY_NOTE, 22.0, 1.5).color(t.text_3))
        .child(text("Select a note").font(BASE).color(t.text_3))
}

fn folder(t: &Theme, on: bool, mark: El, label: &str, count: usize) -> El {
    let ink: Ink = if on { t.accent.into() } else { (t.text_2, t.text_1).into() };
    let b = row()
        .w_full()
        .items_center()
        .gap(7.0)
        .px(9.0)
        .py(5.0)
        .radius(R_SM)
        .fill(if on { t.accent_bg } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label)
        .focusable(true)
        .child(mark.ink(ink))
        .child(text(label.to_string()).font(SM).ink(ink).grow(1.0).min_w(0.0).truncate())
        .child(text(count.to_string()).font(XS).color(t.text_4));
    if on { b } else { b.hover_fill(t.bg_hover) }
}

fn list(s: &State) -> El {
    let t = s.theme();
    let n = &s.notes;
    let archived = s.data.notes.iter().filter(|n| n.archived).count();
    let all = n.tag.is_none() && !n.archive;
    let label = |words: &str| section_label(t, words).mt(8.0).mx(4.0).mb(4.0);
    let mark = |icon| lucide(icon, 12.0, 1.75);
    let mut out = col()
        .grow(1.0)
        .min_h(0.0)
        .px(S2)
        .pb(S3)
        .gap(2.0)
        .child(
            folder(t, all, mark(&icons::STICKY_NOTE), "All Notes", s.data.notes.len() - archived)
                .key("all")
                .on_press(show_all),
        )
        .child(folder(t, n.archive, mark(&icons::ARCHIVE), "Archive", archived).key("archive").on_press(open_archive));
    let tags = tags(s);
    if !tags.is_empty() {
        out = out.child(label("Tags").key("tags"));
    }
    for (name, count) in tags {
        let tag = name.to_string();
        out = out.child(
            folder(t, n.tag.as_deref() == Some(name), tag_dot(name), name, count)
                .key(format!("tag-{name}"))
                .on_press(move |s: &mut State, tx: &mut Tx| toggle_tag(s, &tag, tx)),
        );
    }

    let notes = matches(s);
    if notes.is_empty() {
        let words = nothing_found(s).unwrap_or_else(|| "No notes yet".into());
        return out.child(list_empty(t, words).key("nothing").px(S3).py(32.0));
    }
    let (pinned, other) = if sectioned(s) { notes.into_iter().partition(|n| n.pinned) } else { (vec![], notes) };
    let mut rows = col()
        .key(drag::ROWS)
        .w_full()
        .gap(2.0)
        .animated_changes()
        .on_focus_within_change(|s: &mut State, on: bool, _: &mut Tx| s.notes.in_list = on);
    let titled = !pinned.is_empty();
    for (words, notes) in [("Pinned", pinned), ("Notes", other)] {
        if titled && !notes.is_empty() {
            rows = rows.child(label(words).key(format!("label:{words}")).transition(Transition::none()));
        }
        let mut above = None;
        for n in notes {
            rows = rows.child(cell(s, n.id, note_row(s, n, above)));
            above = Some(n.id);
        }
    }
    out.child(rows)
}

/// A place in the list or the gallery. It slides while another note is dragged
/// past it; what is in it follows the pointer when it is the one held.
fn cell(s: &State, id: i64, content: El) -> El {
    let shown = drag::pose(s, id, content);
    col()
        .key(format!("cell-{id}"))
        .transition(Transition::opacity())
        .transition_motion(Curve::tween(0.2, EASE_OUT), Anim::INSTANT)
        .paint_order(i16::from(shown.above))
        .offset(shown.aside.0, shown.aside.1)
        .offset_motion(shown.motion)
        .child(shown.el)
}

fn note_row(s: &State, n: &Note, above: Option<i64>) -> El {
    let t = s.theme();
    let id = n.id;
    let selected = s.notes.selected == Some(id);
    let date = list_date(&n.updated_at, s.now());
    let day = Span::new(0, date.len()).color(t.text_2);
    // The space between the two and the 4 points after the date
    let sub = rich(format!("{date} \u{2004}{}", preview(n)), vec![day]);
    let mut b = col()
        .key(key_of(id))
        .w_full()
        .gap(2.0)
        .px(11.0)
        .py(9.0)
        .radius(R_MD)
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(title_of(n))
        .a11y_selected(selected)
        .focusable(true)
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| row_keys(s, id, e, tx))
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            // Picked when the button goes down, as in the lists of the system
            if d.phase == Phase::Down {
                select(s, Some(id));
            }
            drag::on_drag(s, id, d, tx);
        })
        .on_press(move |s: &mut State, _: &mut Tx| select(s, Some(id)))
        .on_hover_change(move |s: &mut State, on: bool, _: &mut Tx| {
            s.notes.hovered = if on { Some(id) } else { s.notes.hovered.filter(|h| *h != id) };
        })
        .on_secondary_press(move |s: &mut State, at: PointerPress, tx: &mut Tx| menu(s, id, at.into(), tx))
        .child(text(title_of(n).to_string()).font(BASE.w(600.0)).color(t.text_1).truncate())
        .child(sub.font(SM.leading(1.45)).color(t.text_3).wrap().max_lines(2).max_h(34.8))
        .children(vault_chip(s, n.team_id.as_deref()).map(|chip| chip.w_full().mt(4.0)));
    b = match (selected, s.notes.in_list) {
        (true, true) => b.fill(t.accent_bg),
        (true, false) => b.fill(t.bg_active),
        _ => b.fill(Color::TRANSPARENT).hover_fill(t.bg_hover),
    };
    // The line over it makes room for the shape of the picked and the hovered row
    let marked = |id: Option<i64>| id.is_some() && (id == s.notes.selected || id == s.notes.hovered);
    let line = above.map(|_| {
        el().key("line")
            .pin(Some(11.0), Some(-1.0), Some(11.0), None)
            .h(1.0)
            .fill(t.border)
            .opacity(if marked(above) || marked(Some(id)) { 0.0 } else { 1.0 })
            .opacity_motion(HOVER)
            .inert()
    });
    col().w_full().children(line).child(b)
}

// ---- the gallery ----

fn gallery(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let toolbar = col()
        .key("notes-toolbar")
        .w_full()
        .gap(S2)
        .px(S4)
        .pt(S3)
        .pb(S2)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .border_layout()
        .child(
            row()
                .w_full()
                .items_center()
                .gap(S2)
                .child(search_box(s).max_w(320.0))
                .child(el().grow(1.0))
                .children(tools(s)),
        )
        .child(chips(s));
    let page = s.notes.open.as_ref().map(|open| {
        let (x, y) = s.notes.origin.unwrap_or((0.5, 0.3));
        let scaled = |k| Transition::scale_anchor(k, Vec2::new(x, y));
        col()
            .key("note-page")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(t.bg)
            .animated_changes()
            .transition(Transition::asymmetric(scaled(0.92), scaled(0.95)))
            .transition_motion(Curve::tween(0.26, EASE_OUT), Curve::tween(0.16, EASE_OUT))
            .child(note::view(s, cx, open, true).w_full().h_full().instant_changes())
    });
    let width = cx.layout("cards-scroll").map_or(992.0, |r| r[2]) - 2.0 * S4;
    col()
        .key("notes-gallery")
        .clip_soft(0.0)
        .child(toolbar)
        .child(follows_drag(s, scroll(t, "cards-scroll", cards(s, width, cx.layout("notes-gallery").is_none()))))
        .child(row().key("zone").pin(Some(0.0), None, Some(0.0), Some(16.0)).justify_center().inert().child(
            archive_zone(s).w(320.0),
        ))
        .children(page)
}

fn chips(s: &State) -> El {
    let t = s.theme();
    let n = &s.notes;
    let archived = s.data.notes.iter().filter(|n| n.archived).count();
    let chip = |on: bool, mark: Option<El>, label: &str, count: usize| {
        let ink: Ink = if on { t.accent.into() } else { (t.text_3, t.text_1).into() };
        let b = row()
            .items_center()
            .gap(5.0)
            .px(9.0)
            .py(3.0)
            .radius(999.0)
            .border(1.0, if on { fade(t.accent, 0.3) } else { Color::TRANSPARENT })
            .border_layout()
            .fill(if on { t.accent_bg } else { Color::TRANSPARENT })
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .role("button")
            .label(label)
            .focusable(true)
            .children(mark.map(|mark| mark.ink(ink)))
            .child(text(label.to_string()).font(XS).ink(ink))
            .child(text(count.to_string()).font(type_(10.0, 400.0)).ink(ink).opacity(0.7));
        if on { b } else { b.hover_fill(t.bg_hover) }
    };
    let mark = lucide(&icons::ARCHIVE, 11.0, 1.75);
    let all = n.tag.is_none() && !n.archive;
    let mut out = row()
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(5.0)
        .child(chip(all, None, "All", s.data.notes.len() - archived).key("all").on_press(show_all))
        .child(chip(n.archive, Some(mark), "Archive", archived).key("archive").on_press(open_archive));
    for (name, count) in tags(s) {
        let tag = name.to_string();
        out = out.child(
            chip(n.tag.as_deref() == Some(name), Some(tag_dot(name)), name, count)
                .key(format!("tag-{name}"))
                .on_press(move |s: &mut State, tx: &mut Tx| toggle_tag(s, &tag, tx)),
        );
    }
    out
}

fn cards(s: &State, width: f32, appears: bool) -> El {
    let t = s.theme();
    let page = col().w_full().grow(1.0).min_h(0.0).padding(S4);
    let notes = matches(s);
    if notes.is_empty() {
        let empty = col().w_full().items_center().gap(S2).px(S4).py(48.0);
        return page.child(match nothing_found(s) {
            Some(words) => empty.child(list_empty(t, words)),
            None => empty.children(no_notes(t, t.text_4)),
        });
    }
    let columns = (((width + 12.0) / 227.0) as usize).max(1);
    let grid = col().key(drag::ROWS).w_full().equal_columns(columns).gap(12.0).animated_changes();
    page.child(grid.children(notes.iter().enumerate().map(|(i, n)| cell(s, n.id, card(s, n, appears.then_some(i))))))
}

/// `turn`: the gallery itself comes in now, and its cards one after the other
fn card(s: &State, n: &Note, turn: Option<usize>) -> El {
    let t = s.theme();
    let id = n.id;
    let mut top = row().w_full().items_start().gap(6.0).child(
        text(title_of(n).to_string())
            .font(BASE.w(600.0).leading(1.35))
            .color(t.text_1)
            .grow(1.0)
            .min_w(0.0)
            .wrap_anywhere()
            .max_lines(2),
    );
    if n.pinned {
        top = top.child(lucide(&icons::PIN, 11.0, 1.75).color(t.accent).mt(2.0));
    }
    let mut foot = row().w_full().items_center().justify_between().gap(8.0).child(
        text(list_date(&n.updated_at, s.now())).font(XS).color(t.text_4),
    );
    if !n.tags.is_empty() {
        let dots = n.tags.iter().take(4).map(|tag| tag_dot(tag).help(tag.clone()));
        foot = foot.child(row().gap(4.0).children(dots));
    }
    let shadow = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(R_LG).fill(t.bg_surface);
    let enter = match turn {
        Some(_) => Transition::offset(0.0, 8.0).combined(Transition::opacity()),
        None => Transition::none(),
    };
    col()
        .key(key_of(id))
        .w_full()
        .grow(1.0)
        .hover_group_pointer()
        .press_scale(0.97)
        .press_motion(Curve::tween(0.1, EASE_OUT), Curve::tween(0.1, EASE_OUT))
        .role("button")
        .label(title_of(n))
        .focusable(true)
        .radius(R_LG)
        .transition(enter)
        .transition_motion(Curve::tween(0.28, EASE_OUT), Anim::INSTANT)
        .enter_delay(turn.unwrap_or(0).min(12) as f32 * 0.028)
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| drag::on_drag(s, id, d, tx))
        .on_press(move |s: &mut State, tx: &mut Tx| open_card(s, id, tx))
        .on_secondary_press(move |s: &mut State, at: PointerPress, tx: &mut Tx| menu(s, id, at.into(), tx))
        .child(shadow.elevation(t.shadow_2).group_opacity(0.0, 1.0).inert())
        .child(
            col()
                .w_full()
                .grow(1.0)
                .gap(8.0)
                .px(14.0)
                .pt(13.0)
                .pb(11.0)
                .min_h(128.0)
                .radius(R_LG)
                .fill(t.bg_surface)
                .border(1.0, t.border)
                .border_layout()
                .group_border(t.border_strong)
                .hover_motion(HOVER, HOVER)
                .child(top)
                .child(
                    text(preview(n))
                        .font(SM.leading(1.5))
                        .color(t.text_3)
                        .w_full()
                        .grow(1.0)
                        .wrap_anywhere()
                        .max_lines(4),
                )
                .child(foot),
        )
}
