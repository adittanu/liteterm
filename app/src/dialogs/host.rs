//! `HostDialog`: add or edit a host. What it shares with the side panel of a
//! host is in [`crate::logic::host_form`]; [`cert_hint`] is here.

use crate::icons;
use crate::logic::host_form::{
    ADDRESS_HINT, Auth, KEY_HINT, KEY_PASSPHRASE_HINT, SERIAL_HINT, STARTUP_HINT, baud, credential_choices, file_name,
    group_choices, jump_choices, password_hint, pick_key, port,
};
use crate::logic::hosts::{BAUD_RATES, DEFAULT_BAUD, Protocol, protocol};
use crate::logic::platform::{SECRET_STORE, SSH_AGENT_NAME};
use crate::logic::target::is_ipv4;
use crate::sessions::Connect;
use crate::state::{State, act};
use crate::theme::{BASE, ElTheme, MD, R_MD, R_SM, SM, StyleExt, Theme, XS};
use crate::ui::form::{self, Input, Tab, auth_toggle, check, check_with, field, field_for, hint, vault_field};
use crate::ui::modal::{Modal, actions};
use crate::ui::page::vault_chip;
use crate::ui::select::{Choice, select_field};
use crate::ui::{
    Btn, EASE_OUT, HOVER, InkExt, button, enabled, hairline, lucide, pv_lines, pv_select, scroll, springs,
};
use liteterm_core::Core;
use liteterm_core::commands::net::resolve_host;
use liteterm_core::commands::session::list_serial_ports;
use liteterm_core::store::models::{Credential, CredentialInput, HostInput};
use liteterm_core::stream::SerialPortEntry;
use rune::{
    Align, Color, Curve, Cx, El, Key, KeyEvent, Link, LinkPaint, Side, Span, TextEdit, Transition, Tx, col, rich, row,
    text,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// Fields read from a typed `user@host:port` or a pasted ssh command
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefill {
    pub address: String,
    pub port: i64,
    pub username: Option<String>,
    /// What the name resolved to, shown as a hint
    pub ips: Vec<String>,
    pub key_path: Option<String>,
    pub jump_host_id: Option<i64>,
}

/// What a new host starts from
#[derive(Clone, Debug, Default)]
pub struct NewHost {
    pub group_id: Option<i64>,
    pub prefill: Option<Prefill>,
    pub connect_after: bool,
    /// The vault it starts in
    pub team_id: Option<String>,
}

/// Where the login comes from
#[derive(Clone, Copy, Debug, PartialEq)]
enum Login {
    /// The host's own
    Inline,
    /// A credential made together with the host
    New,
    Saved(i64),
}

type Error = Option<&'static str>;

#[derive(Default)]
struct Errors {
    label: Error,
    address: Error,
    port: Error,
    baud: Error,
    username: Error,
    key_path: Error,
    cred_name: Error,
}

/// The fields that suggest values without insisting on them
#[derive(Clone, Copy, PartialEq)]
enum Suggests {
    Port,
    Baud,
}
impl Suggests {
    /// The key of the box the list hangs from
    fn field(self) -> &'static str {
        match self {
            Suggests::Port => "hf-serial-box",
            Suggests::Baud => "hf-baud-box",
        }
    }
}

/// The open suggestions
struct Suggesting {
    of: Suggests,
    active: Option<usize>,
    /// Typing narrows them down
    typed: bool,
}

pub struct HostDialog {
    /// Tells one opening from the next, for answers that come late
    id: u64,
    /// The host being edited
    host: Option<i64>,
    /// It has a password saved
    has_password: bool,
    connect_after: bool,
    /// What the quick-connect name resolved to
    ips: Vec<String>,
    /// The vault the host is in: chosen for a new one, fixed once it exists
    /// (moving is its own action). Its group, jump host and credential come
    /// from the same vault.
    team: Option<String>,
    protocol: Protocol,
    pub group: Option<i64>,
    jump: Option<i64>,
    agent_forwarding: bool,
    login: Login,
    auth: Auth,
    save_password: bool,
    /// A new credential carries its key. Always on in a team, which has no use
    /// for a file on this computer.
    store_key: bool,
    show_more: bool,
    pub label: TextEdit,
    pub address: TextEdit,
    port: TextEdit,
    baud: TextEdit,
    startup: TextEdit,
    pub username: TextEdit,
    password: TextEdit,
    key_path: TextEdit,
    key_passphrase: TextEdit,
    cred_name: TextEdit,
    errors: Errors,
    saving: bool,
    /// Serial ports found on this computer; any other name can still be typed
    /// (a port that is unplugged right now)
    ports: Vec<SerialPortEntry>,
    suggesting: Option<Suggesting>,
}

fn filled(value: impl Into<String>) -> TextEdit {
    let value = value.into();
    let end = value.len();
    let mut edit = TextEdit::new(value);
    edit.set_caret(end);
    edit
}

impl HostDialog {
    fn new() -> HostDialog {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let empty = || TextEdit::new("");
        HostDialog {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            host: None,
            has_password: false,
            connect_after: false,
            ips: vec![],
            team: None,
            protocol: Protocol::Ssh,
            group: None,
            jump: None,
            agent_forwarding: false,
            login: Login::Inline,
            auth: Auth::Password,
            save_password: true,
            store_key: false,
            show_more: false,
            label: empty(),
            address: empty(),
            port: filled("22"),
            baud: filled(DEFAULT_BAUD.to_string()),
            startup: empty(),
            username: empty(),
            password: empty(),
            key_path: empty(),
            key_passphrase: empty(),
            cred_name: empty(),
            errors: Errors::default(),
            saving: false,
            ports: vec![],
            suggesting: None,
        }
    }

