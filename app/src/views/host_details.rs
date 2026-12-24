//! `HostDetailsPanel`: the side panel of the host picked in a list. There is
//! no Save: a field is saved when it is left, a choice as it is made.

use crate::dialogs::host::cert_hint;
use crate::icons;
use crate::logic::host_form::{
    ADDRESS_HINT, Auth, KEY_HINT, KEY_PASSPHRASE_HINT, SERIAL_HINT, STARTUP_HINT, baud, credential_choices,
    group_choices, jump_choices, password_hint, pick_key, port,
};
use crate::logic::hosts::{DEFAULT_BAUD, Protocol, protocol};
use crate::logic::notes::preview_of;
use crate::logic::platform::{SECRET_STORE, SSH_AGENT_NAME};
use crate::sessions::Connect;
use crate::state::{State, View, act};
use crate::theme::{BASE, MD, R_LG, R_MD, SM, StyleExt, Theme, XS, heading};
use crate::ui::avatar::planet;
use crate::ui::form::{Input, Tab, auth_option, auth_toggle_of, check_with, field, field_for, hint};
use crate::ui::page::vault_chip;
use crate::ui::select::{Choice, select_field};
use crate::ui::{BTN_FONT, Btn, HOVER, btn, btn_icon, button, enabled, lucide, pv, pv_select, scroll};
use liteterm_core::store::models::{Credential, Host, HostInput, Note};
use rune::{Color, Curve, Cx, Easing, Edge, El, TextEdit, Transition, Tx, col, row, text};
use std::cell::RefCell;

/// `--ease-move`
const EASE_MOVE: Easing = Easing::cubic(0.77, 0.0, 0.175, 1.0);

#[derive(Default)]
pub struct Details {
    /// In a cell because it is while drawing that the panel meets another
    /// host, or a change to the one it shows
    form: RefCell<Option<Form>>,
}

/// What the page around the panel adds to it
pub struct Slots {
    /// Buttons beside the X
    pub actions: Vec<El>,
    /// Under everything else
    pub danger: Option<El>,
    /// Runs for the X
    pub close: fn(&mut State),
}

// ---- the form ----

/// The text fields
#[derive(Clone, Copy)]
enum Text {
    Label,
    Address,
    Port,
    Baud,
    Startup,
    Username,
    KeyPath,
    Password,
    Passphrase,
}
impl Text {
    const ALL: [Text; 9] = [
        Text::Label,
        Text::Address,
        Text::Port,
        Text::Baud,
        Text::Startup,
        Text::Username,
        Text::KeyPath,
        Text::Password,
        Text::Passphrase,
    ];

    /// What the field shows of a saved host. A secret never shows.
    fn of(self, h: &Host) -> String {
        match self {
            Text::Label => h.label.clone(),
            Text::Address => h.address.clone(),
            Text::Port => h.port.to_string(),
            Text::Baud => h.baud_rate.unwrap_or(DEFAULT_BAUD).to_string(),
            Text::Startup => h.startup_command.clone().unwrap_or_default(),
            Text::Username => h.username.clone(),
            Text::KeyPath => h.key_path.clone().unwrap_or_default(),
            Text::Password | Text::Passphrase => String::new(),
        }
    }
}

/// What is picked or ticked rather than typed
#[derive(Clone, Copy)]
struct Picks {
    group: Option<i64>,
    jump: Option<i64>,
    agent_forwarding: bool,
    /// `None`: the host has its own login
    credential: Option<i64>,
    auth: Auth,
    save_password: bool,
}
impl Picks {
    fn of(h: &Host) -> Picks {
        Picks {
            group: h.group_id,
            jump: h.jump_host_id,
            agent_forwarding: h.agent_forwarding,
            credential: h.credential_id,
            auth: Auth::of(&h.auth_method),
            save_password: h.password_saved,
        }
    }
}

/// The panel's own copy of a host
struct Form {
    /// The host as the form was last filled from. It can change underneath:
    /// the host's dialog saves it, a credential is edited, a bastion deleted.
    /// A field that still equals this is untouched and follows the change;
    /// one being typed in keeps its text.
    host: Host,
    texts: [TextEdit; 9],
    picks: Picks,
}

impl Form {
    fn new(h: &Host) -> Form {
        let texts = Text::ALL.map(|f| {
            let value = f.of(h);
            let end = value.len();
            let mut edit = TextEdit::new(value);
            edit.set_caret(end);
            edit
        });
        Form { host: h.clone(), texts, picks: Picks::of(h) }
    }

    fn edit(&self, f: Text) -> &TextEdit {
        &self.texts[f as usize]
    }
    fn text(&self, f: Text) -> &str {
        &self.edit(f).text
    }

