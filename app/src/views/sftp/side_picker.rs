//! Chooses what one side of the SFTP page shows: this computer or a host. It
//! opens under the pane's switcher, and is the page of a pane with no host.

use super::pane::{self, Side};
use crate::icons;
use crate::logic::hosts::is_ssh;
use crate::logic::platform::THIS_COMPUTER;
use crate::logic::{by_name, matches_query};
use crate::sessions::{Kind, Status};
use crate::state::State;
use crate::theme::{MD, R_MD, S2, S3, S5, SM, StyleExt, XS};
use crate::ui::{PRESS, avatar, lucide, pv, pv_lines, scroll};
use liteterm_core::store::models::Host;
use rune::{Align, Color, Cursor, El, Key, KeyEvent, Spring, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use std::cmp::Reverse;

#[derive(Default)]
pub struct SidePicker {
    query: TextEdit,
    /// The row the arrow keys and Enter are on
    active: usize,
}

/// Which of a pane's two pickers
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Switcher,
    Page,
}

fn picker(s: &mut State, side: Side, at: At) -> Option<&mut SidePicker> {
    let p = &mut s.sftp.panes[side];
    if at == At::Page { Some(&mut p.chooser) } else { p.picker.as_mut() }
}

pub fn field(side: Side, at: At) -> String {
    format!("pick-{side}-{}", if at == At::Page { "page" } else { "switcher" })
}
fn list_key(side: Side, at: At) -> String {
    field(side, at) + "-list"
}
fn row_key(id: Option<i64>) -> String {
    id.map_or("pick-local".into(), |id| format!("pick-{id}"))
}

fn connected(s: &State, host: i64) -> bool {
    s.sessions.tabs.iter().any(|t| t.host_id == Some(host) && t.kind == Kind::Ssh && t.status == Status::Connected)
}

/// This computer, if the search leaves it, and the hosts: the connected ones
/// lead, as they open instantly
fn found<'a>(s: &'a State, query: &str) -> (bool, Vec<&'a Host>) {
    let fits = |h: &&Host| is_ssh(h) && matches_query(query, &[&h.label, &h.address, &h.username]);
    let mut hosts: Vec<&Host> = s.data.hosts.iter().filter(fits).collect();
    let rank = |h: &Host| (!connected(s, h.id), Reverse(h.last_used_at.unwrap_or(0)));
    hosts.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| by_name(&a.label, &b.label)));
    (matches_query(query, &["local this pc mac computer windows linux"]), hosts)
}

/// `host`: None for this computer
fn choose(s: &mut State, side: Side, host: Option<i64>, tx: &mut Tx) {
    // Nothing has the keyboard then, not a button beside the list
    tx.blur();
    match host {
        Some(id) => pane::choose_host(s, side, id, tx),
        None => pane::choose_local(s, side, tx),
    }
}

fn on_key(s: &mut State, side: Side, at: At, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(p) = picker(s, side, at) else { return false };
    let (active, query) = (p.active, p.query.text.clone());
    let (local, hosts) = found(s, &query);
    let all: Vec<Option<i64>> = local.then_some(None).into_iter().chain(hosts.iter().map(|h| Some(h.id))).collect();
    let next = match e.key {
        Key::Down => active + 1,
        Key::Up => active + all.len().max(1) - 1,
        Key::Enter => {
            if let Some(&host) = all.get(active) {
                choose(s, side, host, tx);
            }
            return true;
        }
        Key::Escape => {
            if !query.is_empty() {
                if let Some(p) = picker(s, side, at) {
                    *p = SidePicker::default();
                    p.query.focused = true;
                }
            } else if at == At::Switcher {
                tx.blur();
                pane::close_picker(s, side, tx);
            }
            return true;
        }
        _ => return false,
    };
    if all.is_empty() {
        return false;
    }
    let next = next % all.len();
    if let Some(p) = picker(s, side, at) {
        p.active = next;
    }
    tx.scroll_into_view_in(list_key(side, at), row_key(all[next]));
    true
}

// ---- on screen ----

