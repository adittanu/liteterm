//! `InstallKeyDialog`: `ssh-copy-id` from the Keychain. LiteTerm logs in to
//! the host the way it does today and adds the public key to its
//! `authorized_keys`; from then on the host can log in with the key.

use crate::logic::by_name;
use crate::logic::hosts::is_ssh;
use crate::sessions::{Connect, Kind, Status};
use crate::state::{State, ToastKind};
use crate::theme::{SM, StyleExt};
use crate::ui::form::{self, check_plain};
use crate::ui::modal::{Modal, actions};
use crate::ui::select::{Choice, select_field};
use crate::ui::{Btn, Part, button, enabled, pv_rich};
use liteterm_core::Core;
use liteterm_core::commands::keys;
use liteterm_core::store::models::{Host, HostInput};
use rune::{Cx, El, Tx, col};

#[derive(Clone)]
pub struct KeySource {
    pub public_key: String,
    /// Empty when the key is stored in LiteTerm
    pub path: String,
    /// Typed when the key was made; saved for the host when it switches
    pub passphrase: Option<String>,
    /// The credential that holds this key, if any
    pub credential: Option<i64>,
}

pub struct InstallKey {
    source: KeySource,
    name: String,
    host: Option<i64>,
    /// The host logs in with the key from now on
    switch_login: bool,
}

impl State {
    /// `name`: what the key is called
    pub fn open_install_key(&mut self, source: KeySource, name: String, tx: &mut Tx) {
        tx.animated();
        self.dialogs.install_key = Some(InstallKey { source, name, host: None, switch_login: true });
    }
}

/// It logs in with this very key already: nothing to switch
fn already_uses(host: &Host, source: &KeySource) -> bool {
    host.auth_method == "key"
        && (host.key_path.as_ref().is_some_and(|p| !p.is_empty() && *p == source.path)
            || (source.credential.is_some() && host.credential_id == source.credential))
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.install_key = None;
}

fn install(s: &mut State, tx: &mut Tx) {
    let picked = s.dialogs.install_key.as_ref().and_then(|d| s.data.host(d.host?)).cloned();
    let Some(host) = picked else { return };
    // Closed first: the login may stop for a password or the host's key, and
    // that question must not sit underneath this dialog
    let Some(d) = s.dialogs.install_key.take() else { return };
    tx.animated();
    // A team's host this account only views keeps its login
    let switch = d.switch_login && !already_uses(&host, &d.source) && s.can_edit(host.team_id.as_deref());
    let job = Job {
        toast: s.hold_toast(ToastKind::Info, format!("Installing the key on {}…", host.label)),
        host: host.id,
        label: host.label,
        switch,
        source: d.source,
    };

    let live = s.sessions.tabs.iter().find(|t| {
        t.host_id == Some(job.host) && t.kind == Kind::Ssh && t.status == Status::Connected
    });
    if let Some(session) = live.map(|t| t.id) {
        return job.add(s, session, false);
    }
    let id = job.host;
    let failures = s.sessions.connect_failures.get(&id).copied().unwrap_or(0);
    s.connect(id, None, Connect { silent: true, split: None });
    s.when_connected(id, failures, move |s, session| match session {
        Some(session) => job.add(s, session, true),
        None => {
            s.dismiss_toast(job.toast);
            s.error(format!("Could not connect to {}, so the key was not installed", job.label));
        }
    });
}

struct Job {
    /// "Installing…", up until this ends
    toast: u64,
    host: i64,
    label: String,
    switch: bool,
    source: KeySource,
}
impl Job {
    /// `opened`: the session is only for this, and closes again
    fn add(self, s: &mut State, session: u32, opened: bool) {
        let key = self.source.public_key.clone();
        s.call(
            move |c: Core| async move { keys::install_public_key(&c.state, session, key).await },
            move |s, result, tx| {
                tx.animated();
                if opened {
                    s.disconnect(session);
                }
                let added = match result {
                    Ok(added) => added,
                    Err(e) => return self.failed(s, e),
                };
                match login_with(s, &self).filter(|_| self.switch) {
                    Some(input) => s.save_host(input, move |s, result, tx| {
                        tx.animated();
                        match result {
                            Ok(_) => self.done(s, added, true),
                            Err(e) => self.failed(s, e),
                        }
                    }),
                    None => self.done(s, added, false),
                }
            },
        );
    }

    fn failed(self, s: &mut State, e: String) {
        s.dismiss_toast(self.toast);
        s.error(format!("Could not install the key on {}: {e}", self.label));
    }

    fn done(self, s: &mut State, added: bool, switched: bool) {
        s.dismiss_toast(self.toast);
        let label = self.label;
        s.ok(match (added, switched) {
            (true, true) => format!("Key added to {label}, which now logs in with it"),
            (true, false) => format!("Key added to {label}"),
            (false, true) => format!("{label} already had this key; it now logs in with it"),
            (false, false) => format!("{label} already had this key"),
        });
    }
}

