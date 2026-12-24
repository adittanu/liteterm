//! The title bar: navigation toggle, tabs, privacy mode, window buttons.

use crate::icons::{self, Lucide};
use crate::logic::platform::IS_MAC;
use crate::logic::shortcuts;
use crate::sessions::{Dir, Status, Tab};
use crate::state::{State, View};
use crate::theme::{BASE, R_MD, R_SM, StyleExt, TOPBAR, Theme};
use crate::ui::{HOVER, Ink, InkExt, lucide, pv};
use rune::{
    Color, Cx, El, Icon, LoopSpec, Span, Spring, SpringPair, Transition, Tx, el, icon, oklch, rich, row, spacer, text,
};

static MINIMIZE: Icon = Icon {
    name: "win-minimize",
    view: 12.0,
    body: r#"<path d="M2 6h8" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
};
static MAXIMIZE: Icon = Icon {
    name: "win-maximize",
    view: 12.0,
    body: r#"<rect x="2.25" y="2.25" width="7.5" height="7.5" rx="1.75" fill="none" stroke="currentColor" stroke-width="1.25"/>"#,
};
static RESTORE: Icon = Icon {
    name: "win-restore",
    view: 12.0,
    body: r#"<rect x="1.75" y="3.75" width="6.5" height="6.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M4 2.25h4a2 2 0 0 1 2 2v4.5" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
};
static CLOSE: Icon = Icon {
    name: "win-close",
    view: 12.0,
    body: r#"<path d="M2.5 2.5l7 7M9.5 2.5l-7 7" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
};