    fn follow(&mut self, fresh: &Host) {
        fn pick<T: PartialEq>(mine: &mut T, was: T, now: T) {
            if *mine == was {
                *mine = now;
            }
        }
        for f in Text::ALL {
            let (was, now) = (f.of(&self.host), f.of(fresh));
            let edit = &mut self.texts[f as usize];
            if was != now && edit.text == was {
                let end = now.len();
                edit.replace_text(now);
                edit.set_caret(end);
            }
        }
        let (mine, was, now) = (&mut self.picks, Picks::of(&self.host), Picks::of(fresh));
        pick(&mut mine.group, was.group, now.group);
        pick(&mut mine.jump, was.jump, now.jump);
        pick(&mut mine.agent_forwarding, was.agent_forwarding, now.agent_forwarding);
        pick(&mut mine.credential, was.credential, now.credential);
        pick(&mut mine.auth, was.auth, now.auth);
        pick(&mut mine.save_password, was.save_password, now.save_password);
        self.host = fresh.clone();
    }

    fn unchanged(&self, h: &Host) -> bool {
        let same = |f: Text| self.text(f) == f.of(h);
        let same_trimmed = |f: Text| self.text(f).trim() == f.of(h);
        let (mine, saved) = (&self.picks, Picks::of(h));
        let same_login = match mine.auth {
            Auth::Password => self.text(Text::Password).is_empty() && mine.save_password == saved.save_password,
            Auth::Key => same(Text::KeyPath) && self.text(Text::Passphrase).is_empty(),
            Auth::Agent => true,
        };
        same(Text::Label)
            && same_trimmed(Text::Address)
            && same(Text::Port)
            && same(Text::Baud)
            && same_trimmed(Text::Startup)
            && mine.group == saved.group
            && mine.jump == saved.jump
            && mine.agent_forwarding == saved.agent_forwarding
            && mine.credential == saved.credential
            && (mine.credential.is_some() || same(Text::Username) && mine.auth == saved.auth && same_login)
    }

    /// What to save over `h`, the host as it is now. `cred` is the one picked.
    fn input(&self, h: &Host, cred: Option<&Credential>) -> Result<HostInput, &'static str> {
        let or = |f: Text, before: &str| match self.text(f).trim() {
            "" => before.to_string(),
            typed => typed.to_string(),
        };
        let some = |f: Text| Some(self.text(f).to_string()).filter(|t| !t.is_empty());
        let trimmed = |f: Text| Some(self.text(f).trim().to_string()).filter(|t| !t.is_empty());
        let kind = protocol(h);
        let port = match kind {
            // Its speed is the baud rate
            Protocol::Serial => 0,
            _ => port(self.text(Text::Port)).ok_or("Port must be a whole number from 1 to 65535")?,
        };
        let baud_rate = match kind {
            Protocol::Serial => {
                Some(baud(self.text(Text::Baud)).ok_or("Baud rate must be a whole number from 50 to 4000000")?)
            }
            _ => None,
        };
        let p = &self.picks;
        let with = |auth: Auth| p.credential.is_none() && p.auth == auth;
        Ok(HostInput {
            id: Some(h.id),
            group_id: p.group,
            label: or(Text::Label, &h.label),
            address: or(Text::Address, &h.address),
            port,
            username: cred.map_or_else(|| or(Text::Username, &h.username), |c| c.username.clone()),
            auth_method: cred.map_or_else(|| p.auth.id().into(), |c| c.auth_method.clone()),
            password: some(Text::Password).filter(|_| with(Auth::Password)),
            // Agent auth stores no secret: dropping the flag clears an old password
            save_password: Some(p.credential.is_none() && p.auth != Auth::Agent && p.save_password),
            key_path: trimmed(Text::KeyPath).filter(|_| with(Auth::Key)),
            key_passphrase: some(Text::Passphrase).filter(|_| with(Auth::Key)),
            credential_id: p.credential,
            create_credential: None,
            jump_host_id: p.jump,
            startup_command: trimmed(Text::Startup),
            agent_forwarding: Some(p.agent_forwarding),
            // Given together with the baud rate, or that isn't saved
            protocol: (kind != Protocol::Ssh).then(|| kind.id().into()),
            baud_rate,
            team_id: h.team_id.clone(),
        })
    }

    /// The secret just typed, for a connection now: "Remember" may be off, or
    /// the keyring slow
    fn typed_secret(&self) -> Option<String> {
        let f = match self.picks.auth {
            _ if self.picks.credential.is_some() => return None,
            Auth::Password => Text::Password,
            Auth::Key => Text::Passphrase,
            Auth::Agent => return None,
        };
        Some(self.text(f).to_string()).filter(|t| !t.is_empty())
    }
}

