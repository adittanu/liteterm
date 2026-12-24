//! A pane on screen: its header, the way to its folder, the files and the
//! bar under them.

use super::fs::{self, SortKey};
use super::pane::{self, Creating, Go, Move, Renaming, Shown, Side, files};
use super::side_picker::{self, SidePicker};
use super::{Dragged, Spot, Zone, path_bar};
use crate::icons::{self, Lucide};
use crate::logic::platform::{MOD_SHIFT_KEY, THIS_COMPUTER};
use crate::logic::plural;
use crate::state::State;
use crate::theme::{BASE, ElTheme, MD, R_LG, R_MD, R_SM, S2, S3, S4, S5, S6, S7, SM, StyleExt, XS, fade};
use crate::ui::form::search_field;
use crate::ui::menu::{At, Item};
use crate::ui::{
    Btn, EASE_OUT, HOVER, InkExt, PRESS, avatar, btn, button, lucide, pv, pv_lines, scroll, spinner, springs,
};
use liteterm_core::store::models::FileEntry;
use rune::el::GrowthSpec;
use rune::{
    Align, Anim, Color, Curve, Cx, DragPayload, El, FileDialogOptions, Key, KeyEvent, LoopSpec, PayloadHover,
    PointerButton, PointerEvent, PointerPress, Shadow, TextEdit, Transition, Tx, col, el, row, text, text_input,
};
use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;

const ROW: f32 = 30.0;

/// The columns beside the name. A narrow pane drops the least important ones.
#[derive(Clone, Copy)]
struct Columns {
    modified: Option<f32>,
    size: f32,
    perms: Option<f32>,
}
impl Columns {
    fn of(width: f32, local: bool) -> Columns {
        if width <= 400.0 {
            Columns { modified: None, size: 64.0, perms: None }
        } else if width <= 560.0 {
            Columns { modified: Some(112.0), size: 64.0, perms: None }
        } else {
            Columns { modified: Some(128.0), size: 70.0, perms: (!local).then_some(82.0) }
        }
    }
}

fn show_hidden(s: &State) -> bool {
    s.prefs.is("sftp.showHidden", "1")
}
fn toggle_hidden(s: &mut State) {
    let next = if show_hidden(s) { "0" } else { "1" };
    s.prefs.set("sftp.showHidden", next);
}

// ---- what the selection can be sent as ("Upload to prod") ----

struct Sending {
    items: Vec<String>,
    label: String,
    /// Why it can't be sent
    reason: Option<&'static str>,
}

fn sending(s: &State, side: Side) -> Sending {
    let (p, o) = (&s.sftp.panes[side], &s.sftp.panes[1 - side]);
    let picked = p.selection();
    // Files and folders both go; a link goes as what it points to
    let items: Vec<String> = picked.iter().filter(|e| e.kind != "other").map(|e| e.name.clone()).collect();
    let reason = if items.is_empty() {
        (!picked.is_empty()).then_some("Devices and sockets can’t be copied")
    } else if !o.ready() {
        Some("Open a location on the other side first")
    } else if p.local() && o.local() {
        Some("Copying between local folders isn’t supported")
    } else {
        None
    };
    let label = match (p.local(), o.local()) {
        (true, true) => "Send".into(),
        (true, false) => format!("Upload to {}", o.host_label),
        (false, true) => format!("Download to {THIS_COMPUTER}"),
        (false, false) if o.session == p.session => {
            format!("Move to {}", if o.path.is_empty() { "/" } else { o.folder() })
        }
        (false, false) => format!("Copy to {}", o.host_label),
    };
    Sending { items, label, reason }
}

fn send(s: &mut State, side: Side, tx: &mut Tx) {
    let send = sending(s, side);
    if send.reason.is_none() && !send.items.is_empty() {
        super::transfer(s, side, &send.items, Spot { side: 1 - side, folder: None }, tx);
    }
}

// ---- mouse and keyboard ----

/// Open a folder; send a file to the other side
fn activate(s: &mut State, side: Side, name: &str, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    let Some(entry) = p.entry(name) else { return };
    if fs::opens(entry) {
        // Links usually lead to folders on servers; opening one that doesn't
        // fails and says so
        return pane::open_dir(s, side, name);
    }
    tx.animated();
    p.select_only(name);
    match sending(s, side).reason {
        None => send(s, side, tx),
        Some(why) => s.info(why),
    }
}

fn on_key(s: &mut State, side: Side, e: &KeyEvent, tx: &mut Tx) -> bool {
    let hidden = show_hidden(s);
    let p = &mut s.sftp.panes[side];
    p.ring |= p.focused;
    if p.renaming.is_some() || p.creating.is_some() {
        return false;
    }
    match (&e.key, e.mods.alt) {
        (Key::Left, true) => pane::go_back(s, side),
        (Key::Right, true) => pane::go_forward(s, side),
        (Key::Up, true) | (Key::Backspace, _) => pane::go_up(s, side),
        (Key::Down, _) => move_cursor(s, side, Move::By(1), e, tx),
        (Key::Up, _) => move_cursor(s, side, Move::By(-1), e, tx),
        (Key::PageDown, _) => move_cursor(s, side, Move::By(12), e, tx),
        (Key::PageUp, _) => move_cursor(s, side, Move::By(-12), e, tx),
        (Key::Home, _) => move_cursor(s, side, Move::First, e, tx),
        (Key::End, _) => move_cursor(s, side, Move::Last, e, tx),
        (Key::Enter, _) => {
            if let Some(name) = p.cursor.clone() {
                activate(s, side, &name, tx);
            }
        }
        (Key::Function(2), _) => {
            if let Some(name) = p.cursor.clone() {
                pane::start_rename(s, side, &name, tx);
            }
        }
        (Key::Function(5), _) => pane::refresh(s, side),
        (Key::Delete, _) => pane::ask_delete(s, side, tx),
        (Key::Escape, _) if !p.selected.is_empty() => {
            tx.animated();
            p.clear_selection();
        }
        (Key::Escape, _) if !p.filter.text.is_empty() => p.filter.replace_text(""),
        (Key::Command(c), _) if c.eq_ignore_ascii_case(&'a') => {
            tx.animated();
            p.select_all(hidden);
        }
        (Key::Command(c), _) if e.mods.shift && c.eq_ignore_ascii_case(&'n') => pane::start_create(s, side, tx),
        (Key::Text(c), false) if c == " " => tx.scroll_page(files(side), if e.mods.shift { -1 } else { 1 }),
        (Key::Text(c), false) if !e.mods.ctrl && !e.mods.logo => {
            tx.animated();
            p.type_ahead(c, hidden);
            pane::reveal(s, side, tx);
        }
        _ => return false,
    }
    true
}

