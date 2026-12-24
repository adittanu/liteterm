//! `PasswordPromptDialog`: a password or key passphrase, asked while connecting.

use crate::icons;
use crate::sessions::Connect;
use crate::state::State;
use crate::theme::{BASE, StyleExt};
use crate::ui::form::{self, Input, check};
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, button, enabled, lucide, pv_lines};
use liteterm_core::store::models::{CredentialInput, HostInput};
use rune::{Cx, El, TextEdit, Tx, col, row, text};

pub struct PasswordPrompt {
    host: i64,
    /// What it is for: the credential, key or host
    name: String,
    /// It unlocks a key rather than signs in
    passphrase: bool,
    silent: bool,
    secret: TextEdit,
    remember: bool,
}

impl State {
    /// `name`: the credential, key or host it is for. `silent`: the connect
    /// that asked must keep the view it came from.
    pub fn ask_password(&mut self, host_id: i64, name: String, passphrase: bool, silent: bool, tx: &mut Tx) {
        tx.animated();
        self.dialogs.password = Some(PasswordPrompt {
            host: host_id,
            name,
            passphrase,
            silent,
            secret: TextEdit::new(""),
            remember: true,
        });
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.password = None;
}

fn submit(s: &mut State, tx: &mut Tx) {
    if s.dialogs.password.as_ref().is_none_or(|p| p.secret.text.is_empty()) {
        return;
    }
    let Some(p) = s.dialogs.password.take() else { return };
    tx.animated();
    let secret = p.secret.text.clone();
    let kept = if p.remember { keep(s, p.host, p.passphrase, secret.clone()) } else { Keep::No };
    // The typed secret makes this connection even if it could not be saved
    let connect = move |s: &mut State, failed: Option<String>, tx: &mut Tx| {
        if let Some(e) = failed {
            tx.animated();
            s.error(format!("Could not save {}: {e}", if p.passphrase { "passphrase" } else { "password" }));
        }
        s.connect(p.host, Some(secret), Connect { silent: p.silent, split: None });
    };
    match kept {
        Keep::No => connect(s, None, tx),
        Keep::Credential(id, input) => s.save_credential(Some(id), input, move |s, r, tx| connect(s, r.err(), tx)),
        Keep::Host(input) => s.save_host(input, move |s, r, tx| connect(s, r.err(), tx)),
    }
}

/// What changes to keep `secret`, in the credential the host uses or else the
/// host itself: where a connect looks for it
#[derive(Debug)]
enum Keep {
    /// Nowhere: a team's host this account only views can't be changed, so
    /// the secret is for this connection alone
    No,
    Credential(i64, CredentialInput),
    Host(HostInput),
}

fn keep(s: &State, host: i64, passphrase: bool, secret: String) -> Keep {
    let Some(h) = s.data.host(host).filter(|h| s.can_edit(h.team_id.as_deref())) else { return Keep::No };
    let (password, key_passphrase) = if passphrase { (None, Some(secret)) } else { (Some(secret), None) };
    let Some(id) = h.credential_id else {
        return Keep::Host(HostInput {
            id: Some(h.id),
            group_id: h.group_id,
            label: h.label.clone(),
            address: h.address.clone(),
            port: h.port,
            username: h.username.clone(),
            auth_method: h.auth_method.clone(),
            password,
            save_password: Some(!passphrase || h.password_saved),
            key_path: h.key_path.clone(),
            key_passphrase,
            credential_id: None,
            create_credential: None,
            jump_host_id: h.jump_host_id,
            startup_command: h.startup_command.clone(),
            // `None` leaves these as they are
            agent_forwarding: None,
            protocol: None,
            baud_rate: None,
            team_id: None,
        });
    };
    let Some(c) = s.data.credential(id) else { return Keep::No };
    let input = CredentialInput {
        name: c.name.clone(),
        username: c.username.clone(),
        auth_method: c.auth_method.clone(),
        password,
        save_password: Some(!passphrase || c.password_saved),
        key_path: c.key_path.clone(),
        key_passphrase,
        team_id: None,
        store_key: None,
        key_text: None,
    };
    Keep::Credential(id, input)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let p = s.dialogs.password.as_ref()?;
    let t = s.theme();
    let (title, lead, hint, remember) = if p.passphrase {
        ("Key passphrase", "Enter the passphrase for", "Passphrase", "Remember passphrase")
    } else {
        ("Password", "Enter the password for", "Password", "Remember password")
    };
    let lead = row()
        .w_full()
        .items_center()
        .gap(7.0)
        .child(lucide(&icons::KEY_ROUND, 14.0, 1.5).color(t.text_2))
        .child(text(lead).font(BASE).color(t.text_2))
        .child(pv_lines(s, &p.name, BASE.w(500.0), t.text_1).shrink());
    let field = Input::new(t, "password-field", &p.secret, |s| match &mut s.dialogs.password {
        Some(p) => &mut p.secret,
        None => &mut s.ui.spare_edit,
    })
    .placeholder(t, hint)
    .label(hint)
    .secure(false)
    .with(|f| f.autofocus().on_submit(submit))
    .view(s);
    let remember = check(t, p.remember, remember)
        .w_full()
        .on_press(|s: &mut State, _: &mut Tx| {
            if let Some(p) = &mut s.dialogs.password {
                p.remember = !p.remember;
            }
        })
        .on_key(form::enter(submit));
    let body = col().w_full().gap(16.0).child(lead).child(field).child(remember).child(actions([
        button(t, Btn::Ghost, None, "Cancel").on_press(close),
        enabled(button(t, Btn::Primary, None, "Connect"), !p.secret.text.is_empty()).on_press(submit),
    ]));
    Some(Modal::new("password", title, 380.0).view(s, cx, close, body))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Key;

    #[test]
    fn it_waits_for_a_secret_and_enter_sends_it() {
        let mut ui = Ui::new(|s| s.ask_password(4, "staging-api".into(), false, true, &mut Tx::default()));
        assert!(ui.sees("Enter the password for"));
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.password.is_some());
        ui.type_text("secret");
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.password.is_none());
    }

    #[test]
    fn a_secret_is_kept_where_a_connect_looks_for_it() {
        let ui = Ui::new(|s| {
            // The team's hosts can be viewed, not changed
            s.cloud.teams.iter_mut().for_each(|t| t.role = "viewer".into());
        });
        let s = ui.s();
        match keep(s, 1, true, "unlock".into()) {
            Keep::Credential(1, c) => {
                assert_eq!((c.password, c.key_passphrase.as_deref()), (None, Some("unlock")));
                assert_eq!(c.save_password, Some(false));
            }
            other => panic!("{other:?}"),
        }
        match keep(s, 4, false, "secret".into()) {
            Keep::Host(h) => {
                assert_eq!((h.id, h.password.as_deref(), h.save_password), (Some(4), Some("secret"), Some(true)));
                assert_eq!((h.protocol, h.agent_forwarding), (None, None));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(keep(s, 11, true, "unlock".into()), Keep::No));
    }
}