impl Details {
    fn show(&self, s: &State, host: &Host) {
        let mut form = self.form.borrow_mut();
        match &mut *form {
            Some(f) if f.host.id == host.id => f.follow(host),
            other => *other = Some(Form::new(host)),
        }
        // A bastion deleted in the meantime must never be saved back
        if let Some(f) = &mut *form {
            f.picks.jump = f.picks.jump.filter(|&j| s.data.host(j).is_some());
        }
    }
}

// ---- actions ----

/// Save what changed, then go on to `next`; not when it couldn't be saved, or
/// the host on screen would differ from the one in use
fn save_then(s: &mut State, tx: &mut Tx, next: impl FnOnce(&mut State, i64, &mut Tx) + Send + 'static) {
    let input = {
        let form = s.details.form.borrow();
        let Some(f) = &*form else { return };
        let Some(h) = s.data.host(f.host.id) else { return };
        // Nothing here can change a host this account only views
        if !s.can_edit(h.team_id.as_deref()) || f.unchanged(h) {
            Err(Ok(h.id))
        } else {
            f.input(h, f.picks.credential.and_then(|c| s.data.credential(c))).map_err(Err)
        }
    };
    let failed = |s: &mut State, tx: &mut Tx, e: &str| {
        tx.animated();
        s.error(format!("Could not save host: {e}"));
    };
    match input {
        Ok(input) => s.save_host(input, move |s, result, tx| match result {
            Ok(host) => next(s, host.id, tx),
            Err(e) => failed(s, tx, &e),
        }),
        Err(Ok(id)) => next(s, id, tx),
        Err(Err(e)) => failed(s, tx, e),
    }
}

fn save(s: &mut State, tx: &mut Tx) {
    save_then(s, tx, |_, _, _| {});
}

fn left_field(s: &mut State, tx: &mut Tx) {
    if !s.in_field_menu() {
        save(s, tx);
    }
}

/// The panel is gone. The field with the keyboard went with it, which is
/// leaving it too. Shown again, it starts from what is saved.
fn leave(s: &mut State, tx: &mut Tx) {
    if s.details.form.get_mut().as_ref().is_some_and(|f| f.texts.iter().any(|t| t.focused)) {
        save(s, tx);
    }
    *s.details.form.get_mut() = None;
}

/// The panel is about to show host `id`, by a right click: that leaves a field
/// as any press elsewhere does, but Rune keeps the keyboard where it is
pub fn turn_to(s: &mut State, id: i64, tx: &mut Tx) {
    if s.details.form.get_mut().as_ref().is_some_and(|f| f.host.id != id) {
        leave(s, tx);
    }
    tx.blur();
}

/// Change a choice and save it
fn choose(s: &mut State, tx: &mut Tx, change: impl FnOnce(&mut Picks)) {
    if let Some(f) = s.details.form.get_mut() {
        change(&mut f.picks);
        save(s, tx);
    }
}

fn connect(s: &mut State, tx: &mut Tx) {
    let secret = s.details.form.get_mut().as_ref().and_then(Form::typed_secret);
    save_then(s, tx, move |s, id, _| s.connect(id, secret, Connect::default()));
}

fn browse_key(s: &mut State, tx: &mut Tx) {
    let Some(id) = s.details.form.get_mut().as_ref().map(|f| f.host.id) else { return };
    pick_key(tx, move |s, path, tx| {
        // The panel may show another host by now
        if let Some(f) = s.details.form.get_mut().as_mut().filter(|f| f.host.id == id) {
            f.texts[Text::KeyPath as usize].replace_text(path);
            save(s, tx);
        }
    });
}

fn new_note(s: &mut State, host: i64) {
    let Some(h) = s.data.host(host) else { return };
    // In the host's vault: a note can only be linked to a host of its own
    let (title, team) = (h.label.clone(), h.team_id.clone());
    let failed = |s: &mut State, e: String, tx: &mut Tx| {
        tx.animated();
        s.error(format!("Could not create note: {e}"));
    };
    s.create_note(title, String::new(), team, move |s, result, tx| match result {
        Ok(note) => s.link_note(note.id, Some(host), move |s, result, tx| match result {
            Ok(note) => s.open_note(note.id),
            Err(e) => failed(s, e, tx),
        }),
        Err(e) => failed(s, e, tx),
    });
}

impl State {
    /// Show a note: the Notes page opens on it
    pub fn open_note(&mut self, id: i64) {
        self.notes.request = Some(id);
        self.open_view(View::Notes);
    }
}