/// `.topbar-btn`
fn bar_button(t: &Theme, i: &'static Lucide, size: f32, stroke: f32, label: &str, on: bool) -> El {
    let (rest, hover) = if on { (t.accent_bg, t.accent_bg_hover) } else { (Color::TRANSPARENT, t.bg_hover) };
    let ink: Ink = if on { t.accent.into() } else { (t.text_3, t.text_1).into() };
    row()
        .size(32.0, 32.0)
        .items_center()
        .justify_center()
        .radius(R_MD)
        .fill(rest)
        .hover_fill(hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .no_window_drag()
        .child(lucide(i, size, stroke).ink(ink))
}

fn window_button(t: &Theme, i: &'static Icon, label: &'static str, close: bool) -> El {
    let (fill, ink) = if close { (oklch(0.62, 0.22, 25.0), Color::WHITE) } else { (t.bg_hover, t.text_1) };
    row()
        .size(40.0, 32.0)
        .mr(2.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(fill)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label)
        .focusable(true)
        // A click leaves the keyboard where it is for when the window is back
        .keyboard_focus_only()
        .no_window_drag()
        .child(icon(i, 12.0).ink((t.text_3, ink)))
}

fn tab_frame(s: &State, active: bool, max: f32) -> El {
    let t = s.theme();
    row()
        .items_center()
        .gap(6.0)
        .h(28.0)
        .px(8.0)
        .max_w(max)
        .radius(7.0)
        .fill(if active { t.bg_surface_2 } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("tab")
        .no_window_drag()
}

fn dot(t: &Theme, status: Status) -> El {
    let d = el().size(5.0, 5.0).radius(2.5);
    match status {
        Status::Connected => d.fill(t.success).shadow(0.0, 5.0, t.success_bg),
        s if s.pending() => d.fill(t.warning).looping(LoopSpec::opacity(2.4, 0.0, 0.35, 1.0)),
        Status::Error => d.fill(t.danger),
        _ => d.fill(t.text_4),
    }
}

fn session_tab(s: &State, tab: &Tab) -> El {
    let t = s.theme();
    let id = tab.id;
    let active = s.ui.view == View::Session(id);
    let ink = if active { (t.text_1, t.text_1) } else { (t.text_3, t.text_1) };
    let title_ink = if active { t.text_3 } else { t.text_4 };
    let font = BASE.w(500.0);

    let label = match &tab.title {
        None => pv(s, &tab.label, font, ink),
        // Two runs of one line, so it is cut at its end
        Some(title) if !s.privacy.blur() => {
            let label = s.pv(&tab.label);
            let whole = format!("{label} · {}", s.pv(title));
            let quiet = Span::new(label.len(), whole.len()).weight(400.0).color(title_ink);
            rich(whole, vec![quiet]).font(font).ink(ink).shrink().truncate()
        }
        Some(title) => row()
            .shrink()
            .clip_soft(0.0)
            .child(pv(s, &tab.label, font, ink))
            .child(text(" · ").font(BASE).color(title_ink))
            .child(pv(s, title, BASE, title_ink)),
    };

    let mut b = tab_frame(s, active, if tab.title.is_some() { 240.0 } else { 180.0 })
        .key(format!("tab-{id}"))
        .label(s.pv(&tab.label))
        .on_hover_change(move |s: &mut State, on, _| {
            if on {
                s.ui.hover_tab = Some(id);
            } else if s.ui.hover_tab == Some(id) {
                s.ui.hover_tab = None;
            }
        })
        .on_press(move |s: &mut State, _: &mut Tx| s.open_view(View::Session(id)))
        .child(dot(t, tab.status));
    if let Some(title) = &tab.title {
        b = b.help(s.pv(&format!("{} · {title}", tab.label)));
    }
    if let Some(split) = tab.split {
        let i = if split.dir == Dir::Right { &icons::COLUMNS_2 } else { &icons::ROWS_2 };
        b = b.child(lucide(i, 12.0, 1.75).color(t.text_4).label("Split in two"));
    }
    b = b.child(label.key("label"));
    // Room for the close button only while it shows
    if active || s.ui.hover_tab == Some(id) {
        let close = row()
            .key("close")
            .pin(None, Some(6.0), Some(6.0), None)
            .size(16.0, 16.0)
            .items_center()
            .justify_center()
            .radius(4.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.bg_active)
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .role("button")
            .label(format!("Close {}", s.pv(&tab.label)))
            .on_press(move |s: &mut State, _: &mut Tx| s.close_tab(id))
            .animated_changes()
            .transition(Transition::opacity().springs(SpringPair::new(Spring::new(0.15, 0.0), Spring::NONE)))
            .child(lucide(&icons::X, 11.0, 2.0).ink((t.text_3, t.text_1)));
        b = b.pr(28.0).child(close);
    }
    b
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();

    let sftp_on = s.ui.view == View::Sftp;
    let ink = if sftp_on { (t.text_1, t.text_1) } else { (t.text_3, t.text_1) };
    let sftp = tab_frame(s, sftp_on, 180.0)
        .key("tab-sftp")
        .label("SFTP")
        .on_press(|s: &mut State, _: &mut Tx| s.open_view(View::Sftp))
        .child(lucide(&icons::FOLDER_TREE, 13.0, 1.5).ink(ink))
        .child(text("SFTP").font(BASE.w(500.0)).ink(ink));

    let plus = bar_button(t, &icons::PLUS, 15.0, 1.5, "New session", false)
        .help(format!("Quick connect ({})", shortcuts::keys("palette", &s.settings)))
        .on_press(|s: &mut State, tx: &mut Tx| s.open_palette(tx));

    let tabs = row()
        .key("top-tabs")
        .items_center()
        .gap(2.0)
        .shrink()
        .scroll_x()
        .role("tablist")
        .child(sftp)
        .children(s.sessions.roots().map(|tab| session_tab(s, tab)))
        .child(plus);

    let on = s.privacy.enabled;
    let what = if on { "Privacy mode on — names are hidden" } else { "Hide names and addresses for screenshots" };
    let (eye, stroke) = if on { (&icons::EYE_OFF, 1.75) } else { (&icons::EYE, 1.5) };
    let privacy = bar_button(t, eye, 15.0, stroke, "Privacy mode", on)
        .mr(if IS_MAC { 10.0 } else { 6.0 })
        .help(format!("{what} ({})", shortcuts::keys("privacyMode", &s.settings)))
        .on_press(|s: &mut State, _: &mut Tx| s.toggle_privacy());

    let toggle = bar_button(
        t,
        &icons::MENU,
        17.0,
        1.5,
        if s.ui.rail_collapsed { "Expand navigation" } else { "Collapse navigation" },
        false,
    )
    .ml(8.0)
    .help("Toggle navigation")
    .on_press(|s: &mut State, _: &mut Tx| s.toggle_rail());

    let mut bar = row()
        .key("topbar")
        .w_full()
        .h(TOPBAR)
        .items_center()
        .fill(t.bg)
        .window_drag()
        // Room for a Mac's own traffic lights over the left edge
        .pl(if IS_MAC { 68.0 } else { 0.0 })
        .child(toggle)
        .child(tabs)
        .child(spacer())
        .child(privacy);
    if !IS_MAC {
        let max = cx.is_maximized();
        bar = bar
            .child(window_button(t, &MINIMIZE, "Minimize", false).on_press(|_: &mut State, tx: &mut Tx| tx.minimize()))
            .child(
                window_button(t, if max { &RESTORE } else { &MAXIMIZE }, if max { "Restore" } else { "Maximize" }, false)
                    .on_press(|_: &mut State, tx: &mut Tx| tx.toggle_maximized()),
            )
            .child(window_button(t, &CLOSE, "Close", true).on_press(|_: &mut State, tx: &mut Tx| tx.close_window()));
    }
    bar
}
