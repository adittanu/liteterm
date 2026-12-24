//! The host keys this computer trusts.

use super::fetched::{self, Fetched};
use crate::icons;
use crate::logic::when::{date_time, parse_sql_date, relative_age};
use crate::logic::{by_name_numeric, matches_query, plural};
use crate::state::{State, View};
use crate::theme::{SM, StyleExt, Theme, XS};
use crate::ui::form::search_field;
use crate::ui::page::{self, ROW_TITLE};
use crate::ui::{Btn, Tone, btn, btn_icon, btn_icon_danger, button, pv_whole};
use liteterm_core::commands::hosts;
use liteterm_core::store::models::KnownHostRow;
use rune::{Cx, El, Span, TextEdit, TextStyle, Tx, col, el, rich, row, text};

#[derive(Default)]
pub struct Known {
    pub keys: Fetched<KnownHostRow>,
    query: TextEdit,
}

pub fn entered(s: &mut State) {
    s.known = Known::default();
    refresh(s);
}

/// The keys may have changed: an import, or a sync from another device
pub fn refresh(s: &mut State) {
    if s.ui.view == View::Known {
        fetched::read(s, |s| &mut s.known.keys, |c| hosts::list_known_hosts(&c.db));
    }
}

// ---- one row per server, its keys nested underneath ----

struct Server<'a> {
    host: &'a str,
    keys: Vec<&'a KnownHostRow>,
    added_at: Option<i64>,
}

fn servers(rows: &[KnownHostRow]) -> Vec<Server<'_>> {
    let mut out: Vec<Server> = vec![];
    for k in rows {
        let added = parse_sql_date(&k.added_at, true);
        match out.iter_mut().find(|g| g.host == k.host) {
            Some(g) => {
                g.keys.push(k);
                g.added_at = [g.added_at, added].into_iter().flatten().min();
            }
            None => out.push(Server { host: &k.host, keys: vec![k], added_at: added }),
        }
    }
    for g in &mut out {
        g.keys.sort_by_key(|k| rank(&k.key_type));
    }
    out.sort_by(|a, b| by_name_numeric(a.host, b.host));
    out
}

fn rank(key_type: &str) -> usize {
    ["ed25519", "ecdsa", "rsa"].iter().position(|k| key_type.contains(k)).unwrap_or(3)
}

fn key_label(key_type: &str) -> String {
    match rank(key_type) {
        0 => "ED25519".into(),
        1 => "ECDSA".into(),
        _ if key_type == "ssh-rsa" || key_type.starts_with("rsa") => "RSA".into(),
        _ => key_type.strip_prefix("ssh-").unwrap_or(key_type).to_uppercase(),
    }
}

// ---- actions ----

fn forget_key(s: &mut State, host: String, key_type: String) {
    let label = key_label(&key_type);
    s.confirm(
        format!("Forget the {label} key for {host}?"),
        "The next connection will ask you to verify this server again.",
        "Forget key",
        true,
        move |s, _| {
            let (h, k) = (host.clone(), key_type.clone());
            let (host, key_type, label) = (host.clone(), key_type.clone(), label.clone());
            s.db(move |c| hosts::delete_known_host_entry(&c.db, h, k), move |s, result, tx| {
                tx.animated();
                match result {
                    Ok(()) => {
                        s.known.keys.rows.retain(|e| e.host != host || e.key_type != key_type);
                        s.info(format!("Forgot {label} key for {host}"));
                    }
                    Err(e) => {
                        s.error(e);
                        refresh(s);
                    }
                }
            });
        },
    );
}

fn forget_server(s: &mut State, host: &str) {
    let types: Vec<String> =
        s.known.keys.rows.iter().filter(|k| k.host == host).map(|k| k.key_type.clone()).collect();
    let host = host.to_string();
    if let [only] = &types[..] {
        return forget_key(s, host, only.clone());
    }
    s.confirm(
        format!("Forget {host}?"),
        format!(
            "All {} saved keys are removed. The next connection will ask you to verify this server again.",
            types.len()
        ),
        "Forget server",
        true,
        move |s, _| {
            let (h, types, host) = (host.clone(), types.clone(), host.clone());
            s.db(
                move |c| types.into_iter().try_for_each(|k| hosts::delete_known_host_entry(&c.db, h.clone(), k)),
                move |s, result, tx| {
                    tx.animated();
                    match result {
                        Ok(()) => s.info(format!("Forgot {host}")),
                        Err(e) => s.error(e),
                    }
                    refresh(s);
                },
            );
        },
    );
}

