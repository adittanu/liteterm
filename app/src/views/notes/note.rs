//! The note in the editor: `NoteEditor`.

use super::{close_card, list_date, remove, toggle_pin};
use crate::editor::{Body, Kind, Look, Tr, Which, draw, pictures};
use crate::icons::{self, Lucide};
use crate::logic::by_name;
use crate::logic::platform::MOD_KEY;
use crate::logic::when::{clock, parse_sql_date, same_day};
use crate::state::State;
use crate::theme::{S2, S4, S5, StyleExt, XS, heading};
use crate::ui::page::vault_chip;
use crate::ui::select::{Choice, select_plain};
use crate::ui::{icon_button, lucide, scroll};
use liteterm_core::store::models::Note;
use rune::el::DragAutoScroll;
use rune::{Align, Color, Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};
use std::hash::{DefaultHasher, Hash, Hasher};

pub const TITLE: &str = "note-title";

/// Each note has its own editor, and with it its own undo: one shared editor
/// brought the last note's text back with Ctrl+Z, and saved it over this one
pub struct Open {
    pub id: i64,
    title: TextEdit,
    pub body: Body,
    /// Every title and text the list had from here, as hashes. Others come from a sync.
    given: Vec<u64>,
}

pub fn open(s: &mut State, id: Option<i64>) {
    s.notes.pictures.tidy();
    s.notes.open = id.and_then(|id| s.data.note(id)).map(|note| Open {
        id: note.id,
        title: TextEdit::new(&note.title),
        body: Body::new(&note.body, "Start typing… #tag to organize"),
        given: vec![hash(&note.title, &note.body)],
    });
    pictures::wanted(s, Which::Page);
    pictures::wanted(s, Which::Quick);
}

fn hash(title: &str, body: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (title, body).hash(&mut hasher);
    hasher.finish()
}

/// The notes were read again: one that is gone closes, and one that was
/// changed on another device shows that
pub fn reload(s: &mut State) {
    let Some(open) = &mut s.notes.open else { return };
    let id = open.id;
    let Some(note) = s.data.notes.iter().find(|n| n.id == id) else { return self::open(s, None) };
    let read = hash(&note.title, &note.body);
    if open.given.last() == Some(&read) {
        return;
    }
    if open.given.contains(&read) {
        // Read before the last words were saved
        return s.note_edited();
    }
    if open.title.text != note.title {
        open.title = TextEdit::new(&note.title);
    }
    open.body.replace(&note.body);
    open.given = vec![read];
    pictures::wanted(s, Which::Page);
}

impl State {
    pub fn note_edited(&mut self) {
        let Some(open) = &mut self.notes.open else { return };
        let (title, body) = (open.title.text.clone(), open.body.markdown());
        open.given.push(hash(&title, &body));
        let id = open.id;
        self.edit_note(id, title, body);
        self.forget_empty_tag();
    }
}

fn edited_label(saved: &str, now: i64) -> String {
    let Some(ms) = parse_sql_date(saved, false) else { return String::new() };
    let time = clock(ms);
    if same_day(ms, now) { format!("Edited today at {time}") } else { format!("Edited {} at {time}", list_date(saved, now)) }
}

