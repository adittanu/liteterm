//! `GenerateKeyDialog`: `ssh-keygen -t ed25519`, then if wanted a credential
//! that uses the key. The second step shows the public key, to copy or to
//! install on a host.

use super::install_key::KeySource;
use crate::icons;
use crate::logic::host_form::file_name;
use crate::logic::platform::SECRET_STORE;
use crate::state::State;
use crate::theme::{MD, R_MD, SM, StyleExt, Theme, XS};
use crate::ui::form::{self, Input, check_plain, field, field_for, hint, select_text};
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, break_all, btn_icon, button, enabled, hairline};
use liteterm_core::commands::keys::{self, GeneratedKey};
use liteterm_core::store::models::CredentialInput;
use rune::{Cx, El, TextEdit, Tx, col, row, text};

pub struct GenerateKey {
    pub name: TextEdit,
    comment: TextEdit,
    dir: String,
    passphrase: TextEdit,
    confirm: TextEdit,
    as_credential: bool,
    username: TextEdit,
    credential_name: TextEdit,
    submitted: bool,
    busy: bool,
    error: Option<String>,
    made: Option<Made>,
}

struct Made {
    key: GeneratedKey,
    credential: Option<i64>,
}

impl State {
    pub fn open_generate_key(&mut self, tx: &mut Tx) {
        let empty = || TextEdit::new("");
        self.dialogs.generate_key = Some(GenerateKey {
            name: empty(),
            comment: empty(),
            dir: "~/.ssh".into(),
            passphrase: empty(),
            confirm: empty(),
            as_credential: true,
            username: empty(),
            credential_name: empty(),
            submitted: false,
            busy: false,
            error: None,
            made: None,
        });
        tx.animated();
        tx.focus_when_shown("gk-name", false);
        self.db(
            |_| keys::keygen_defaults(),
            |s, result, _| {
                let Some(d) = &mut s.dialogs.generate_key else { return };
                d.suggest(result.ok().map(|k| (k.name, k.comment, k.dir)));
            },
        );
    }
}

/// `name` as the file of a key
fn valid_name(name: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    name.starts_with(ok) && name.chars().all(|c| ok(c) || c == '.')
}

impl GenerateKey {
    /// A free file name, "user@computer" and the folder, unless something was
    /// typed before they were known
    pub fn suggest(&mut self, defaults: Option<(String, String, String)>) {
        let (name, comment, dir) =
            defaults.unwrap_or_else(|| ("id_ed25519".into(), String::new(), self.dir.clone()));
        if self.name.text.is_empty() {
            self.name.replace_text(name);
            select_text(&mut self.name);
        }
        if self.comment.text.is_empty() {
            self.comment.replace_text(comment);
        }
        self.dir = dir;
    }

    fn name_error(&self) -> Option<&'static str> {
        (!valid_name(self.name.text.trim())).then_some("Letters, digits, dots, dashes or underscores")
    }
    fn confirm_error(&self) -> Option<&'static str> {
        (self.passphrase.text != self.confirm.text).then_some("The passphrases differ")
    }
    fn username_error(&self) -> Option<&'static str> {
        (self.as_credential && self.username.text.trim().is_empty()).then_some("The login this key is for")
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.generate_key = None;
}

fn generate(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.generate_key else { return };
    d.submitted = true;
    if d.busy || d.name_error().or(d.confirm_error()).or(d.username_error()).is_some() {
        return;
    }
    d.busy = true;
    d.error = None;
    let (name, comment) = (d.name.text.trim().to_string(), d.comment.text.trim().to_string());
    let passphrase = Some(d.passphrase.text.clone()).filter(|p| !p.is_empty());
    let credential = d.as_credential.then(|| CredentialInput {
        name: match d.credential_name.text.trim() {
            "" => name.clone(),
            own => own.into(),
        },
        username: d.username.text.trim().into(),
        auth_method: "key".into(),
        password: None,
        save_password: None,
        key_path: None,
        key_passphrase: passphrase.clone(),
        team_id: None,
        store_key: None,
        key_text: None,
    });
    // Once the key is made it gets its credential, even if the dialog closes
    s.db(
        move |_| keys::keygen(name, comment, passphrase),
        move |s, result, tx| match (result, credential) {
            (Err(e), _) => finished(s, Err(e), tx),
            (Ok(key), None) => finished(s, Ok(Made { key, credential: None }), tx),
            (Ok(key), Some(input)) => {
                let input = CredentialInput { key_path: Some(key.path.clone()), ..input };
                s.save_credential(None, input, move |s, result, tx| {
                    finished(s, result.map(|c| Made { key, credential: Some(c.id) }), tx);
                });
            }
        },
    );
}

fn finished(s: &mut State, result: Result<Made, String>, tx: &mut Tx) {
    let Some(d) = s.dialogs.generate_key.as_mut().filter(|d| d.busy) else { return };
    tx.animated();
    d.busy = false;
    match result {
        Ok(made) => d.made = Some(made),
        Err(e) => d.error = Some(e),
    }
}

fn install(s: &mut State, tx: &mut Tx) {
    let Some(GenerateKey { made: Some(made), passphrase, .. }) = s.dialogs.generate_key.take() else { return };
    let name = file_name(&made.key.path).to_string();
    let source = KeySource {
        public_key: made.key.public_key,
        path: made.key.path,
        passphrase: Some(passphrase.text.clone()).filter(|p| !p.is_empty()),
        credential: made.credential,
    };
    s.open_install_key(source, name, tx);
}

// ---- drawing ----

type Get = fn(&mut GenerateKey) -> &mut TextEdit;

