//! Port forwards.

use crate::icons;
use crate::logic::forwards::{forward_address, kind_of, started_text};
use crate::logic::platform::THIS_COMPUTER_LOWER;
use crate::logic::{by_name, matches_query};
use crate::sessions::{Connect, Status};
use crate::state::{State, ToastKind, act};
use crate::theme::{R_SM, SM, XS};
use crate::ui::form::search_field;
use crate::ui::menu::{At, Item};
use crate::ui::page::{self, ROW_TITLE};
use crate::ui::{Btn, Tone, btn_icon, button, chip, lucide, pv, pv_whole_then, switch};
use liteterm_core::store::models::PortForward;
use rune::{Color, Cx, El, Span, Spring, TextEdit, Tx, col, el, rich, row, text};
use std::collections::HashMap;

#[derive(Default)]
pub struct Forwards {
    query: TextEdit,
    /// On their way up or down: the switch is busy and takes no more clicks
    pending: HashMap<i64, Pending>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pending {
    Connecting,
    Starting,
    Stopping,
}

pub fn entered(s: &mut State) {
    s.forwards.query = TextEdit::default();
    if !s.data.hosts_loaded {
        s.load_hosts();
    }
    s.load_forwards();
}

fn host_label(s: &State, id: i64) -> String {
    s.data.host(id).map_or_else(|| format!("host #{id}"), |h| h.label.clone())
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    Connected,
    Connecting,
    Idle,
}
fn link(s: &State, host: i64) -> Link {
    match s.sessions.of_host(host).map(|t| t.status) {
        Some(Status::Connected) => Link::Connected,
        Some(status) if status.pending() || status == Status::Reconnecting => Link::Connecting,
        _ => Link::Idle,
    }
}

fn active(s: &State, id: i64) -> bool {
    s.data.active_forwards.contains(&id)
}

fn status_text(s: &State, f: &PortForward) -> String {
    match s.forwards.pending.get(&f.id) {
        Some(Pending::Connecting) => format!("Connecting to {}…", host_label(s, f.host_id)),
        Some(Pending::Starting) => "Starting…".into(),
        Some(Pending::Stopping) => "Stopping…".into(),
        None if active(s, f.id) && f.kind == "remote" => "Server listening".into(),
        None if active(s, f.id) => "Listening".into(),
        None if link(s, f.host_id) == Link::Connected => "Stopped".into(),
        None => "Host offline".into(),
    }
}

// ---- actions ----

fn toggle(s: &mut State, id: i64) {
    if s.forwards.pending.contains_key(&id) {
        return;
    }
    let Some(f) = s.data.forwards.iter().find(|f| f.id == id).cloned() else { return };
    if active(s, id) {
        s.forwards.pending.insert(id, Pending::Stopping);
        return s.stop_forward(id, move |s, result, tx| {
            s.forwards.pending.remove(&id);
            tx.animated();
            if let Err(e) = result {
                s.error(e);
            }
        });
    }
    if link(s, f.host_id) == Link::Connected {
        return start(s, f);
    }
    s.forwards.pending.insert(id, Pending::Connecting);
    let host = f.host_id;
    let failures = s.sessions.connect_failures.get(&host).copied().unwrap_or(0);
    s.connect(host, None, Connect { silent: true, split: None });
    s.when_connected(host, failures, move |s, session| {
        if session.is_some() {
            return start(s, f);
        }
        s.forwards.pending.remove(&id);
        s.error(format!("Couldn’t connect to {} — the tunnel was not started", host_label(s, host)));
    });
}

fn start(s: &mut State, f: PortForward) {
    s.forwards.pending.insert(f.id, Pending::Starting);
    s.start_forward(f.id, move |s, result, tx| {
        s.forwards.pending.remove(&f.id);
        tx.animated();
        if let Err(e) = result {
            return s.error(e);
        }
        let started = s.pv(&started_text(&f, &host_label(s, f.host_id)));
        let copy = act(move |s, tx| copy_address(s, &f, tx));
        s.toast_with(ToastKind::Success, started, Some(("Copy", copy)), 4000);
    });
}

fn copy_address(s: &mut State, f: &PortForward, tx: &mut Tx) {
    let at = forward_address(f);
    s.copy(tx, at.address, if at.on_server { "Server address copied" } else { "Address copied" });
}
fn copy_label(f: &PortForward) -> &'static str {
    if f.kind == "remote" { "Copy server address" } else { "Copy local address" }
}

fn edit(s: &mut State, f: &PortForward, tx: &mut Tx) {
    // A team forward this account only views can be started, not changed
    if s.can_edit(f.team_id.as_deref()) {
        s.open_forward(Some(f.clone()), tx);
    }
}