/// `back`: over the gallery, with a way back to it
pub fn view(s: &State, cx: &mut Cx<State>, open: &Open, back: bool) -> El {
    let t = s.theme();
    let Some(note) = s.data.note(open.id) else { return col() };
    let read_only = s.is_read_only(Which::Page);

    let title = text_input(&open.title, heading(22.0, 600.0))
        .key(TITLE)
        .single_line()
        .w_full()
        .placeholder("Title", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Note title")
        .read_only(read_only)
        .on_edit(|s: &mut State| match &mut s.notes.open {
            Some(open) => &mut open.title,
            None => &mut s.ui.spare_edit,
        })
        .on_input_change(|s: &mut State, _: &mut Tx| s.note_edited())
        .on_input_key(|s: &mut State, e: &KeyEvent, tx: &mut Tx| e.key == Key::Escape && super::on_key(s, e, tx))
        .on_submit(|s: &mut State, tx: &mut Tx| s.focus_end(Which::Page, tx));
    let edited = text(edited_label(&note.updated_at, s.now())).font(XS.tnum()).color(t.text_3).align(Align::Center);
    let least = cx.window_size().1 * 0.45;
    let paper = col()
        .w_full()
        .max_w(720.0)
        .child(edited.w_full().mb(S4))
        .child(title)
        .child(draw::view(s, cx, Which::Page, least).mt(S2.max(draw::space_above(&open.body.draft.root))));
    let mut page = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(S5)
        .items_center()
        .on_background_press(|s: &mut State, tx: &mut Tx| s.focus_end(Which::Page, tx))
        .child(paper);
    if open.body.is_selecting() {
        page = page.scroll_drag_auto_scroll(DragAutoScroll::default().on_pointer_drag(true));
    }
    col()
        .key(format!("open-{}", open.id))
        .child(toolbar(s, open, note, read_only, back))
        .child(scroll(t, "note-scroll", page))
}

fn toolbar(s: &State, open: &Open, note: &Note, read_only: bool, back: bool) -> El {
    let t = s.theme();
    let line = || el().size(1.0, 16.0).mx(5.0).fill(t.border);
    let tool = |icon: &'static Lucide, size: f32, stroke: f32, label: &str, on: bool| {
        let (ink, hover) = if on { (t.accent.into(), t.accent_bg) } else { ((t.text_3, t.text_1).into(), t.bg_hover) };
        let b = icon_button(t, icon, size, stroke, label, ink, hover).help(label).keeps_text_selection();
        if on { b.fill(t.accent_bg) } else { b }
    };
    let danger = |label: &str, size: f32| {
        icon_button(t, &icons::TRASH_2, size, 1.5, label, (t.text_3, t.danger).into(), t.bg_hover)
    };

    let mut left = row().shrink().min_w(0.0).items_center().flex_wrap().gap(1.0);
    if back {
        left = left
            .child(
                tool(&icons::ARROW_LEFT, 14.0, 1.5, "All notes", false)
                    .key("back")
                    .on_press(|s: &mut State, tx: &mut Tx| close_card(s, false, tx)),
            )
            .child(line().key("back-line"));
    }
    let chip = vault_chip(s, note.team_id.as_deref()).map(|chip| chip.key("vault"));
    let mut right = row().items_center().gap(2.0);
    if read_only {
        left = left.children(chip);
        return bar(t.border).child(left).child(right);
    }

    let tr = open.body.draft.tr();
    let heading = |level| tr.is_in(|k| *k == Kind::Heading(level));
    let on = |press: fn(&mut Tr) -> bool| move |s: &mut State, tx: &mut Tx| s.command(Which::Page, tx, press);
    let code = tr.has_look(Look::Code) || tr.is_in(|k| matches!(k, Kind::Code(_)));
    let group = row()
        .key("format")
        .items_center()
        .flex_wrap()
        .gap(1.0)
        .role("toolbar")
        .label("Formatting")
        .child(
            tool(&icons::HEADING_1, 14.0, 1.5, "Heading 1", heading(1))
                .on_press(on(|tr| tr.toggle_block(&Kind::Heading(1)))),
        )
        .child(
            tool(&icons::HEADING_2, 14.0, 1.5, "Heading 2", heading(2))
                .on_press(on(|tr| tr.toggle_block(&Kind::Heading(2)))),
        )
        .child(line())
        .child(
            tool(&icons::LIST, 14.0, 1.5, "Bulleted list", tr.is_in(|k| matches!(k, Kind::Bullets { .. })))
                .on_press(on(|tr| tr.toggle_list(&Kind::Bullets { tight: true }))),
        )
        .child(
            tool(&icons::LIST_ORDERED, 14.0, 1.5, "Numbered list", tr.is_in(|k| matches!(k, Kind::Numbers { .. })))
                .on_press(on(|tr| tr.toggle_list(&Kind::Numbers { start: 1, tight: true }))),
        )
        .child(
            tool(&icons::LIST_TODO, 14.0, 1.5, "Checklist", tr.is_in(|k| *k == Kind::Tasks))
                .on_press(on(|tr| tr.toggle_list(&Kind::Tasks))),
        )
        .child(tool(&icons::TABLE, 14.0, 1.5, "Insert table", false).on_press(on(|tr| {
            tr.insert_table(2, 2);
            true
        })))
        .child(line())
        .child(
            tool(&icons::BOLD, 13.0, 1.75, "Bold", tr.has_look(Look::Bold))
                .help(format!("Bold ({MOD_KEY}B)"))
                .on_press(on(|tr| tr.toggle_look(Look::Bold))),
        )
        .child(
            tool(&icons::ITALIC, 13.0, 1.75, "Italic", tr.has_look(Look::Italic))
                .help(format!("Italic ({MOD_KEY}I)"))
                .on_press(on(|tr| tr.toggle_look(Look::Italic))),
        )
        .child(
            tool(&icons::CODE, 13.0, 1.5, "Code", code)
                .help(format!("Code ({MOD_KEY}E)"))
                .on_press(on(|tr| tr.toggle_look(Look::Code))),
        );
    left = left.child(group);
    if tr.is_in(|k| *k == Kind::Table) {
        left = left.child(line().key("rows-line")).child(
            row()
                .key("rows")
                .items_center()
                .flex_wrap()
                .gap(1.0)
                .role("group")
                .label("Table rows")
                .child(tool(&icons::PLUS, 13.0, 1.75, "Add row", false).on_press(on(Tr::add_row)))
                .child(tool(&icons::MINUS, 13.0, 1.75, "Delete row", false).on_press(on(Tr::delete_row)))
                .child(
                    danger("Delete table", 13.0)
                        .help("Delete table")
                        .keeps_text_selection()
                        .on_press(on(Tr::delete_table)),
                ),
        );
    }

    let id = note.id;
    let (pin, label) = if note.pinned { (&icons::PIN_OFF, "Unpin") } else { (&icons::PIN, "Pin") };
    let ink = if note.pinned { t.accent.into() } else { (t.text_3, t.text_1).into() };
    right = right
        .children(chip)
        .child(host_link(s, note).key("host"))
        .child(
            icon_button(t, pin, 14.0, 1.5, format!("{label} note"), ink, t.bg_hover)
                .key("pin")
                .help(label)
                .on_press(move |s: &mut State, tx: &mut Tx| toggle_pin(s, id, tx)),
        )
        .child(
            danger("Delete note", 14.0)
                .key("delete")
                .help("Delete")
                .on_press(move |s: &mut State, _: &mut Tx| remove(s, id)),
        );
    bar(t.border).child(left).child(right)
}