    fn set_protocol(&mut self, p: Protocol) {
        let before = std::mem::replace(&mut self.protocol, p);
        // A port left at the old protocol's default follows the new one
        if before != Protocol::Serial
            && p != Protocol::Serial
            && self.port.text == before.default_port().to_string()
        {
            self.port = filled(p.default_port().to_string());
        }
        // A hostname is no serial device, nor the other way round
        if (before == Protocol::Serial) != (p == Protocol::Serial) {
            self.address = TextEdit::new("");
            if before == Protocol::Serial {
                self.port = filled(p.default_port().to_string());
            }
        }
        self.suggesting = None;
        let e = &mut self.errors;
        (e.address, e.port, e.baud, e.username) = (None, None, None, None);
    }

    /// An error goes as soon as what it asked for is there
    fn recheck(&mut self) {
        let has = |edit: &TextEdit| !edit.text.trim().is_empty();
        let own = self.login == Login::Inline;
        let e = &mut self.errors;
        let clear = |error: &mut Error, right: bool| {
            if right {
                *error = None;
            }
        };
        clear(&mut e.label, has(&self.label));
        clear(&mut e.address, has(&self.address));
        clear(&mut e.port, self.port.text.is_empty() || port(&self.port.text).is_some());
        clear(&mut e.baud, baud(&self.baud.text).is_some());
        clear(&mut e.username, has(&self.username) || !own);
        clear(&mut e.key_path, self.auth != Auth::Key || has(&self.key_path) || !own);
        clear(&mut e.cred_name, has(&self.cred_name) || self.login != Login::New);
    }

    fn validate(&mut self) -> bool {
        let missing = |edit: &TextEdit| edit.text.trim().is_empty();
        let when = |wrong: bool, say: &'static str| wrong.then_some(say);
        let mut e = Errors { label: when(missing(&self.label), "Give this connection a name"), ..Errors::default() };
        if self.protocol == Protocol::Serial {
            e.address = when(missing(&self.address), "Choose or type the serial port");
            e.baud = when(baud(&self.baud.text).is_none(), "Baud rate must be 50–4000000");
        } else {
            e.address = when(missing(&self.address), "Hostname or IP is required");
            e.port = when(port(&self.port.text).is_none(), "Port must be 1–65535");
        }
        // Telnet and serial sign in at the server's own prompt
        if self.protocol == Protocol::Ssh && !matches!(self.login, Login::Saved(_)) {
            e.username = when(missing(&self.username), "Username is required");
            if self.auth == Auth::Key {
                e.key_path = when(missing(&self.key_path), "Choose a private key file");
                // Nobody else in the team has the file
                if self.login == Login::Inline && self.team.is_some() {
                    e.key_path = Some(
                        "In a team, pick + New credential: the key is stored with it, so everyone can sign in",
                    );
                }
            }
            if self.login == Login::New {
                e.cred_name = when(missing(&self.cred_name), "Name this credential");
            }
        }
        let all = [e.label, e.address, e.port, e.baud, e.username, e.key_path, e.cred_name];
        self.errors = e;
        all.iter().all(Option::is_none)
    }

    /// `saved`: the credential picked
    fn input(&self, saved: Option<&Credential>) -> HostInput {
        let trimmed = |edit: &TextEdit| edit.text.trim().to_string();
        let given = |edit: &TextEdit| (!edit.text.is_empty()).then(|| edit.text.clone());
        let serial = self.protocol == Protocol::Serial;
        let mut input = HostInput {
            id: self.host,
            group_id: self.group,
            label: trimmed(&self.label),
            address: trimmed(&self.address),
            port: if serial { 0 } else { port(&self.port.text).unwrap_or(self.protocol.default_port()) },
            username: trimmed(&self.username),
            auth_method: Auth::Password.id().into(),
            password: None,
            save_password: Some(false),
            key_path: None,
            key_passphrase: None,
            credential_id: None,
            create_credential: None,
            jump_host_id: None,
            startup_command: None,
            agent_forwarding: Some(false),
            protocol: Some(self.protocol.id().into()),
            baud_rate: if serial { baud(&self.baud.text) } else { None },
            team_id: self.team.clone(),
        };
        // Telnet and serial log in at the device's own prompt: no stored login
        if self.protocol != Protocol::Ssh {
            return input;
        }
        input.jump_host_id = self.jump;
        input.startup_command = Some(trimmed(&self.startup)).filter(|c| !c.is_empty());
        input.agent_forwarding = Some(self.agent_forwarding);
        if let Some(cred) = saved {
            input.username.clone_from(&cred.username);
            input.auth_method.clone_from(&cred.auth_method);
            input.save_password = None;
            input.credential_id = Some(cred.id);
            return input;
        }
        input.auth_method = self.auth.id().into();
        let key = self.auth == Auth::Key;
        let password = given(&self.password);
        // Agent auth stores no secret: dropping the flag clears an old password
        let save_password = Some(self.auth != Auth::Agent && self.save_password);
        let key_path = key.then(|| trimmed(&self.key_path));
        let key_passphrase = given(&self.key_passphrase);
        if self.login == Login::New {
            input.save_password = None;
            input.create_credential = Some(CredentialInput {
                name: trimmed(&self.cred_name),
                username: input.username.clone(),
                auth_method: input.auth_method.clone(),
                password,
                save_password,
                key_path,
                key_passphrase,
                team_id: None,
                store_key: key.then_some(self.store_key),
                key_text: None,
            });
        } else {
            (input.password, input.save_password) = (password, save_password);
            (input.key_path, input.key_passphrase) = (key_path, key_passphrase);
        }
        input
    }

    /// The secret just typed, for the first connection even if "Remember" is off
    fn typed_secret(&self) -> Option<String> {
        if self.protocol != Protocol::Ssh || matches!(self.login, Login::Saved(_)) {
            return None;
        }
        let edit = match self.auth {
            Auth::Password => &self.password,
            Auth::Key => &self.key_passphrase,
            Auth::Agent => return None,
        };
        Some(edit.text.clone()).filter(|t| !t.is_empty())
    }
}

