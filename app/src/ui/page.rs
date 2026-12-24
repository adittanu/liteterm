//! `page.css`: the parts every list page is made of.

use super::{HOVER, InkExt, Tone, lucide, scroll, shadowed};
use crate::icons::{self, Lucide};
use crate::state::State;
use crate::theme::{R_LG, R_MD, SM, StyleExt, Theme, XS, fade, heading};
use rune::{Align, Color, El, TextStyle, col, el, row, text};

/// `.page`
pub fn page() -> El {
    col().w_full().h_full().min_h(0.0)
}

pub const TITLE: TextStyle = heading(22.0, 650.0);
pub const COUNT: TextStyle = TextStyle::new(14.0, 500.0).lh(16.1).features("'tnum' 1");

/// `.page-title` with its `.page-count`
pub fn title(t: &Theme, label: &str, count: usize) -> El {
    let mut b = row().items_baseline().gap(8.0).child(text(label.to_string()).font(TITLE).color(t.text_1));
    if count > 0 {
        b = b.child(text(count.to_string()).font(COUNT).color(t.text_4));
    }
    b
}

/// `.page-header`: where am I, what can I do
pub fn header(t: &Theme, label: &str, count: usize, sub: Option<&str>, actions: Vec<El>) -> El {
    let mut left = col().shrink().gap(3.0).child(title(t, label, count));
    if let Some(sub) = sub {
        // 64ch of 12 points
        left = left.child(text(sub.to_string()).font(SM).color(t.text_3).wrap().max_w(64.0 * 6.75));
    }
    row()
        .w_full()
        .items_start()
        .justify_between()
        .gap(16.0)
        .px(24.0)
        .pt(24.0)
        .pb(12.0)
        .child(left)
        .child(row().items_center().gap(8.0).children(actions))
}

/// `.page-toolbar`
pub fn toolbar(children: Vec<El>) -> El {
    row().w_full().items_center().gap(8.0).px(24.0).pb(12.0).children(children)
}

/// `.page-scroll`
pub fn page_scroll(t: &Theme, key: &str, content: El) -> El {
    scroll(t, key, col().w_full().grow(1.0).min_h(0.0).pt(4.0).px(24.0).pb(32.0).child(content.w_full()))
}

/// `.inset-list`: one surface, its rows divided by hairlines that start
/// `inset` points in, past the leading column
pub fn inset_list(t: &Theme, inset: f32, rows: impl IntoIterator<Item = El>) -> El {
    let rows = rows.into_iter().enumerate().map(|(i, r)| {
        if i == 0 {
            return r;
        }
        r.child(el().pin(Some(inset), Some(0.0), Some(0.0), None).h(1.0).fill(t.border))
    });
    let list = col()
        .w_full()
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .clip_rounded(R_LG)
        .children(rows);
    shadowed(R_LG, t.shadow_1, list)
}

/// `.list-row`
pub fn list_row(t: &Theme) -> El {
    row()
        .w_full()
        .items_center()
        .gap(12.0)
        .min_h(52.0)
        .px(14.0)
        .py(10.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(fade(t.bg_hover, 0.7))
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
}

/// `.row-tile`
pub fn row_tile(t: &Theme, tone: Tone, icon: &'static Lucide, size: f32, stroke: f32) -> El {
    let (bg, fg) = tone.colors(t);
    row()
        .size(32.0, 32.0)
        .items_center()
        .justify_center()
        .radius(R_MD)
        .fill(bg)
        .child(lucide(icon, size, stroke).color(fg))
}

/// `.row-main`: a title over its details
pub fn row_main(title: El, sub: El) -> El {
    col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(sub)
}
pub const ROW_TITLE: TextStyle = crate::theme::type_(13.0, 600.0);

/// `.row-actions`: shown while the row is hovered or something in it has
/// the keyboard
pub fn row_actions(buttons: impl IntoIterator<Item = El>) -> El {
    row().items_center().gap(2.0).group_opacity(0.0, 1.0).children(buttons)
}

/// `.list-row:focus-within .row-actions`: the actions of the row `key` also
/// stay after a click on one of them, until the focus goes elsewhere. The row
/// tells with [`knows_focus`], for `group_focus_within` follows only the
/// keyboard.
pub fn stay_with_focus(s: &State, actions: El, key: &str) -> El {
    let focused = s.ui.focus_row.as_deref() == Some(key);
    actions.group_opacity(if focused { 1.0 } else { 0.0 }, 1.0).group_focus_within(key)
}

/// The row of [`stay_with_focus`], keyed `key`
pub fn knows_focus(row: El, key: String) -> El {
    row.key(key.clone()).on_focus_within_change(move |s: &mut State, on, _| {
        if on {
            s.ui.focus_row = Some(key.clone());
        } else if s.ui.focus_row.as_ref() == Some(&key) {
            s.ui.focus_row = None;
        }
    })
}

/// `.empty-hero`
pub fn empty_hero(t: &Theme, icon: &'static Lucide, title: &str, sub: &str, actions: Vec<El>) -> El {
    empty_hero_with(t, icon, title, text(sub.to_string()), actions)
}
/// [`empty_hero`] with some of its text styled
pub fn empty_hero_with(t: &Theme, icon: &'static Lucide, title: &str, sub: El, actions: Vec<El>) -> El {
    let tile = row()
        .size(48.0, 48.0)
        .mb(8.0)
        .items_center()
        .justify_center()
        .radius(14.0)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .child(lucide(icon, 22.0, 1.5).color(t.text_3));
    let mut b = col()
        .w_full()
        .items_center()
        .gap(8.0)
        .px(24.0)
        .py(48.0)
        .child(tile)
        .child(text(title.to_string()).font(HERO_TITLE).color(t.text_1))
        .child(sub.font(SM).color(t.text_3).align(Align::Center).wrap().max_w(46.0 * 6.75));
    if !actions.is_empty() {
        b = b.child(row().gap(8.0).mt(12.0).children(actions));
    }
    b
}
pub const HERO_TITLE: TextStyle = TextStyle::new(17.0, 600.0).lh(24.65).tracking(-0.34);

/// `.no-results`
pub fn no_results(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(SM).color(t.text_4).align(Align::Center).wrap().w_full().px(16.0).py(32.0)
}

/// `.section-label`: tiny capitals
pub fn section_label(t: &Theme, label: &str) -> El {
    text(label.to_uppercase()).font(XS.w(600.0).tracking(0.44)).color(t.text_3)
}

/// `.list-foot`
pub fn list_foot(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(XS).color(t.text_4).align(Align::Center).wrap().w_full().mt(12.0)
}

/// `VaultChip`: marks an item that lives in a team vault
pub fn vault_chip(s: &State, team: Option<&str>) -> Option<El> {
    let team = team?;
    let t = s.theme();
    let name = s.team_name(Some(team)).to_string();
    let view_only = !s.can_edit(Some(team));
    let help = if view_only { format!("In {name}. You can view it, not change it.") } else { format!("In {name}") };
    let font = XS.w(500.0).leading(1.5);
    let mut chip = row()
        .items_center()
        .gap(4.0)
        .px(7.0)
        .py(1.0)
        .radius(999.0)
        .fill(t.accent_bg)
        .help(help)
        .child(lucide(&icons::USERS, 11.0, 1.75).ink(t.text_2))
        .child(text(name).font(font).color(t.text_2).shrink().truncate());
    if view_only {
        chip = chip.child(text("· view only").font(font.w(400.0)).color(t.text_3));
    }
    Some(chip)
}

