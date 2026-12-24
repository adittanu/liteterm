//! Screens with the sample data, opened by name:
//! `liteterm --scene hosts-grid --size 1200x760 --scale 2 --snap out.png`

use crate::dialogs::settings::Tab;
use crate::fixtures;
use crate::sessions::{Dir, Kind, SplitTarget, Status};
use crate::state::{State, View};
use liteterm_core::import::ImportPreview;
use liteterm_core::store::models::HostKeyEvent;
use crate::ui::menu::At;
use rune::Tx;

pub type Scene = (&'static str, fn(&mut State));

fn tx() -> Tx {
    Tx::default()
}

fn typed(s: &mut State, query: &str) {
    s.hosts.query.replace_text(query);
    s.hosts.query.set_caret(query.len());
    s.hosts.query.focused = true;
    s.smart_typed(|s| &mut s.hosts.smart, query, false);
}

/// A connected terminal with some output, in the split's second pane if there
/// is one to split. This wide, and with the keyboard or not.
fn terminal(s: &mut State, id: u32, split: Option<SplitTarget>, width: f32, focused: bool) {
    s.attach(id, Kind::Ssh, Some(1), "web-01".into(), "192.0.2.10".into(), split, false, &mut tx());
    if let Some(tab) = s.sessions.tab_mut(id) {
        tab.status = Status::Connected;
    }
    s.terminal_sample(id, [width, 720.0], focused);
    let shown = fixtures::all()["terminal"].as_str().unwrap_or_default();
    s.terminal_output(id, shown.as_bytes(), &mut tx());
}

/// The settings at one section, with the teams read
fn settings(s: &mut State, tab: Tab) {
    s.dialogs.settings_tab = tab;
    s.open_settings(&mut tx());
    s.teams_view(fixtures::command("cloud_teams"));
}

pub const ALL: &[Scene] = &[
    ("hosts-grid", |_| {}),
    ("hosts-list", |s| s.prefs.set("hosts.layout", "list")),
    ("hosts-group", |s| s.prefs.set("hosts.group", "1")),
    ("hosts-search", |s| typed(s, "web")),
    ("hosts-quick", |s| typed(s, "root@203.0.113.77")),
    ("hosts-details", |s| s.hosts.selected = Some(3)),
    ("hosts-menu", |s| crate::views::hosts::host_menu(s, 4, At::Point(703.0, 343.0), &mut tx())),
    ("hosts-rail-collapsed", |s| s.toggle_rail()),
    ("hosts-empty", |s| {
        s.data.hosts.clear();
        s.data.groups.clear();
    }),
    ("hosts-classic", |s| s.settings.hosts_layout = "classic".into()),
    ("hosts-classic-group", |s| {
        s.settings.hosts_layout = "classic".into();
        crate::views::hosts_classic::open_group(s, 1);
    }),
    ("keychain", |s| s.open_view(View::Keychain)),
    ("keychain-edit", |s| {
        s.open_view(View::Keychain);
        let first = s.data.credentials.iter().find(|c| c.name == "Admin password").cloned();
        s.open_credential(first, &mut tx());
    }),
    ("keychain-keygen", |s| {
        s.open_view(View::Keychain);
        s.open_generate_key(&mut tx());
        let made_up: serde_json::Value = fixtures::command("keygen_defaults");
        let of = |field: &str| made_up[field].as_str().unwrap_or_default().to_string();
        if let Some(d) = &mut s.dialogs.generate_key {
            d.suggest(Some((of("name"), of("comment"), of("dir"))));
            d.name.focused = true;
        }
    }),
    ("forwards", |s| s.open_view(View::Forwards)),
    ("forwards-new", |s| {
        s.open_view(View::Forwards);
        s.open_forward(None, &mut tx());
    }),
    ("snippets", |s| s.open_view(View::Snippets)),
    ("snippets-new", |s| {
        s.open_view(View::Snippets);
        s.open_snippet(None, &mut tx());
        if let Some(d) = &mut s.dialogs.snippet {
            d.command.focused = true;
        }
    }),
    ("notes", |s| s.open_view(View::Notes)),
    ("notes-gallery", |s| {
        s.prefs.set("notes.layout", "gallery");
        s.open_view(View::Notes);
    }),
    ("known", |s| {
        s.open_view(View::Known);
        s.known.keys.arrived(Ok(fixtures::command("list_known_hosts")));
    }),
    ("logs", |s| {
        s.open_view(View::Logs);
        s.logs.sessions.arrived(Ok(fixtures::command("list_session_logs")));
    }),
    ("sftp", |s| crate::views::sftp::sample(s, None, &mut tx())),
    ("sftp-remote", |s| {
        terminal(s, 1, None, 1152.0, false);
        crate::views::sftp::sample(s, Some(1), &mut tx());
    }),
    ("session", |s| terminal(s, 1, None, 1152.0, true)),
    ("session-split", |s| {
        terminal(s, 1, None, 575.5, false);
        terminal(s, 2, Some(SplitTarget { parent: 1, dir: Dir::Right, ratio: 0.5 }), 575.5, true);
    }),
    ("session-find", |s| {
        terminal(s, 1, None, 1152.0, false);
        s.terminal_find(1, &mut tx());
        s.terminal_sample(1, [1152.0, 720.0], false);
    }),
    ("palette", |s| s.open_palette(&mut tx())),
    ("host-new", |s| s.new_host(Default::default(), &mut tx())),
    ("host-edit", |s| {
        s.hosts.selected = Some(3);
        s.edit_host(3, &mut tx());
        if let Some(d) = &mut s.dialogs.host {
            d.label.focused = true;
        }
    }),
    ("group-new", |s| {
        s.new_group(None, &mut tx());
        if let Some(d) = &mut s.dialogs.group {
            d.name.focused = true;
        }
    }),
    ("confirm", |s| {
        s.hosts.selected = Some(4);
        s.ask_remove_host(4);
    }),
    ("hostkey", |s| {
        terminal(s, 1, None, 1152.0, true);
        s.host_key_pending(HostKeyEvent {
            session_id: 1,
            fingerprint: "SHA256:Zk3uQx7PbN0tVw9RrYc1LmA5sDf8GhJ2kXeTiOpUa4".into(),
            key_type: "ssh-ed25519".into(),
            address: "192.0.2.10:22".into(),
        });
    }),
    ("import", |s| {
        s.open_import(&mut tx());
        let found = &fixtures::all()["commands"]["import_ssh_preview"];
        let preview = ImportPreview {
            config_found: true,
            hosts: serde_json::from_value(found["hosts"].clone()).unwrap_or_default(),
            known_host_count: found["known_host_count"].as_u64().unwrap_or_default() as usize,
        };
        if let Some(d) = &mut s.dialogs.import {
            d.config_read(Ok(preview));
        }
    }),
    ("export", |s| s.open_export(&mut tx())),
    ("quick-note", |s| s.toggle_quick_note(&mut tx())),
    ("settings-general", |s| s.open_settings(&mut tx())),
    ("settings-appearance", |s| settings(s, Tab::Appearance)),
    ("settings-terminal", |s| settings(s, Tab::Terminal)),
    ("settings-shortcuts", |s| settings(s, Tab::Shortcuts)),
    ("settings-account", |s| settings(s, Tab::Account)),
    ("settings-teams", |s| settings(s, Tab::Teams)),
];