impl State {
    pub fn new_host(&mut self, start: NewHost, tx: &mut Tx) {
        let mut d = HostDialog::new();
        // It starts in its group's vault, or the one it was opened for; one
        // this account can't add to falls back to the personal vault
        let team = match start.group_id.and_then(|g| self.data.group(g)) {
            Some(g) => g.team_id.clone(),
            None => start.team_id,
        };
        d.team = team.filter(|t| self.can_edit(Some(t)));
        d.group = start.group_id;
        d.connect_after = start.connect_after;
        let mut resolving = None;
        if let Some(p) = start.prefill {
            // The name typed stays as the label; what is saved is the address
            // it resolved to
            d.label = filled(&*p.address);
            d.address = filled(p.ips.first().unwrap_or(&p.address).as_str());
            d.port = filled(p.port.to_string());
            d.username = filled(p.username.unwrap_or_default());
            d.jump = p.jump_host_id;
            if let Some(key) = p.key_path {
                d.auth = Auth::Key;
                d.key_path = filled(key);
            }
            // The answer can still be on its way: it fills in once it lands,
            // unless the address was already edited
            if p.ips.is_empty() && !p.address.is_empty() && !is_ipv4(&p.address) {
                resolving = Some(p.address);
            }
            d.ips = p.ips;
        }
        let id = d.id;
        self.open_host_dialog(d, tx);
        let Some(name) = resolving else { return };
        let asked = name.clone();
        self.call(move |_| resolve_host(asked), move |s, result, _| {
            if let Some(ip) = result.ok().and_then(|ips| ips.into_iter().next())
                && let Some(d) = s.host_dialog(id)
                && d.address.text == name
            {
                d.address.replace_text(ip);
            }
        });
    }

    pub fn edit_host(&mut self, id: i64, tx: &mut Tx) {
        let Some(h) = self.data.host(id) else { return };
        let mut d = HostDialog::new();
        d.host = Some(id);
        d.has_password = h.has_password;
        d.team.clone_from(&h.team_id);
        d.protocol = protocol(h);
        d.group = h.group_id;
        d.jump = h.jump_host_id;
        d.agent_forwarding = h.agent_forwarding;
        d.login = h.credential_id.map_or(Login::Inline, Login::Saved);
        d.auth = Auth::of(&h.auth_method);
        d.save_password = h.password_saved;
        d.label = filled(&*h.label);
        d.address = filled(&*h.address);
        d.port = filled(h.port.to_string());
        d.baud = filled(h.baud_rate.unwrap_or(DEFAULT_BAUD).to_string());
        d.startup = filled(h.startup_command.clone().unwrap_or_default());
        d.username = filled(&*h.username);
        d.key_path = filled(h.key_path.clone().unwrap_or_default());
        let serial = d.protocol == Protocol::Serial;
        self.open_host_dialog(d, tx);
        if serial {
            find_ports(self);
        }
    }

    fn open_host_dialog(&mut self, d: HostDialog, tx: &mut Tx) {
        tx.animated();
        self.dialogs.host = Some(d);
        self.changed_vault();
        if let Some(d) = &mut self.dialogs.host {
            d.store_key = d.team.is_some();
        }
    }

    /// The dialog, if it is still the same one
    fn host_dialog(&mut self, id: u64) -> Option<&mut HostDialog> {
        self.dialogs.host.as_mut().filter(|d| d.id == id)
    }

    /// Another vault: what was picked from the old one doesn't belong
    fn changed_vault(&mut self) {
        let Some(d) = &mut self.dialogs.host else { return };
        let data = &self.data;
        let team = &d.team;
        d.group = d.group.filter(|&g| data.group(g).is_some_and(|g| g.team_id == *team));
        d.jump = d.jump.filter(|&h| data.host(h).is_some_and(|h| h.team_id == *team));
        if let Login::Saved(c) = d.login
            && data.credential(c).is_none_or(|c| c.team_id != *team)
        {
            d.login = Login::Inline;
        }
        if d.team.is_some() {
            d.store_key = true;
        }
    }
}

fn find_ports(s: &mut State) {
    let Some(id) = s.dialogs.host.as_ref().map(|d| d.id) else { return };
    s.call(|_: Core| list_serial_ports(), move |s, result, _| {
        if let Some(d) = s.host_dialog(id) {
            d.ports = result.unwrap_or_default();
        }
    });
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.host = None;
}

fn save(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.host else { return };
    if d.saving {
        return;
    }
    // A credential deleted meanwhile leaves the host's own login to fill in
    if let Login::Saved(c) = d.login
        && s.data.credential(c).is_none()
    {
        d.login = Login::Inline;
    }
    if !d.validate() {
        return;
    }
    d.saving = true;
    d.suggesting = None;
    let saved = match d.login {
        Login::Saved(c) => s.data.credential(c),
        _ => None,
    };
    let input = d.input(saved);
    let (id, connect, secret) = (d.id, d.connect_after, d.typed_secret());
    s.save_host(input, move |s, result, tx| {
        tx.animated();
        let open = s.host_dialog(id).is_some();
        match result {
            Ok(host) if open => {
                s.dialogs.host = None;
                if connect {
                    s.connect(host.id, secret, Connect::default());
                }
            }
            Ok(_) => {}
            Err(e) => {
                if let Some(d) = s.host_dialog(id) {
                    d.saving = false;
                }
                s.error(format!("Could not save host: {e}"));
            }
        }
    });
}

fn browse_key(s: &mut State, tx: &mut Tx) {
    let Some(id) = s.dialogs.host.as_ref().map(|d| d.id) else { return };
    pick_key(tx, move |s, path, _| {
        let Some(d) = s.host_dialog(id) else { return };
        if d.label.text.trim().is_empty() {
            d.label = filled(file_name(&path));
        }
        d.key_path = filled(path);
        d.recheck();
    });
}

