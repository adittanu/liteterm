use super::{Tab, account, teams};
use crate::fixtures::command;
use crate::logic::shortcuts::keys;
use crate::state::{State, View};
use crate::testing::Ui;
use liteterm_core::cloud::engine::Status;
use rune::{Key, Mods, Tx};

fn open(tab: Tab, prepare: impl FnOnce(&mut State)) -> Ui {
    Ui::new(|s| {
        prepare(s);
        s.dialogs.settings_tab = tab;
        s.open_settings(&mut Tx::default());
    })
}

fn status(s: &State, state: &'static str) -> Status {
    Status { state, ..s.cloud.status.clone().unwrap() }
}

const CTRL: Mods = Mods { shift: false, cmd: true, alt: false, ctrl: true, logo: false };

#[test]
fn a_new_combo_is_recorded_unless_it_is_taken_or_would_stop_typing() {
    let mut ui = open(Tab::Shortcuts, |_| {});
    let is = |ui: &Ui, combo: &str| keys("newLocal", &ui.s().settings) == combo;
    ui.click("Change shortcut for New local terminal");
    assert!(ui.sees("Press keys — Esc to cancel"));
    ui.key(Key::Text("y".into()));
    assert!(ui.sees("(or an F-key) so typing stays free"));
    // Taken: the palette must not open either
    ui.press(Key::Command('k'), CTRL);
    assert!(ui.sees("Already used by “Quick connect”") && ui.s().dialogs.palette.is_none());
    // Escape ends the recording, not the settings
    ui.key(Key::Escape);
    assert!(!ui.sees("Already used by") && ui.s().dialogs.settings.is_some() && !ui.sees("Reset all"));

    ui.click("Change shortcut for New local terminal");
    ui.press(Key::Command('y'), CTRL);
    assert!(is(&ui, "Ctrl+Y") && ui.sees("Default: ") && ui.sees("Reset all"));
    ui.click("Reset New local terminal to default");
    assert!(ui.s().settings.keybindings.is_empty() && !ui.sees("Default: "));

    // Nothing is recorded in a section that isn't there
    ui.click("Change shortcut for Quick note");
    ui.click("General");
    ui.press(Key::Command('y'), CTRL);
    assert!(ui.s().settings.keybindings.is_empty());
    ui.key(Key::Escape);
    assert!(ui.s().dialogs.settings.is_none());
}

#[test]
fn it_opens_where_it_was_left() {
    let mut ui = open(Tab::General, |_| {});
    ui.click("Teams");
    ui.click("Close dialog");
    assert!(ui.s().dialogs.settings.is_none());
    ui.click("Settings");
    assert!(ui.sees("Loading teams…"));
}

#[test]
fn switches_and_cards_change_the_settings_at_once() {
    let mut ui = open(Tab::General, |_| {});
    ui.click("Reconnect dropped sessions");
    assert!(!ui.s().settings.auto_reconnect);
    ui.click("Privacy mode");
    assert!(ui.s().privacy.enabled);
    ui.click("Appearance");
    ui.click("Catppuccin Latte");
    ui.click("Classic");
    assert!(ui.s().theme().id == "catppuccin-latte" && ui.s().settings.hosts_layout == "classic");
    ui.click("Terminal");
    ui.click("Suggest commands as you type");
    // Off limits without suggestions
    ui.click("Learn from the server's history");
    assert!(!ui.s().settings.autosuggest && ui.s().settings.autosuggest_import);
    ui.scroll_to("Clear history");
    ui.click("Clear history");
    assert!(ui.sees("Clear command history?") && ui.s().ui.view == View::Hosts);
}

#[test]
fn the_font_size_slides() {
    let mut ui = open(Tab::Terminal, |_| {});
    // The middle of 10 to 20
    ui.click("Terminal font size");
    assert!(ui.sees("15 px"));
    ui.key(Key::Right);
    assert!(ui.sees("16 px"));
    ui.key(Key::End);
    ui.key(Key::Right);
    assert_eq!(ui.s().settings.terminal_font_size, 20);
}