// ---- drawing ----

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = s.theme();
    let keys = &s.known.keys.rows;
    let servers = servers(keys);
    let import = |label: &str| {
        button(t, Btn::Secondary, Some((&icons::FILE_DOWN, 14.0, 1.5)), label)
            .on_press(|s: &mut State, tx: &mut Tx| s.open_import(tx))
    };
    let mut page = page::page().child(page::header(
        t,
        "Known Hosts",
        servers.len(),
        Some("Servers you’ve verified. You’ll be warned if a server’s key ever changes."),
        vec![import("Import")],
    ));
    if !servers.is_empty() {
        let search = search_field(
            s,
            "known-search",
            &s.known.query,
            "Search hosts or fingerprints",
            "Search known hosts",
            |s| &mut s.known.query,
        );
        page = page.child(page::toolbar(vec![
            search.w(320.0).shrink(),
            el().grow(1.0),
            text(plural(keys.len(), "key")).font(SM).color(t.text_3),
        ]));
    }
    let query = &s.known.query.text;
    let listed: Vec<_> = servers
        .into_iter()
        .filter(|g| {
            let mut fields = vec![g.host];
            fields.extend(g.keys.iter().flat_map(|k| [k.key_type.as_str(), &k.fingerprint]));
            matches_query(query, &fields)
        })
        .collect();
    let content = if let Some(e) = s.known.keys.stand_in(t, "Couldn’t read known hosts", refresh) {
        e
    } else if keys.is_empty() {
        let (before, file) = (
            "A server’s key is saved the first time you verify it on connect. You can also bring in the ones from ",
            "~/.ssh/known_hosts",
        );
        let code = Span::new(before.len(), before.len() + file.len()).mono().size(11.4);
        page::empty_hero_with(
            t,
            &icons::SHIELD_CHECK,
            "No trusted servers yet",
            rich(format!("{before}{file}."), vec![code]),
            vec![import("Import from ~/.ssh")],
        )
    } else if listed.is_empty() {
        page::no_results(t, format!("No servers match “{}”", query.trim()))
    } else {
        page::inset_list(t, 58.0, listed.iter().map(|g| server_row(s, t, g)))
    };
    page.child(page::page_scroll(t, "known-scroll", content))
}

const KEY_TYPE: TextStyle = TextStyle::new(10.0, 500.0).lh(15.0).tracking(0.4);

fn server_row(s: &State, t: &Theme, g: &Server) -> El {
    let host = g.host.to_string();
    let shown = s.privacy.host_text(g.host);
    let row_key = format!("known-{host}");

    // A tooltip can't be blurred
    let mut name = pv_whole(s, &shown, ROW_TITLE.mono(), t.text_1);
    if !s.privacy.blur() {
        name = name.help(shown.clone());
    }
    let mut head = row().items_baseline().gap(8.0).min_w(0.0).child(name);
    if let Some(at) = g.added_at {
        head = head.child(
            text(format!("Trusted {}", relative_age(at, s.now()))).font(XS).color(t.text_4).help(date_time(at)),
        );
    }
    let keys = g.keys.iter().map(|k| key_row(s, t, k, &shown, g.keys.len() > 1));
    let forget_key = format!("{row_key} forget");
    let forget = btn(t, Btn::Ghost)
        .px(10.0)
        .py(4.0)
        .hover_fill(t.danger_bg)
        .label(format!("Forget {shown}"))
        .on_press(move |s: &mut State, _: &mut Tx| forget_server(s, &host))
        .child(text("Forget").font(SM.w(500.0)).color(t.text_2).group_color(t.danger));

    // Also while one of the keys has the focus, which tells for itself
    let focused = s.ui.focus_row.as_ref().is_some_and(|k| k.strip_prefix(&row_key).is_some_and(|k| k.starts_with(' ')));
    let actions = page::row_actions([forget])
        .mt(1.0)
        .group_opacity(if focused { 1.0 } else { 0.0 }, 1.0)
        .group_focus_within(row_key.clone());

    page::list_row(t)
        .key(row_key)
        .items_start()
        .py(12.0)
        .child(page::row_tile(t, Tone::Success, &icons::SHIELD_CHECK, 15.0, 1.75))
        .child(page::row_main(head, col().gap(2.0).mt(4.0).children(keys)))
        .child(page::knows_focus(actions, forget_key))
}