/// Change the open dialog
fn set(change: impl Fn(&mut HostDialog) + 'static) -> impl Fn(&mut State, &mut Tx) {
    move |s, _| {
        if let Some(d) = &mut s.dialogs.host {
            change(d);
            d.recheck();
        }
    }
}

// ---- drawing ----

type Get = fn(&mut HostDialog) -> &mut TextEdit;

/// A text field of the form: Enter saves from any of them
fn input<'a>(t: &Theme, key: &str, edit: &'a TextEdit, mono: bool, get: Get) -> Input<'a> {
    let font = if mono { MD.mono() } else { MD };
    let input = Input::styled(t, key, edit, font, move |s| match &mut s.dialogs.host {
        Some(d) => get(d),
        None => &mut s.ui.spare_edit,
    });
    input.with(|f| f.on_submit(save).on_input_change(set(|_| {})))
}

fn error(t: &Theme, e: Error) -> Option<El> {
    e.map(|e| form::error(t, e))
}

pub fn cert_hint(t: &Theme) -> El {
    let all = "A certificate next to it (id_ed25519-cert.pub) is offered first.";
    let at = all.find("id_").unwrap_or(0);
    rich(all, vec![Span::new(at, at + "id_ed25519-cert.pub".len()).mono()]).font(XS).color(t.text_3).wrap()
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Vec<El> {
    let Some(d) = &s.dialogs.host else { return vec![] };
    let t = s.theme();
    let editing = d.host.is_some();
    let ssh = d.protocol == Protocol::Ssh;

    let mut form = col().w_full().gap(16.0).child(
        field_for(
            t,
            "Name",
            "hf-label",
            input(t, "hf-label", &d.label, false, |d| &mut d.label)
                .label("Name")
                .placeholder(t, "My server")
                .private()
                .invalid(d.errors.label.is_some())
                .with(|f| f.autofocus())
                .view(s),
        )
        .children(error(t, d.errors.label)),
    );

    // Where it goes; an existing host only says where it is
    if !editing {
        form = form.children(vault_field(s, "hf-vault", &d.team, |s, team, _| {
            if let Some(d) = &mut s.dialogs.host {
                d.team = team;
                s.changed_vault();
            }
        }));
    } else if let Some(chip) = vault_chip(s, d.team.as_deref()) {
        form = form.child(row().key("vault").w_full().items_center().gap(8.0).child(chip).child(hint(t, "Move it from the host's menu.").shrink()));
    }

    form = form.child(protocol_field(t, d));
    form = form.child(if d.protocol == Protocol::Serial {
        serial_row(s, d).key("serial")
    } else {
        address_row(s, d).key("address")
    });
    form = form.child(select_field(s, "Group", "hf-group", group_choices(s, d.team.as_deref()), &d.group, |s, group, _| {
        if let Some(d) = &mut s.dialogs.host {
            d.group = group;
        }
    }));
    if ssh {
        form = form.children(ssh_fields(s, d)).child(hairline(t).key("line")).children(login_fields(s, d));
    }

    let go = match (d.saving, editing, d.connect_after) {
        (true, ..) => "Saving…",
        (_, true, _) => "Save changes",
        (.., true) => "Add & connect",
        _ => "Add host",
    };
    let form = form.child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(button(t, Btn::Primary, None, go), !d.saving).on_press(save),
        ])
        .key("actions")
        .pt(8.0),
    );
    let title = if editing { "Edit Host" } else { "New Host" };
    let mut out = vec![Modal::new("host", title, 500.0).view(s, cx, close, form)];
    out.extend(suggestions(s, cx, d));
    out
}

fn protocol_field(t: &Theme, d: &HostDialog) -> El {
    let options = Protocol::ALL.map(|p| Tab {
        icon: None,
        label: p.label().into(),
        on: d.protocol == p,
        act: act(move |s, _| {
            let Some(d) = &mut s.dialogs.host else { return };
            if d.protocol != p {
                d.set_protocol(p);
                if p == Protocol::Serial {
                    find_ports(s);
                }
            }
        }),
    });
    let b = field(t, "Protocol", auth_toggle(t, options.into()).role("radiogroup").label("Protocol"));
    match d.protocol {
        Protocol::Ssh => b,
        Protocol::Telnet => b.child(hint(
            t,
            "Unencrypted: everything you type, passwords included, crosses the network as is. For switches, routers \
             and old systems without SSH.",
        )),
        Protocol::Serial => b.child(hint(
            t,
            "A console cable or USB-serial adapter on this computer. 8 data bits, no parity, 1 stop bit, no flow \
             control.",
        )),
    }
}

fn address_row(s: &State, d: &HostDialog) -> El {
    let t = s.theme();
    let e = &d.errors;
    let mut host = field_for(
        t,
        "Host",
        "hf-address",
        input(t, "hf-address", &d.address, true, |d| &mut d.address)
            .label("Host")
            .placeholder(t, ADDRESS_HINT)
            .private()
            .invalid(e.address.is_some())
            .view(s),
    )
    .children(error(t, e.address));
    // Once the address holds the resolved IP itself, the hint is just noise
    let typed = d.address.text.trim().to_lowercase();
    let ips: Vec<&str> = d.ips.iter().map(String::as_str).filter(|ip| *ip != typed).collect();
    if e.address.is_none() && !ips.is_empty() {
        host = host.child(pv_lines(s, &format!("Resolves to {}", ips.join(", ")), XS.mono(), t.text_3));
    }
    let port = field_for(
        t,
        "Port",
        "hf-port",
        input(t, "hf-port", &d.port, true, |d| &mut d.port)
            .label("Port")
            .placeholder(t, &d.protocol.default_port().to_string())
            .invalid(e.port.is_some())
            .view(s),
    )
    .children(error(t, e.port));
    row().w_full().gap(12.0).child(host.grow(1.0).min_w(0.0)).child(port.w(96.0))
}

