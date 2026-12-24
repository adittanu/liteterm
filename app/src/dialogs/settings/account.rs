//! Settings, the optional account: signing in, the master password that locks
//! the vault, and syncing.

use super::{Tab, Work, actions, form, intro, notice, row_desc, row_text, setting};
use crate::icons;
use crate::logic::plural;
use crate::logic::when::relative_age;
use crate::state::State;
use crate::theme::{MD, R_MD, Theme, XS, type_};
use crate::ui::form::{self as fields, Input, check, field_for, hint};
use crate::ui::{BTN_FONT, Btn, InkExt, btn, button, enabled, lucide};
use liteterm_core::commands::cloud;
use liteterm_core::cloud::engine::Status;
use rune::{El, LoopSpec, TextEdit, Tx, col, row, text};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

/// Matches the core (cloud/vault.rs): counted after NFC normalization
const MIN_PASSWORD: usize = 10;

/// What the section keeps while it is shown
#[derive(Default)]
pub struct Section {
    pub(super) work: Work,
    email: TextEdit,
    /// Where the sign-in code went; `None` asks for the address first
    sent_to: Option<String>,
    code: TextEdit,
    /// Seconds until another code can be asked for
    resend_in: u32,
    /// Codes sent: each starts a countdown of its own
    codes: u32,
    password: TextEdit,
    confirm: TextEdit,
    current: TextEdit,
    recovery: TextEdit,
    /// What a locked vault asks for
    locked: Locked,
    changing: bool,
    /// The new recovery key is written down
    saved: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Locked {
    #[default]
    Password,
    Recovery,
    Reset,
}

fn section(s: &mut State) -> Option<&mut Section> {
    s.dialogs.settings.as_mut().map(|d| &mut d.account)
}
fn work(s: &mut State) -> Option<&mut Work> {
    section(s).map(|d| &mut d.work)
}

/// The section was just shown
pub fn entered(s: &mut State, _: &mut Tx) {
    let email = s.cloud.status.as_ref().and_then(|c| c.email.clone()).unwrap_or_default();
    let work = Work::new();
    let id = work.id;
    if let Some(d) = section(s) {
        *d = Section { work, email: TextEdit::new(email), ..Section::default() };
    }
    s.load_cloud();
    age(s, id);
}

/// "Synced 3 min ago" ages while it is on screen
fn age(s: &State, id: u64) {
    s.be.after(Duration::from_secs(30), move |s, _| {
        if s.dialogs.settings_tab == Tab::Account && work(s).is_some_and(|w| w.id == id) {
            age(s, id);
        }
    });
}

/// The account's address may arrive after the section was shown
pub fn email_known(s: &mut State) {
    let known = s.cloud.status.as_ref().and_then(|c| c.email.clone());
    if let (Some(known), Some(d)) = (known, section(s).filter(|d| d.email.text.is_empty())) {
        d.email.replace_text(known);
    }
}

/// A new state is a new form: no stale error or half-typed password
pub fn state_changed(s: &mut State) {
    let Some(d) = section(s) else { return };
    d.work.error = None;
    d.clear();
    d.changing = false;
    d.locked = Locked::Password;
}

impl Section {
    fn clear(&mut self) {
        for edit in [&mut self.password, &mut self.confirm, &mut self.current, &mut self.recovery] {
            edit.replace_text("");
        }
    }
    fn email_ok(&self) -> bool {
        valid_email(&self.email.text)
    }
    fn digits(&self) -> String {
        self.code.text.chars().filter(char::is_ascii_digit).collect()
    }
    fn too_short(&self) -> bool {
        !self.password.text.is_empty() && self.password.text.nfc().count() < MIN_PASSWORD
    }
    fn mismatch(&self) -> bool {
        !self.confirm.text.is_empty() && self.confirm.text != self.password.text
    }
    fn password_ok(&self) -> bool {
        self.password.text.nfc().count() >= MIN_PASSWORD && self.password.text == self.confirm.text
    }
}

/// Something, an @, something with a dot in it
pub fn valid_email(text: &str) -> bool {
    let text = text.trim();
    let Some((name, domain)) = text.split_once('@') else { return false };
    let dot = domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len());
    !name.is_empty() && dot && !domain.contains('@') && !text.contains(char::is_whitespace)
}

// ---- actions ----