fn bar(line: Color) -> El {
    row()
        .w_full()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(S2)
        .px(S4)
        .py(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], line)
        .border_layout()
}

/// Where the code blocks of the note run: a host of its own vault
fn host_link(s: &State, note: &Note) -> El {
    let t = s.theme();
    let mut hosts: Vec<_> = s.data.hosts.iter().filter(|h| h.team_id == note.team_id).collect();
    hosts.sort_by(|a, b| by_name(&a.label, &b.label));
    let mut choices = vec![Choice::new(None, "No host").muted()];
    choices.extend(hosts.iter().map(|h| Choice::new(Some(h.id), &h.label).hint(&h.address)));
    let id = note.id;
    let link = move |s: &mut State, host: Option<i64>, _: &mut Tx| {
        if s.data.note(id).is_none_or(|n| n.host_id == host) {
            return;
        }
        s.link_note(id, host, |s, result, tx| {
            if let Err(e) = result {
                tx.animated();
                s.error(format!("Could not link note: {e}"));
            }
        });
    };
    row()
        .min_w(0.0)
        .max_w(200.0)
        .mr(4.0)
        .items_center()
        .gap(4.0)
        .help("Linked host — code blocks run there, and the note shows in its details")
        .child(lucide(&icons::SERVER, 13.0, 1.5).color(t.text_3))
        .child(select_plain(s, "note-host", choices, &note.host_id, link).label("Linked host").max_w(180.0))
}
