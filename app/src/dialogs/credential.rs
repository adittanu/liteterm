//! `CredentialDialog`: a login to add to the Keychain, or a saved one to
//! change.

use super::host::cert_hint;
use crate::icons;
use crate::logic::host_form::{Auth, KEY_HINT, KEY_PASSPHRASE_HINT, password_hint, pick_key};
use crate::logic::platform::{SECRET_STORE, SSH_AGENT_NAME};
use crate::state::{State, act};
use crate::theme::{MD, R_MD, SM, Theme};
use crate::ui::form::{self, Input, Tab, auth_toggle, check, check_with, field, field_for, hint};
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, button, enabled, lucide};
use liteterm_core::store::models::{Credential, CredentialInput};
use rune::{Cx, El, TextEdit, Tx, col, row, text};

pub struct CredentialDialog {
    /// The one being changed; `None`: a new one
    saved: Option<Credential>,
    /// The vault a new credential goes in; an existing one stays where it is
    team: Option<String>,
    name: TextEdit,
    username: TextEdit,
    auth: Auth,
    password: TextEdit,
    save_password: bool,
    key_path: TextEdit,
    key_passphrase: TextEdit,
    /// "Store the key in LiteTerm": always on in a team, which has no use for
    /// a file on this computer
    store_key: bool,
    /// The key stored already stays as it is
    keep_stored: bool,
    /// What the last save found wrong. It stays until the next one.
    errors: Errors,
    saving: bool,
}

#[derive(Default)]
struct Errors {
    name: Option<&'static str>,
    username: Option<&'static str>,
    key_path: Option<&'static str>,
}

impl State {
    /// `None`: a new one
    pub fn open_credential(&mut self, saved: Option<Credential>, tx: &mut Tx) {
        let c = saved.as_ref();
        let stored = c.is_some_and(|c| c.key_stored);
        let dialog = CredentialDialog {
            team: None,
            name: TextEdit::new(c.map_or("", |c| &c.name)),
            username: TextEdit::new(c.map_or("", |c| &c.username)),
            auth: c.map_or(Auth::Password, |c| Auth::of(&c.auth_method)),
            password: TextEdit::new(""),
            save_password: c.is_none_or(|c| c.password_saved),
            key_path: TextEdit::new(c.and_then(|c| c.key_path.as_deref()).unwrap_or_default()),
            key_passphrase: TextEdit::new(""),
            store_key: stored || c.is_some_and(|c| c.team_id.is_some()),
            keep_stored: stored,
            errors: Errors::default(),
            saving: false,
            saved,
        };
        tx.animated();
        self.dialogs.credential = Some(dialog);
    }
}

impl CredentialDialog {
    fn in_team(&self) -> bool {
        self.saved.as_ref().map_or(&self.team, |c| &c.team_id).is_some()
    }

    fn validate(&mut self) -> bool {
        let empty = |edit: &TextEdit| edit.text.trim().is_empty();
        let name = empty(&self.name).then_some("Name this credential");
        let username = empty(&self.username).then_some("Username is required");
        let no_file = self.auth == Auth::Key && !self.keep_stored && empty(&self.key_path);
        let key_path = no_file.then_some(if self.store_key {
            "Choose the private key file to store"
        } else {
            "Choose a private key file"
        });
        let had = &self.errors;
        self.errors =
            Errors { name: name.or(had.name), username: username.or(had.username), key_path: key_path.or(had.key_path) };
        name.or(username).or(key_path).is_none()
    }

