//! `SearchSelect`: a dropdown whose list can be searched. The open one lives
//! in `State::ui`, so it draws above everything.

use super::form::field_on;
use super::{HOVER, InkExt, PRESS, lucide, pv, scroll};
use crate::icons;
use crate::state::State;
use crate::theme::{BASE, ElTheme, MD, R_MD, R_SM, SM, XS};
use rune::{
    Align, Color, Cx, El, Key, KeyEvent, PointerButton, PointerEvent, Side, Spring, SpringPair, TextEdit, TextStyle,
    Transition, Tx, col, el, row, text, text_input,
};
use std::rc::Rc;

/// One entry, and the value it stands for
#[derive(Clone)]
pub struct Choice<T> {
    pub value: T,
    pub label: String,
    /// Shown at the right in mono, and searched too
    pub hint: String,
    /// The "No group" kind of entry
    pub muted: bool,
}
impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<String>) -> Choice<T> {
        Choice { value, label: label.into(), hint: String::new(), muted: false }
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Choice<T> {
        self.hint = hint.into();
        self
    }
    pub fn muted(mut self) -> Choice<T> {
        self.muted = true;
        self
    }
}

struct Entry {
    label: String,
    hint: String,
    muted: bool,
}

type Pick = Rc<dyn Fn(&mut State, usize, &mut Tx)>;

pub struct Select {
    /// The trigger's key
    key: String,
    entries: Vec<Entry>,
    selected: Option<usize>,
    query: TextEdit,
    active: usize,
    searchable: bool,
    /// The last press was in the list
    pressed: bool,
    pick: Pick,
}
impl Select {
    fn shown(&self) -> Vec<usize> {
        let q = self.query.text.trim().to_lowercase();
        let hit = |e: &Entry| q.is_empty() || e.label.to_lowercase().contains(&q) || e.hint.to_lowercase().contains(&q);
        (0..self.entries.len()).filter(|&i| hit(&self.entries[i])).collect()
    }
}

/// The control under its label, which opens the list too, as `<label for>`
/// does. `key` must be its own among everything on screen.
pub fn select_field<T: Clone + PartialEq + 'static>(
    s: &State,
    label: &str,
    key: &str,
    choices: Vec<Choice<T>>,
    value: &T,
    pick: impl Fn(&mut State, T, &mut Tx) + 'static,
) -> El {
    let (list, toggle) = build(s, key, choices, value, false, MD, pick);
    field_on(s.theme(), label, move |s, tx| toggle(s, tx), list.w_full().label(label.to_string()))
}

/// In the base size and a little lower, for a toolbar
pub fn select_small<T: Clone + PartialEq + 'static>(
    s: &State,
    key: &str,
    choices: Vec<Choice<T>>,
    value: &T,
    pick: impl Fn(&mut State, T, &mut Tx) + 'static,
) -> El {
    build(s, key, choices, value, false, BASE, pick).0.py(5.0)
}

/// The toolbar size without a frame, in the text font
pub fn select_plain<T: Clone + PartialEq + 'static>(
    s: &State,
    key: &str,
    choices: Vec<Choice<T>>,
    value: &T,
    pick: impl Fn(&mut State, T, &mut Tx) + 'static,
) -> El {
    let t = s.theme();
    let (el, _) = build(s, key, choices, value, true, SM, pick);
    el.border(1.0, Color::TRANSPARENT).hover_border(Color::TRANSPARENT).fill(Color::TRANSPARENT).hover_fill(t.bg_hover)
}