/// The host as it is, logging in with this key as the same user. `None` when
/// it can't: a key stored in LiteTerm comes only through its credential.
fn login_with(s: &State, job: &Job) -> Option<HostInput> {
    let h = s.data.host(job.host)?;
    // The key's credential fits only when it logs in as the host's user, from
    // the host's own vault
    let credential = job.source.credential.and_then(|id| s.data.credential(id));
    let credential = credential.filter(|c| c.username == h.username && c.team_id == h.team_id).map(|c| c.id);
    if credential.is_none() && job.source.path.is_empty() {
        return None;
    }
    let own = credential.is_none();
    Some(HostInput {
        id: Some(h.id),
        group_id: h.group_id,
        label: h.label.clone(),
        address: h.address.clone(),
        port: h.port,
        username: h.username.clone(),
        auth_method: "key".into(),
        password: None,
        // A saved password stays: it is the way back in if the key is refused
        save_password: Some(h.password_saved),
        key_path: own.then(|| job.source.path.clone()),
        key_passphrase: job.source.passphrase.clone().filter(|_| own),
        credential_id: credential,
        create_credential: None,
        jump_host_id: h.jump_host_id,
        startup_command: h.startup_command.clone(),
        // `None` leaves these as they are
        agent_forwarding: None,
        protocol: None,
        baud_rate: None,
        team_id: None,
    })
}

// ---- drawing ----

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.install_key.as_ref()?;
    let t = s.theme();
    let intro = pv_rich(s, SM.leading(1.5), &[
        Part::plain("LiteTerm logs in the way it does today and adds the public key to the server's ", t.text_2),
        Part::plain("~/.ssh/authorized_keys", t.text_2).mono(),
        Part::plain(".", t.text_2),
    ]);
    let mut hosts: Vec<&Host> = s.data.hosts.iter().filter(|h| is_ssh(h)).collect();
    hosts.sort_by(|a, b| {
        b.last_used_at.unwrap_or(0).cmp(&a.last_used_at.unwrap_or(0)).then_with(|| by_name(&a.label, &b.label))
    });
    let choices = hosts
        .into_iter()
        .map(|h| Choice::new(Some(h.id), &h.label).hint(format!("{}@{}", h.username, h.address)))
        .collect();
    let picker = select_field(s, "Host", "install-host", choices, &d.host, |s, host, _| {
        if let Some(d) = &mut s.dialogs.install_key {
            d.host = host;
        }
    });
    let mut body = col().w_full().gap(16.0).child(intro).child(picker);
    let host = d.host.and_then(|id| s.data.host(id));
    if host.is_some_and(|h| !already_uses(h, &d.source)) {
        let switch = check_plain(t, d.switch_login, "Log in to this host with the key from now on")
            .key("switch")
            .on_press(|s: &mut State, _: &mut Tx| {
                if let Some(d) = &mut s.dialogs.install_key {
                    d.switch_login = !d.switch_login;
                }
            })
            .on_key(form::enter(install));
        body = body.child(switch);
    }
    let body = body.child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(button(t, Btn::Primary, None, "Install key"), host.is_some()).on_press(install),
        ])
        .key("actions")
        .pt(4.0),
    );
    Some(Modal::new("install-key", format!("Install {} on a host", d.name), 460.0).view(s, cx, close, body))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;

    fn job(host: i64, path: &str, credential: Option<i64>) -> Job {
        let source = KeySource {
            public_key: "ssh-ed25519 AAAA".into(),
            path: path.into(),
            passphrase: Some("unlock".into()),
            credential,
        };
        Job { toast: 0, host, label: String::new(), switch: true, source }
    }

    #[test]
    fn a_host_switches_to_the_key_the_way_it_can() {
        let mut s = crate::fixtures::state();
        let h = s.data.hosts.iter_mut().find(|h| h.id == 4).unwrap();
        (h.username, h.password_saved) = ("deploy".into(), true);
        // Through the credential, when it logs in as the same user
        let input = login_with(&s, &job(4, "/home/sari/.ssh/id", Some(1))).unwrap();
        assert_eq!((input.credential_id, input.key_path, input.key_passphrase), (Some(1), None, None));
        assert_eq!((input.auth_method.as_str(), input.save_password), ("key", Some(true)));
        // Else with the file and its passphrase
        let input = login_with(&s, &job(4, "/home/sari/.ssh/id", Some(2))).unwrap();
        assert_eq!((input.credential_id, input.key_path.as_deref()), (None, Some("/home/sari/.ssh/id")));
        assert_eq!(input.key_passphrase.as_deref(), Some("unlock"));
        // A stored key has no file, and another user's credential doesn't fit
        assert!(login_with(&s, &job(4, "", Some(3))).is_none());
    }
}
