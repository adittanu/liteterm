//! Sample data for the tests and for pictures of the interface, from
//! `samples/`. Built only with the `fixtures` feature.

use crate::state::State;
use liteterm_core::cloud::engine::Status;
use liteterm_core::commands::update::UpdateInfo;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::OnceLock;

pub fn all() -> &'static Value {
    static ALL: OnceLock<Value> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../samples/fixtures.json")).expect("fixtures.json"))
}

/// What the core would answer to this command
pub fn command<T: DeserializeOwned>(name: &str) -> T {
    serde_json::from_value(all()["commands"][name].clone()).unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

/// The app as the reference pictures show it, at the hosts page
pub fn state() -> State {
    let mut s = State { fixed_now: all()["now"].as_i64(), ..State::default() };
    s.settings = command("get_settings");
    if let Ok(theme) = std::env::var("LITETERM_THEME") {
        s.settings.theme = theme;
    }
    let d = &mut s.data;
    d.hosts = command("list_hosts");
    d.groups = command("list_groups");
    d.credentials = command("list_credentials");
    d.snippets = command("list_snippets");
    d.forwards = command("list_forwards");
    d.active_forwards = command::<Vec<i64>>("list_active_forwards").into_iter().collect();
    d.notes = command("list_notes");
    d.hosts_loaded = true;
    d.credentials_loaded = true;
    d.snippets_loaded = true;
    d.forwards_loaded = true;
    d.notes_loaded = true;

    let status = &all()["commands"]["cloud_status"];
    s.cloud.status = Some(Status {
        state: "ready",
        email: status["email"].as_str().map(Into::into),
        syncing: false,
        last_sync_at: status["lastSyncAt"].as_i64(),
        error: None,
        pending: 0,
    });
    s.cloud.teams = command("list_teams");

    let version = all()["version"].as_str().unwrap_or_default().to_string();
    s.updater.phase = crate::updater::Phase::UpToDate;
    s.updater.info = Some(UpdateInfo {
        available: false,
        current_version: version.clone(),
        latest_version: version,
        release_url: None,
        notes: None,
        asset: None,
        auto_install: true,
        install_method: "installer",
    });
    s.relearn_privacy();

    let planets = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/planets");
    for id in s.data.hosts.iter().map(|h| h.id).collect::<Vec<_>>() {
        if let Ok(svg) = std::fs::read(format!("{planets}/{id}.svg")) {
            s.avatars.set_planet(id, &svg);
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread().build().expect("a runtime for the picture");
    s.set_rail_art(rt.block_on(crate::rail_art()));
    s
}
