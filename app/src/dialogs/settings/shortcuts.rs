//! Settings, the keyboard shortcuts: press one to record another.

use super::row_text;
use crate::icons;
use crate::logic::shortcuts::{
    GROUPS, SHORTCUTS, Shortcut, combo_for, combo_parts, combo_text, default_for, is_default, key_label, recorded,
};
use crate::state::State;
use crate::theme::{R_SM, SM, StyleExt, Theme, XS};
use crate::ui::form::field_label;
use crate::ui::{HOVER, InkExt, icon_button};
use rune::{Color, El, Key, KeyEvent, Tx, col, el, row, text};

/// The next combo pressed becomes this action's
pub struct Recording {
    id: &'static str,
    error: Option<String>,
}

/// While a combo is recorded every key is for it, before the app or a text
/// field hears of it
pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(d) = &mut s.dialogs.settings else { return false };
    let Some(r) = &mut d.recording else { return false };
    if e.key == Key::Escape {
        d.recording = None;
        return true;
    }
    let combo = match recorded(e, tx.physical_key()) {
        None => return true,
        Some(Err(why)) => {
            r.error = Some(why.into());
            return true;
        }
        Some(Ok(combo)) => combo,
    };
    let id = r.id;
    if let Some(other) = SHORTCUTS.iter().find(|o| o.id != id && combo_for(o.id, &s.settings) == combo) {
        r.error = Some(format!("Already used by “{}”", other.label));
        return true;
    }
    d.recording = None;
    s.update_settings(|all| {
        all.keybindings.insert(id.into(), combo);
    });
    true
}

fn record(s: &mut State, id: &'static str) {
    let Some(d) = &mut s.dialogs.settings else { return };
    let again = d.recording.as_ref().is_some_and(|r| r.id == id);
    d.recording = (!again).then_some(Recording { id, error: None });
}

pub fn view(s: &State, recording: Option<&Recording>) -> El {
    let t = s.theme();
    let mut head = row().w_full().items_center().justify_between().mb(12.0).child(field_label(t, "Keyboard shortcuts"));
    if SHORTCUTS.iter().any(|o| !is_default(o.id, &s.settings)) {
        head = head.child(
            row()
                .px(8.0)
                .py(4.0)
                .radius(R_SM)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.bg_hover)
                .hover_group_pointer()
                .hover_motion(HOVER, HOVER)
                .role("button")
                .label("Reset all")
                .focusable(true)
                .on_press(|s: &mut State, _: &mut Tx| s.update_settings(|all| all.keybindings.clear()))
                .child(text("Reset all").font(XS.w(500.0)).ink((t.text_3, t.text_1))),
        );
    }
    let groups = GROUPS.map(|group| {
        let label = text(group.to_uppercase()).font(XS.w(600.0).tracking(0.44)).color(t.text_4);
        let rows = SHORTCUTS.iter().filter(|o| o.group == group).enumerate().map(|(i, o)| {
            let r = line(s, o, recording.filter(|r| r.id == o.id));
            if i > 0 { r.border_sides([1.0, 0.0, 0.0, 0.0], t.border).border_layout() } else { r }
        });
        col().w_full().child(row().px(2.0).pb(6.0).child(label)).children(rows)
    });
    col().child(head).child(col().w_full().gap(16.0).children(groups))
}

fn line(s: &State, o: &'static Shortcut, recording: Option<&Recording>) -> El {
    let t = s.theme();
    let own = !is_default(o.id, &s.settings);
    let words = if own {
        let was = format!("Default: {}", combo_text(&default_for(o.id)));
        row_text(t, o.label, text(was).font(XS).color(t.text_3))
    } else {
        text(o.label).font(SM.w(500.0)).color(t.text_1).shrink()
    };
    let mut r = row()
        .key(o.id)
        .w_full()
        .items_center()
        .gap(12.0)
        .px(2.0)
        .py(7.0)
        .child(words)
        .child(rune::spacer())
        .child(keys(s, o, recording).key("keys"));
    if own {
        let id = o.id;
        r = r.child(
            icon_button(
                t,
                &icons::ROTATE_CCW,
                12.0,
                1.5,
                format!("Reset {} to default", o.label),
                (t.text_4, t.text_1).into(),
                t.bg_hover,
            )
            .key("reset")
            .size(24.0, 24.0)
            .press_scale(1.0)
            .help("Reset to default")
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.update_settings(|all| {
                    all.keybindings.remove(id);
                });
            }),
        );
    }
    r
}

/// `.kb-key`: the keys of an action, or that new ones are awaited
fn keys(s: &State, o: &'static Shortcut, recording: Option<&Recording>) -> El {
    let t = s.theme();
    let b = row()
        .items_center()
        .gap(5.0)
        .min_h(28.0)
        .px(9.0)
        .py(4.0)
        .radius(R_SM)
        .border_layout()
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(format!("Change shortcut for {}", o.label))
        .focusable(true)
        .on_press(move |s: &mut State, _: &mut Tx| record(s, o.id));
    if let Some(r) = recording {
        let (edge, ink) = if r.error.is_some() { (t.danger, t.danger) } else { (t.accent, t.text_2) };
        let hint = r.error.as_deref().unwrap_or("Press keys — Esc to cancel").to_string();
        return b
            .justify_center()
            .min_w(180.0)
            .border(1.0, edge)
            .border_dash(3.0, 2.0)
            .fill(t.accent_bg)
            .child(text(hint).font(XS).color(ink));
    }
    let combo = combo_for(o.id, &s.settings);
    b.justify_end()
        .min_w(128.0)
        .border(1.0, t.border)
        .hover_border(t.border_strong)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .children(combo_parts(&combo).into_iter().map(|part| keycap(t, key_label(part))))
}

fn keycap(t: &Theme, label: &str) -> El {
    el().min_w(18.0)
        .px(6.0)
        .py(1.0)
        .radius(5.0)
        .fill(t.bg_hover)
        .border_sides([1.0, 1.0, 2.0, 1.0], t.border)
        .border_layout()
        .items_center()
        .child(text(label.to_string()).font(XS.w(500.0)).color(t.text_1))
}
