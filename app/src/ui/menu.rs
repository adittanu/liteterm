//! Context menus, at the pointer or under a button.

use super::{HOVER, InkExt, lucide};
use crate::icons::{self, Lucide};
use crate::state::{Act, State, act};
use crate::theme::{BASE, ElTheme, R_MD, R_SM};
use rune::{
    Color, Cx, El, FieldMenuRequest, Key, KeyEvent, PointerButton, PointerEvent, PointerPress, PopupEntry, Spring,
    SpringPair, Transition, Tx, col, el, row, text,
};

pub struct Item {
    pub label: String,
    pub icon: Option<&'static Lucide>,
    pub danger: bool,
    pub disabled: bool,
    /// A choice among several: the one in use has a check
    pub checked: Option<bool>,
    pub action: Act,
}
impl Item {
    pub fn new(label: impl Into<String>, icon: &'static Lucide, action: impl Fn(&mut State, &mut Tx) + 'static) -> Item {
        Item { label: label.into(), icon: Some(icon), danger: false, disabled: false, checked: None, action: act(action) }
    }
    pub fn plain(label: impl Into<String>, action: impl Fn(&mut State, &mut Tx) + 'static) -> Item {
        Item { label: label.into(), icon: None, danger: false, disabled: false, checked: None, action: act(action) }
    }
    pub fn danger(mut self) -> Item {
        self.danger = true;
        self
    }
    pub fn disabled(mut self, off: bool) -> Item {
        self.disabled = off;
        self
    }
    pub fn checked(mut self, on: bool) -> Item {
        self.checked = Some(on);
        self
    }
}

/// Where a menu opens
pub enum At {
    Point(f32, f32),
    /// Below the control with this key, at its left or right end
    Under(String, bool),
}
impl At {
    /// Where the pointer pressed the control with this key, or under it when
    /// the keyboard did
    pub fn pressed(tx: &Tx, key: impl Into<String>) -> At {
        tx.press_point().map_or_else(|| At::Under(key.into(), false), |p| At::Point(p.x, p.y))
    }
}
impl From<PointerPress> for At {
    fn from(p: PointerPress) -> At {
        At::Point(p.x, p.y)
    }
}

pub struct Menu {
    at: At,
    items: Vec<Item>,
    /// The item the arrow keys are on
    active: Option<usize>,
    of_field: bool,
}

impl State {
    pub fn open_menu(&mut self, at: At, items: Vec<Item>, tx: &mut Tx) {
        tx.animated();
        self.ui.menu = Some(Menu { at, items, active: None, of_field: false });
    }

    /// A text field shows its menu. It has no keyboard meanwhile, but nobody
    /// left it: what a field does then must wait.
    pub fn in_field_menu(&self) -> bool {
        self.ui.menu.as_ref().is_some_and(|m| m.of_field)
    }
}

/// Cut, copy and paste in a text field, where the system has no menu for it (Linux)
pub fn for_field(s: &mut State, ask: FieldMenuRequest, tx: &mut Tx) {
    let items = ask.menu().entries().iter().filter_map(|entry| match entry {
        PopupEntry::Item(item) => {
            let id = item.id().to_string();
            let pick = move |_: &mut State, tx: &mut Tx| tx.resolve_field_menu(Some(&id));
            Some(Item::plain(item.title.clone(), pick).disabled(!item.is_enabled()))
        }
        _ => None,
    });
    tx.animated();
    s.ui.menu = Some(Menu { at: ask.point().into(), items: items.collect(), active: None, of_field: true });
}

fn close(s: &mut State, tx: &mut Tx) {
    s.ui.menu = None;
    tx.resolve_field_menu(None);
}

fn choose(s: &mut State, i: usize, tx: &mut Tx) {
    let Some(action) = s.ui.menu.take().and_then(|m| m.items.get(i).map(|item| item.action.clone())) else { return };
    action(s, tx);
}

/// The arrow keys and Enter act on the menu, wherever the keyboard is; what it
/// has no use for goes there
fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(menu) = &mut s.ui.menu else { return false };
    let on: Vec<usize> = (0..menu.items.len()).filter(|&i| !menu.items[i].disabled).collect();
    let at = menu.active.and_then(|a| on.iter().position(|&i| i == a));
    let last = on.len().saturating_sub(1);
    let next = match (&e.key, at) {
        (Key::Escape, _) => {
            close(s, tx);
            return true;
        }
        (Key::Enter, Some(at)) => {
            choose(s, on[at], tx);
            return true;
        }
        (Key::Down, None) | (Key::Home, _) => 0,
        (Key::Up, None) | (Key::End, _) => last,
        (Key::Down, Some(at)) => (at + 1) % on.len(),
        (Key::Up, Some(at)) => (at + last) % on.len(),
        _ => return false,
    };
    menu.active = on.get(next).copied();
    true
}