fn key_row(s: &State, t: &Theme, k: &KnownHostRow, shown: &str, several: bool) -> El {
    let label = key_label(&k.key_type);
    let row_key = format!("known-{} {}", k.host, k.key_type);
    let (bg, fg) = Tone::Neutral.colors(t);
    let kind = row()
        .min_w(58.0)
        .justify_center()
        .px(7.0)
        .py(1.0)
        .radius(999.0)
        .fill(bg)
        .help(k.key_type.clone())
        .child(text(label.clone()).font(KEY_TYPE).color(fg));
    let print = if k.fingerprint.is_empty() {
        text("No fingerprint").font(XS.mono()).color(t.text_3).shrink().truncate()
    } else {
        let shown = s.privacy.fingerprint(&k.fingerprint);
        let print = pv_whole(s, &shown, XS.mono(), t.text_3);
        if s.privacy.blur() { print } else { print.selectable(true).help(shown) }
    };

    let mut actions = row().gap(2.0);
    if !k.fingerprint.is_empty() {
        let print = k.fingerprint.clone();
        actions = actions.child(
            btn_icon(t, &icons::COPY, 13.0, 1.5, format!("Copy {label} fingerprint for {shown}"))
                .size(24.0, 24.0)
                .help("Copy fingerprint")
                .on_press(move |s: &mut State, tx: &mut Tx| s.copy(tx, print.clone(), "Fingerprint copied")),
        );
    }
    if several {
        let (host, key_type) = (k.host.clone(), k.key_type.clone());
        actions = actions.child(
            btn_icon_danger(t, &icons::TRASH_2, 13.0, 1.5, format!("Forget {label} key for {shown}"))
                .size(24.0, 24.0)
                .help("Forget this key")
                .on_press(move |s: &mut State, _: &mut Tx| forget_key(s, host.clone(), key_type.clone())),
        );
    }
    let actions = page::stay_with_focus(s, actions, &row_key);
    page::knows_focus(row(), row_key)
        .h(26.0)
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .hover_group()
        .hover_motion(crate::ui::HOVER, crate::ui::HOVER)
        .child(kind)
        .child(print)
        .child(actions)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::testing::Ui;

    fn key(host: &str, key_type: &str, added_at: &str) -> KnownHostRow {
        KnownHostRow {
            host: host.into(),
            key_type: key_type.into(),
            public_key: String::new(),
            fingerprint: format!("SHA256:{key_type}"),
            added_at: added_at.into(),
        }
    }

    #[test]
    fn a_servers_keys_share_a_row_strongest_first() {
        let rows = [
            key("web:22", "ssh-rsa", "2026-12-01 10:00:00"),
            key("10.0.0.10:22", "ssh-dss", "2026-12-01 10:00:00"),
            key("web:22", "ssh-ed25519", "2026-12-03 10:00:00"),
            key("10.0.0.9:22", "ecdsa-sha2-nistp256", ""),
        ];
        let all = servers(&rows);
        assert_eq!(all.iter().map(|g| g.host).collect::<Vec<_>>(), ["10.0.0.9:22", "10.0.0.10:22", "web:22"]);
        assert_eq!(all[2].keys.iter().map(|k| key_label(&k.key_type)).collect::<Vec<_>>(), ["ED25519", "RSA"]);
        assert_eq!(all[2].added_at, parse_sql_date("2026-12-01 10:00:00", true));
        assert_eq!((all[0].added_at, key_label("ssh-dss"), key_label("rsa-sha2-512")), (None, "DSS".into(), "RSA".into()));
    }

    #[test]
    fn a_clicked_key_keeps_its_buttons_and_its_servers() {
        let mut ui = Ui::new(|s| {
            s.open_view(View::Known);
            s.known.keys.arrived(Ok(fixtures::command("list_known_hosts")));
        });
        ui.click("Copy ED25519 fingerprint for 192.0.2.10:22");
        assert_eq!(ui.s().ui.focus_row.as_deref(), Some("known-192.0.2.10:22 ssh-ed25519"));
        ui.0.pointer_move(700.0, 750.0);
        ui.settle();
        let shown = |ui: &Ui, label: &str| {
            ui.0.elements().iter().rfind(|e| e.label.as_deref() == Some(label)).is_some_and(|e| e.opacity > 0.9)
        };
        assert!(shown(&ui, "Copy ED25519 fingerprint for 192.0.2.10:22") && shown(&ui, "Forget 192.0.2.10:22"));
        assert!(!shown(&ui, "Forget bastion.example.net:22"));
        ui.click("Search known hosts");
        assert!(ui.s().ui.focus_row.is_none() && !shown(&ui, "Forget 192.0.2.10:22"));
    }

    #[test]
    fn searching_and_forgetting() {
        let mut ui = Ui::new(|s| {
            s.open_view(View::Known);
            s.known.keys.arrived(Ok(fixtures::command("list_known_hosts")));
        });
        ui.click("Search known hosts");
        ui.type_text("rsa bastion");
        assert!(ui.sees("bastion.example.net:22") && !ui.sees("192.0.2.10:22"));
        ui.type_text("x");
        assert!(ui.sees("No servers match “rsa bastionx”"));
        ui.key(rune::Key::Escape);
        ui.click("Forget 192.0.2.10:22");
        assert!(ui.sees("Forget the ED25519 key for 192.0.2.10:22?"));
    }
}