fn menu(s: &mut State, f: &PortForward, at: At, tx: &mut Tx) {
    let read_only = !s.can_edit(f.team_id.as_deref());
    let (one, two, three) = (f.clone(), f.clone(), f.clone());
    let items = vec![
        Item::new("Edit", &icons::PENCIL, move |s, tx| edit(s, &one, tx)).disabled(read_only),
        Item::new(copy_label(f), &icons::COPY, move |s, tx| copy_address(s, &two, tx)),
        Item::new("Delete", &icons::TRASH_2, move |s, _| remove(s, &three)).danger().disabled(read_only),
    ];
    s.open_menu(at, items, tx);
}

/// Gone at once; Undo puts it back
fn remove(s: &mut State, f: &PortForward) {
    let gone = f.clone();
    s.remove_forward(f.id, move |s, result, tx| {
        tx.animated();
        if let Err(e) = result {
            return s.error(format!("Could not delete: {e}"));
        }
        let message = format!("Deleted “{}”", gone.name);
        let undo = act(move |s, _| {
            s.save_forward(PortForward { id: 0, ..gone.clone() }, |s, result, tx| {
                if let Err(e) = result {
                    tx.animated();
                    s.error(e);
                }
            });
        });
        s.toast_with(ToastKind::Info, message, Some(("Undo", undo)), 6000);
    });
}

// ---- drawing ----

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = s.theme();
    let all = &s.data.forwards;
    let new = |label: &str| button(t, Btn::Primary, Some((&icons::PLUS, 14.0, 2.0)), label);
    let new_forward = || new("New forward").on_press(|s: &mut State, tx: &mut Tx| s.open_forward(None, tx));
    let about = format!(
        "Reach a service behind an SSH host from {THIS_COMPUTER_LOWER}, share one of yours with the server, or browse \
         through it with a SOCKS proxy."
    );
    let actions = if s.data.hosts.is_empty() { vec![] } else { vec![new_forward()] };
    let mut page = page::page().child(page::header(t, "Port Forwarding", all.len(), Some(&about), actions));
    if !all.is_empty() {
        page = page.child(toolbar(s));
    }
    let query = &s.forwards.query.text;
    let listed = || {
        let mut listed: Vec<_> = all
            .iter()
            .filter(|f| {
                let (host, kind) = (host_label(s, f.host_id), kind_of(&f.kind).label);
                let (local, remote) = (f.local_port.to_string(), f.remote_port.to_string());
                matches_query(query, &[&f.name, &host, &f.remote_host, &local, &remote, kind])
            })
            .collect();
        listed.sort_by(|a, b| by_name(&a.name, &b.name));
        listed
    };
    let content = if s.data.hosts.is_empty() {
        page::empty_hero(
            t,
            &icons::ARROW_LEFT_RIGHT,
            "Add a host first",
            "Forwards tunnel through an SSH connection, so they need a saved host to go through.",
            vec![new("New host").on_press(|s: &mut State, tx: &mut Tx| s.new_host(Default::default(), tx))],
        )
    } else if all.is_empty() {
        let (before, code) = ("For example, open a database that only listens on the server at ", "localhost:5432");
        let span = Span::new(before.len(), before.len() + code.len()).mono().size(11.4).color(t.text_2);
        page::empty_hero_with(
            t,
            &icons::ARROW_LEFT_RIGHT,
            "No forwards yet",
            rich(format!("{before}{code} on {THIS_COMPUTER_LOWER}."), vec![span]),
            vec![new_forward()],
        )
    } else {
        match listed() {
            none if none.is_empty() => page::no_results(t, format!("No forwards match “{}”", query.trim())),
            listed => page::inset_list(t, 58.0, listed.into_iter().map(|f| forward_row(s, f))),
        }
    };
    page.child(page::page_scroll(t, "forwards-scroll", content))
}

fn dot(size: f32, color: Color) -> El {
    el().size(size, size).radius(size / 2.0).fill(color)
}

fn toolbar(s: &State) -> El {
    let t = s.theme();
    let search = search_field(
        s,
        "forwards-search",
        &s.forwards.query,
        "Search by name, host or port",
        "Search forwards",
        |s| &mut s.forwards.query,
    );
    let up = s.data.forwards.iter().filter(|f| active(s, f.id)).count();
    let count = if up > 0 { format!("{up} active") } else { "None active".into() };
    page::toolbar(vec![
        search.w(320.0).shrink(),
        el().grow(1.0),
        row()
            .items_center()
            .gap(6.0)
            .child(dot(7.0, if up > 0 { t.success } else { t.text_4 }))
            .child(text(count).font(SM).color(t.text_3)),
    ])
}