fn serial_row(s: &State, d: &HostDialog) -> El {
    let t = s.theme();
    let e = &d.errors;
    let port = field_for(
        t,
        "Serial port",
        "hf-serial",
        input(t, "hf-serial", &d.address, true, |d| &mut d.address)
            .label("Serial port")
            .placeholder(t, d.ports.first().map_or(SERIAL_HINT, |p| &p.name))
            .invalid(e.address.is_some())
            .with(|f| suggesting_field(f, Suggests::Port))
            .view(s)
            .key(Suggests::Port.field()),
    )
    .child(error(t, e.address).unwrap_or_else(|| found_ports(t, &d.ports)));
    let baud = field_for(
        t,
        "Baud rate",
        "hf-baud",
        input(t, "hf-baud", &d.baud, true, |d| &mut d.baud)
            .label("Baud rate")
            .invalid(e.baud.is_some())
            .with(|f| suggesting_field(f, Suggests::Baud))
            .view(s)
            .key(Suggests::Baud.field()),
    )
    .children(error(t, e.baud));
    row().w_full().gap(12.0).child(port.grow(1.0).min_w(0.0)).child(baud.w(128.0))
}

/// "Found: …" or that there is none, and a way to look again
fn found_ports(t: &Theme, ports: &[SerialPortEntry]) -> El {
    let mut spans = vec![];
    let mut line = if ports.is_empty() {
        "No serial port found. Plug the adapter in, then ".to_string()
    } else {
        let names: Vec<String> = ports
            .iter()
            .map(|p| match &p.description {
                Some(d) if !d.is_empty() => format!("{} ({d})", p.name),
                _ => p.name.clone(),
            })
            .collect();
        let names = names.join(", ");
        spans.push(Span::new(7, 7 + names.len()).mono());
        format!("Found: {names}. ")
    };
    let at = line.len();
    // One word to the line breaker, as a button is
    line.push_str("look\u{a0}again");
    spans.push(Span::new(at, line.len()).color(t.accent));
    let link = Link::new(at..line.len(), "again")
        .role("button")
        .label("look again")
        .hover(LinkPaint::new().underline(t.accent));
    rich(line, spans).font(XS).color(t.text_3).wrap().link(link).on_link(|s: &mut State, _, _| find_ports(s))
}

fn ssh_fields(s: &State, d: &HostDialog) -> [El; 3] {
    let t = s.theme();
    let hops = jump_choices(s, d.team.as_deref(), d.host, "None — connect directly");
    let jump = select_field(s, "Jump host", "hf-jump", hops, &d.jump, |s, jump, _| {
        if let Some(d) = &mut s.dialogs.host {
            d.jump = jump;
        }
    });
    [
        jump.child(hint(
            t,
            "Reach this server through a bastion (ProxyJump). The jump host's login must be saved — a password with \
             “Remember”, a key, or the SSH agent.",
        )),
        field_for(
            t,
            "Startup command",
            "hf-startup",
            input(t, "hf-startup", &d.startup, true, |d| &mut d.startup)
                .label("Startup command")
                .placeholder(t, STARTUP_HINT)
                .view(s),
        )
        .child(hint(
            t,
            "Typed into the shell after every login, reconnects too. With tmux, work keeps running while the \
             connection is down.",
        )),
        col()
            .key("agent")
            .w_full()
            .gap(4.0)
            .child(
                check(t, d.agent_forwarding, "Forward the SSH agent")
                    .w_full()
                    .on_press(set(|d| d.agent_forwarding = !d.agent_forwarding))
                    .on_key(form::enter(save)),
            )
            .child(hint(
                t,
                "Lets ssh and git on this server sign in with the keys in your SSH agent, without copying a key \
                 there. Anyone with root on the server can use your keys while you're connected, so turn it on only \
                 for servers you trust.",
            )),
    ]
}

fn login_fields(s: &State, d: &HostDialog) -> Vec<El> {
    let t = s.theme();
    let mut logins = vec![
        Choice::new(Login::Inline, "No credential").hint("fill in below").muted(),
        Choice::new(Login::New, "+ New credential").hint("save & reuse"),
    ];
    logins.extend(credential_choices(s, d.team.as_deref(), Login::Saved));
    let pick = select_field(s, "Credentials", "hf-cred", logins, &d.login, |s, login, _| {
        if let Some(d) = &mut s.dialogs.host {
            d.login = login;
            d.recheck();
        }
    });
    let mut out = vec![pick];
    if let Login::Saved(id) = d.login
        && let Some(cred) = s.data.credential(id)
    {
        out.push(cred_chip(s, d, cred).key("credential"));
        if d.show_more {
            out.push(cred_details(s, cred).key("details"));
        }
        return out;
    }
    let fresh = d.login == Login::New;
    if fresh {
        out.push(
            field_for(
                t,
                "Credential name",
                "hf-credname",
                input(t, "hf-credname", &d.cred_name, false, |d| &mut d.cred_name)
                    .label("Credential name")
                    .placeholder(t, &s.pv("e.g. admindqli"))
                    .private()
                    .invalid(d.errors.cred_name.is_some())
                    .view(s),
            )
            .children(error(t, d.errors.cred_name))
            .child(hint(t, "Saved so other hosts with the same login can reuse it.")),
        );
    }
    out.push(
        field_for(
            t,
            "Username",
            "hf-user",
            input(t, "hf-user", &d.username, true, |d| &mut d.username)
                .label("Username")
                .placeholder(t, "root")
                .private()
                .invalid(d.errors.username.is_some())
                .view(s),
        )
        .children(error(t, d.errors.username)),
    );
    let auth = |auth: Auth, label: &str, icon: Option<&'static icons::Lucide>| Tab {
        icon: icon.map(|i| (i, 13.0, 1.5)),
        label: label.into(),
        on: d.auth == auth,
        act: act(set(move |d| d.auth = auth)),
    };
    let methods = vec![
        auth(Auth::Password, "Password", None),
        auth(Auth::Key, "Private key", Some(&icons::KEY_ROUND)),
        auth(Auth::Agent, "SSH agent", Some(&icons::FINGERPRINT)),
    ];
    let methods = auth_toggle(t, methods).role("radiogroup").label("Authentication method");
    out.push(field(t, "Authentication", methods));
    match d.auth {
        Auth::Password => out.push(password_field(s, d)),
        Auth::Key => out.extend(key_fields(s, d, fresh)),
        Auth::Agent => out.push(
            text(format!(
                "Signs in with keys from the running SSH agent — {SSH_AGENT_NAME}, 1Password, Bitwarden or \
                 KeePassXC. Nothing secret is stored here."
            ))
            .font(XS.leading(1.5))
            .color(t.text_3)
            .wrap()
            // 52ch
            .max_w(52.0 * CH)
            .mt(-8.0),
        ),
    }
    out
}