fn move_cursor(s: &mut State, side: Side, to: Move, e: &KeyEvent, tx: &mut Tx) {
    let hidden = show_hidden(s);
    tx.animated();
    s.sftp.panes[side].move_cursor(to, e.mods.shift, hidden);
    pane::reveal(s, side, tx);
}

/// Whether the pointer is in the element that hears of it
fn inside(at: PointerEvent) -> bool {
    (0.0..at.w).contains(&at.x) && (0.0..at.h).contains(&at.y)
}

/// A button went down somewhere: a pane under it becomes the active one, and
/// the side buttons go back and forward in it, as in a browser
fn any_press(s: &mut State, side: Side, button: PointerButton, at: PointerEvent) {
    if !inside(at) {
        return;
    }
    s.sftp.active = side;
    match button {
        PointerButton::Back => pane::go_back(s, side),
        PointerButton::Forward => pane::go_forward(s, side),
        _ => {}
    }
}

// ---- menus ----

fn places_menu(s: &mut State, side: Side, tx: &mut Tx) {
    let roots = &s.sftp.roots;
    let go = |label: &str, icon: &'static Lucide, path: &str| {
        let path = path.to_string();
        Item::new(label, icon, move |s, _| pane::navigate(s, side, path.clone(), Go::default()))
    };
    let places = roots.places.iter().map(|(label, path)| {
        go(label, if label == "Home" { &icons::HOUSE } else { &icons::FOLDER_OPEN }, path)
    });
    let items = places.chain(roots.drives.iter().map(|d| go(d, &icons::HARD_DRIVE, d))).collect();
    s.open_menu(At::Under(format!("places-{side}"), false), items, tx);
}

fn open_in_terminal(s: &mut State, side: Side) {
    let p = &s.sftp.panes[side];
    let Some(id) = p.session else { return };
    let command = format!("cd {}\n", fs::shell_quote(&p.path));
    s.write_session(id, command);
    s.show_session(id);
}

fn pane_items(s: &State, side: Side) -> Vec<Item> {
    let p = &s.sftp.panes[side];
    let mut items = vec![];
    if p.ready() {
        items.push(Item::new("New folder", &icons::FOLDER_PLUS, move |s, tx| pane::start_create(s, side, tx)));
        if !p.local() {
            items.push(Item::new("Upload files…", &icons::UPLOAD, move |s, tx| pick_files(s, side, tx)));
            items.push(Item::new("Upload folder…", &icons::FOLDER_UP, move |s, tx| pick_folder(s, side, tx)));
        }
        let (label, icon) =
            if show_hidden(s) { ("Hide hidden files", &icons::EYE_OFF) } else { ("Show hidden files", &icons::EYE) };
        items.push(Item::new("Refresh", &icons::REFRESH_CW, move |s, _| pane::refresh(s, side)));
        items.push(Item::new(label, icon, |s, _| toggle_hidden(s)));
        items.push(Item::new("Copy path", &icons::CLIPBOARD_COPY, move |s, tx| {
            let path = s.sftp.panes[side].path.clone();
            s.copy(tx, path, "Path copied");
        }));
        if !p.local() {
            items.push(Item::new("Open in terminal", &icons::SQUARE_TERMINAL, move |s, _| open_in_terminal(s, side)));
        }
    }
    items.push(Item::new("Switch location…", &icons::ARROW_LEFT_RIGHT, move |s, tx| open_picker(s, side, tx)));
    if !p.local() && p.host.is_some() {
        items.push(Item::new("Close this server", &icons::UNPLUG, move |s, _| pane::unbind(s, side)));
    }
    items
}

fn row_menu(s: &mut State, side: Side, name: &str, at: PointerPress, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    if !p.selected.contains(name) {
        p.select_only(name);
    }
    let send = sending(s, side);
    let p = &s.sftp.panes[side];
    let picked = p.selection();
    let n = picked.len();
    let single = if let [one] = picked[..] { Some((one.name.clone(), fs::opens(one))) } else { None };
    let paths = picked.iter().map(|e| p.join(&e.name)).collect::<Vec<_>>().join("\n");

    let mut items = vec![];
    if let Some((name, true)) = single.clone() {
        items.push(Item::new("Open", &icons::FOLDER_OPEN, move |s, _| pane::open_dir(s, side, &name)));
    }
    if !send.items.is_empty() {
        let count = send.items.len();
        let label = if count > 1 { format!("{} ({count})", send.label) } else { send.label };
        let down = !p.local() && s.sftp.panes[1 - side].local();
        let icon = if down { &icons::ARROW_DOWN_TO_LINE } else { &icons::ARROW_UP_FROM_LINE };
        items.push(
            Item::new(s.pv(&label), icon, move |s, tx| self::send(s, side, tx)).disabled(send.reason.is_some()),
        );
    }
    let (copy, copied) = match &single {
        Some(_) => ("Copy path".to_string(), "Path copied"),
        None => (format!("Copy {n} paths"), "Paths copied"),
    };
    if let Some((name, _)) = single {
        items.push(Item::new("Rename", &icons::PENCIL, move |s, tx| pane::start_rename(s, side, &name, tx)));
    }
    items.push(Item::new(copy, &icons::CLIPBOARD_COPY, move |s, tx| s.copy(tx, paths.clone(), copied)));
    if !p.local() {
        let label = if n > 1 { format!("Delete {n} items") } else { "Delete".into() };
        items.push(Item::new(label, &icons::TRASH_2, move |s, tx| pane::ask_delete(s, side, tx)).danger());
    }
    s.open_menu(at.into(), items, tx);
}