// ---- drawing ----

/// "used 3h ago"
fn last_used(at: Option<i64>, now: i64) -> String {
    let Some(at) = at.filter(|at| *at != 0) else { return "never used".into() };
    let round = |a: i64, b: i64| (a as f64 / b as f64).round() as i64;
    let mins = round(now - at, 60_000);
    let hours = round(mins, 60);
    if mins < 1 {
        "used just now".into()
    } else if mins < 60 {
        format!("used {mins}m ago")
    } else if hours < 24 {
        format!("used {hours}h ago")
    } else {
        format!("used {}d ago", round(hours, 24))
    }
}

/// How it is reached. The login shows nowhere else when a credential is
/// linked, which hides the Login card.
fn summary(h: &Host) -> String {
    match protocol(h) {
        Protocol::Telnet => format!("Telnet · port {}", h.port),
        Protocol::Serial => format!("Serial · {} baud", h.baud_rate.unwrap_or(DEFAULT_BAUD)),
        Protocol::Ssh => {
            let os = h.os.as_deref().filter(|os| !os.is_empty() && *os != "unknown");
            let os = os.map(|os| format!(" · {os}")).unwrap_or_default();
            format!("{} · port {}{os}", h.username, h.port)
        }
    }
}

/// `host` must be the one the page shows as picked
pub fn view(s: &State, _: &mut Cx<State>, host: &Host, slots: Slots) -> El {
    s.details.show(s, host);
    let form = s.details.form.borrow();
    let Some(f) = &*form else { return col() };
    let t = s.theme();
    let read_only = !s.can_edit(host.team_id.as_deref());

    let close = slots.close;
    let header = row()
        .w_full()
        .items_center()
        .justify_between()
        .px(16.0)
        .py(12.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .border_layout()
        .child(pv(s, &host.label, heading(14.0, 600.0), t.text_1).help(s.pv(&host.label)))
        .child(
            row().gap(2.0).children(slots.actions).child(
                btn_icon(t, &icons::X, 15.0, 1.5, "Close details").on_press(move |s: &mut State, _: &mut Tx| close(s)),
            ),
        );

    let mut body = col().w_full().grow(1.0).min_h(0.0).gap(12.0).padding(16.0).child(identity(s, host));
    if read_only {
        body = body.child(
            text("You can connect to this team's hosts, but not change them.")
                .font(XS)
                .color(t.text_2)
                .wrap()
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(R_MD)
                .fill(t.bg_surface_2)
                .key("read-only"),
        );
    }
    let mut cards = vec![general(s, f, host, read_only).key("general")];
    if protocol(host) == Protocol::Ssh && f.picks.credential.is_none() {
        cards.push(login(s, f, host, read_only).key("login"));
    }
    body = body
        .children(cards.into_iter().map(|c| if read_only { c.inert() } else { c }))
        .child(notes(s, host, read_only).key("notes"))
        .children(slots.danger.map(|b| b.key("danger")));

    let panel = col()
        .w(340.0)
        .h_full()
        .fill(t.bg_surface)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.border)
        .border_layout()
        .instant_changes()
        .child(header)
        .child(scroll(t, "host-details", body))
        .child(footer(s, host));
    // It slides in and out; what is in it changes at once
    col()
        .key("host-details-panel")
        .h_full()
        .animated_changes()
        .transition(Transition::move_edge(Edge::Trailing).fade_last(0.01))
        .transition_motion(Curve::tween(0.22, EASE_MOVE), Curve::tween(0.16, EASE_MOVE))
        .on_unmount(leave)
        .on_escape(move |s: &mut State, _: &mut Tx| close(s))
        .child(panel)
}

fn identity(s: &State, host: &Host) -> El {
    let t = s.theme();
    let line = format!("{} · {}", summary(host), last_used(host.last_used_at, s.now()));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            row()
                .self_start()
                .max_w_full()
                .px(9.0)
                .py(5.0)
                .radius(R_MD)
                .fill(t.bg_input)
                .border(1.0, t.border)
                .border_layout()
                .child(pv_select(s, &host.address, SM.mono(), t.text_1).shrink()),
        )
        .child(pv(s, &line, XS, t.text_3))
        .children(vault_chip(s, host.team_id.as_deref()).map(|c| c.self_start().max_w_full().mt(4.0)));
    row().w_full().items_center().gap(12.0).child(planet(s, host, 48.0)).child(words)
}

fn card(t: &Theme) -> El {
    col()
        .w_full()
        .gap(8.0)
        .padding(12.0)
        .radius(R_LG)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
}
fn card_title(t: &Theme, label: &'static str) -> El {
    text(label).font(SM.w(600.0)).color(t.text_2)
}

