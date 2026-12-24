//! The terminal's right-click menu. While it is open the keyboard belongs to it.

use super::view::screen_key;
use crate::logic::platform::{TERMINAL_COPY, TERMINAL_PASTE};
use crate::logic::shortcuts::keys;
use crate::sessions::Dir;
use crate::state::State;
use crate::theme::{ElTheme, R_LG, R_SM, SM, XS};
use crate::ui::{HOVER, springs};
use rune::{Color, El, Key, KeyEvent, Transition, Tx, col, el, row, text};

pub struct Menu {
    /// Where the pointer was, in the pane
    at: [f32; 2],
    /// There was something to copy
    copy: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Copy,
    Paste,
    SelectAll,
    Split(Dir),
    ClosePane,
}

const MIN_WIDTH: f32 = 176.0;
/// Between an entry and its shortcut
const GAP: f32 = 18.0;
const ITEM: f32 = 12.0 * 1.45 + 12.0;
const LINE: f32 = 9.0;

fn item_key(id: u32, i: usize) -> String {
    format!("term-menu-{id}-{i}")
}

impl State {
    pub(super) fn open_terminal_menu(&mut self, id: u32, at: [f32; 2], tx: &mut Tx) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let copy = p.has_selection();
        p.menu = Some(Menu { at, copy });
        tx.animated();
        // The first entry that can be used, so Shift+F10 users can walk on
        tx.focus_when_shown(item_key(id, if copy { 0 } else { 1 }), true);
    }

    /// `refocus`: the terminal gets the keyboard back
    pub(super) fn close_terminal_menu(&mut self, id: u32, refocus: bool, tx: &mut Tx) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        if p.menu.take().is_some() && refocus {
            tx.focus(screen_key(id), false);
        }
    }

    fn do_in_terminal(&mut self, id: u32, what: Do, tx: &mut Tx) {
        self.close_terminal_menu(id, !matches!(what, Do::Split(_) | Do::ClosePane), tx);
        match what {
            Do::Copy => self.copy_selection(id, tx),
            Do::Paste => self.paste_clipboard(id, tx),
            Do::SelectAll => {
                if let Some(p) = self.terms.panes.get_mut(&id) {
                    p.selection.select_all();
                }
            }
            Do::Split(dir) => self.split_pane(id, dir),
            Do::ClosePane => self.disconnect(id),
        }
    }

    pub(super) fn copy_selection(&mut self, id: u32, tx: &mut Tx) {
        let text = self.terms.selected_text(id);
        if !text.is_empty() {
            self.copy_from_terminal(text, tx);
        }
    }
}

pub fn view(s: &State, id: u32, menu: &Menu, pane: [f32; 2]) -> El {
    let t = s.theme();
    let split = s.sessions.tab(id).is_some_and(|t| t.parent.is_some() || t.split.is_some());
    let shortcut = |name: &str| keys(name, &s.settings);
    // None is a line between groups
    let mut items = vec![
        Some(("Copy", TERMINAL_COPY.to_string(), Do::Copy)),
        Some(("Paste", TERMINAL_PASTE.to_string(), Do::Paste)),
        None,
        Some(("Select All", String::new(), Do::SelectAll)),
        None,
    ];
    if split {
        items.push(Some(("Close pane", shortcut("closeTab"), Do::ClosePane)));
    } else {
        items.push(Some(("Split right", shortcut("splitRight"), Do::Split(Dir::Right))));
        items.push(Some(("Split down", shortcut("splitDown"), Do::Split(Dir::Down))));
    }
    let count = items.iter().flatten().count();
    let first = usize::from(!menu.copy);
    let lines = items.len() - count;
    let height = count as f32 * ITEM + lines as f32 * LINE + 10.0;

    let width = items.iter().flatten().map(|(label, combo, _)| {
        let combo = if combo.is_empty() { 0.0 } else { GAP + rune::text::advance(combo, XS.mono()) };
        rune::text::advance(label, SM) + combo + 30.0
    });
    let width = width.fold(MIN_WIDTH, f32::max).round();

    let mut n = 0;
    let rows = items.into_iter().map(|item| {
        let Some((label, combo, what)) = item else {
            return el().h(1.0).mx(6.0).my(4.0).fill(t.border);
        };
        let i = n;
        n += 1;
        let off = what == Do::Copy && !menu.copy;
        let ink = if off { t.text_3 } else { t.text_1 };
        let mut line = row()
            .key(item_key(id, i))
            .items_center()
            .justify_between()
            .gap(GAP)
            .w_full()
            .px(10.0)
            .py(6.0)
            .radius(R_SM)
            .role("menuitem")
            .label(label)
            .focusable(true)
            .no_focus_ring()
            .child(text(label).font(SM).color(ink));
        if !combo.is_empty() {
            line = line.child(text(combo).font(XS.mono()).color(t.text_3));
        }
        if off {
            return line.disabled(true).opacity(0.55);
        }
        line.fill(Color::TRANSPARENT)
            .hover_fill(t.bg_hover)
            .focus_fill(t.bg_hover)
            .hover_motion(HOVER, HOVER)
            .on_press(move |s: &mut State, tx: &mut Tx| s.do_in_terminal(id, what, tx))
    });

    col()
        .key(format!("term-menu-{id}"))
        .absolute(
            menu.at[0].min(pane[0] - width - 8.0).max(0.0),
            menu.at[1].min(pane[1] - height - 8.0).max(0.0),
        )
        .min_w(MIN_WIDTH)
        .padding(4.0)
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_strong)
        .border_layout()
        .elevation(t.shadow_pop)
        .role("menu")
        .label("Terminal clipboard")
        .origin(0.0, 0.0)
        .animated_changes()
        .transition(Transition::scale(0.96).combined(Transition::opacity()).springs(springs(0.1, 0.01)))
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            let at = (0..count).find(|i| tx.focused() == Some(item_key(id, *i).as_str()));
            match e.key {
                Key::Escape | Key::Tab => s.close_terminal_menu(id, true, tx),
                Key::Down | Key::Up => {
                    let on = count - first;
                    let next = match at.map(|i| i - first) {
                        Some(i) if e.key == Key::Down => (i + 1) % on,
                        Some(i) => (i + on - 1) % on,
                        None if e.key == Key::Down => 0,
                        None => on - 1,
                    };
                    tx.focus(item_key(id, first + next), true);
                }
                // These press the entry they are on
                Key::Enter => return at.is_none(),
                Key::Text(ref c) if c == " " => return at.is_none(),
                _ => {}
            }
            true
        })
        .modal_tx(true, move |s: &mut State, tx: &mut Tx| s.close_terminal_menu(id, false, tx))
        .modal_secondary_repost(true)
        .children(rows)
}