    fn input(&self) -> CredentialInput {
        let typed = |edit: &TextEdit| Some(edit.text.clone()).filter(|text| !text.is_empty());
        let key = self.auth == Auth::Key && !self.keep_stored;
        CredentialInput {
            name: self.name.text.trim().into(),
            username: self.username.text.trim().into(),
            auth_method: self.auth.id().into(),
            password: typed(&self.password),
            // An agent login stores no secret: this clears an old password
            save_password: Some(self.auth != Auth::Agent && self.save_password),
            key_path: key.then(|| self.key_path.text.trim().into()),
            key_passphrase: typed(&self.key_passphrase).filter(|_| key),
            team_id: self.team.clone(),
            // Left out while the stored key stays as it is
            store_key: key.then_some(self.store_key),
            key_text: None,
        }
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.credential = None;
}

fn save(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.credential else { return };
    if d.saving || !d.validate() {
        return;
    }
    d.saving = true;
    let (id, input) = (d.saved.as_ref().map(|c| c.id), d.input());
    s.save_credential(id, input, |s, result, tx| {
        // It may have been closed, and another opened, while this was saved
        let mine = s.dialogs.credential.as_mut().filter(|d| d.saving);
        match result {
            Ok(_) if mine.is_some() => close(s, tx),
            Ok(_) => {}
            Err(e) => {
                if let Some(d) = mine {
                    d.saving = false;
                }
                tx.animated();
                s.error(format!("Could not save credential: {e}"));
            }
        }
    });
}

/// Change the open dialog
fn set(change: impl Fn(&mut CredentialDialog) + 'static) -> impl Fn(&mut State, &mut Tx) {
    move |s, _| {
        if let Some(d) = &mut s.dialogs.credential {
            change(d);
        }
    }
}

fn browse(tx: &mut Tx) {
    pick_key(tx, |s, path, _| {
        if let Some(d) = &mut s.dialogs.credential {
            // The one picked is stored in place of the one kept
            if d.keep_stored {
                d.keep_stored = false;
                d.store_key = true;
            }
            d.key_path.replace_text(path);
        }
    });
}

// ---- drawing ----

type Get = fn(&mut CredentialDialog) -> &mut TextEdit;

/// A text field of the form: Enter saves from any of them
fn input<'a>(t: &Theme, key: &str, label: &str, edit: &'a TextEdit, mono: bool, get: Get) -> Input<'a> {
    let font = if mono { MD.mono() } else { MD };
    let input = Input::styled(t, key, edit, font, move |s| match &mut s.dialogs.credential {
        Some(d) => get(d),
        None => &mut s.ui.spare_edit,
    });
    input.label(label).with(|f| f.on_submit(save))
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.credential.as_ref()?;
    let t = s.theme();
    let wrong = |e: Option<&str>| e.map(|e| form::error(t, e));

    let name = input(t, "cf-name", "Name", &d.name, false, |d| &mut d.name)
        .placeholder(t, &s.pv("e.g. admindqli"))
        .private()
        .invalid(d.errors.name.is_some());
    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(field_for(t, "Name", "cf-name", name.view(s)).children(wrong(d.errors.name)));
    if d.saved.is_none() {
        body = body.children(form::vault_field(s, "cf-vault", &d.team, |s, team, _| {
            if let Some(d) = &mut s.dialogs.credential {
                d.store_key |= team.is_some();
                d.team = team;
            }
        }));
    }
    let username = input(t, "cf-user", "Username", &d.username, true, |d| &mut d.username)
        .placeholder(t, "root")
        .private()
        .invalid(d.errors.username.is_some());
    body = body.child(field_for(t, "Username", "cf-user", username.view(s)).children(wrong(d.errors.username)));

    let method = |auth: Auth, label: &str, icon: Option<&'static icons::Lucide>| Tab {
        icon: icon.map(|i| (i, 13.0, 1.5)),
        label: label.into(),
        on: d.auth == auth,
        act: act(set(move |d| d.auth = auth)),
    };
    let methods = vec![
        method(Auth::Password, "Password", None),
        method(Auth::Key, "Private key", Some(&icons::KEY_ROUND)),
        method(Auth::Agent, "SSH agent", Some(&icons::FINGERPRINT)),
    ];
    let methods = auth_toggle(t, methods).role("radiogroup").label("Authentication method");
    let mut methods = field(t, "Authentication", methods);
    if d.auth == Auth::Agent {
        methods = methods.child(hint(
            t,
            format!(
                "Keys come from the running SSH agent ({SSH_AGENT_NAME}, 1Password, Bitwarden, KeePassXC). Nothing \
                 secret is stored."
            ),
        ));
    }
    body = body.child(methods.key("methods"));
    match d.auth {
        Auth::Password => {
            let saved = d.saved.as_ref().is_some_and(|c| c.has_password);
            let password = input(t, "cf-pass", "Password", &d.password, false, |d| &mut d.password)
                .placeholder(t, password_hint(saved))
                .secure(false);
            let remember = check(t, d.save_password, format!("Remember password ({SECRET_STORE})"))
                .w_full()
                .on_press(set(|d| d.save_password = !d.save_password))
                .on_key(form::enter(save));
            body = body.child(field_for(t, "Password", "cf-pass", password.view(s)).child(remember));
        }
        Auth::Key if d.keep_stored => body = body.child(stored_key(t, d.in_team()).key("stored")),
        Auth::Key => body = body.children(key_fields(s, d)),
        Auth::Agent => {}
    }

    let body = body.child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(button(t, Btn::Primary, None, if d.saving { "Saving…" } else { "Save credential" }), !d.saving)
                .on_press(save),
        ])
        .key("actions")
        .pt(8.0),
    );
    let title = if d.saved.is_some() { "Edit Credential" } else { "New Credential" };
    Some(Modal::new("credential", title, 460.0).view(s, cx, close, body))
}