fn open_picker(s: &mut State, side: Side, tx: &mut Tx) {
    tx.animated();
    s.sftp.panes[side].picker = Some(SidePicker::default());
    tx.focus_when_shown(side_picker::field(side, side_picker::At::Switcher), false);
}

// ---- uploads from a dialog ----

fn pick_files(s: &mut State, side: Side, tx: &mut Tx) {
    let title = s.pv(&format!("Upload to {}", s.sftp.panes[side].host_label));
    tx.open_files(FileDialogOptions { title, ..FileDialogOptions::new() }, move |s: &mut State, picked, tx| {
        picked_paths(s, side, picked.map(Option::unwrap_or_default), tx);
    });
}
fn pick_folder(s: &mut State, side: Side, tx: &mut Tx) {
    let title = s.pv(&format!("Upload a folder to {}", s.sftp.panes[side].host_label));
    tx.open_folder(FileDialogOptions { title, ..FileDialogOptions::new() }, move |s: &mut State, picked, tx| {
        picked_paths(s, side, picked.map(|p| p.into_iter().collect()), tx);
    });
}
fn picked_paths<E: std::fmt::Display>(s: &mut State, side: Side, picked: Result<Vec<PathBuf>, E>, tx: &mut Tx) {
    match picked {
        Ok(paths) if paths.is_empty() => {}
        Ok(paths) => super::upload(s, &paths, Spot { side, folder: None }, tx),
        Err(e) => {
            tx.animated();
            s.error(e.to_string());
        }
    }
}

// ---- dragging ----

/// Takes files of the other pane, or from outside the app, when `spot` is a
/// place for them
fn drop_target(target: El, spot: Spot) -> El {
    let (accepts, hover, drop) = (spot.clone(), spot.clone(), spot.clone());
    let (os_hover, os_drop) = (spot.clone(), spot);
    target
        .accepts_payload(move |_: &State, p| p.downcast_ref::<Dragged>().is_some_and(|d| d.fits(&accepts)))
        .on_payload_hover(move |s: &mut State, h: &PayloadHover, tx: &mut Tx| {
            super::hovering(&mut s.sftp.hover, &hover, !h.left(), tx);
        })
        .on_payload_drop_as(move |s: &mut State, d: &Dragged, _, tx: &mut Tx| super::dropped(s, d, &drop, tx))
        .on_drop_hover(move |s: &mut State, on, tx: &mut Tx| super::hovering(&mut s.sftp.os_hover, &os_hover, on, tx))
        .on_drop_files(move |s: &mut State, paths, tx: &mut Tx| super::dropped_files(s, paths, &os_drop, tx))
}

// ---- the pane ----

pub fn view(s: &State, cx: &mut Cx<State>, side: Side, width: f32) -> El {
    let p = &s.sftp.panes[side];
    let choosing = !p.local() && p.host.is_none();
    let mut b = col()
        .key(format!("pane-{side}"))
        .w(width)
        .h_full()
        .role("region")
        .label(s.pv(&format!("{} files", p.label())))
        // What hangs down from its header and path lies over the files, and over
        // the other pane; the tray over both
        .paint_order((s.sftp.active == side).into())
        .on_any_press(move |s: &mut State, button, at, _: &mut Tx| any_press(s, side, button, at))
        .child(head(s, cx, side, width, choosing).key("head").paint_order(2));
    b = if choosing {
        b.child(chooser(s, side).key("chooser"))
    } else if !p.local() && p.connecting {
        b.child(connecting(s, side).key("connecting"))
    } else if !p.local() && p.connect_error.is_some() {
        b.child(failed(s, side).key("failed"))
    } else {
        let zone = super::zone(s, side);
        let columns = Columns::of(width, p.local());
        let whole = zone.as_ref().filter(|z| z.folder.is_none()).map(|z| cue(s, z));
        b.child(nav(s, side).key("nav").paint_order(1))
            .child(columns_head(s, side, columns).key("columns"))
            .child(list(s, side, columns, zone))
            .child(status(s, side, width).key("status"))
            .children(whole)
    };
    b
}

