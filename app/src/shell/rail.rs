//! The navigation down the left side.

use crate::icons::{self, Lucide};
use crate::logic::shortcuts;
use crate::state::{State, View};
use crate::theme::{BASE, R_MD, RAIL, RAIL_COLLAPSED, StyleExt, TOPBAR};
use crate::ui::{EASE_OUT, HOVER, Ink, InkExt, lucide, springs};
use crate::updater::Phase;
use rune::{Color, Curve, Cx, El, LoopSpec, ScrollSpec, Spring, Transition, Tx, col, el, row, spacer, text};

const ITEMS: [(View, &str, &Lucide); 7] = [
    (View::Hosts, "Hosts", &icons::MONITOR_COG),
    (View::Keychain, "Keychain", &icons::KEY_ROUND),
    (View::Forwards, "Port Forwarding", &icons::ARROW_LEFT_RIGHT),
    (View::Snippets, "Snippets", &icons::SCROLL_TEXT),
    (View::Notes, "Notes", &icons::STICKY_NOTE),
    (View::Known, "Known Hosts", &icons::SHIELD_CHECK),
    (View::Logs, "Logs", &icons::CLOCK),
];

fn item(s: &State, icon: &'static Lucide, label: &'static str, active: bool) -> El {
    let t = s.theme();
    let open = !s.ui.rail_collapsed;
    let ink = if active { (t.text_1, t.text_1) } else { (t.text_2, t.text_1) };
    let icon_ink: Ink = if active { t.accent.into() } else { ink.into() };
    let mut b = row()
        .items_center()
        .gap(10.0)
        .h(36.0)
        .radius(R_MD)
        .fill(if active { t.accent_bg } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label)
        .focusable(true)
        .child(lucide(icon, 17.0, 1.5).ink(icon_ink));
    if !active {
        b = b.hover_fill(t.bg_hover);
    }
    if open {
        b.px(10.0).child(text(label).font(BASE.w(500.0)).ink(ink).shrink().truncate())
    } else {
        b.w(36.0).justify_center().self_center()
    }
}

fn update_button(s: &State) -> El {
    let t = s.theme();
    let u = &s.updater;
    let (icon, ink): (_, Ink) = match u.phase {
        Phase::Idle => (&icons::REFRESH_CW, (t.text_2, t.text_1).into()),
        Phase::Available => (&icons::DOWNLOAD, t.accent.into()),
        Phase::Ready => (&icons::ROTATE_CCW, t.accent.into()),
        Phase::UpToDate => (&icons::CHECK, t.success.into()),
        Phase::Checking | Phase::Downloading | Phase::Installing => (&icons::LOADER_CIRCLE, t.text_2.into()),
    };
    let mut glyph = lucide(icon, 17.0, 1.5).ink(ink);
    if u.busy() {
        glyph = glyph.looping(LoopSpec::rotation(0.7).essential(true));
    }
    // One icon turns into the next
    let morph = Transition::scale(0.25)
        .allow_small_scale()
        .combined(Transition::opacity())
        .combined(Transition::blur(4.0))
        .springs(springs(0.2, 0.2));
    let kind = if u.busy() { "busy".into() } else { format!("{:?}", u.phase) };
    let glyph = el().key(kind).absolute(0.0, 0.0).size(17.0, 17.0).animated_changes().transition(morph).child(glyph);
    let ready = u.phase == Phase::Ready;
    let mut b = row()
        .size(36.0, 36.0)
        .items_center()
        .justify_center()
        .radius(R_MD)
        .fill(if ready { t.accent_bg } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(u.tooltip())
        .help(u.tooltip())
        .child(el().size(17.0, 17.0).child(glyph));
    if u.phase == Phase::Available {
        // Attention dot, ringed in the rail's colour
        b = b.child(el().absolute(24.5, 6.5).size(6.0, 6.0).radius(3.0).fill(t.accent).outline(1.5, 0.0, t.bg_sidebar));
    }
    if u.phase == Phase::Downloading {
        let bar = el().pin(Some(0.0), None, None, Some(0.0)).h(2.0).fill(t.accent);
        // Only now: a clip would hide the focus ring too
        b = b.clip_rounded(R_MD).child(match u.percent() {
            Some(p) => bar.w(36.0 * p / 100.0).animated_changes().motion(Spring::new(0.12, 0.0)),
            None => bar.w(10.8).looping(LoopSpec::slide(1.1, [-10.8, 0.0], [46.8, 0.0])),
        });
    }
    if u.busy() {
        return b;
    }
    b.focusable(true)
        .hover_fill(if ready { t.accent_bg_hover } else { t.bg_hover })
        .on_press(|s: &mut State, tx: &mut Tx| s.run_update(tx))
}

/// `rail-art-crop.png`, wider than the rail and dissolved at its cut edges
fn art(s: &State) -> Option<El> {
    let px = s.avatars.rail_art()?;
    let (w, h) = px.size();
    let width = (RAIL - 1.0) * 1.15;
    Some(
        el().size(width, width * h as f32 / w as f32)
            .ml(-8.0)
            .mt(8.0)
            .opacity(0.9)
            .pixels(px)
            .mask_linear(std::f32::consts::PI, [(0.0, 0.0), (0.26, 1.0), (0.86, 1.0), (1.0, 0.0)]),
    )
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let collapsed = s.ui.rail_collapsed;
    let (_, h) = cx.window_size();

    let mut list = col().w_full().min_h(h - TOPBAR).gap(2.0).py(12.0).px(if collapsed { 6.0 } else { 8.0 });
    for (view, label, icon) in ITEMS {
        let help = if collapsed {
            format!("{label} ({})", shortcuts::keys(shortcuts::view_shortcut(view), &s.settings))
        } else {
            label.to_string()
        };
        list = list.child(
            item(s, icon, label, s.ui.view == view)
                .key(label)
                .help(help)
                .on_press(move |s: &mut State, _: &mut Tx| s.open_view(view)),
        );
    }
    list = list.child(spacer().key("space"));
    if !collapsed && let Some(art) = art(s) {
        list = list.child(art.key("art"));
    }
    let mut settings = item(s, &icons::SETTINGS, "Settings", false)
        .key("Settings")
        .on_press(|s: &mut State, tx: &mut Tx| s.open_settings(tx));
    let update = update_button(s).key("update");
    // Settings leads; the update button sits beside it, or over it when narrow.
    // Tab reaches the update button first either way
    let bottom = if collapsed {
        settings = settings.help("Settings");
        col().gap(2.0).items_center().child(update).child(settings)
    } else {
        let update = update.pin(None, None, Some(0.0), Some(0.0));
        row().w_full().pr(38.0).child(update).child(settings.grow(1.0))
    };
    list = list.child(bottom.key("bottom"));

    // Only the edge moves, over the page, which is in its new place at once
    let slides = |el: El| {
        el.w(if collapsed { RAIL_COLLAPSED } else { RAIL }).h_full().frame_motion(Curve::tween(0.18, EASE_OUT))
    };
    let list = col().key("rail-scroll").w_full().h_full().instant_changes().scroll(ScrollSpec::default()).child(list);
    let rail = slides(col())
        .key("rail")
        .fill(if cx.system_reduced_transparency() { t.bg_surface } else { t.bg_sidebar })
        .border_sides([0.0, 1.0, 0.0, 0.0], t.material_edge)
        .border_layout()
        .clip_soft(0.0)
        .role("navigation")
        .label("Main navigation")
        .child(list);
    // The sidebar's colour lets the page through
    slides(col()).key("rail-ground").fill(t.bg).animated_changes().paint_order(1).child(rail)
}
