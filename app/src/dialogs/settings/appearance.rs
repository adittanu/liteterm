//! Settings, how things look: the hosts page's layout and the theme.

use super::choice;
use crate::icons;
use crate::state::State;
use crate::theme::{META, R_MD, R_SM, SM, StyleExt, Theme, ThemeMeta, XS};
use crate::ui::form::field_label;
use crate::ui::{HOVER, lucide};
use rune::{Color, El, Tx, col, el, row, text};

pub fn view(s: &State) -> El {
    let t = s.theme();
    let layout = |id: &'static str, name: &str, about: &str| {
        let words = col()
            .gap(2.0)
            .px(2.0)
            .child(text(name.to_string()).font(SM.w(600.0)).color(t.text_1))
            .child(text(about.to_string()).font(XS.leading(1.4)).color(t.text_3).wrap());
        choice(t, s.settings.hosts_layout == id, name)
            .gap(9.0)
            .px(8.0)
            .pt(8.0)
            .pb(10.0)
            .on_press(move |s: &mut State, _: &mut Tx| s.update_settings(|all| all.hosts_layout = id.into()))
            .child(miniature(t, id == "classic"))
            .child(words)
    };
    col()
        .child(field_label(t, "Hosts layout"))
        .child(
            row()
                .w_full()
                .items_stretch()
                .gap(12.0)
                .mt(8.0)
                .mb(24.0)
                .role("radiogroup")
                .label("Hosts layout")
                .child(layout("modern", "Modern", "Group chips, fuzzy search, hover Connect & SFTP"))
                .child(layout("classic", "Classic", "Termius-style: group folders you open, then hosts")),
        )
        .child(field_label(t, "Theme"))
        .child(col().w_full().gap(8.0).mt(8.0).role("radiogroup").label("Theme").children(META.chunks(3).map(|three| {
            let mut line = row().w_full().gap(8.0).children(three.iter().map(|m| theme(t, m, s.settings.theme == m.id)));
            for _ in three.len()..3 {
                line = line.child(el().grow(1.0).flex_basis(0.0));
            }
            line
        })))
}

/// The hosts page in small, so the choice is visual, not verbal
fn miniature(t: &Theme, classic: bool) -> El {
    let three = |cells: [El; 3]| row().w_full().gap(4.0).children(cells);
    let cell = || {
        el().grow(1.0).flex_basis(0.0).h(17.0).radius(4.0).fill(t.bg_surface).border(1.0, t.border).border_layout()
    };
    let square = |c: Color| el().absolute(3.0, 4.0).size(7.0, 7.0).radius(2.0).fill(c);
    let page = col()
        .w_full()
        .h(92.0)
        .gap(5.0)
        .padding(8.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(t.bg)
        .border(1.0, t.border)
        .border_layout()
        .child(el().w_full().h(9.0).radius(3.0).fill(t.bg_input).border(1.0, t.border_strong));
    if classic {
        let folder = || cell().child(square(t.accent_bg_hover));
        let new = cell().fill(Color::TRANSPARENT).border_dash(3.0, 2.0).child(square(t.bg_surface_3));
        return page.child(three([folder(), folder(), new])).child(three([cell(), cell(), cell()]).mt(4.0));
    }
    // The play button and the dot of a live session are the tell
    let host = || {
        let play = el().pin(None, Some(4.0), Some(3.0), None).size(7.0, 7.0).radius(3.5).fill(t.accent).opacity(0.85);
        cell().child(play)
    };
    let live = el().pin(Some(3.0), None, None, Some(2.0)).size(4.0, 4.0).radius(2.0).fill(t.success);
    let chip = |on: bool| {
        let (fill, edge) = if on { (t.accent_bg_hover, t.accent) } else { (Color::TRANSPARENT, t.border_strong) };
        el().size(16.0, 7.0).radius(3.5).fill(fill).border(1.0, edge)
    };
    page.child(row().gap(3.0).children([true, false, false, false].map(chip)))
        .child(three([host().child(live), host(), host()]))
        .child(three([host(), host(), cell().opacity(0.0)]))
}

fn theme(t: &Theme, m: &'static ThemeMeta, on: bool) -> El {
    let [bg, side, words, accent, status] = m.swatches.map(|c| Color::srgb(c >> 8));
    let bar = |top: f32, width: f32, c: Color| el().absolute(24.0, top).size(width, 4.0).radius(2.0).fill(c);
    let preview = el()
        .w_full()
        .h(48.0)
        .radius(R_SM)
        .fill(bg)
        .border(1.0, t.border)
        .border_layout()
        .child(el().absolute(6.0, 6.0).size(12.0, 34.0).radius(2.0).fill(side))
        .child(bar(11.0, 20.0, words))
        .child(bar(22.0, 14.0, accent))
        .child(bar(33.0, 24.0, status));
    let icon = match m.id {
        "system" => Some(&icons::MONITOR_COG),
        "light" => Some(&icons::SUN),
        "dark" => Some(&icons::MOON_STAR),
        _ => None,
    };
    let ink = if on { t.text_1 } else { t.text_2 };
    col()
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .gap(6.0)
        .padding(6.0)
        .radius(R_MD)
        .fill(if on { t.accent_bg } else { Color::TRANSPARENT })
        .hover_fill(if on { t.accent_bg } else { t.bg_hover })
        .hover_motion(HOVER, HOVER)
        .border(1.0, if on { t.accent } else { Color::TRANSPARENT })
        .border_layout()
        .role("radio")
        .label(m.name)
        .checked(on)
        .focusable(true)
        .on_press(|s: &mut State, _: &mut Tx| s.update_settings(|all| all.theme = m.id.into()))
        .child(preview)
        .child(
            row()
                .items_center()
                .gap(4.0)
                .px(2.0)
                .children(icon.map(|i| lucide(i, 11.0, 1.5).color(ink)))
                .child(text(m.name).font(XS.w(500.0)).color(ink)),
        )
}