/// `.tool`, for its icons
fn tool_box(s: &State, label: &str, help: &str) -> El {
    row()
        .h(28.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(s.theme().bg_hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.94)
        .press_motion(PRESS, PRESS)
        .role("button")
        .label(label.to_string())
        .help(help.to_string())
        .focusable(true)
}
fn tool(s: &State, icon: &'static Lucide, size: f32, stroke: f32, label: &str, help: &str) -> El {
    let t = s.theme();
    tool_box(s, label, help).w(28.0).child(lucide(icon, size, stroke).ink((t.text_3, t.text_1)))
}

fn head(s: &State, cx: &mut Cx<State>, side: Side, width: f32, choosing: bool) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let host = p.host.and_then(|id| s.data.host(id));
    let tile = match host {
        _ if p.local() => Some(
            row()
                .size(22.0, 22.0)
                .items_center()
                .justify_center()
                .radius(6.0)
                .fill(t.accent_bg)
                .child(lucide(&icons::LAPTOP, 14.0, 1.6).color(t.accent)),
        ),
        Some(host) => Some(avatar::planet_rounded(s, host, 22.0, 6.0)),
        None => None,
    };
    let help = match host {
        Some(h) if !p.local() => s.pv(&format!("{}@{}", h.username, h.address)),
        _ => "Choose what this side shows".into(),
    };
    let state = if p.connecting {
        t.warning
    } else if p.session.is_some() {
        t.success
    } else {
        t.danger
    };
    let label = if choosing { "Choose a server" } else { p.label() };
    let open = p.picker.is_some();
    let key = format!("switcher-{side}");
    let chevron = lucide(&icons::CHEVRON_DOWN, 13.0, 1.75)
        .color(t.text_3)
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .rotate_motion(Curve::tween(0.15, EASE_OUT));
    let switcher = row()
        .key(key.clone())
        .h(32.0)
        .max_w(260.0)
        .items_center()
        .gap(8.0)
        .pl(5.0)
        .pr(8.0)
        .radius(R_MD)
        .fill(if open { t.bg_hover } else { Color::TRANSPARENT })
        .hover_fill(t.bg_hover)
        .hover_motion(HOVER, HOVER)
        .press_scale(0.97)
        .press_motion(PRESS, PRESS)
        .label(s.pv(label))
        .help(help)
        .expanded(open)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if open {
                pane::close_picker(s, side, tx);
            } else {
                open_picker(s, side, tx);
            }
        })
        .focusable(true)
        .children(tile)
        .child(pv(s, label, MD.w(600.0).tracking(-0.07), t.text_1))
        .children((!p.local() && p.host.is_some()).then(|| el().size(6.0, 6.0).radius(3.0).fill(state)))
        .child(chevron);
    let mut wrap = row().min_w(0.0).shrink().child(switcher);
    if open {
        wrap = wrap.child(picker(s, side, cx.layout(&key).unwrap_or_default()));
    }

    let mut b = row().w_full().h(46.0).items_center().gap(S2).pl(S3).pr(S2).child(wrap).child(el().grow(1.0));
    if p.ready() && !p.entries().is_empty() {
        let label = s.pv(&format!("Filter {}", p.label()));
        let field = search_field(s, &format!("filter-{side}"), &p.filter, "Filter", &label, move |s: &mut State| {
            &mut s.sftp.panes[side].filter
        });
        b = b.child(field.key("filter").h(28.0).w((width * 0.34).min(180.0)).shrink().min_w(0.0));
    }
    let more = format!("more-{side}");
    let label = s.pv(&format!("More actions for {}", p.label()));
    let tool = tool(s, &icons::MORE_HORIZONTAL, 15.0, 1.5, &label, "More").key(more.clone());
    b.child(tool.on_press(move |s: &mut State, tx: &mut Tx| {
        let items = pane_items(s, side);
        s.open_menu(At::Under(more.clone(), true), items, tx);
    }))
}

/// The choice of locations under the switcher, whose place in the window is
/// `switcher`. A press anywhere else closes it.
fn picker(s: &State, side: Side, switcher: [f32; 4]) -> El {
    let t = s.theme();
    col()
        .key("picker")
        .pin(Some(0.0), Some(38.0), None, None)
        .w(340.0)
        .max_h(420.0)
        .padding(S2)
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .elevation(t.shadow_3)
        .origin(0.0, 0.0)
        .animated_changes()
        .transition(Transition::scale(0.96).combined(Transition::opacity()).springs(springs(0.18, 0.12)))
        .on_any_press(move |s: &mut State, _, at: PointerEvent, tx: &mut Tx| {
            let [x, y, w, h] = switcher;
            let on_switcher = (x..x + w).contains(&at.window_x) && (y..y + h).contains(&at.window_y);
            if !inside(at) && !on_switcher {
                pane::close_picker(s, side, tx);
            }
        })
        .child(side_picker::view(s, side, side_picker::At::Switcher))
}

fn chooser(s: &State, side: Side) -> El {
    let t = s.theme();
    let sub = "Pick a host to open its files here. Connected hosts open instantly.";
    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .justify_center()
        .px(S4)
        .py(S5)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(
            col()
                .grow(1.0)
                .max_w(420.0)
                .min_h(0.0)
                .gap(S2)
                .child(text("Browse a server").font(crate::theme::type_(17.0, 600.0).tracking(-0.34)).color(t.text_1))
                .child(text(sub).font(SM).color(t.text_3).wrap().mb(S2))
                .child(side_picker::view(s, side, side_picker::At::Page)),
        )
}

// ---- states instead of files ----

/// `.pane-state`
fn state_box() -> El {
    col().w_full().items_center().justify_center().gap(6.0).px(S4).py(S7)
}
fn state_title(s: &State, title: &str) -> El {
    pv_lines(s, title, MD.w(600.0), s.theme().text_1).align(Align::Center)
}
fn state_sub(s: &State, sub: &str) -> El {
    // 36ch
    text(sub.to_string()).font(SM).color(s.theme().text_3).align(Align::Center).wrap().max_w(36.0 * 6.75)
}
fn state_icon(s: &State, icon: &'static Lucide, ink: Color) -> El {
    let t = s.theme();
    row()
        .size(42.0, 42.0)
        .mb(4.0)
        .items_center()
        .justify_center()
        .radius(12.0)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .child(lucide(icon, 20.0, 1.5).color(ink))
}

fn connecting(s: &State, side: Side) -> El {
    let t = s.theme();
    let title = format!("Connecting to {}…", s.sftp.panes[side].host_label);
    state_box()
        .grow(1.0)
        .child(spinner(t, false))
        .child(state_title(s, &title))
        .child(state_sub(s, "Answer any password or host-key prompt to continue."))
        .child(button(t, Btn::Ghost, None, "Cancel").mt(S2).on_press(move |s: &mut State| pane::unbind(s, side)))
}