pub fn layer(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let menu = s.ui.menu.as_ref()?;
    let t = s.theme();
    let (w, h) = cx.window_size();
    let (x, y) = match &menu.at {
        At::Point(x, y) => (*x, *y),
        At::Under(key, right) => {
            let [x, y, w, h] = cx.layout(key).unwrap_or_default();
            (if *right { x + w - 200.0 } else { x }, y + h + 6.0)
        }
    };
    let left = x.min(w - 210.0);
    let top = y.min((h - 48.0 - menu.items.len() as f32 * 32.0).max(10.0));

    let items = menu.items.iter().enumerate().map(|(i, item)| {
        let ink = if item.danger { t.danger } else { t.text_1 };
        let mut row = row()
            .key(i.to_string())
            .items_center()
            .gap(9.0)
            .w_full()
            .px(10.0)
            .py(6.0)
            .radius(R_SM)
            .role(if item.checked.is_some() { "menuitemradio" } else { "menuitem" })
            .label(item.label.clone())
            .focusable(menu.of_field);
        if let Some(icon) = item.icon {
            row = row.child(lucide(icon, 14.0, 1.5).ink(ink));
        }
        row = row.child(text(item.label.clone()).font(BASE).ink(ink));
        if item.checked == Some(true) {
            row = row.child(el().grow(1.0)).child(lucide(&icons::CHECK, 13.0, 2.0).color(t.accent));
        }
        if item.disabled {
            return row.disabled(true).opacity(0.45);
        }
        let lit = if item.danger { t.danger_bg } else { t.bg_hover };
        row.fill(if menu.active == Some(i) { lit } else { Color::TRANSPARENT })
            .hover_fill(lit)
            .hover_motion(HOVER, HOVER)
            .on_press(move |s: &mut State, tx: &mut Tx| choose(s, i, tx))
    });

    let list = col()
        .key("menu")
        .absolute(left, top)
        .min_w(180.0)
        .padding(5.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .elevation(t.shadow_pop)
        .role("menu")
        .origin(0.0, 0.0)
        .animated_changes()
        .transition(
            Transition::scale(0.97)
                .combined(Transition::opacity())
                .springs(SpringPair::new(Spring::new(0.12, 0.0), Spring::NONE)),
        )
        .children(items);
    Some(if menu.of_field {
        list.modal_tx(true, close)
    } else {
        // Not a modal: a click beside it closes it and does what it does there
        list.modal_exempt(true).key_layer(on_key).on_any_press(|s: &mut State, _: PointerButton, p: PointerEvent, tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h {
                close(s, tx);
            }
        })
    })
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::{Key, PopupItem, PopupMenu};

    #[test]
    fn a_text_field_has_a_menu_of_its_own() {
        let mut ui = Ui::new(|_| {});
        let ask = || {
            let items = [PopupItem::new("cut", "Cut").enabled(false), PopupItem::new("paste", "Paste")];
            FieldMenuRequest::new(None, String::new(), PointerPress { x: 400.0, y: 300.0 }, PopupMenu::new().items(items))
        };
        ui.0.update(|s, tx| for_field(s, ask(), tx));
        ui.settle();
        assert!(ui.sees("Cut"));
        ui.click("Cut");
        assert!(ui.s().ui.menu.is_some(), "nothing is selected: Cut does nothing");
        ui.click("Paste");
        assert!(ui.s().ui.menu.is_none());
        ui.0.update(|s, tx| for_field(s, ask(), tx));
        ui.settle();
        ui.key(Key::Escape);
        assert!(ui.s().ui.menu.is_none());
    }

    /// Right-click a host's card on the hosts page
    fn over_host(ui: &mut Ui, id: i64) {
        let card = format!("host-{id}");
        let [x, y, w, h] = ui.0.elements().iter().find(|e| e.key.as_deref() == Some(&*card)).expect("a card").rect;
        ui.0.pointer_move(x + w / 2.0, y + h / 2.0);
        ui.0.secondary_down(x + w / 2.0, y + h / 2.0);
        ui.0.secondary_up(x + w / 2.0, y + h / 2.0);
        ui.settle();
    }

    #[test]
    fn a_click_beside_a_menu_closes_it_and_does_what_it_does_there() {
        let mut ui = Ui::new(|_| {});
        over_host(&mut ui, 2);
        assert!(ui.sees("Copy SSH command"));
        ui.click("Snippets");
        assert!(ui.s().ui.menu.is_none() && ui.s().ui.view == crate::state::View::Snippets);
        ui.click("Hosts");
        over_host(&mut ui, 2);
        let place = |ui: &Ui| match ui.s().ui.menu.as_ref().map(|m| &m.at) {
            Some(At::Point(x, _)) => Some(*x),
            _ => None,
        };
        let before = place(&ui);
        over_host(&mut ui, 3);
        assert!(before.is_some() && place(&ui).is_some() && place(&ui) != before);
    }

    #[test]
    fn the_keys_belong_to_a_menu_over_a_dialog() {
        let mut ui = Ui::new(|s| s.confirm("Sure?", "", "Do it", true, |s, _| s.info("did it")));
        let open = |ui: &mut Ui| {
            ui.0.update(|s, tx| {
                let say = |what: &'static str| Item::plain(what, move |s: &mut State, _: &mut Tx| s.info(what));
                s.open_menu(At::Point(500.0, 300.0), vec![say("One"), say("Two")], tx);
            });
            ui.settle();
        };
        open(&mut ui);
        ui.key(Key::Escape);
        assert!(ui.s().ui.menu.is_none() && ui.s().ui.confirm.is_some());
        open(&mut ui);
        ui.key(Key::Down);
        ui.key(Key::Down);
        ui.key(Key::Enter);
        let said = |ui: &Ui| ui.s().ui.toasts.last().map(|t| t.message.clone());
        assert!(ui.s().ui.confirm.is_some() && said(&ui).as_deref() == Some("Two"));
        // A message stays in reach over a dialog too
        ui.click("Dismiss");
        assert!(ui.s().ui.toasts.is_empty() && ui.s().ui.confirm.is_some());
        open(&mut ui);
        ui.click("Do it");
        assert!(ui.s().ui.confirm.is_none() && said(&ui).as_deref() == Some("did it"));
    }
}