/// A text field of the form: leaving it saves, and so does Enter
fn input<'a>(t: &Theme, f: &'a Form, of: Text, key: &str, label: &str, mono: bool) -> Input<'a> {
    let font = if mono { MD.mono() } else { MD };
    Input::styled(t, key, f.edit(of), font, move |s| match s.details.form.get_mut() {
        Some(f) => &mut f.texts[of as usize],
        None => &mut s.ui.spare_edit,
    })
    .label(label)
    .with(|f| f.on_submit(save).on_focus_lost(left_field))
}

fn tick(t: &Theme, on: bool, read_only: bool, label: String, flip: impl Fn(&mut Picks) + Copy + 'static) -> El {
    check_with(t, on, !read_only, label.clone(), text(label).font(SM).color(t.text_2).shrink().wrap())
        .w_full()
        .no_press_on_return()
        .on_press(move |s: &mut State, tx: &mut Tx| choose(s, tx, flip))
}

fn general(s: &State, f: &Form, host: &Host, read_only: bool) -> El {
    let t = s.theme();
    let team = host.team_id.as_deref();
    let kind = protocol(host);

    let name = input(t, f, Text::Label, "hp-label", "Name", false).private().view(s);
    let (address, number) = if kind == Protocol::Serial {
        let port = input(t, f, Text::Address, "hp-address", "Serial port", true).placeholder(t, SERIAL_HINT);
        let baud = input(t, f, Text::Baud, "hp-baud", "Baud", true);
        (
            field_for(t, "Serial port", "hp-address", port.view(s)),
            field_for(t, "Baud", "hp-baud", baud.view(s)),
        )
    } else {
        let host = input(t, f, Text::Address, "hp-address", "Host", true).private().placeholder(t, ADDRESS_HINT);
        let port = input(t, f, Text::Port, "hp-port", "Port", true);
        (field_for(t, "Host", "hp-address", host.view(s)), field_for(t, "Port", "hp-port", port.view(s)))
    };
    let group = select_field(s, "Group", "hp-group", group_choices(s, team), &f.picks.group, |s, group, tx| {
        choose(s, tx, |p| p.group = group);
    });
    let b = card(t)
        .child(card_title(t, "General"))
        .child(field_for(t, "Name", "hp-label", name))
        .child(row().w_full().gap(8.0).child(address.grow(1.0).min_w(0.0)).child(number.w(84.0)))
        .child(group);
    if kind != Protocol::Ssh {
        let what = if kind == Protocol::Telnet { "Telnet" } else { "A serial console" };
        return b.child(hint(
            t,
            format!("{what} signs in at the device's own prompt. Change the protocol under Edit."),
        )
        .key("prompt"));
    }

    let hops = jump_choices(s, team, Some(host.id), "None — direct");
    let jump = select_field(s, "Jump host", "hp-jump", hops, &f.picks.jump, |s, jump, tx| {
        choose(s, tx, |p| p.jump = jump);
    });
    let startup = input(t, f, Text::Startup, "hp-startup", "Startup command", true).placeholder(t, STARTUP_HINT);
    let mut creds = vec![Choice::new(None, "No credential").hint("set below").muted()];
    creds.extend(credential_choices(s, team, Some));
    let mut cred = select_field(s, "Credentials", "hp-cred", creds, &f.picks.credential, |s, cred, tx| {
        choose(s, tx, |p| p.credential = cred);
    });
    if s.data.credentials.is_empty() {
        cred = cred.child(hint(t, "Create reusable credentials in Keychain."));
    }
    let forward = tick(t, f.picks.agent_forwarding, read_only, "Forward the SSH agent".into(), |p| {
        p.agent_forwarding = !p.agent_forwarding;
    });
    b.child(jump.key("jump"))
        .child(
            field_for(t, "Startup command", "hp-startup", startup.view(s))
                .child(hint(t, "Typed into the shell after every login, reconnects too."))
                .key("startup"),
        )
        .child(col().key("forward").w_full().gap(4.0).child(forward).child(hint(
            t,
            "ssh and git on this server can use your agent's keys. Root there can too, while you're connected. \
             Applies from the next connection.",
        )))
        .child(cred.key("cred"))
}