fn failed(s: &State, side: Side) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let again = button(t, Btn::Primary, None, "Reconnect").on_press(move |s: &mut State| {
        if let Some(id) = s.sftp.panes[side].host {
            pane::bind_host(s, side, id);
        }
    });
    let other = button(t, Btn::Secondary, None, "Choose another")
        .on_press(move |s: &mut State, tx: &mut Tx| open_picker(s, side, tx));
    state_box()
        .grow(1.0)
        .child(state_icon(s, &icons::UNPLUG, t.warning))
        .child(state_title(s, p.connect_error.as_deref().unwrap_or_default()))
        .child(row().gap(S2).mt(S2).child(again).child(other))
}

// ---- the way to the folder ----

fn nav(s: &State, side: Side) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let step = |icon, label: &str, help: &str, on: bool, go: fn(&mut State, Side)| {
        let b = tool(s, icon, 15.0, 1.6, label, help).on_press(move |s: &mut State| go(s, side));
        if on { b } else { b.disabled(true).opacity(0.3) }
    };
    let history = row()
        .gap(1.0)
        .mr(2.0)
        .role("group")
        .label("History")
        .child(step(&icons::ARROW_LEFT, "Back", "Back (Alt+←)", !p.back.is_empty(), pane::go_back))
        .child(step(&icons::ARROW_RIGHT, "Forward", "Forward (Alt+→)", !p.fwd.is_empty(), pane::go_forward))
        .child(step(&icons::ARROW_UP, "Up one level", "Up (Backspace)", p.parent().is_some(), pane::go_up));
    let mut b = row().w_full().items_center().gap(4.0).px(S2).pb(6.0).child(history);
    if p.local() {
        let ink = (t.text_2, t.text_1);
        let places = tool_box(s, "Places and drives", "Places and drives")
            .key(format!("places-{side}"))
            .px(5.0)
            .gap(2.0)
            .on_press(move |s: &mut State, tx: &mut Tx| places_menu(s, side, tx))
            .child(lucide(&icons::HARD_DRIVE, 14.0, 1.6).ink(ink))
            .child(lucide(&icons::CHEVRON_DOWN, 11.0, 2.0).ink(ink));
        b = b.child(places);
    }
    b = b.child(path_bar::view(s, side));

    let ink = (t.text_3, t.text_1);
    let mut turning = lucide(&icons::REFRESH_CW, 14.0, 1.6).ink(ink);
    if p.loading {
        turning = turning.looping(LoopSpec::rotation(0.7));
    }
    let again = tool_box(s, "Refresh", "Refresh (F5)")
        .w(28.0)
        .child(turning)
        .on_press(move |s: &mut State| pane::refresh(s, side));
    let new = tool(s, &icons::FOLDER_PLUS, 15.0, 1.6, "New folder", &format!("New folder ({MOD_SHIFT_KEY}N)"))
        .on_press(move |s: &mut State, tx: &mut Tx| pane::start_create(s, side, tx));
    b = b.child(again).child(new);
    if !p.local() {
        b = b.child(
            tool(s, &icons::UPLOAD, 14.0, 1.6, "Upload files", "Upload files…")
                .key("upload")
                .on_press(move |s: &mut State, tx: &mut Tx| pick_files(s, side, tx)),
        );
    }
    b
}

fn columns_head(s: &State, side: Side, columns: Columns) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let cell = || row().h(22.0).gap(3.0).items_center().radius(4.0);
    let font = XS.w(500.0);
    let head = |label: &str, key: SortKey| {
        let on = p.sort == key;
        let ink = (if on { t.text_2 } else { t.text_4 }, t.text_2);
        let arrow = if p.descending { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_UP };
        let mut parts = vec![text(label.to_string()).font(font).ink(ink)];
        if on {
            parts.push(lucide(arrow, 11.0, 2.0).ink(ink).key("arrow"));
        }
        if key == SortKey::Size {
            parts.reverse();
        }
        cell()
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .label(label.to_string())
            .on_press(move |s: &mut State| s.sftp.panes[side].sort_by(key))
            .focusable(true)
            .children(parts)
    };
    let mut b = row()
        .w_full()
        .h(26.0)
        .items_center()
        .gap(10.0)
        .pl(12.0)
        .pr(14.0)
        .border_sides([1.0, 0.0, 1.0, 0.0], t.border)
        .border_layout()
        .child(el().w(22.0))
        .child(head("Name", SortKey::Name).grow(1.0));
    if let Some(w) = columns.modified {
        b = b.child(head("Modified", SortKey::Modified).key("modified").w(w));
    }
    b = b.child(head("Size", SortKey::Size).w(columns.size).justify_end());
    if let Some(w) = columns.perms {
        b = b.child(cell().key("perms").w(w).child(text("Permissions").font(font).color(t.text_4)));
    }
    b
}

// ---- the files ----