fn send_code(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| d.email_ok()) else { return };
    let (to, sent) = (d.email.text.trim().to_string(), d.email.text.trim().to_string());
    Work::run(s, work, |c| async move { cloud::cloud_send_code(&c.cloud, to).await }, move |s, (), _| {
        // The server sends at most one email a minute per address
        sent_code(s, sent, 60);
    });
}

pub(super) fn sent_code(s: &mut State, to: String, wait: u32) {
    let Some(d) = section(s) else { return };
    d.sent_to = Some(to);
    d.code.replace_text("");
    d.resend_in = wait;
    d.codes += 1;
    let (id, code) = (d.work.id, d.codes);
    count_down(s, id, code);
}

fn count_down(s: &State, id: u64, code: u32) {
    s.be.after(Duration::from_secs(1), move |s, _| {
        let Some(d) = section(s).filter(|d| d.work.id == id && d.codes == code) else { return };
        d.resend_in = d.resend_in.saturating_sub(1);
        if d.resend_in > 0 {
            count_down(s, id, code);
        }
    });
}

fn verify(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| d.digits().len() >= 6) else { return };
    let (to, code) = (d.sent_to.clone().unwrap_or_else(|| d.email.text.trim().into()), d.digits());
    Work::run(s, work, |c| async move { cloud::cloud_verify_code(&c.app, &c.cloud, to, code).await }, |s, status, _| {
        s.cloud_status(status);
        if let Some(d) = section(s) {
            d.sent_to = None;
            d.code.replace_text("");
        }
    });
}

fn other_email(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s) else { return };
    d.sent_to = None;
    d.code.replace_text("");
    d.work.error = None;
}

/// A recovery key was made: it is shown once, so it is brought up wherever
/// the settings are by now
fn show_recovery_key(s: &mut State, (key, status): (String, Result<Status, String>), tx: &mut Tx) {
    s.cloud.recovery_key = Some(key);
    if let Ok(status) = status {
        s.cloud_status(status);
    }
    if s.dialogs.settings.is_none() || s.dialogs.settings_tab != Tab::Account {
        s.dialogs.settings_tab = Tab::Account;
        s.open_settings(tx);
    }
    if let Some(d) = section(s) {
        d.clear();
        d.saved = false;
        d.locked = Locked::Password;
    }
}

fn create_vault(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| d.password_ok()) else { return };
    let password = d.password.text.clone();
    let job = |c: liteterm_core::Core| async move {
        let key = cloud::cloud_create_vault(&c.app, &c.cloud, password).await?;
        Ok((key, cloud::cloud_status(&c.app, &c.cloud)))
    };
    Work::run(s, work, job, show_recovery_key);
}

fn unlock(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| !d.current.text.is_empty()) else { return };
    let password = d.current.text.clone();
    Work::run(s, work, |c| async move { cloud::cloud_unlock(&c.app, &c.cloud, password).await }, |s, status, _| {
        s.cloud_status(status);
        if let Some(d) = section(s) {
            d.clear();
        }
    });
}

fn recover(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| d.password_ok() && !d.recovery.text.trim().is_empty()) else { return };
    let (recovery, password) = (d.recovery.text.clone(), d.password.text.clone());
    let job = |c: liteterm_core::Core| async move {
        let key = cloud::cloud_recover(&c.app, &c.cloud, recovery, password).await?;
        Ok((key, cloud::cloud_status(&c.app, &c.cloud)))
    };
    Work::run(s, work, job, show_recovery_key);
}

fn reset_vault(s: &mut State, _: &mut Tx) {
    Work::run(s, work, |c| async move { cloud::cloud_reset_vault(&c.app, &c.cloud).await }, |s, status, _| {
        s.cloud_status(status);
        if let Some(d) = section(s) {
            d.locked = Locked::Password;
        }
    });
}

fn change_password(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| d.password_ok() && !d.current.text.is_empty()) else { return };
    let (current, new) = (d.current.text.clone(), d.password.text.clone());
    let job = |c: liteterm_core::Core| async move { cloud::cloud_change_password(&c.app, &c.cloud, current, new).await };
    Work::run(s, work, job, |s, (), tx| {
        tx.animated();
        if let Some(d) = section(s) {
            d.clear();
            d.changing = false;
        }
        s.ok("Master password changed");
    });
}