/// Stored in LiteTerm already: kept unless replaced
fn stored_key(t: &Theme, in_team: bool) -> El {
    let mut key = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .pl(10.0)
        .pr(6.0)
        .py(6.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .child(lucide(&icons::KEY_ROUND, 14.0, 1.5).color(t.text_3))
        .child(text("Stored in LiteTerm").font(SM).color(t.text_1).grow(1.0))
        .child(button(t, Btn::Secondary, None, "Replace…").on_press(|_: &mut State, tx: &mut Tx| browse(tx)));
    if !in_team {
        key = key.child(button(t, Btn::Ghost, None, "Use a key file").on_press(set(|d| {
            d.keep_stored = false;
            d.store_key = false;
            d.key_path.replace_text("");
        })));
    }
    let whose = if in_team { " and for everyone in the team" } else { "" };
    let about = format!("It syncs with the credential, encrypted, so it works on every computer{whose}.");
    field(t, "Private key", key).child(hint(t, about))
}

fn key_fields(s: &State, d: &CredentialDialog) -> [El; 3] {
    let t = s.theme();
    let path = input(t, "cf-key", "Private key file", &d.key_path, true, |d| &mut d.key_path)
        .placeholder(t, KEY_HINT)
        .invalid(d.errors.key_path.is_some());
    let file = row()
        .w_full()
        .gap(8.0)
        .child(row().grow(1.0).min_w(0.0).child(path.view(s)))
        .child(button(t, Btn::Secondary, None, "Browse…").on_press(|_: &mut State, tx: &mut Tx| browse(tx)));
    let file = field_for(t, "Private key file", "cf-key", file).children(match d.errors.key_path {
        Some(e) => Some(form::error(t, e)),
        None if d.store_key => None,
        None => Some(cert_hint(t)),
    });

    let (label, team) = ("Store the key in LiteTerm", d.in_team());
    let store = check_with(t, d.store_key, !team, label, text(label).font(SM).color(t.text_2))
        .w_full()
        .on_press(set(|d| d.store_key = !d.store_key))
        .on_key(form::enter(save));
    let about = if team {
        "A team credential carries its key, so everyone in the team can sign in with it."
    } else {
        "The key syncs with the credential, encrypted, so it works on your other computers too."
    };
    let store = col().w_full().gap(4.0).child(store).child(hint(t, about));

    let passphrase = input(t, "cf-keypass", "Key passphrase", &d.key_passphrase, false, |d| &mut d.key_passphrase)
        .placeholder(t, KEY_PASSPHRASE_HINT)
        .secure(false);
    let mut passphrase = field_for(t, "Key passphrase", "cf-keypass", passphrase.view(s));
    if d.store_key {
        passphrase = passphrase.child(hint(t, "Unlocks the key once, before it's stored. It isn't kept."));
    }
    [file, store, passphrase]
}