fn list(s: &State, side: Side, columns: Columns, zone: Option<Zone>) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let shown = p.shown(show_hidden(s));

    // Clicking a message or the row of a new folder only brings the keyboard:
    // what is selected, though hidden by a filter, stays so
    let quiet = |m: El| m.on_background_press(move |_: &mut State, tx: &mut Tx| pane::focus_list(side, tx));
    let mut content = col().w_full().grow(1.0).min_h(0.0).px(6.0).pt(4.0).pb(S3);
    if let Some(new) = &p.creating {
        content = content.child(quiet(new_folder_row(s, side, new, columns)));
    }
    content = if p.loading && p.entries().is_empty() {
        content.child(quiet(state_box().child(spinner(t, false).label("Loading"))).key("reading"))
    } else if let Some(error) = &p.error {
        content.child(quiet(unreadable(s, side, error)).key("unreadable"))
    } else if shown.len() == 0 {
        // The field for a new folder's name is enough to look at
        content.children(p.creating.is_none().then(|| quiet(nothing(s, side)).key("nothing")))
    } else {
        let folder = zone.as_ref().and_then(|z| z.folder.clone());
        let rows = Rows { side, columns, folder, active: s.sftp.active == side, shown: shown.clone() };
        let names = shown.clone();
        // With room to press under the files
        content.pb(S3 + 24.0).child(
            col()
                .key("rows")
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows(
                    shown.len(),
                    ROW,
                    move |_: &State, i| names.get(i).map_or(Cow::Borrowed(""), |e| Cow::Owned(pane::row_key(&e.name))),
                    move |s: &State, i| file_row(s, &rows, i),
                )
                .virtual_rows_version(shown.version),
        )
    };

    let mut b = scroll(t, &files(side), content)
        .key(pane::list_key(side))
        .role("listbox")
        .multiselectable(true)
        .label(s.pv(&format!("{} — {}", p.label(), p.path)))
        .hover_motion(HOVER, HOVER)
        .on_background_press(move |s: &mut State, tx: &mut Tx| {
            tx.animated();
            s.sftp.panes[side].clear_selection();
            pane::focus_list(side, tx);
        })
        // Before its menu, which gives the keyboard back when it closes
        .on_any_press(move |_: &mut State, button, at: PointerEvent, tx: &mut Tx| {
            if button == PointerButton::Secondary && inside(at) {
                pane::focus_list(side, tx);
            }
        })
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| {
            s.sftp.panes[side].clear_selection();
            let items = pane_items(s, side);
            s.open_menu(at.into(), items, tx);
        })
        .focusable(true)
        .no_focus_ring()
        .on_focus_change(move |s: &mut State, on, tx: &mut Tx| {
            let p = &mut s.sftp.panes[side];
            (p.focused, p.ring) = (on, on && (p.ring || tx.focus_visible()));
        })
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| on_key(s, side, e, tx));
    if let Some(cursor) = &p.cursor {
        b = b.active_descendant(pane::row_key(cursor));
    }
    if let Some(z) = zone.filter(|z| z.folder.is_none()) {
        let (fill, ring) = if z.ok { (fade(t.accent_bg, 0.6), t.accent) } else { (Color::TRANSPARENT, t.border_strong) };
        b = b.fill(fill).box_shadow(inset(2.0, ring));
    } else if p.focused && p.ring {
        b = b.radius(R_SM).box_shadow(inset(2.0, t.border_focus));
    }
    drop_target(b, Spot { side, folder: None })
}

/// `inset 0 0 0 <width>`
fn inset(width: f32, color: Color) -> Shadow {
    Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: width, color, inset: true }
}

fn unreadable(s: &State, side: Side, error: &str) -> El {
    let t = s.theme();
    let mut actions = row()
        .gap(S2)
        .mt(S2)
        .child(button(t, Btn::Secondary, None, "Try again").on_press(move |s: &mut State| pane::refresh(s, side)));
    if s.sftp.panes[side].parent().is_some() {
        let up = button(t, Btn::Ghost, None, "Go up");
        actions = actions.child(up.on_press(move |s: &mut State| pane::go_up(s, side)));
    }
    state_box()
        .child(state_title(s, "Couldn’t open this folder"))
        // 48ch
        .child(pv_lines(s, error, XS.mono(), t.danger).align(Align::Center).selectable(true).max_w(48.0 * 6.62))
        .child(actions)
}

fn nothing(s: &State, side: Side) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let b = state_box().pt(S6);
    let filter = p.filter.text.trim();
    if !filter.is_empty() {
        let title = text(format!("No matches for “{filter}”")).font(MD.w(600.0)).color(t.text_1);
        let clear = button(t, Btn::Ghost, None, "Clear filter");
        return b.child(title.align(Align::Center).wrap()).child(
            clear.mt(S2).on_press(move |s: &mut State| s.sftp.panes[side].filter.replace_text("")),
        );
    }
    let hint = if p.local() { "Drag files or folders here from the other side." } else { "Drop files or folders here to upload." };
    let hidden = if p.hidden > 0 { format!("{} — ", plural(p.hidden, "hidden item")) } else { String::new() };
    let b = b
        .child(state_icon(s, &icons::FOLDER_OPEN, t.text_3))
        .child(state_title(s, "This folder is empty"))
        .child(state_sub(s, &(hidden + hint)));
    if p.hidden == 0 {
        return b;
    }
    b.child(button(t, Btn::Ghost, None, "Show hidden").key("show-hidden").mt(S2).on_press(|s: &mut State| toggle_hidden(s)))
}

/// What the rows of a list have in common
struct Rows {
    side: Side,
    columns: Columns,
    /// The folder the dragged files would go in
    folder: Option<String>,
    /// The pane has the focus: its selection is in the accent colour
    active: bool,
    shown: Rc<Shown>,
}

fn row_box() -> El {
    row().w_full().h(ROW).items_center().gap(10.0).pl(6.0).pr(8.0)
}