/// The control, and what a press on it does
fn build<T: Clone + PartialEq + 'static>(
    s: &State,
    key: &str,
    choices: Vec<Choice<T>>,
    value: &T,
    compact: bool,
    font: TextStyle,
    pick: impl Fn(&mut State, T, &mut Tx) + 'static,
) -> (El, impl Fn(&mut State, &mut Tx) + 'static) {
    let t = s.theme();
    let selected = choices.iter().position(|c| c.value == *value);
    let open = s.ui.select.as_ref().is_some_and(|o| o.key == key);
    let shown = selected.map(|i| &choices[i]);
    let label = shown.map_or("Select…", |c| &c.label).to_string();
    let muted = shown.is_some_and(|c| c.muted);

    let choices = Rc::new(choices);
    let pick = Rc::new(pick);
    let id = key.to_string();
    let toggle = move |s: &mut State, tx: &mut Tx| {
        if s.ui.select.as_ref().is_some_and(|o| o.key == id) {
            return close(s, tx);
        }
        let entries: Vec<Entry> = choices
            .iter()
            .map(|c| Entry { label: c.label.clone(), hint: c.hint.clone(), muted: c.muted })
            .collect();
        let (values, pick) = (choices.clone(), pick.clone());
        let searchable = entries.len() > 7;
        s.ui.select = Some(Select {
            key: id.clone(),
            active: selected.unwrap_or(0),
            entries,
            selected,
            query: TextEdit::new(""),
            searchable,
            pressed: false,
            pick: Rc::new(move |s, i, tx| pick(s, values[i].value.clone(), tx)),
        });
        tx.animated();
        tx.focus_when_shown(if searchable { "select-query" } else { "select-pop" }, false);
        tx.scroll_into_view(item_key(selected.unwrap_or(0)));
    };
    let open_by_arrow = {
        let toggle = toggle.clone();
        move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            let arrow = matches!(e.key, Key::Down | Key::Up);
            if arrow {
                toggle(s, tx);
            }
            arrow
        }
    };

    let trigger = row()
        .key(key.to_string())
        .items_center()
        .justify_between()
        .gap(8.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, if open { t.accent } else { t.border })
        .border_layout()
        .focus_border(t.accent)
        .focus_ring(3.0, 0.0, t.accent_bg)
        .hover_motion(HOVER, HOVER)
        .press_scale(0.98)
        .press_motion(PRESS, PRESS)
        .role("combobox")
        .label(label.clone())
        .focusable(true)
        .on_press(toggle.clone())
        .on_key(open_by_arrow)
        .child(pv(s, &label, font, if muted { t.text_3 } else { t.text_1 }).grow(1.0))
        .child(
            lucide(&icons::CHEVRON_DOWN, 14.0, 1.5)
                .color(t.text_3)
                .rotate(if open { std::f32::consts::PI } else { 0.0 })
                .animated_changes()
                .motion(Spring::new(0.15, 0.0)),
        );
    let trigger = if open {
        // A press beside the list closes it and does what it does there. One
        // on the control is left to the control. The list hears it first.
        trigger.outline(3.0, 0.0, t.accent_bg).on_any_press(|s: &mut State, _: PointerButton, p: PointerEvent, _| {
            if !within(p) && s.ui.select.as_ref().is_some_and(|open| !open.pressed) {
                s.ui.select = None;
            }
        })
    } else {
        trigger.hover_border(t.border_strong)
    };
    (if compact { trigger.pt(5.0).pb(5.0).pr(7.0).pl(9.0) } else { trigger.px(10.0).py(7.0) }, toggle)
}

fn within(p: PointerEvent) -> bool {
    (0.0..=p.w).contains(&p.x) && (0.0..=p.h).contains(&p.y)
}

fn item_key(i: usize) -> String {
    format!("select-{i}")
}

fn close(s: &mut State, tx: &mut Tx) {
    if let Some(open) = s.ui.select.take() {
        tx.focus(open.key, false);
    }
}

/// `keyboard`: the control shows that it has the focus again, `:focus-visible`
fn choose(s: &mut State, i: usize, keyboard: bool, tx: &mut Tx) {
    let Some(open) = s.ui.select.take() else { return };
    tx.focus(open.key.clone(), keyboard);
    (open.pick)(s, i, tx);
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(open) = &mut s.ui.select else { return false };
    let shown = open.shown();
    let step = match e.key {
        Key::Down => 1,
        Key::Up => shown.len().max(1) - 1,
        Key::Enter => {
            if let Some(&i) = shown.get(open.active) {
                choose(s, i, true, tx);
            }
            return true;
        }
        Key::Escape => {
            let key = open.key.clone();
            close(s, tx);
            tx.focus(key, true);
            return true;
        }
        // There is nothing else in the list to go to
        Key::Tab => return true,
        _ => return false,
    };
    if !shown.is_empty() {
        open.active = (open.active + step) % shown.len();
        tx.instant();
        tx.scroll_into_view(item_key(shown[open.active]));
    }
    true
}