/// The width of "0" at 11 points
const CH: f32 = 6.29;

fn password_field(s: &State, d: &HostDialog) -> El {
    let t = s.theme();
    let field = input(t, "hf-pass", &d.password, false, |d| &mut d.password)
        .label("Password")
        .placeholder(t, password_hint(d.has_password))
        .secure(false)
        .view(s);
    let remember = format!("Remember password ({SECRET_STORE})");
    field_for(t, "Password", "hf-pass", field).child(
        check(t, d.save_password, remember)
            .w_full()
            .on_press(set(|d| d.save_password = !d.save_password))
            .on_key(form::enter(save)),
    )
}

fn key_fields(s: &State, d: &HostDialog, fresh: bool) -> Vec<El> {
    let t = s.theme();
    let stored = fresh && d.store_key;
    let path = input(t, "hf-key", &d.key_path, true, |d| &mut d.key_path)
        .label("Private key file")
        .placeholder(t, KEY_HINT)
        .invalid(d.errors.key_path.is_some())
        .view(s);
    let file = row()
        .w_full()
        .gap(8.0)
        .child(row().grow(1.0).min_w(0.0).child(path))
        .child(button(t, Btn::Secondary, None, "Browse…").on_press(browse_key));
    let file = field_for(t, "Private key file", "hf-key", file);
    let mut out = vec![match error(t, d.errors.key_path) {
        Some(e) => file.child(e),
        None if !stored => file.child(cert_hint(t)),
        None => file,
    }];
    if fresh {
        let team = d.team.is_some();
        let label = "Store the key in LiteTerm";
        let store = check_with(t, d.store_key, !team, label, text(label).font(SM).color(t.text_2))
            .w_full()
            .on_press(set(|d| d.store_key = !d.store_key))
            .on_key(form::enter(save));
        out.push(col().w_full().gap(4.0).child(store).child(hint(
            t,
            if team {
                "A team credential carries its key, so everyone in the team can sign in with it."
            } else {
                "The key syncs with the credential, encrypted, so it works on your other computers too."
            },
        )));
    }
    let passphrase = input(t, "hf-keypass", &d.key_passphrase, false, |d| &mut d.key_passphrase)
        .label("Key passphrase")
        .placeholder(t, KEY_PASSPHRASE_HINT)
        .secure(false)
        .view(s);
    let mut passphrase = field_for(t, "Key passphrase", "hf-keypass", passphrase);
    if stored {
        passphrase = passphrase.child(hint(t, "Unlocks the key once, before it's stored. It isn't kept."));
    }
    out.push(passphrase);
    out
}

/// The saved credential the host uses
fn cred_chip(s: &State, d: &HostDialog, cred: &Credential) -> El {
    let t = s.theme();
    let quiet = (t.text_3, t.text_1);
    let label = if d.show_more { "Show less" } else { "Show more" };
    let turn = if d.show_more { std::f32::consts::PI } else { 0.0 };
    let more = row()
        .items_center()
        .gap(4.0)
        .px(6.0)
        .py(3.0)
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(label)
        .expanded(d.show_more)
        .focusable(true)
        .on_press(set(|d| d.show_more = !d.show_more))
        .child(text(label).font(XS).ink(quiet))
        .child(
            lucide(&icons::CHEVRON_DOWN, 12.0, 1.5)
                .ink(quiet)
                .rotate(turn)
                .rotate_motion(Curve::tween(0.15, EASE_OUT))
                .animated_changes(),
        );
    row()
        .w_full()
        .items_center()
        .gap(10.0)
        .px(12.0)
        .py(9.0)
        .radius(R_MD)
        .fill(t.accent_bg)
        .border(1.0, t.border)
        .border_layout()
        .child(lucide(&icons::ID_CARD, 14.0, 1.5).color(t.accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(pv_lines(s, &cred.name, BASE.w(500.0).leading(1.3), t.text_1))
                .child(pv_lines(s, &cred.username, XS.leading(1.3).mono(), t.text_3)),
        )
        .child(more)
}

fn cred_details(s: &State, cred: &Credential) -> El {
    let t = s.theme();
    let value = |v: String, spans: Vec<Span>| {
        rich(v, spans).font(SM).color(t.text_1).wrap_anywhere().selectable(true).grow(1.0).min_w(0.0)
    };
    let auth = match Auth::of(&cred.auth_method) {
        Auth::Key if cred.key_stored => value("Private key · stored in LiteTerm".into(), vec![]),
        Auth::Key => {
            let start = "Private key · ";
            let line = format!("{start}{}", cred.key_path.as_deref().unwrap_or_default());
            let mono = Span::new(start.len(), line.len()).mono();
            value(line, vec![mono])
        }
        Auth::Agent => value("SSH agent".into(), vec![]),
        Auth::Password => value("Password".into(), vec![]),
    };
    let password = if cred.has_password { format!("Saved in {SECRET_STORE}") } else { "Asked on connect".into() };
    let username = pv_select(s, &cred.username, SM.mono(), t.text_1);
    let line = |name: &'static str, value: El| {
        row().w_full().gap(12.0).child(text(name).font(SM).color(t.text_3).w(80.0)).child(value)
    };
    col()
        .w_full()
        .gap(6.0)
        .mt(-8.0)
        .px(12.0)
        .py(10.0)
        .radius(R_MD)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
        .child(line("Username", username.grow(1.0).min_w(0.0)))
        .child(line("Auth", auth))
        .child(line("Password", value(password, vec![])))
}