fn file_row(s: &State, rows: &Rows, i: usize) -> El {
    let Some(e) = rows.shown.get(i) else { return el() };
    let t = s.theme();
    let side = rows.side;
    let p = &s.sftp.panes[side];
    let selected = p.selected.contains(&e.name);
    let into = rows.folder.as_ref() == Some(&e.name);
    // Selected rows one after the other merge into a block
    let joined = |i: Option<usize>| {
        let near = i.and_then(|i| rows.shown.get(i));
        if selected && near.is_some_and(|e| p.selected.contains(&e.name)) { 0.0 } else { R_SM }
    };
    let (top, bottom) = (joined(i.checked_sub(1)), joined(Some(i + 1)));
    let hover = fade(t.bg_hover, 0.75);
    let fill = match (selected, into) {
        (true, _) if rows.active => t.accent_bg_hover,
        (true, false) => t.bg_active,
        // Files dragged from the other side bring the pointer, and its hover
        (false, true) if s.sftp.drag.is_some() => hover,
        (_, true) => t.accent_bg_hover,
        (false, false) => Color::TRANSPARENT,
    };
    let mut b = row_box()
        .corners([top, top, bottom, bottom])
        .fill(fill)
        .role("option")
        .label(e.name.clone())
        .checked(selected)
        .help(e.name.clone());
    if !selected {
        b = b.hover_fill(hover).hover_motion(Anim::INSTANT, Anim::INSTANT);
    }
    if into {
        b = b.box_shadow(inset(1.5, t.accent));
    } else if !selected && rows.active && p.focused && p.cursor.as_ref() == Some(&e.name) {
        b = b.box_shadow(inset(1.0, t.border_strong));
    }
    if let Some(mode) = e.permissions.filter(|_| !p.local()) {
        b = b.help_row(format!("{} ({})", fs::fmt_perms(mode), fs::octal_perms(mode)));
    }

    let (icon, ink) = fs::visual(t, e);
    let dim = if fs::is_hidden(e) { 0.55 } else { 1.0 };
    b = b.child(row().w(22.0).justify_center().opacity(dim).child(lucide(icon, 16.0, 1.5).color(ink)));
    b = match p.renaming.as_ref().filter(|r| r.from == e.name) {
        Some(r) => b.child(rename_input(s, side, r)),
        None => b.child(text(e.name.clone()).font(BASE).color(t.text_1).opacity(dim).grow(1.0).min_w(0.0).truncate()),
    };
    let small = |what: String, w: f32| text(what).font(XS.tnum()).color(t.text_3).w(w).truncate();
    if let Some(w) = rows.columns.modified {
        b = b.child(small(fs::fmt_modified(e.mtime, s.now()), w).key("modified"));
    }
    let size = if e.kind == "file" { fs::fmt_bytes(e.size) } else { String::new() };
    b = b.child(small(size, rows.columns.size).align(Align::End));
    if let Some(w) = rows.columns.perms {
        let perms = e.permissions.map(fs::fmt_perms).unwrap_or_default();
        b = b.child(text(perms).key("perms").font(XS.mono().tracking(0.22)).color(t.text_4).w(w).truncate());
    }

    b = with_actions(b, side, e);
    if fs::is_dir(e) { drop_target(b, Spot { side, folder: Some(e.name.clone()) }) } else { b }
}

/// Pressing, opening, dragging and the menu of a file's row
fn with_actions(b: El, side: Side, e: &FileEntry) -> El {
    let (click, open, menu, drag) = (e.name.clone(), e.name.clone(), e.name.clone(), e.name.clone());
    b.on_press(move |s: &mut State, tx: &mut Tx| {
        let (hidden, held) = (show_hidden(s), tx.mods());
        tx.animated();
        s.sftp.panes[side].click(&click, held.ctrl || held.logo, held.shift, hidden);
        pane::reveal(s, side, tx);
        pane::focus_list(side, tx);
    })
    .focusable(false)
    .on_double_press(move |s: &mut State, tx: &mut Tx| activate(s, side, &open, tx))
    .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| row_menu(s, side, &menu, at, tx))
    .on_drag_payload(move |s: &State| {
        let p = &s.sftp.panes[side];
        // The whole selection when it is grabbed by one of its rows
        let names = if p.selected.contains(&drag) {
            p.selection().iter().map(|e| e.name.clone()).collect()
        } else {
            vec![drag.clone()]
        };
        p.renaming.is_none().then(|| DragPayload::new(Dragged { from: side, names }))
    })
    .drag_threshold(6.0)
    .drag_preview(super::ghost)
    .on_payload_drag_start(|s: &mut State, payload: &DragPayload, tx: &mut Tx| {
        tx.animated();
        s.sftp.drag = payload.downcast_ref::<Dragged>().cloned();
    })
    .on_payload_drag_end(|s: &mut State, _, tx: &mut Tx| super::drag_ended(s, tx))
}

// ---- names being typed ----

/// `.row-input` around a text field
fn name_box(s: &State, field: El) -> El {
    let t = s.theme();
    row()
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .ml(-7.0)
        .items_center()
        .radius(5.0)
        .fill(t.bg_input)
        .border(1.0, t.accent)
        .border_layout()
        .outline(3.0, 0.0, t.accent_bg)
        .child(field)
}
fn name_input(s: &State, key: String, edit: &TextEdit, label: String) -> El {
    let t = s.theme();
    // The padding is the field's own, so that a click there lands in it
    let edges = (22.0 - SM.line_px()) / 2.0;
    let field = text_input(edit, SM.mono()).key(key).single_line().grow(1.0).px(7.0).py(edges).label(label);
    field.color(t.text_1).caret(t.text_1, t.accent_bg_hover)
}

fn rename_input(s: &State, side: Side, r: &Renaming) -> El {
    let field = name_input(s, pane::rename_field(side), &r.name, format!("Rename {}", r.from))
        .on_edit(move |s: &mut State| match &mut s.sftp.panes[side].renaming {
            Some(r) => &mut r.name,
            None => &mut s.ui.spare_edit,
        })
        .on_submit(move |s: &mut State, tx: &mut Tx| {
            pane::commit_rename(s, side, tx);
            pane::focus_list(side, tx);
        })
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            if e.key == Key::Escape {
                s.sftp.panes[side].renaming = None;
                pane::focus_list(side, tx);
            }
            e.key == Key::Escape
        })
        .on_focus_change(move |s: &mut State, on, tx: &mut Tx| {
            if !on && !s.in_field_menu() {
                pane::commit_rename(s, side, tx);
            }
        });
    name_box(s, field)
}

