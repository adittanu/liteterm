//! What the New/Edit Host dialog and the side panel of a host share: the
//! choices for its group, jump host and credential (all from the vault the
//! host is in), how it signs in, what counts as a port, and the key file
//! picker.

use super::hosts::jump_candidates;
use crate::state::State;
use crate::ui::select::Choice;
use liteterm_core::store::models::Host;
use rune::{FileDialogOptions, Tx};

pub const ADDRESS_HINT: &str = "example.com or 192.168.1.10";
pub const SERIAL_HINT: &str = "COM3 or /dev/ttyUSB0";
pub const STARTUP_HINT: &str = "cd /var/www && tmux new -A -s main";
pub const KEY_HINT: &str = "C:\\Users\\you\\.ssh\\id_ed25519";
pub const KEY_PASSPHRASE_HINT: &str = "Leave empty if the key has none";

/// What an empty password field says: whether a password is saved
pub fn password_hint(saved: bool) -> &'static str {
    if saved { "•••••••• (saved)" } else { "Leave empty to type on connect" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Password,
    Key,
    Agent,
}
impl Auth {
    pub fn of(id: &str) -> Auth {
        match id {
            "key" => Auth::Key,
            "agent" => Auth::Agent,
            _ => Auth::Password,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Auth::Password => "password",
            Auth::Key => "key",
            Auth::Agent => "agent",
        }
    }
}

pub fn group_choices(s: &State, team: Option<&str>) -> Vec<Choice<Option<i64>>> {
    let groups = s.data.groups.iter().filter(|g| g.team_id.as_deref() == team);
    let none = Choice::new(None, "No group").muted();
    std::iter::once(none).chain(groups.map(|g| Choice::new(Some(g.id), &*g.name))).collect()
}

/// `host`: the one that would hop through them. `none`: what no jump host is called.
pub fn jump_choices(s: &State, team: Option<&str>, host: Option<i64>, none: &str) -> Vec<Choice<Option<i64>>> {
    let near: Vec<Host> = s.data.hosts.iter().filter(|h| h.team_id.as_deref() == team).cloned().collect();
    let hops = jump_candidates(&near, host);
    let none = Choice::new(None, none).muted();
    std::iter::once(none)
        .chain(hops.into_iter().map(|h| {
            Choice::new(Some(h.id), &*h.label).hint(format!("{}@{}", h.username, h.address))
        }))
        .collect()
}

/// The saved credentials, each as `value` makes of its id
pub fn credential_choices<T>(s: &State, team: Option<&str>, value: impl Fn(i64) -> T) -> Vec<Choice<T>> {
    let creds = s.data.credentials.iter().filter(|c| c.team_id.as_deref() == team);
    creds.map(|c| Choice::new(value(c.id), &*c.name).hint(&*c.username)).collect()
}

/// The port number typed, when it is one
pub fn port(typed: &str) -> Option<i64> {
    typed.trim().parse().ok().filter(|p| (1..=65535).contains(p))
}
pub fn baud(typed: &str) -> Option<i64> {
    typed.trim().parse().ok().filter(|b| (50..=4_000_000).contains(b))
}

/// Ask for a private key file; `done` gets its path
pub fn pick_key(tx: &mut Tx, done: impl FnOnce(&mut State, String, &mut Tx) + 'static) {
    let options = FileDialogOptions { title: "Select private key".into(), ..FileDialogOptions::new() }
        .filter("Private keys", &["pem", "key", "ppk", "id_rsa", "ed25519", "ecdsa"])
        .filter("All files", &["*"]);
    tx.open_file(options, |s: &mut State, result, tx| match result {
        Ok(Some(path)) => done(s, path.to_string_lossy().into_owned(), tx),
        Ok(None) => {}
        Err(e) => s.error(format!("Could not open the file picker: {e}")),
    });
}

/// A path's last part, whichever way its slashes lean
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