/// The host's own login, when no credential is linked
fn login(s: &State, f: &Form, host: &Host, read_only: bool) -> El {
    let t = s.theme();
    let user = input(t, f, Text::Username, "hp-user", "Username", true).private();
    let method = |auth: Auth, label: &str, icon| {
        auth_option(t, Tab {
            icon: Some((icon, 13.0, 1.5)),
            label: label.into(),
            on: f.picks.auth == auth,
            act: act(move |s, tx| choose(s, tx, |p| p.auth = auth)),
        })
    };
    let methods = [
        method(Auth::Password, "Password", &icons::ID_CARD),
        method(Auth::Key, "Key", &icons::KEY_ROUND),
        method(Auth::Agent, "Agent", &icons::FINGERPRINT).help("Keys from the running SSH agent"),
    ];
    let methods = auth_toggle_of(t, methods).role("radiogroup").label("Authentication method");
    let mut auth = field(t, "Authentication", methods);
    if f.picks.auth == Auth::Agent {
        auth = auth.child(hint(t, format!("Uses {SSH_AGENT_NAME}, 1Password, Bitwarden or KeePassXC.")));
    }
    let b = card(t)
        .child(card_title(t, "Login"))
        .child(field_for(t, "Username", "hp-user", user.view(s)))
        .child(auth);
    match f.picks.auth {
        Auth::Agent => b,
        Auth::Password => {
            let password = input(t, f, Text::Password, "hp-pass", "Password", false)
                .placeholder(t, password_hint(host.has_password))
                .secure(false);
            let remember = format!("Remember password ({SECRET_STORE})");
            b.child(
                field_for(t, "Password", "hp-pass", password.view(s)).child(tick(
                    t,
                    f.picks.save_password,
                    read_only,
                    remember,
                    |p| p.save_password = !p.save_password,
                ))
                .key("password"),
            )
        }
        Auth::Key => {
            let path = input(t, f, Text::KeyPath, "hp-key", "Private key file", true).placeholder(t, KEY_HINT);
            let passphrase = input(t, f, Text::Passphrase, "hp-keypass", "Key passphrase", false)
                .placeholder(t, KEY_PASSPHRASE_HINT)
                .secure(false);
            let browse = enabled(button(t, Btn::Secondary, None, "Browse…"), !read_only).on_press(browse_key);
            let path = row().w_full().gap(8.0).child(row().grow(1.0).min_w(0.0).child(path.view(s))).child(browse);
            b.child(field_for(t, "Private key file", "hp-key", path).child(cert_hint(t)).key("key"))
                .child(field_for(t, "Key passphrase", "hp-keypass", passphrase.view(s)).key("passphrase"))
        }
    }
}

/// The notes linked to this host: runbooks, quirks, commands
fn notes(s: &State, host: &Host, read_only: bool) -> El {
    let t = s.theme();
    let id = host.id;
    let mut linked: Vec<&Note> = s.data.notes.iter().filter(|n| n.host_id == Some(id) && !n.archived).collect();
    linked.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at.cmp(&a.updated_at)));

    let mut head =
        row().w_full().items_center().justify_between().h(if read_only { 17.4 } else { 24.0 }).child(card_title(t, "Notes"));
    if !read_only {
        head = head.child(
            btn_icon(t, &icons::PLUS, 14.0, 1.75, s.pv(&format!("New note for {}", host.label)))
                .size(24.0, 24.0)
                .mr(-4.0)
                .help("New note for this host")
                .on_press(move |s: &mut State, _: &mut Tx| new_note(s, id)),
        );
    }
    let b = card(t).child(head.mt(-4.0));
    if linked.is_empty() {
        return b.child(hint(
            t,
            "Keep runbooks and commands for this server here — code blocks get a Run button.",
        ));
    }
    b.children(linked.into_iter().map(|n| {
        let note = n.id;
        let title = if n.title.is_empty() { "New Note" } else { &n.title };
        let preview = preview_of(&n.body);
        let sub = if preview.is_empty() { "No additional text".to_string() } else { preview };
        row()
            .key(format!("note-{note}"))
            .mx(-8.0)
            .items_start()
            .gap(8.0)
            .px(8.0)
            .py(7.0)
            .radius(R_MD)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.bg_hover)
            .press_fill(t.bg_active)
            .hover_motion(HOVER, HOVER)
            .role("button")
            .label(s.pv(title))
            .focusable(true)
            .on_press(move |s: &mut State, _: &mut Tx| s.open_note(note))
            .child(lucide(&icons::STICKY_NOTE, 13.0, 1.5).color(t.text_3).mt(2.0))
            .child(
                col()
                    .shrink()
                    .min_w(0.0)
                    .gap(1.0)
                    .child(pv(s, title, BASE.w(500.0), t.text_1))
                    .child(text(sub).font(XS).color(t.text_3).shrink().truncate()),
            )
    }))
}