fn input<'a>(t: &Theme, key: &str, label: &str, edit: &'a TextEdit, mono: bool, get: Get) -> Input<'a> {
    let font = if mono { MD.mono() } else { MD };
    let input = Input::styled(t, key, edit, font, move |s| match &mut s.dialogs.generate_key {
        Some(d) => get(d),
        None => &mut s.ui.spare_edit,
    });
    input.label(label).with(|f| f.on_submit(generate))
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.generate_key.as_ref()?;
    let (title, body) = match &d.made {
        Some(made) => ("Key created", created(s.theme(), &made.key)),
        None => ("Generate SSH key", ask(s, d)),
    };
    Some(Modal::new("generate-key", title, 500.0).view(s, cx, close, body))
}

fn ask(s: &State, d: &GenerateKey) -> El {
    let t = s.theme();
    let shown = |e: Option<&'static str>| e.filter(|_| d.submitted);
    let pair = |one: El, two: El| {
        let half = |half: El| half.grow(1.0).flex_basis(0.0).min_w(0.0);
        row().w_full().items_start().gap(12.0).child(half(one)).child(half(two))
    };

    let wrong = shown(d.name_error());
    let name = input(t, "gk-name", "File name", &d.name, true, |d| &mut d.name).invalid(wrong.is_some());
    let named = match d.name.text.trim() {
        "" => "…",
        name => name,
    };
    let files = format!("{}/{named} and .pub · Ed25519", d.dir);
    let name = field_for(t, "File name", "gk-name", name.view(s)).child(match wrong {
        Some(e) => form::error(t, e),
        None => text(files).font(XS.mono()).color(t.text_3).wrap_anywhere(),
    });

    let comment = input(t, "gk-comment", "Comment", &d.comment, true, |d| &mut d.comment);
    let comment = field_for(t, "Comment", "gk-comment", comment.view(s))
        .child(hint(t, "Shown next to the key in authorized_keys, so you can tell it apart."));

    let passphrase = input(t, "gk-pass", "Passphrase", &d.passphrase, false, |d| &mut d.passphrase)
        .placeholder(t, "Optional")
        .secure(false);
    let wrong = shown(d.confirm_error());
    let confirm = input(t, "gk-confirm", "Repeat passphrase", &d.confirm, false, |d| &mut d.confirm)
        .secure(false)
        .invalid(wrong.is_some())
        .disabled(d.passphrase.text.is_empty());
    let passphrases = pair(
        field_for(t, "Passphrase", "gk-pass", passphrase.view(s)),
        field_for(t, "Repeat passphrase", "gk-confirm", confirm.view(s)).children(wrong.map(|e| form::error(t, e))),
    );

    let keep = check_plain(t, d.as_credential, "Save as a credential, so hosts can pick it")
        .on_press(|s: &mut State, _: &mut Tx| {
            if let Some(d) = &mut s.dialogs.generate_key {
                d.as_credential = !d.as_credential;
            }
        })
        .on_key(form::enter(generate));

    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(name)
        .child(comment)
        .child(passphrases)
        // `.divider` twice over: its own height and the shared border
        .child(hairline(t).child(hairline(t)))
        .child(keep);
    if d.as_credential {
        let wrong = shown(d.username_error());
        let username = input(t, "gk-user", "Username", &d.username, true, |d| &mut d.username)
            .placeholder(t, "root")
            .invalid(wrong.is_some());
        let own = input(t, "gk-cred", "Credential name", &d.credential_name, false, |d| &mut d.credential_name)
            .placeholder(t, d.name.text.trim());
        body = body.child(pair(
            field_for(t, "Username", "gk-user", username.view(s)).children(wrong.map(|e| form::error(t, e))),
            field_for(t, "Credential name", "gk-cred", own.view(s)),
        ));
        if !d.passphrase.text.is_empty() {
            body = body.child(hint(t, format!("The passphrase is kept in the {SECRET_STORE}.")).key("gk-kept"));
        }
    }
    if let Some(e) = &d.error {
        body = body.child(form::error(t, e.clone()).role("alert"));
    }
    let go = button(t, Btn::Primary, None, if d.busy { "Generating…" } else { "Generate key" });
    body.child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(go, !d.busy).on_press(generate),
        ])
        .pt(4.0),
    )
}

fn created(t: &Theme, key: &GeneratedKey) -> El {
    let copy = key.public_key.clone();
    let code = XS.leading(1.5).mono();
    let public = row()
        .w_full()
        .items_start()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(R_MD)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
        .child(
            text(break_all(&key.public_key, code, 390.0))
                .font(code)
                .color(t.text_2)
                .wrap_anywhere()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            btn_icon(t, &icons::COPY, 14.0, 1.5, "Copy public key")
                .help("Copy public key")
                .on_press(move |s: &mut State, tx: &mut Tx| s.copy(tx, copy.clone(), "Public key copied")),
        );
    let path = text(break_all(&key.path, SM.mono(), 452.0)).font(SM.mono()).color(t.text_1).wrap_anywhere();
    col()
        .w_full()
        .gap(16.0)
        .child(field(t, "Public key", public).child(hint(t, key.fingerprint.clone()).font(XS.mono())))
        .child(
            field(t, "Private key", path)
                .child(hint(t, "Never leaves this computer. Back it up if losing it would lock you out.")),
        )
        .child(
            actions([
                button(t, Btn::Ghost, None, "Done").on_press(close),
                button(t, Btn::Primary, None, "Install on a host…").on_press(install),
            ])
            .pt(4.0),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_key_file_can_have() {
        for good in ["id_ed25519", "work-key.2", "-x", "9"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in ["", ".hidden", "a b", "../x", "kunci/é", "a\\b"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