#[test]
fn signing_in_asks_for_an_address_then_the_code() {
    let mut ui = open(Tab::Account, |s| s.cloud.status = Some(Status { email: None, ..status(s, "signedOut") }));
    ui.click("Email me a sign-in code");
    assert!(!ui.sees("Sending…"));
    ui.click("Email");
    ui.type_text("sari@example.com");
    ui.key(Key::Enter);
    assert!(ui.sees("Sending…"));
    ui.0.update(|s, _| {
        let d = s.dialogs.settings.as_mut().unwrap();
        d.account.work.busy = false;
        account::sent_code(s, "sari@example.com".into(), 60);
    });
    ui.settle();
    assert!(ui.sees("Sent to sari@example.com. It works once, for an hour.") && ui.sees("Send a new code in 60s"));
    ui.click("Sign-in code");
    ui.type_text("123 45");
    ui.key(Key::Enter);
    assert!(!ui.sees("Signing in…"));
    ui.type_text("6");
    ui.key(Key::Enter);
    assert!(ui.sees("Signing in…"));
}

#[test]
fn a_code_can_go_to_another_address_at_once() {
    let mut ui = open(Tab::Account, |s| s.cloud.status = Some(Status { email: None, ..status(s, "signedOut") }));
    ui.click("Email");
    ui.type_text("sari@example.con");
    // The address on this computer comes too late to replace what was typed
    ui.0.update(|s, _| {
        let late = Status { email: Some("sari@example.com".into()), ..status(s, "signedOut") };
        s.cloud_status(late);
    });
    ui.settle();
    assert!(ui.sees("sari@example.con") && !ui.sees("sari@example.com"));
    ui.0.update(|s, _| account::sent_code(s, "sari@example.con".into(), 60));
    ui.settle();
    ui.click("Use another email");
    ui.click("Email");
    ui.press(Key::Command('a'), CTRL);
    ui.type_text("budi@example.com");
    ui.key(Key::Enter);
    assert!(ui.sees("Sending…") && ui.sees("budi@example.com"));
}

#[test]
fn the_address_on_this_computer_fills_the_empty_field() {
    let mut ui = open(Tab::Account, |s| s.cloud.status = Some(Status { email: None, ..status(s, "signedOut") }));
    ui.0.update(|s, _| {
        let late = Status { email: Some("sari@example.com".into()), ..status(s, "signedOut") };
        s.cloud_status(late);
    });
    ui.settle();
    ui.click("Email me a sign-in code");
    assert!(ui.sees("Sending…"));
}

#[test]
fn a_master_password_is_long_enough_and_typed_twice() {
    let mut ui = open(Tab::Account, |s| s.cloud.status = Some(status(s, "noVault")));
    ui.click("Master password");
    ui.type_text("short");
    assert!(ui.sees("Use at least 10 characters"));
    ui.type_text(" but longer");
    ui.click("Confirm master password");
    ui.type_text("something else");
    ui.key(Key::Enter);
    assert!(ui.sees("The passwords don’t match") && !ui.sees("Use at least") && !ui.sees("Creating…"));
    // What was typed is gone when the vault opens
    ui.0.update(|s, _| {
        let ready = status(s, "locked");
        s.cloud_status(ready);
    });
    ui.settle();
    assert!(ui.sees("Unlock your vault"));
    ui.click("Forgot it? Use your recovery key");
    ui.click("Lost both? Reset the vault");
    ui.click("Cancel");
    assert!(ui.sees("Use your recovery key") && !ui.sees("The passwords don’t match"));
}

#[test]
fn a_recovery_key_stays_until_it_is_saved() {
    let mut ui = open(Tab::Account, |s| s.cloud.recovery_key = Some("ABCD-1234".into()));
    ui.click("Done");
    ui.key(Key::Escape);
    ui.click("Settings");
    assert!(ui.sees("ABCD-1234") && !ui.sees("Sign out"));
    ui.click("I’ve saved my recovery key");
    ui.click("Done");
    assert!(ui.s().cloud.recovery_key.is_none() && ui.sees("Synced 2 min ago"));
}