fn new_folder_row(s: &State, side: Side, new: &Creating, columns: Columns) -> El {
    let t = s.theme();
    let field = name_input(s, pane::create_field(side), &new.name, "New folder name".into())
        .on_edit(move |s: &mut State| match &mut s.sftp.panes[side].creating {
            Some(new) => &mut new.name,
            None => &mut s.ui.spare_edit,
        })
        .on_submit(move |s: &mut State, tx: &mut Tx| pane::commit_create(s, side, tx))
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            if e.key == Key::Escape {
                s.sftp.panes[side].creating = None;
                pane::focus_list(side, tx);
            }
            e.key == Key::Escape
        })
        .on_focus_change(move |s: &mut State, on, tx: &mut Tx| {
            if !on && !s.in_field_menu() {
                pane::leave_create(s, side, tx);
            }
        });
    let icon = lucide(&icons::FOLDER_PLUS, 16.0, 1.5).color(t.accent);
    let empty = [columns.modified, Some(columns.size), columns.perms].into_iter().flatten().map(|w| el().w(w));
    row_box()
        .key("new-folder")
        .radius(R_SM)
        .fill(t.accent_bg)
        .child(row().w(22.0).justify_center().child(icon))
        .child(name_box(s, field))
        .children(empty)
}

// ---- over and under the files ----

/// What letting go will do, in words
fn cue(s: &State, zone: &Zone) -> El {
    let t = s.theme();
    let (fill, ink, icon) = if zone.ok {
        (t.accent, t.accent_text, &icons::ARROW_DOWN_TO_LINE)
    } else {
        (t.bg_surface_3, t.text_2, &icons::UNPLUG)
    };
    let enter = Transition::offset(0.0, 6.0).combined(Transition::scale(0.97)).combined(Transition::opacity());
    let pill = row()
        .max_w_full()
        .items_center()
        .gap(8.0)
        .px(14.0)
        .py(8.0)
        .radius(999.0)
        .fill(fill)
        .elevation(t.shadow_pop)
        .child(lucide(icon, 15.0, 1.6).color(ink))
        .child(pv(s, &zone.label, SM.w(500.0), ink));
    row()
        .key("cue")
        .pin(Some(S4), None, Some(S4), Some(54.0))
        .justify_center()
        .animated_changes()
        .transition(Transition::asymmetric(enter, Transition::opacity()).springs(springs(0.18, 0.1)))
        .child(pill)
}

/// Counts, and the one obvious thing to do next
fn status(s: &State, side: Side, width: f32) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let hidden = show_hidden(s);
    let total = p.shown(hidden).len();
    let font = XS.tnum();
    let mut info = row().items_center().gap(8.0);
    if p.selected.is_empty() {
        info = info.child(text(plural(total, "item")).font(font).color(t.text_3));
    } else {
        let bytes: i64 = p.selection().iter().filter(|e| e.kind == "file").map(|e| e.size).sum();
        let size = if bytes > 0 { format!(" · {}", fs::fmt_bytes(bytes)) } else { String::new() };
        info = info
            .child(text(p.selected.len().to_string()).key("selected").font(font.w(600.0)).color(t.text_1))
            .child(text(format!("of {total} selected{size}")).font(font).color(t.text_3));
    }
    if p.hidden > 0 {
        let label = if hidden { "Hide hidden".to_string() } else { format!("{} hidden", p.hidden) };
        info = info.child(
            row()
                .key("hidden")
                .px(6.0)
                .py(2.0)
                .radius(999.0)
                .fill(t.bg_surface_2)
                .hover_fill(t.bg_surface_3)
                .hover_group_pointer()
                .hover_motion(HOVER, HOVER)
                .label(label.clone())
                .on_press(|s: &mut State| toggle_hidden(s))
                .focusable(true)
                .child(text(label).font(font).ink((t.text_3, t.text_1))),
        );
    }

    let send = sending(s, side);
    let next = match send.reason {
        Some(why) => Some(text(why).key("hint").font(XS).color(t.text_4).shrink().min_w(0.0).truncate()),
        None if send.items.is_empty() => None,
        None => Some(send_button(s, side, &send, (width - S3 - S2) * 0.62)),
    };
    let from = if side == 0 { -6.0 } else { 6.0 };
    let enter = Transition::offset(from, 0.0).combined(Transition::opacity());
    let motion = Transition::asymmetric(enter, Transition::opacity()).springs(springs(0.16, 0.1));
    row()
        .w_full()
        .min_h(40.0)
        .items_center()
        .justify_between()
        .gap(S3)
        .pl(S3)
        .pr(S2)
        .py(5.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(info)
        .children(next.map(|e| e.animated_changes().transition(motion)))
}

fn send_button(s: &State, side: Side, send: &Sending, max_width: f32) -> El {
    let t = s.theme();
    let n = send.items.len();
    let label = if n > 1 { format!("{} · {n}", send.label) } else { send.label.clone() };
    let arrow = |i| lucide(i, 13.0, 2.0).color(t.accent_text);
    let mut b = btn(t, Btn::Primary)
        .key("send")
        .shrink()
        .min_w(0.0)
        .max_w(max_width)
        .px(11.0)
        .py(5.0)
        .label(s.pv(&label))
        .help(s.pv(&format!("{} — you can also drag, or double-click a file", send.label)))
        .on_press(move |s: &mut State, tx: &mut Tx| self::send(s, side, tx));
    if side == 1 {
        b = b.child(arrow(&icons::ARROW_LEFT));
    }
    b = b.child(pv(s, &label, SM.w(500.0), t.accent_text));
    if side == 0 { b.child(arrow(&icons::ARROW_RIGHT)) } else { b }
}