// ---- suggestions, as `<datalist>` gives them ----

/// A click in the field, an arrow or typing opens its suggestions
fn suggesting_field(f: El, of: Suggests) -> El {
    f.on_input_change(move |s: &mut State, _: &mut Tx| {
        if let Some(d) = &mut s.dialogs.host {
            d.recheck();
            d.suggesting = Some(Suggesting { of, active: None, typed: true });
        }
    })
    .on_input_key(move |s: &mut State, e: &KeyEvent, _: &mut Tx| {
        let open = matches!(e.key, Key::Down | Key::Up);
        if open && let Some(d) = &mut s.dialogs.host {
            d.suggesting = Some(Suggesting { of, active: None, typed: false });
        }
        open
    })
    .on_focus_change(move |s: &mut State, focused: bool, tx: &mut Tx| {
        let Some(d) = &mut s.dialogs.host else { return };
        if focused && !tx.focus_visible() {
            d.suggesting = Some(Suggesting { of, active: None, typed: false });
        } else if !focused {
            d.suggesting = None;
        }
    })
}

/// What the open list holds: each value and what it stands for
fn suggested(d: &HostDialog) -> Vec<(String, String)> {
    let Some(open) = &d.suggesting else { return vec![] };
    let (all, typed): (Vec<(String, String)>, _) = match open.of {
        Suggests::Port => {
            let ports = d.ports.iter().map(|p| (p.name.clone(), p.description.clone().unwrap_or_default()));
            (ports.collect(), &d.address.text)
        }
        Suggests::Baud => (BAUD_RATES.iter().map(|b| (b.to_string(), String::new())).collect(), &d.baud.text),
    };
    let q = typed.to_lowercase();
    let hit = |v: &str| v.to_lowercase().contains(&q);
    all.into_iter().filter(|(v, about)| !open.typed || (hit(v) || hit(about)) && v != typed).collect()
}

fn take_suggestion(s: &mut State, value: &str) {
    let Some(d) = &mut s.dialogs.host else { return };
    let Some(open) = d.suggesting.take() else { return };
    let edit = match open.of {
        Suggests::Port => &mut d.address,
        Suggests::Baud => &mut d.baud,
    };
    edit.replace_text(value);
    edit.set_caret(value.len());
    d.recheck();
}

fn suggestion_keys(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(d) = &mut s.dialogs.host else { return false };
    let shown = suggested(d);
    let Some(open) = &mut d.suggesting else { return false };
    let n = shown.len();
    if n == 0 {
        return false;
    }
    open.active = match e.key {
        Key::Down => Some(open.active.map_or(0, |i| (i + 1) % n)),
        Key::Up => Some(open.active.map_or(n - 1, |i| (i + n - 1) % n)),
        Key::Enter => {
            let Some((value, _)) = open.active.and_then(|i| shown.get(i)) else { return false };
            take_suggestion(s, value);
            return true;
        }
        Key::Escape => {
            d.suggesting = None;
            return true;
        }
        _ => return false,
    };
    tx.scroll_into_view("suggested");
    true
}