#[test]
fn teams_need_sync_first() {
    let mut ui = open(Tab::Teams, |s| s.cloud.status = Some(status(s, "locked")));
    ui.click("Open Account & sync");
    assert!(ui.sees("Unlock your vault"));
}

fn team(role: &str) -> Ui {
    let mut ui = open(Tab::Teams, |_| {});
    ui.0.update(|s, _| {
        let mut view: liteterm_core::cloud::engine::TeamsView = command("cloud_teams");
        view.teams[0].role = role.into();
        view.invites.clear();
        s.teams_view(view);
    });
    ui.settle();
    ui.click("Nusantara Ops");
    assert!(ui.sees("Loading members…"));
    ui.0.update(|s, _| teams::read(s, Ok(command("cloud_team_detail"))));
    ui.settle();
    assert!(ui.sees("3 members"));
    ui
}

#[test]
fn an_owner_admits_after_the_codes_were_compared() {
    let mut ui = team("owner");
    assert!(ui.sees("Role of budi@example.com") && !ui.sees("Remove sari@example.com"));
    // Further down than the dialog shows
    ui.0.update(|s, _| teams::read(s, Ok(command("cloud_team_detail"))));
    ui.scroll_to("wati@example.com read me the same code");
    ui.click("Admit");
    assert!(ui.sees("10934 55720 88314 26107") && !ui.s().dialogs.settings.as_ref().unwrap().teams.work.busy);
    ui.click("wati@example.com read me the same code");
    ui.click("Admit");
    assert!(ui.s().dialogs.settings.as_ref().unwrap().teams.work.busy);
}

#[test]
fn a_viewer_only_looks_and_a_team_that_is_gone_closes() {
    let mut ui = team("viewer");
    assert!(ui.sees("You can connect with what’s in this team, but not change it."));
    for not in ["Role of budi@example.com", "Remove budi@example.com", "Invited", "Invite by email", "Rename", "Delete team"] {
        assert!(!ui.sees(not), "{not}");
    }
    ui.scroll_to("Leave team");
    ui.click("Leave team");
    assert!(ui.sees("Leave “Nusantara Ops”?"));
    ui.key(Key::Escape);
    ui.0.update(|s, _| {
        let mut view: liteterm_core::cloud::engine::TeamsView = command("cloud_teams");
        view.teams.clear();
        s.teams_view(view);
    });
    ui.settle();
    assert!(ui.sees("No teams yet. Create one, or ask a teammate to invite sari@example.com."));
    ui.click("New team");
    ui.click("Team name");
    ui.type_text("Ops");
    ui.key(Key::Enter);
    assert!(ui.sees("Creating…"));
}

#[test]
fn a_section_fades_out_before_the_next_and_changes_at_once() {
    let mut ui = open(Tab::General, |_| {});
    let press = |ui: &mut Ui, name: &str| {
        let all = ui.0.elements();
        let at = all.iter().rfind(|e| e.label.as_deref() == Some(name)).unwrap().rect;
        let (x, y) = (at[0] + at[2] / 2.0, at[1] + at[3] / 2.0);
        ui.0.pointer_move(x, y);
        ui.0.pointer_down(x, y);
        ui.0.pointer_up(x, y);
    };
    let opacity = |ui: &Ui, words: &str| {
        ui.0.elements().iter().find(|e| e.text.as_deref() == Some(words)).map_or(0.0, |e| e.opacity)
    };
    press(&mut ui, "Account & sync");
    ui.0.frame(0.06);
    assert!((0.01..0.99).contains(&opacity(&ui, "Reconnect dropped sessions")) && opacity(&ui, "Change…") == 0.0);
    ui.settle();
    press(&mut ui, "Change…");
    ui.0.frame(0.01);
    assert!(opacity(&ui, "Current master password") == 1.0 && opacity(&ui, "Change…") == 0.0);
}