/// The open list, anchored to its trigger
pub fn layer(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let open = s.ui.select.as_ref()?;
    let t = s.theme();
    let width = cx.layout(&open.key).map_or(180.0, |r| r[2]);
    let shown = open.shown();

    let mut pop = col()
        .key("select-pop")
        .anchored(open.key.clone(), Side::Bottom, Align::Start, 6.0)
        .min_w(width)
        .padding(5.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .elevation(t.shadow_pop)
        .animated_changes()
        .transition(
            Transition::scale(0.97)
                .combined(Transition::opacity())
                .springs(SpringPair::new(Spring::new(0.18, 0.0), Spring::NONE)),
        )
        .focusable(true)
        .focus_ring(0.0, 0.0, Color::TRANSPARENT)
        .key_layer(on_key)
        .on_any_press(|s: &mut State, _: PointerButton, p: PointerEvent, _| {
            if let Some(open) = &mut s.ui.select {
                open.pressed = within(p);
            }
        });

    if open.searchable {
        let query = text_input(&open.query, BASE)
            .key("select-query")
            .single_line()
            .grow(1.0)
            // What Chrome gives an <input>
            .px(2.0)
            .py(1.0)
            .placeholder("Search…", t.text_4)
            .color(t.text_1)
            .caret(t.text_1, t.accent_bg_hover)
            .label("Search options")
            .on_edit(|s: &mut State| match &mut s.ui.select {
                Some(open) => &mut open.query,
                None => &mut s.ui.spare_edit,
            })
            .on_input_key(on_key)
            .on_input_change(|s: &mut State, _| {
                if let Some(open) = &mut s.ui.select {
                    open.active = 0;
                }
            });
        pop = pop.child(
            row()
                .items_center()
                .gap(7.0)
                .px(10.0)
                .py(7.0)
                .mx(-5.0)
                .mt(-5.0)
                .mb(5.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .border_layout()
                .child(lucide(&icons::SEARCH, 13.0, 1.5).color(t.text_3))
                .child(query),
        );
    }

    let mut list = col().gap(1.0).max_h(264.0).role("listbox");
    if shown.is_empty() {
        let none = format!("No matches for “{}”", open.query.text.trim());
        list = list.child(text(none).font(SM).color(t.text_4).align(Align::Center).px(8.0).py(12.0));
    }
    for (n, &i) in shown.iter().enumerate() {
        let e = &open.entries[i];
        let (active, selected) = (n == open.active, open.selected == Some(i));
        let mut item = row()
            .key(item_key(i))
            .items_center()
            .gap(10.0)
            .w_full()
            .px(8.0)
            .py(6.0)
            .radius(R_SM)
            .fill(if active { t.bg_hover } else { Color::TRANSPARENT })
            .role("option")
            .label(e.label.clone())
            .on_hover_change(move |s: &mut State, on, tx| {
                if on && let Some(open) = &mut s.ui.select {
                    tx.instant();
                    open.active = n;
                }
            })
            .on_press(move |s: &mut State, tx: &mut Tx| choose(s, i, false, tx))
            .child(pv(s, &e.label, BASE, if e.muted { t.text_3 } else { t.text_1 }).grow(1.0));
        if !e.hint.is_empty() {
            item = item.child(pv(s, &e.hint, XS.mono(), t.text_3).max_w(width * 0.4));
        }
        let check = lucide(&icons::CHECK, 13.0, 2.0).ink(t.accent).opacity(if selected { 1.0 } else { 0.0 });
        list = list.child(item.child(el().w(14.0).child(check)));
    }
    Some(pop.child(scroll(t, "select-list", list)))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use crate::state::View;
    use crate::testing::Ui;
    use rune::Key;

    #[test]
    fn a_tap_picks_with_no_pointer_over_the_list_before() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        ui.click("New credential");
        ui.click("Private key");
        ui.click("Vault");
        let all = ui.0.elements();
        let [x, y, w, h] = all.iter().rfind(|e| e.label.as_deref() == Some("Nusantara Ops")).expect("an item").rect;
        ui.0.pointer_down(x + w / 2.0, y + h / 2.0);
        ui.0.pointer_up(x + w / 2.0, y + h / 2.0);
        ui.settle();
        assert!(ui.s().ui.select.is_none() && ui.sees("so everyone in the team can sign in"));
    }

    #[test]
    fn a_list_in_a_dialog_closes_alone_and_lets_clicks_through() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        ui.click("New credential");
        ui.click("Private key");
        let state = |ui: &Ui| (ui.s().ui.select.is_some(), ui.s().dialogs.credential.is_some());
        let focused = |ui: &Ui| ui.0.elements().iter().find(|e| e.focused).and_then(|e| e.label.clone());
        ui.click("Vault");
        assert_eq!(state(&ui), (true, true));
        ui.key(Key::Escape);
        assert_eq!((state(&ui), focused(&ui).as_deref()), ((false, true), Some("Vault")));
        ui.click("Vault");
        ui.click("Name");
        assert_eq!((state(&ui), focused(&ui).as_deref()), ((false, true), Some("Name")));
        ui.click("Vault");
        ui.click("Close dialog");
        assert_eq!(state(&ui), (false, false));
    }
}