fn suggestions(s: &State, cx: &mut Cx<State>, d: &HostDialog) -> Option<El> {
    let open = d.suggesting.as_ref()?;
    let shown = suggested(d);
    if shown.is_empty() {
        return None;
    }
    let t = s.theme();
    let key = open.of.field();
    let items = shown.into_iter().enumerate().map(|(i, (value, about))| {
        let active = open.active == Some(i);
        let mut item = row()
            .key(if active { "suggested".to_string() } else { value.clone() })
            .w_full()
            .items_center()
            .gap(10.0)
            .px(8.0)
            .py(6.0)
            .radius(R_SM)
            .fill(if active { t.bg_hover } else { Color::TRANSPARENT })
            .hover_fill(t.bg_hover)
            .role("option")
            .label(value.clone())
            .focusable(false)
            .child(text(value.clone()).font(BASE.mono()).color(t.text_1).grow(1.0));
        if !about.is_empty() {
            item = item.child(text(about).font(XS).color(t.text_3));
        }
        item.on_press(move |s: &mut State, _: &mut Tx| take_suggestion(s, &value))
    });
    let list = col().w_full().gap(1.0).max_h(264.0).children(items);
    let width = cx.layout(key).map_or(180.0, |r| r[2]);
    Some(
        col()
            .key("suggestions")
            .anchored(key, Side::Bottom, Align::Start, 6.0)
            .min_w(width)
            .padding(5.0)
            .radius(R_MD)
            .fill(t.bg_surface)
            .border(1.0, t.border)
            .border_layout()
            .elevation(t.shadow_pop)
            .role("listbox")
            .transition(Transition::opacity().springs(springs(0.12, 0.08)))
            .key_layer(suggestion_keys)
            .child(scroll(t, "suggestions-list", list)),
    )
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Mods;

    fn dialog(ui: &Ui) -> &HostDialog {
        ui.s().dialogs.host.as_ref().expect("the dialog is open")
    }
    fn new_host() -> Ui {
        Ui::new(|s| s.new_host(NewHost::default(), &mut Tx::default()))
    }

    #[test]
    fn it_says_what_is_missing_until_it_is_there() {
        let mut ui = new_host();
        // The name has the keyboard from the start
        ui.key(Key::Enter);
        let missing = ["Give this connection a name", "Hostname or IP is required", "Username is required"];
        assert!(missing.iter().all(|m| ui.sees(m)));
        ui.type_text("web");
        assert!(!ui.sees(missing[0]) && ui.sees(missing[1]));
        // Telnet signs in at the server's own prompt
        ui.click("Telnet");
        assert!(!missing.iter().any(|m| ui.sees(m)));
        ui.click("Host");
        ui.type_text("192.0.2.99");
        ui.key(Key::Enter);
        assert!(dialog(&ui).saving);
        assert!(ui.sees("Saving…"));
    }

    #[test]
    fn a_protocol_brings_its_port_but_keeps_a_chosen_one() {
        let mut d = HostDialog::new();
        d.set_protocol(Protocol::Telnet);
        assert_eq!(d.port.text, "23");
        d.port = filled("2323");
        d.address = filled("switch");
        d.set_protocol(Protocol::Ssh);
        assert_eq!((&*d.port.text, &*d.address.text), ("2323", "switch"));
        // A hostname is no serial device
        d.set_protocol(Protocol::Serial);
        assert_eq!(d.address.text, "");
        d.set_protocol(Protocol::Ssh);
        assert_eq!(d.port.text, "22");
    }

    #[test]
    fn what_was_picked_stays_in_its_vault() {
        let mut ui = Ui::new(|s| s.edit_host(3, &mut Tx::default()));
        ui.0.update(|s, _| {
            let d = s.dialogs.host.as_mut().expect("open");
            assert_eq!((d.group, d.jump, d.store_key), (Some(1), Some(1), false));
            d.login = Login::Saved(1);
            d.team = Some("team-nusantara".into());
            s.changed_vault();
        });
        let d = dialog(&ui);
        assert_eq!((d.group, d.jump, d.login, d.store_key), (None, None, Login::Inline, true));
        // A key file on this computer is no use to the others in a team
        ui.key(Key::Enter);
        assert!(ui.sees("In a team, pick + New credential"));
    }

    #[test]
    fn a_host_is_saved_as_it_was_read() {
        let ui = Ui::new(|s| s.edit_host(3, &mut Tx::default()));
        let input = dialog(&ui).input(None);
        let h = ui.s().data.host(3).expect("host 3");
        assert_eq!((input.id, input.group_id, input.port), (Some(3), h.group_id, h.port));
        assert_eq!((&input.label, &input.address, &input.username), (&h.label, &h.address, &h.username));
        assert_eq!((&input.auth_method, &input.key_path), (&h.auth_method, &Some(h.key_path.clone().unwrap_or_default())));
        assert_eq!((input.jump_host_id, &input.startup_command), (h.jump_host_id, &h.startup_command));
        assert_eq!(input.agent_forwarding, Some(true));
        // Nothing typed: what is stored stays
        assert_eq!((input.password, input.key_passphrase), (None, None));
    }

    #[test]
    fn each_login_saves_only_what_is_its_own() {
        let mut d = HostDialog::new();
        d.username = filled("root");
        d.password = filled("secret");
        d.key_path = filled("/key");
        let inline = d.input(None);
        assert_eq!((inline.password.as_deref(), inline.save_password), (Some("secret"), Some(true)));
        assert_eq!(inline.key_path, None);
        assert_eq!(d.typed_secret().as_deref(), Some("secret"));

        d.auth = Auth::Agent;
        assert_eq!(d.input(None).save_password, Some(false));
        assert_eq!(d.typed_secret(), None);

        (d.login, d.auth, d.store_key) = (Login::New, Auth::Key, true);
        d.cred_name = filled(" Ops ");
        let new = d.input(None);
        assert_eq!((new.password, new.key_path), (None, None));
        let made = new.create_credential.expect("a credential");
        assert_eq!((&*made.name, made.key_path.as_deref(), made.store_key), ("Ops", Some("/key"), Some(true)));

        // A console has no login to keep, whatever was filled in before
        d.set_protocol(Protocol::Serial);
        d.address = filled("COM3");
        let serial = d.input(None);
        assert!(serial.create_credential.is_none() && serial.password.is_none());
        assert_eq!((serial.port, serial.baud_rate, serial.save_password), (0, Some(DEFAULT_BAUD), Some(false)));
    }

    #[test]
    fn serial_ports_are_suggested_and_escape_leaves_the_dialog() {
        let mut ui = new_host();
        ui.click("Serial");
        ui.0.update(|s, _| {
            let port = |name: &str| SerialPortEntry { name: name.into(), description: None };
            s.dialogs.host.as_mut().expect("open").ports = vec![port("COM3"), port("COM7")];
        });
        ui.settle();
        ui.click("Serial port");
        assert!(dialog(&ui).suggesting.is_some());
        ui.key(Key::Escape);
        assert!(dialog(&ui).suggesting.is_none());
        ui.type_text("7");
        ui.key(Key::Down);
        ui.key(Key::Enter);
        assert_eq!(dialog(&ui).address.text, "COM7");
        ui.press(Key::Escape, Mods::default());
        assert!(ui.s().dialogs.host.is_none());
    }

    #[test]
    fn a_typed_target_fills_the_form() {
        let ui = Ui::new(|s| {
            let prefill = Prefill {
                address: "db.example.com".into(),
                port: 2200,
                username: Some("ci".into()),
                ips: vec!["192.0.2.10".into(), "192.0.2.11".into()],
                ..Default::default()
            };
            s.new_host(NewHost { prefill: Some(prefill), connect_after: true, ..Default::default() }, &mut Tx::default());
        });
        let d = dialog(&ui);
        assert_eq!((&*d.label.text, &*d.address.text, &*d.port.text), ("db.example.com", "192.0.2.10", "2200"));
        // The address in the field needs no mention
        assert!(ui.sees("Resolves to 192.0.2.11") && ui.sees("Add & connect"));
    }
}