fn sync_now(s: &mut State, _: &mut Tx) {
    Work::run(s, work, |c| async move { cloud::cloud_sync_now(&c.app, &c.cloud).await }, |s, status, _| {
        s.cloud_status(status);
    });
}

fn sign_out(s: &mut State, _: &mut Tx) {
    Work::run(s, work, |c| async move { cloud::cloud_sign_out(&c.app, &c.cloud).await }, |s, status, _| {
        let email = status.email.clone();
        s.cloud_status(status);
        if let (Some(d), Some(email)) = (section(s), email) {
            d.email.replace_text(email);
        }
    });
}

// ---- drawing ----

type Get = fn(&mut Section) -> &mut TextEdit;

fn input<'a>(t: &Theme, key: &str, label: &str, edit: &'a TextEdit, font: rune::TextStyle, get: Get, submit: fn(&mut State, &mut Tx)) -> Input<'a> {
    let input = Input::styled(t, key, edit, font, move |s| match &mut s.dialogs.settings {
        Some(d) => get(&mut d.account),
        None => &mut s.ui.spare_edit,
    });
    input.label(label).with(|f| f.on_submit(submit))
}

/// A password field, with what is wrong with it below
fn secret(
    s: &State,
    key: &'static str,
    label: &str,
    edit: &TextEdit,
    get: Get,
    submit: fn(&mut State, &mut Tx),
    wrong: Option<String>,
) -> El {
    let t = s.theme();
    field_for(t, label, key, input(t, key, label, edit, MD, get, submit).secure(false).view(s))
        .children(wrong.map(|w| fields::error(t, w)))
}

/// The master password twice
fn new_password(s: &State, d: &Section, first: &str, second: &str, submit: fn(&mut State, &mut Tx)) -> [El; 2] {
    let short = d.too_short().then(|| format!("Use at least {MIN_PASSWORD} characters"));
    let differ = d.mismatch().then(|| "The passwords don’t match".to_string());
    [
        secret(s, "account-new", first, &d.password, |d| &mut d.password, submit, short),
        secret(s, "account-again", second, &d.confirm, |d| &mut d.confirm, submit, differ),
    ]
}

fn go(t: &Theme, kind: Btn, label: impl Into<String>, on: bool, act: fn(&mut State, &mut Tx)) -> El {
    enabled(button(t, kind, None, label), on).on_press(act)
}

pub fn view(s: &State, d: &Section) -> El {
    let t = s.theme();
    let status = s.cloud.status.as_ref();
    let state = s.cloud.state();
    let recovery = s.cloud.recovery_key.as_deref();
    let mut out = col().gap(12.0);
    // Why this device left "ready" (session ended, vault reset elsewhere)
    if let Some(why) = status.and_then(|c| c.error.as_deref()).filter(|_| state != "ready" && recovery.is_none()) {
        out = out.child(notice(t, why).key("why"));
    }
    let step: Vec<El> = match recovery {
        Some(key) => vec![recovery_key(t, d, key)],
        None => match state {
            "signedOut" => signed_out(s, d).into_iter().collect(),
            "noVault" => no_vault(s, d).into_iter().collect(),
            "locked" => locked(s, d).into_iter().collect(),
            _ => ready(s, d).into_iter().collect(),
        },
    };
    // Every step is a form of its own
    let name = match state {
        _ if recovery.is_some() => "recovery",
        "signedOut" if d.sent_to.is_some() => "code",
        state => state,
    };
    out = out.children(step.into_iter().enumerate().map(|(i, e)| e.key(format!("{name}-{i}"))));
    if recovery.is_none() && state != "signedOut" {
        // Who is signed in, under every signed-in step
        let email = status.and_then(|c| c.email.as_deref()).unwrap_or_default();
        let words = row_text(t, "Account", row_desc(t, email).wrap_anywhere());
        out = out.child(setting(t, true, words, Some(go(t, Btn::Ghost, "Sign out", !d.work.busy, sign_out))).key("who"));
    }
    out.children(d.work.error.as_deref().map(|e| fields::error(t, e).role("alert").key("error")))
}