fn forward_row(s: &State, f: &PortForward) -> El {
    let t = s.theme();
    let (id, up, busy) = (f.id, active(s, f.id), s.forwards.pending.get(&f.id).copied());
    let row_key = format!("forward-{id}");
    let host = host_label(s, f.host_id);

    let mut title = row().min_w(0.0).items_center().gap(8.0).child(pv(s, &f.name, ROW_TITLE, t.text_1));
    if f.kind != "local" {
        let kind = kind_of(&f.kind);
        title = title.child(chip(t, Tone::Neutral, kind.label).help(kind.hint));
    }
    if f.auto_start {
        title = title.child(chip(t, Tone::Neutral, "Auto").help("Starts whenever the host connects"));
    }
    let title = title.children(page::vault_chip(s, f.team_id.as_deref()));

    let code = SM.mono();
    let words = |shown: String, ink: Color| text(shown).font(code).color(ink);
    let dest = |rest: String| pv_whole_then(s, &s.privacy.host_text(&f.remote_host), &rest, code, t.text_2);
    let here = || words(format!("localhost:{}", f.local_port), t.text_1);
    let (from, arrow, to) = match f.kind.as_str() {
        "remote" => (
            row().child(pv(s, &format!("{host}:{}", f.remote_port), code, t.text_1)),
            &icons::ARROW_LEFT,
            dest(format!(":{} here", f.local_port)),
        ),
        "dynamic" => (here(), &icons::ARROW_RIGHT, words("any address".into(), t.text_2).shrink().truncate()),
        _ => (here(), &icons::ARROW_RIGHT, dest(format!(":{}", f.remote_port))),
    };
    let route = row().min_w(0.0).items_center().gap(6.0).child(from).child(lucide(arrow, 11.0, 1.75).color(t.text_4)).child(to);

    let link = link(s, f.host_id);
    let light = match link {
        Link::Connected => t.success,
        Link::Connecting => t.warning,
        Link::Idle => t.text_4,
    };
    let state = format!("· {}", status_text(s, f));
    let state = pv(s, &state, XS, if up && busy.is_none() { t.success } else { t.text_4 });
    let via = row()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .child(dot(6.0, light))
        .child(pv(s, &format!("via {host}"), XS, t.text_3))
        // A long host name is cut, what the tunnel does never
        .child(row().child(state));

    let of = |act: fn(&mut State, &PortForward, &mut Tx)| {
        let f = f.clone();
        move |s: &mut State, tx: &mut Tx| act(s, &f, tx)
    };
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .radius(R_SM)
        .role("button")
        .label(s.pv(&format!("Edit {}", f.name)))
        .focusable(true)
        .on_press(of(edit))
        .child(title)
        .child(route)
        .child(via);

    let more_key = format!("forward-more-{id}");
    let actions = page::row_actions([
        btn_icon(t, &icons::COPY, 14.0, 1.5, format!("Copy {}", forward_address(f).address))
            .help(copy_label(f))
            .on_press(of(copy_address)),
        btn_icon(t, &icons::MORE_HORIZONTAL, 15.0, 1.5, s.pv(&format!("Options for {}", f.name)))
            .key(more_key.clone())
            .on_press({
                let f = f.clone();
                move |s: &mut State, tx: &mut Tx| {
                    let at = At::pressed(tx, more_key.clone());
                    menu(s, &f, at, tx);
                }
            }),
    ]);

    let on = match busy {
        Some(busy) => busy != Pending::Stopping || up,
        None => up,
    };
    let help = match link {
        _ if up => "Stop tunnel",
        Link::Connected => "Start tunnel",
        _ => "Connect and start",
    };
    let mut flip = switch(t, on)
        .ml(4.0)
        .label(s.pv(&format!("{} {}", if up { "Stop" } else { "Start" }, f.name)))
        .checked(on)
        .help(help)
        .on_press(move |s: &mut State, _: &mut Tx| toggle(s, id));
    if busy.is_some() {
        flip = flip.opacity(0.6);
    }

    let tile = page::row_tile(t, if up { Tone::Success } else { Tone::Neutral }, &icons::ARROW_LEFT_RIGHT, 15.0, 1.75);
    let own = f.clone();
    let actions = page::stay_with_focus(s, actions, &row_key);
    page::knows_focus(page::list_row(t), row_key)
        .py(11.0)
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| menu(s, &own, at.into(), tx))
        .child(tile.animated_changes().motion(Spring::new(0.2, 0.0)))
        .child(main)
        .child(actions)
        .child(flip)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::sessions::Kind;
    use crate::state::View;
    use crate::testing::Ui;
    use liteterm_core::ssh::pool::StatusEvent;
    use rune::Key;

    /// The silent connect the switch asked for turns out like this
    fn connect_ends(ui: &mut Ui, status: &str) {
        let event = StatusEvent {
            session_id: 5,
            status: status.into(),
            error: None,
            attempt: None,
            max_attempts: None,
            retry_in_ms: None,
            reason: None,
        };
        ui.0.update(|s, tx| {
            s.attach(5, Kind::Ssh, Some(1), "web-01".into(), "192.0.2.10".into(), None, true, tx);
            s.session_status(event, tx);
        });
        ui.settle();
    }

    #[test]
    fn a_tunnel_waits_for_its_host() {
        let mut ui = Ui::new(|s| s.open_view(View::Forwards));
        assert!(ui.sees("1 active") && ui.sees("· Host offline") && ui.sees("· Listening"));
        ui.click("Start Webhook to laptop");
        assert!(ui.sees("· Connecting to web-01…"));
        connect_ends(&mut ui, "connected");
        assert_eq!(ui.s().forwards.pending.get(&2), Some(&Pending::Starting));
        // Busy: another click changes nothing
        ui.click("Start Webhook to laptop");
        assert_eq!(ui.s().forwards.pending.get(&2), Some(&Pending::Starting));
    }

    #[test]
    fn a_host_that_fails_leaves_the_tunnel_down() {
        let mut ui = Ui::new(|s| s.open_view(View::Forwards));
        ui.click("Start Webhook to laptop");
        connect_ends(&mut ui, "error");
        assert!(ui.sees("Couldn’t connect to web-01") && ui.s().forwards.pending.is_empty());
        assert!(ui.sees("· Host offline"));
    }

    #[test]
    fn a_row_keeps_its_actions_until_the_focus_goes_elsewhere() {
        let mut ui = Ui::new(|s| s.open_view(View::Forwards));
        ui.click("Start Webhook to laptop");
        assert_eq!(ui.s().ui.focus_row.as_deref(), Some("forward-2"));
        // From row to row, whichever of the two is told first
        ui.click("Stop Production database");
        assert_eq!(ui.s().ui.focus_row.as_deref(), Some("forward-1"));
        ui.click("Search forwards");
        assert_eq!(ui.s().ui.focus_row, None);
    }

    #[test]
    fn a_long_host_name_is_cut_before_what_the_tunnel_does() {
        let width = |name: &'static str| {
            let ui = Ui::new(|s| {
                s.data.hosts.iter_mut().filter(|h| h.id == 1).for_each(|h| h.label = name.into());
                s.open_view(View::Forwards);
            });
            let state = ui.0.elements().into_iter().find(|e| e.text.as_deref() == Some("· Host offline"));
            state.expect("a tunnel that waits for its host").rect[2]
        };
        const LONG: &str = "the application server behind the load balancer in the second data centre, kept for the old customers";
        assert_eq!(width(LONG), width("web-01"));
    }

    #[test]
    fn a_label_opens_its_list_and_the_apps_words_are_not_private() {
        let mut ui = Ui::new(|s| {
            s.open_view(View::Forwards);
            // A host that goes by a word of the dialog
            s.data.hosts.iter_mut().filter(|h| h.id == 1).for_each(|h| h.label = "server".into());
            s.privacy.enabled = true;
            s.relearn_privacy();
        });
        ui.click("New forward");
        ui.click("Remote");
        let [x, y, ..] = ui.0.elements().iter().find(|e| e.text.as_deref() == Some("Through host")).unwrap().rect;
        ui.click_at(x + 4.0, y + 4.0);
        assert!(ui.s().ui.select.is_some());
        ui.click("server-01");
        assert!(ui.sees("Programs on server-01 connect to localhost on this port"));
        assert!(ui.sees("Only programs on the server itself can reach the port."));
    }

    #[test]
    fn searching_by_port_and_editing() {
        let mut ui = Ui::new(|s| {
            s.cloud.teams.iter_mut().for_each(|t| t.role = "viewer".into());
            s.open_view(View::Forwards);
        });
        // Its team's hosts can be viewed, not changed
        ui.click("Edit Office proxy");
        assert!(ui.s().dialogs.forward.is_none());
        ui.click("Search forwards");
        ui.type_text("5432 db");
        assert!(ui.sees("Production database") && !ui.sees("Office proxy"));
        ui.click("Edit Production database");
        assert!(ui.sees("Edit Forward"));
        ui.click("Local port");
        ui.key(Key::Backspace);
        ui.type_text("x");
        assert!(!ui.sees("Numbers only"));
        ui.click("Save changes");
        assert!(ui.sees("Numbers only"));
        ui.click("SOCKS");
        assert!(ui.sees("Any address") && !ui.sees("Destination host"));
        ui.click("Cancel");
        assert!(ui.s().dialogs.forward.is_none());
    }
}