pub fn view(s: &State, side: Side, at: At) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let Some(me) = (if at == At::Page { Some(&p.chooser) } else { p.picker.as_ref() }) else { return col() };
    let (local, hosts) = found(s, &me.query.text);
    // On the page of a pane with no host nothing is in use yet
    let used = |host: Option<i64>| at == At::Switcher && if host.is_none() { p.local() } else { p.host == host };
    let item = |i: usize, host: Option<i64>| {
        let fill = match (used(host), me.active == i) {
            (true, _) => t.accent_bg,
            (_, true) => t.bg_hover,
            _ => Color::TRANSPARENT,
        };
        item(side, at, i, host).fill(fill).checked(used(host))
    };

    let mut list = col().w_full().gap(1.0).role("listbox").label("Choose a location");
    if local {
        let tile = row()
            .size(30.0, 30.0)
            .items_center()
            .justify_center()
            .radius(R_MD)
            .fill(t.accent_bg)
            .child(lucide(&icons::LAPTOP, 15.0, 1.5).color(t.accent));
        let name = text(THIS_COMPUTER).font(NAME).color(t.text_1);
        let sub = text("Local files").font(XS.leading(1.3)).color(t.text_3);
        list = list.child(item(0, None).label(THIS_COMPUTER).child(tile).child(lines(name, sub)));
    }
    if !hosts.is_empty() {
        let any = s.sessions.tabs.iter().any(|t| t.kind == Kind::Ssh && t.status == Status::Connected);
        let title = text(if any { "SERVERS" } else { "SAVED HOSTS" }).font(XS.w(600.0).tracking(0.44)).color(t.text_4);
        list = list.child(row().key("title").mt(6.0).mx(8.0).mb(2.0).child(title));
    }
    for (i, h) in hosts.iter().enumerate() {
        let name = pv(s, &h.label, NAME, t.text_1);
        let sub = pv(s, &format!("{}@{}", h.username, h.address), XS.leading(1.3).mono(), t.text_3);
        let row = item(i + usize::from(local), Some(h.id))
            .label(s.pv(&h.label))
            .child(avatar::planet(s, h, 30.0))
            .child(lines(name, sub));
        list = list.child(if connected(s, h.id) { row.child(live(s)) } else { row });
    }
    if !local && hosts.is_empty() {
        let none = if s.data.hosts.is_empty() {
            "No saved hosts yet — add one in Hosts.".to_string()
        } else {
            format!("No hosts match “{}”", me.query.text.trim())
        };
        list = list.child(pv_lines(s, &none, SM, t.text_4).key("none").align(Align::Center).px(S3).py(S5));
    }

    // Both give way when there is not enough room, the box a little too
    let list = scroll(t, &list_key(side, at), list).shrink().min_h(0.0);
    let list = list.on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| on_key(s, side, at, e, tx));
    col().w_full().shrink().min_h(0.0).gap(S2).child(search(s, side, at, me)).child(list)
}

const NAME: TextStyle = TextStyle::new(13.0, 600.0).lh(16.9);

fn lines(name: El, sub: El) -> El {
    col().grow(1.0).min_w(0.0).child(name).child(sub)
}

/// `.sp-row`
fn item(side: Side, at: At, i: usize, host: Option<i64>) -> El {
    row()
        .key(row_key(host))
        .w_full()
        .items_center()
        .gap(10.0)
        .px(8.0)
        .py(7.0)
        .radius(R_MD)
        .motion(Spring::new(0.08, 0.0))
        .press_scale(0.985)
        .press_motion(PRESS, PRESS)
        .role("option")
        .focusable(true)
        .on_hover_change(move |s: &mut State, on, _: &mut Tx| {
            if on && let Some(p) = picker(s, side, at) {
                p.active = i;
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| choose(s, side, host, tx))
}

/// `.sp-live`
fn live(s: &State) -> El {
    let t = s.theme();
    row()
        .items_center()
        .gap(5.0)
        .help("Connected — opens instantly")
        .child(el().size(6.0, 6.0).radius(3.0).fill(t.success))
        .child(text("Connected").font(XS).color(t.success))
}

/// `.sp-search`
fn search(s: &State, side: Side, at: At, me: &SidePicker) -> El {
    let t = s.theme();
    let focused = me.query.focused;
    let input = text_input(&me.query, MD)
        .key(field(side, at))
        .single_line()
        .grow(1.0)
        // What Chrome gives an <input>
        .px(2.0)
        .py(1.0)
        .placeholder("Search hosts", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Search hosts")
        .on_edit(move |s: &mut State| {
            let p = &mut s.sftp.panes[side];
            match (at, &mut p.picker) {
                (At::Page, _) => &mut p.chooser.query,
                (At::Switcher, Some(open)) => &mut open.query,
                (At::Switcher, None) => &mut s.ui.spare_edit,
            }
        })
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| on_key(s, side, at, e, tx))
        .on_input_change(move |s: &mut State, _: &mut Tx| {
            if let Some(p) = picker(s, side, at) {
                p.active = 0;
            }
        });
    let b = row()
        .w_full()
        .h(34.0)
        .shrink()
        .min_h(24.3)
        .items_center()
        .gap(8.0)
        .px(11.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, if focused { t.accent } else { t.border })
        .border_layout()
        .child(lucide(&icons::SEARCH, 14.0, 1.5).color(if focused { t.text_3 } else { t.text_4 }))
        .child(input.cursor(Cursor::Text));
    if focused { b.outline(3.0, 0.0, t.accent_bg) } else { b }
}