fn footer(s: &State, host: &Host) -> El {
    let t = s.theme();
    let b = row()
        .w_full()
        .gap(8.0)
        .px(16.0)
        .py(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(
            btn(t, Btn::Primary)
                .grow(1.0)
                .padding(10.0)
                .label("Connect")
                .on_press(connect)
                .child(text("Connect").font(MD.w(500.0)).color(t.accent_text)),
        );
    if protocol(host) != Protocol::Ssh {
        return b;
    }
    b.child(
        btn(t, Btn::Secondary)
            .py(10.0)
            .label(s.pv(&format!("Browse files on {}", host.label)))
            .help("Browse files (SFTP)")
            .on_press(|s: &mut State, tx: &mut Tx| save_then(s, tx, |s, id, tx| s.open_sftp_for(id, tx)))
            .child(lucide(&icons::FOLDER_TREE, 15.0, 1.5).color(t.text_1))
            .child(text("SFTP").font(BTN_FONT).color(t.text_1)),
    )
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Key;

    const BAD_PORT: &str = "Could not save host: Port must be a whole number from 1 to 65535";

    fn host(id: i64) -> Host {
        crate::fixtures::state().data.host(id).cloned().expect("a sample host")
    }
    fn typed(h: &Host, texts: &[(Text, &str)]) -> Form {
        let mut f = Form::new(h);
        for (field, value) in texts {
            f.texts[*field as usize].replace_text(*value);
        }
        f
    }
    fn form<T>(ui: &Ui, read: impl FnOnce(&Form) -> T) -> Option<T> {
        ui.s().details.form.borrow().as_ref().map(read)
    }
    fn said(ui: &Ui, message: &str) -> bool {
        ui.s().ui.toasts.iter().any(|t| t.message == message)
    }

    #[test]
    fn a_change_made_elsewhere_shows_except_where_one_is_typing() {
        let mut ui = Ui::new(|_| {});
        ui.click("db-primary");
        ui.click("Name");
        ui.type_text("!");
        ui.0.update(|s, _| {
            let h = s.data.hosts.iter_mut().find(|h| h.id == 3).expect("host 3");
            (h.label, h.address, h.group_id) = ("renamed".into(), "10.0.0.3".into(), None);
        });
        ui.settle();
        let now = form(&ui, |f| (f.text(Text::Label).to_string(), f.text(Text::Address).to_string(), f.picks.group));
        assert_eq!(now, Some(("db-primary!".into(), "10.0.0.3".into(), None)));
        // Its jump host is deleted: never saved back
        ui.0.update(|s, _| s.data.hosts.retain(|h| h.id != 1));
        ui.settle();
        assert_eq!(form(&ui, |f| f.picks.jump), Some(None));
    }

    #[test]
    fn a_field_is_saved_when_it_is_left() {
        let mut ui = Ui::new(|_| {});
        ui.click("db-primary");
        for (leave, what) in [
            ((|ui| ui.click("macbook")) as fn(&mut Ui), "another host"),
            (|ui| ui.click("Close details"), "the X"),
            (|ui| ui.key(Key::Escape), "Escape"),
            (|ui| ui.click("Keychain"), "another page"),
            (|ui| ui.right_click("macbook"), "another host's menu"),
        ] {
            ui.0.update(|s, _| {
                (s.ui.toasts, s.ui.menu) = (vec![], None);
                s.open_view(View::Hosts);
                s.hosts.selected = Some(3);
            });
            ui.settle();
            ui.click("Port");
            ui.type_text("x");
            assert!(!said(&ui, BAD_PORT));
            leave(&mut ui);
            assert!(said(&ui, BAD_PORT), "leaving it for {what}");
            // Shown again, it starts from what is saved
            assert_ne!(form(&ui, |f| f.text(Text::Port).to_string()).as_deref(), Some("2222x"));
        }
    }

    #[test]
    fn a_right_click_does_not_leave_the_field() {
        let mut ui = Ui::new(|s| s.hosts.selected = Some(3));
        ui.click("Port");
        ui.type_text("x");
        ui.right_click("Port");
        assert!(ui.s().in_field_menu());
        ui.key(Key::Escape);
        ui.key(Key::End);
        ui.type_text("y");
        assert_eq!(form(&ui, |f| f.text(Text::Port).to_string()).as_deref(), Some("2222xy"));
        assert!(!said(&ui, BAD_PORT));
        ui.click("Name");
        assert!(said(&ui, BAD_PORT));
    }

    #[test]
    fn escape_closes_what_is_on_top_first() {
        let mut ui = Ui::new(|s| s.hosts.selected = Some(3));
        ui.click("Group");
        assert!(ui.sees("No group"));
        ui.key(Key::Escape);
        assert!(!ui.sees("No group") && ui.s().hosts.selected == Some(3));
        ui.key(Key::Escape);
        assert!(ui.s().hosts.selected.is_none() && !ui.sees("Close details"));
    }

    #[test]
    fn a_failed_save_does_not_connect() {
        let mut ui = Ui::new(|s| s.hosts.selected = Some(3));
        ui.click("Port");
        ui.type_text("x");
        ui.click("Connect");
        assert!(said(&ui, BAD_PORT) && ui.s().ui.view == View::Hosts);
    }

    #[test]
    fn only_a_real_change_is_saved() {
        let h = host(3);
        assert!(Form::new(&h).unchanged(&h));
        assert!(typed(&h, &[(Text::Address, " db.example.com "), (Text::Password, "x")]).unchanged(&h));
        assert!(!typed(&h, &[(Text::Passphrase, "x")]).unchanged(&h));
        // With a credential the login beside it is out of play
        let mut f = typed(&h, &[(Text::Username, "root")]);
        assert!(!f.unchanged(&h));
        f.picks.credential = Some(1);
        let linked = Host { credential_id: Some(1), ..h };
        assert!(f.unchanged(&linked));
    }

    #[test]
    fn a_save_keeps_to_the_login_in_use() {
        let h = host(3);
        let mut f = typed(&h, &[
            (Text::Label, " "),
            (Text::Address, " db2 "),
            (Text::Username, " root "),
            (Text::Password, "pw"),
            (Text::Passphrase, "pp"),
        ]);
        let i = f.input(&h, None).expect("saves");
        assert_eq!((&*i.label, &*i.address, &*i.username), ("db-primary", "db2", "root"));
        assert_eq!((i.password.as_deref(), i.key_passphrase.as_deref()), (None, Some("pp")));
        assert_eq!((i.key_path, i.protocol, i.baud_rate), (h.key_path.clone(), None, None));
        assert_eq!(f.typed_secret().as_deref(), Some("pp"));

        (f.picks.auth, f.picks.save_password) = (Auth::Password, true);
        let i = f.input(&h, None).expect("saves");
        assert_eq!((i.password.as_deref(), i.save_password, i.key_path), (Some("pw"), Some(true), None));
        f.picks.auth = Auth::Agent;
        let i = f.input(&h, None).expect("saves");
        assert_eq!((i.password, i.save_password), (None, Some(false)));
        assert_eq!(f.typed_secret(), None);

        let s = crate::fixtures::state();
        let cred = s.data.credential(1).expect("a credential");
        f.picks.credential = Some(1);
        let i = f.input(&h, Some(cred)).expect("saves");
        assert_eq!((&i.username, &i.auth_method, i.save_password), (&cred.username, &cred.auth_method, Some(false)));

        let serial = host(10);
        let i = Form::new(&serial).input(&serial, None).expect("saves");
        assert_eq!((i.port, i.protocol.as_deref(), i.baud_rate), (0, Some("serial"), Some(115_200)));
        assert!(typed(&serial, &[(Text::Baud, "9")]).input(&serial, None).is_err());
    }

    #[test]
    fn a_viewer_sees_everything_and_changes_nothing() {
        let mut ui = Ui::new(|s| {
            s.cloud.teams[0].role = "viewer".into();
            s.hosts.selected = Some(11);
        });
        assert!(ui.sees("You can connect to this team's hosts, but not change them."));
        assert!(ui.sees("SFTP") && !ui.sees("Edit host") && !ui.sees("New note for bastion"));
        ui.click("Forward the SSH agent");
        ui.click("Name");
        ui.type_text("x");
        let as_saved = |f: &Form| f.unchanged(ui.s().data.host(11).expect("host 11"));
        assert_eq!(form(&ui, as_saved), Some(true));
    }

    #[test]
    fn a_note_opens_on_its_page() {
        let mut ui = Ui::new(|s| {
            s.hosts.selected = Some(9);
            s.data.notes[0].host_id = Some(9);
        });
        let (id, title) = (ui.s().data.notes[0].id, ui.s().data.notes[0].title.clone());
        ui.click(&title);
        assert!(ui.s().ui.view == View::Notes && ui.s().notes.open.as_ref().is_some_and(|open| open.id == id));
    }

    #[test]
    fn when_it_was_last_used() {
        let min = 60_000;
        let at = |ago: i64| last_used(Some(100 * 24 * 60 * min - ago), 100 * 24 * 60 * min);
        assert_eq!(last_used(None, 0), "never used");
        assert_eq!([at(min / 3), at(59 * min), at(90 * min)], ["used just now", "used 59m ago", "used 2h ago"]);
        assert_eq!(at(36 * 60 * min), "used 2d ago");
    }
}