fn recovery_key(t: &Theme, d: &Section, key: &str) -> El {
    let shown = row()
        .px(10.0)
        .py(8.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .child(text(key.to_string()).font(MD.mono()).color(t.text_1).selectable(true));
    let own = key.to_string();
    let copy = button(t, Btn::Secondary, Some((&icons::COPY, 14.0, 1.5)), "Copy")
        .on_press(move |s: &mut State, tx: &mut Tx| s.copy(tx, own.clone(), "Recovery key copied"));
    let saved = check(t, d.saved, "I’ve saved my recovery key").w_full().gap(8.0).on_press(|s: &mut State, _: &mut Tx| {
        if let Some(d) = section(s) {
            d.saved = !d.saved;
        }
    });
    let done = go(t, Btn::Primary, "Done", d.saved, |s, _| s.cloud.recovery_key = None);
    col()
        .w_full()
        .items_start()
        .gap(12.0)
        .child(intro(
            t,
            "Save your recovery key",
            "If you forget the master password, this key is the only way back into your vault. Keep it somewhere safe, \
             like a password manager or on paper. It won’t be shown again.",
        ))
        .child(row().w_full().flex_wrap().items_center().gap(8.0).child(shown).child(copy))
        .child(saved)
        .child(actions([done]))
}

fn signed_out(s: &State, d: &Section) -> Vec<El> {
    let t = s.theme();
    let busy = d.work.busy;
    let about = intro(
        t,
        "Sync across your computers",
        "Sign in to keep hosts, credentials, snippets, notes and port forwards the same on every computer. Everything is \
         encrypted here with your master password before it’s uploaded, so the server can’t read it. Without an account, \
         LiteTerm keeps working as it does now.",
    );
    let Some(to) = &d.sent_to else {
        let email = input(t, "account-email", "Email", &d.email, MD, |d| &mut d.email, send_code)
            .placeholder(t, "you@example.com");
        let send = if busy { "Sending…" } else { "Email me a sign-in code" };
        let ask = form([
            field_for(t, "Email", "account-email", email.view(s)),
            actions([go(t, Btn::Primary, send, !busy && d.email_ok(), send_code)]),
        ]);
        return vec![about, ask];
    };
    // `letter-spacing: 0.2em`
    let font = type_(17.0, 400.0).mono().tracking(3.4);
    let code = input(t, "account-code", "Sign-in code", &d.code, font, |d| &mut d.code, verify).with(|f| f.max_len(12));
    let again = match d.resend_in {
        0 => "Send a new code".to_string(),
        n => format!("Send a new code in {n}s"),
    };
    let ask = form([
        field_for(t, "Sign-in code", "account-code", code.view(s))
            .child(hint(t, format!("Sent to {to}. It works once, for an hour."))),
        actions([
            go(t, Btn::Primary, if busy { "Signing in…" } else { "Sign in" }, !busy && d.digits().len() >= 6, verify),
            go(t, Btn::Ghost, again, !busy && d.resend_in == 0, send_code),
            go(t, Btn::Ghost, "Use another email", !busy, other_email),
        ]),
    ]);
    vec![about, ask]
}

fn no_vault(s: &State, d: &Section) -> Vec<El> {
    let t = s.theme();
    let busy = d.work.busy;
    let [one, two] = new_password(s, d, "Master password", "Confirm master password", create_vault);
    let create = if busy { "Creating…" } else { "Create vault" };
    vec![
        intro(
            t,
            "Set a master password",
            "It encrypts your data before it leaves this computer. It’s never sent anywhere, so nobody can reset it for \
             you; you’ll get a recovery key in case you forget it.",
        ),
        form([one, two, actions([go(t, Btn::Primary, create, !busy && d.password_ok(), create_vault)])]),
    ]
}

fn locked(s: &State, d: &Section) -> Vec<El> {
    let t = s.theme();
    let busy = d.work.busy;
    let to = |label: &str, mode: Locked| {
        enabled(button(t, Btn::Ghost, None, label), !busy).on_press(move |s: &mut State, _: &mut Tx| {
            if let Some(d) = section(s) {
                d.locked = mode;
            }
        })
    };
    match d.locked {
        Locked::Password => {
            let password =
                secret(s, "account-current", "Master password", &d.current, |d| &mut d.current, unlock, None);
            let open = if busy { "Unlocking…" } else { "Unlock" };
            vec![
                intro(t, "Unlock your vault", "Enter the master password you set when you created your vault."),
                form([
                    password,
                    actions([
                        go(t, Btn::Primary, open, !busy && !d.current.text.is_empty(), unlock),
                        to("Forgot it? Use your recovery key", Locked::Recovery),
                    ]),
                ])
                .key("password"),
            ]
        }
        Locked::Recovery => {
            let key = input(t, "account-recovery", "Recovery key", &d.recovery, MD.mono(), |d| &mut d.recovery, recover)
                .placeholder(t, "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX");
            let [one, two] = new_password(s, d, "New master password", "Confirm new master password", recover);
            let on = !busy && !d.recovery.text.trim().is_empty() && d.password_ok();
            vec![
                intro(
                    t,
                    "Use your recovery key",
                    "Enter the recovery key you saved, then choose a new master password. You’ll get a new recovery key; \
                     the old one stops working.",
                ),
                form([
                    field_for(t, "Recovery key", "account-recovery", key.view(s)),
                    one,
                    two,
                    actions([
                        go(t, Btn::Primary, if busy { "Recovering…" } else { "Recover vault" }, on, recover),
                        to("Back", Locked::Password),
                        to("Lost both? Reset the vault", Locked::Reset),
                    ]),
                ])
                .key("recovery"),
            ]
        }
        Locked::Reset => vec![
            intro(
                t,
                "Reset the cloud vault?",
                "This deletes everything stored in your cloud vault. What’s on this computer stays, and is uploaded again \
                 once you set a new master password. Your other computers will have to unlock with the new one.",
            ),
            actions([
                go(t, Btn::Danger, if busy { "Deleting…" } else { "Delete cloud data" }, !busy, reset_vault),
                to("Cancel", Locked::Recovery),
            ])
            .key("reset"),
        ],
    }
}

fn ready(s: &State, d: &Section) -> Vec<El> {
    let t = s.theme();
    let busy = d.work.busy;
    let Some(c) = &s.cloud.status else { return vec![] };

    let mut state = match (&c.error, c.last_sync_at) {
        _ if c.syncing => "Syncing…".to_string(),
        (Some(e), _) => e.clone(),
        (None, Some(at)) => format!("Synced {}", relative_age(at, s.now())),
        (None, None) => "Not synced yet".to_string(),
    };
    if c.pending > 0 && !c.syncing {
        state += &format!(" · {} waiting", plural(c.pending as usize, "change"));
    }
    let bad = c.error.is_some() && !c.syncing;
    let state = text(state).font(XS).color(if bad { t.danger } else { t.text_3 }).wrap_anywhere();
    let ink = Btn::Secondary.ink(t);
    let mut turn = lucide(&icons::REFRESH_CW, 14.0, 1.5).ink(ink);
    if c.syncing {
        turn = turn.looping(LoopSpec::rotation(1.0));
    }
    let sync = btn(t, Btn::Secondary).label("Sync now").child(turn).child(text("Sync now").font(BTN_FONT).ink(ink));
    let sync = enabled(sync, !busy && !c.syncing).on_press(sync_now);

    let change = (!d.changing).then(|| {
        button(t, Btn::Secondary, None, "Change…").on_press(|s: &mut State, _: &mut Tx| {
            if let Some(d) = section(s) {
                d.changing = true;
            }
        })
    });
    let about = "Encrypts your data on this computer. Changing it keeps your recovery key.";
    let mut out = vec![
        setting(t, false, row_text(t, "Sync", state), Some(sync)),
        setting(t, true, row_text(t, "Master password", row_desc(t, about)), change),
    ];
    if d.changing {
        let current =
            secret(s, "account-current", "Current master password", &d.current, |d| &mut d.current, change_password, None);
        let [one, two] = new_password(s, d, "New master password", "Confirm new master password", change_password);
        let on = !busy && !d.current.text.is_empty() && d.password_ok();
        let cancel = |s: &mut State, _: &mut Tx| {
            if let Some(d) = section(s) {
                d.changing = false;
                d.clear();
                d.work.error = None;
            }
        };
        out.push(
            form([
                current,
                one,
                two,
                actions([
                    go(t, Btn::Primary, if busy { "Saving…" } else { "Change password" }, on, change_password),
                    go(t, Btn::Ghost, "Cancel", !busy, cancel),
                ]),
            ])
            .pb(8.0)
            .key("change"),
        );
    }
    let about = "Hosts, groups, credentials with their saved passwords, snippets, notes, port forwards and known hosts. \
                 Private key files stay on each computer: only their path syncs, and images in notes don’t sync yet.";
    out.push(setting(t, true, row_text(t, "What syncs", row_desc(t, about)), None).key("what"));
    out
}
