//! The open terminals: their tabs, splits, connection state and file
//! transfers. What a terminal shows is in [`crate::term`].

use crate::backend::Backend;
use crate::logic::hosts::{host_target, protocol};
use crate::logic::platform::THIS_COMPUTER_LOWER;
use crate::state::{State, ToastKind, View, act};
use liteterm_core::Core;
use liteterm_core::commands::{power, session as cmd, sftp};
use liteterm_core::ssh::pool::{StatusEvent, SudoFilledEvent, TransferEvent};
use liteterm_core::store::models::{AppSettings, HostKeyEvent};
use rune::Tx;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ssh,
    Telnet,
    Serial,
    Local,
    /// The herdr multiplexer, running as a local program
    Herdr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    HostKey,
    Connected,
    Reconnecting,
    Closed,
    Error,
}
impl Status {
    fn parse(s: &str) -> Status {
        match s {
            "connecting" => Status::Connecting,
            "hostkey" => Status::HostKey,
            "connected" => Status::Connected,
            "reconnecting" => Status::Reconnecting,
            "error" => Status::Error,
            _ => Status::Closed,
        }
    }
    /// The session ended; only a fresh one can follow
    pub fn over(self) -> bool {
        matches!(self, Status::Closed | Status::Error)
    }
    /// On its way to connected
    pub fn pending(self) -> bool {
        matches!(self, Status::Connecting | Status::HostKey | Status::Reconnecting)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Right,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    /// The second pane's session
    pub child: u32,
    pub dir: Dir,
    /// The first pane's share
    pub ratio: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Retry {
    pub attempt: u32,
    pub max: u32,
    /// Milliseconds since 1970; 0 while dialing
    pub at: i64,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: u32,
    pub kind: Kind,
    pub host_id: Option<i64>,
    pub label: String,
    pub address: String,
    pub status: Status,
    pub error: Option<String>,
    /// The server's key, waiting for an answer
    pub host_key: Option<HostKeyEvent>,
    pub retry: Option<Retry>,
    /// What the shell or program calls itself (OSC 0/2), shown after the label
    pub title: Option<String>,
    /// A command typed at the prompt is still running
    pub busy: bool,
    /// The tab this session is the second pane of
    pub parent: Option<u32>,
    pub split: Option<Split>,
}

#[derive(Clone, Debug, Default)]
pub struct Transfer {
    pub id: u32,
    pub session: u32,
    pub upload: bool,
    pub name: String,
    pub size: u64,
    pub transferred: u64,
    pub done: bool,
    pub error: Option<String>,
    /// Folders: files copied so far, of how many, and entries left out
    pub files_done: Option<u32>,
    pub files_total: Option<u32>,
    pub skipped: Option<u32>,
}

/// A terminal's size in cells and in device pixels
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u32,
    pub rows: u32,
    pub width: u32,
    pub height: u32,
}

/// The way to a session. A write that has to wait does not hold up its size.
struct Writer {
    text: UnboundedSender<String>,
    size: watch::Sender<Option<Size>>,
}

/// Something that goes on once a host has a connected SSH session
struct Waiting {
    host: i64,
    /// Failed connects to the host before this one
    failures: u32,
    seen: Option<(u32, Status)>,
    /// The attempt has a tab, so its going away is a failure too
    saw_tab: bool,
    serial: u64,
    done: Box<dyn FnOnce(&mut State, Option<u32>)>,
}

/// Where a second pane goes
#[derive(Clone, Copy, Debug)]
pub struct SplitTarget {
    pub parent: u32,
    pub dir: Dir,
    pub ratio: f32,
}

#[derive(Default)]
pub struct Sessions {
    pub tabs: Vec<Tab>,
    /// The pane with the keyboard, or that had it last
    pub active: Option<u32>,
    /// The line between two panes is being dragged
    pub resizing: bool,
    pub transfers: Vec<Transfer>,
    /// Counts connects per host that failed before any session existed (a
    /// missing key file). No tab appears then, so whoever waits for one (an
    /// SFTP pane, a port forward's switch) watches this.
    pub connect_failures: HashMap<i64, u32>,
    /// What arrives for a session before its tab does
    early_status: HashMap<u32, (Status, Option<String>)>,
    early_keys: HashMap<u32, HostKeyEvent>,
    early_transfers: HashMap<u32, TransferEvent>,
    /// A split whose connect stopped for a password: the retry goes in the
    /// same place rather than a tab of its own
    pending_splits: HashMap<i64, (SplitTarget, i64)>,
    last_bell: HashMap<u32, i64>,
    waiting: Vec<Waiting>,
    next_wait: u64,
    /// One queue per session, so what is typed arrives in order
    writers: RefCell<HashMap<u32, Writer>>,
    awake: Cell<bool>,
}

/// How long [`State::when_connected`] waits
const WAIT: Duration = Duration::from_secs(90);
const PENDING_SPLIT_MS: i64 = 5 * 60_000;
const BELL_EVERY_MS: i64 = 30_000;
const MAX_EARLY_TRANSFERS: usize = 50;

/// How a connect behaves
#[derive(Clone, Copy, Default)]
pub struct Connect {
    /// Keep the view: the terminal isn't what was asked for (SFTP, Forwards)
    pub silent: bool,
    pub split: Option<SplitTarget>,
}

impl Sessions {
    pub fn tab(&self, id: u32) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
    pub fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    /// The tabs of the top bar: a split's second pane is not one
    pub fn roots(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|t| t.parent.is_none())
    }
    pub fn of_host(&self, host: i64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.host_id == Some(host))
    }
    /// The tab a session is shown in: its own, or the one it is the second pane of
    pub fn root_of(&self, id: u32) -> u32 {
        self.tab(id).and_then(|t| t.parent).unwrap_or(id)
    }
    /// The pane with the keyboard in this tab
    pub fn focused_pane(&self, root: u32) -> u32 {
        let child = self.tab(root).and_then(|t| t.split).map(|s| s.child);
        match self.active {
            Some(a) if Some(a) == child => a,
            _ => root,
        }
    }

    /// Hold off sleep while a live tab runs a command
    pub fn keep_awake(&self, settings: &AppSettings, be: &Backend) {
        let on = settings.keep_awake && self.tabs.iter().any(|t| t.busy && t.status == Status::Connected);
        if self.awake.replace(on) != on {
            be.spawn(move |_| async move { power::set_keep_awake(on) });
        }
    }

    /// Send keystrokes or pasted text, in order
    pub fn write(&self, be: &Backend, id: u32, data: String) {
        self.with_writer(be, id, |w| {
            let _ = w.text.send(data);
        });
    }
    /// Only the latest size matters
    pub fn resize(&self, be: &Backend, id: u32, size: Size) {
        self.with_writer(be, id, |w| {
            w.size.send_replace(Some(size));
        });
    }

    fn with_writer(&self, be: &Backend, id: u32, go: impl FnOnce(&Writer)) {
        let mut writers = self.writers.borrow_mut();
        go(writers.entry(id).or_insert_with(|| {
            let (text, mut texts) = unbounded_channel::<String>();
            let (size, mut sizes) = watch::channel(None::<Size>);
            // The session died: its status event says so
            be.spawn(move |c: Core| async move {
                while let Some(data) = texts.recv().await {
                    let _ = cmd::session_write(&c.state, id, data).await;
                }
            });
            be.spawn(move |c: Core| async move {
                while sizes.changed().await.is_ok() {
                    let Some(s) = *sizes.borrow_and_update() else { continue };
                    let _ = cmd::session_resize(&c.state, id, s.cols, s.rows, Some(s.width), Some(s.height)).await;
                }
            });
            Writer { text, size }
        }));
    }

    fn ssh_tab(&self, host: i64) -> Option<(u32, Status)> {
        self.tabs.iter().find(|t| t.host_id == Some(host) && t.kind == Kind::Ssh).map(|t| (t.id, t.status))
    }

    /// How an attempt ended, once it did
    fn outcome(&self, w: &mut Waiting) -> Option<Option<u32>> {
        let tab = self.ssh_tab(w.host);
        let changed = std::mem::replace(&mut w.seen, tab) != tab;
        match tab {
            Some((id, Status::Connected)) => Some(Some(id)),
            _ if self.connect_failures.get(&w.host).copied().unwrap_or(0) != w.failures => Some(None),
            Some((_, status)) if status.over() && changed => Some(None),
            None if w.saw_tab => Some(None),
            _ => {
                w.saw_tab |= tab.is_some_and(|(_, status)| !status.over());
                None
            }
        }
    }

    /// The connected terminal a command should go to: one on this host, else
    /// the one with the keyboard last, else the newest
    pub fn run_target(&self, prefer: Option<i64>) -> Option<&Tab> {
        let live = || self.tabs.iter().filter(|t| t.status == Status::Connected);
        let on_host = live().find(|t| prefer.is_some() && t.host_id == prefer);
        on_host.or_else(|| live().find(|t| Some(t.id) == self.active)).or_else(|| live().next_back())
    }
}

/// "42s", "3m 5s", "1h 12m"
fn took(ms: i64) -> String {
    let s = (ms as f64 / 1000.0).round() as i64;
    match (s / 3600, s / 60) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m {}s", s % 60),
        (h, m) => format!("{h}h {}m", m % 60),
    }
}

/// What a tab shows of the title a program set
fn clean_title(raw: &str) -> Option<String> {
    let mut title = raw.trim();
    // A shell's own path ("C:\…\pwsh.exe") says nothing the tab doesn't
    if title.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    // Debian and Ubuntu's bash sets "user@host: ~/dir"; the tab names the host
    if let Some((who, rest)) = title.split_once(':')
        && who.split_once('@').is_some_and(|(u, h)| !u.is_empty() && !h.is_empty() && !h.contains('@'))
        && !who.contains(char::is_whitespace)
    {
        title = rest.trim_start();
    }
    let title: String = title.chars().take(120).collect();
    (!title.is_empty()).then_some(title)
}

pub enum Activity {
    /// A long command finished, after this many milliseconds
    Done(i64),
    Bell,
}

impl State {
    /// The session's pane is on screen
    pub fn pane_visible(&self, id: u32) -> bool {
        self.ui.view == View::Session(self.sessions.root_of(id))
    }

    pub fn show_session(&mut self, id: u32) {
        self.sessions.active = Some(id);
        self.open_view(View::Session(self.sessions.root_of(id)));
    }

    // ---- opening ----

    pub fn connect(&mut self, host_id: i64, password: Option<String>, opts: Connect) {
        let Some(host) = self.data.host(host_id).cloned() else { return };
        self.touch_host(host_id);
        let pending = self.sessions.pending_splits.remove(&host_id);
        let now = self.now();
        let split = opts.split.or_else(|| {
            pending.filter(|(_, at)| password.is_some() && now - at < PENDING_SPLIT_MS).map(|(target, _)| target)
        });

        if split.is_none() {
            // Reconnect: the tab of a session that ended makes way
            let over = self.sessions.tabs.iter().find(|t| {
                t.host_id == Some(host_id) && t.parent.is_none() && t.split.is_none() && t.status.over()
            });
            if let Some(id) = over.map(|t| t.id) {
                self.disconnect(id);
            }
            if let Some(open) = self.sessions.of_host(host_id).map(|t| t.id) {
                self.sessions.active = Some(open);
                if !opts.silent {
                    self.show_session(open);
                }
                return;
            }
        }

        self.call(
            move |c: Core| async move { cmd::connect_host(&c.state, &c.db, host_id, password).await },
            move |s, result, tx| match result {
                Ok(id) => {
                    let kind = match protocol(&host) {
                        crate::logic::hosts::Protocol::Ssh => Kind::Ssh,
                        crate::logic::hosts::Protocol::Telnet => Kind::Telnet,
                        crate::logic::hosts::Protocol::Serial => Kind::Serial,
                    };
                    s.attach(id, kind, Some(host_id), host.label.clone(), host_target(&host), split, opts.silent, tx);
                }
                Err(e) => {
                    // The core asks for a secret: "password_required:<name>".
                    // A name may hold colons too.
                    let (what, name) = e.split_once(':').unwrap_or((&e, ""));
                    let passphrase = match what {
                        "password_required" => false,
                        "passphrase_required" => true,
                        _ => {
                            *s.sessions.connect_failures.entry(host_id).or_default() += 1;
                            s.check_waiting();
                            tx.animated();
                            return s.error(format!("Failed to start connection: {e}"));
                        }
                    };
                    if let Some(target) = split {
                        let now = s.now();
                        s.sessions.pending_splits.insert(host_id, (target, now));
                    }
                    let name = if name.is_empty() { host.label.clone() } else { name.to_string() };
                    tx.animated();
                    s.ask_password(host_id, name, passphrase, opts.silent, tx);
                }
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach(
        &mut self,
        id: u32,
        kind: Kind,
        host_id: Option<i64>,
        label: String,
        address: String,
        split: Option<SplitTarget>,
        silent: bool,
        tx: &mut Tx,
    ) {
        let mut tab = Tab {
            id,
            kind,
            host_id,
            label,
            address,
            status: Status::Connecting,
            error: None,
            host_key: None,
            retry: None,
            title: None,
            busy: false,
            parent: None,
            split: None,
        };
        let parent = split.and_then(|t| {
            let p = self.sessions.tabs.iter_mut().find(|p| p.id == t.parent && p.split.is_none() && p.parent.is_none())?;
            p.split = Some(Split { child: id, dir: t.dir, ratio: t.ratio });
            Some(p.id)
        });
        tab.parent = parent;
        if let Some(key) = self.sessions.early_keys.remove(&id) {
            tab.status = Status::HostKey;
            tab.host_key = Some(key);
        }
        if let Some((status, error)) = self.sessions.early_status.remove(&id) {
            tab.status = status;
            tab.error = error.or(tab.error);
        }
        self.sessions.tabs.push(tab);
        self.sessions.active = Some(id);
        if !silent {
            self.open_view(View::Session(parent.unwrap_or(id)));
        }
        self.terminal_opened(id, tx);
        self.check_waiting();
    }

    /// Go on with `done` once the host has a connected SSH session, or with
    /// None when the attempt failed, its tab went away, or it took 90
    /// seconds: a password or a new host key may need an answer in between.
    /// `failures` is the host's entry in `connect_failures` from before the
    /// connect, so one that failed at once counts too.
    pub fn when_connected(&mut self, host: i64, failures: u32, done: impl FnOnce(&mut State, Option<u32>) + 'static) {
        let seen = self.sessions.ssh_tab(host);
        // A tab left over from an attempt that failed is about to be
        // replaced: its going away says nothing about this one
        let saw_tab = seen.is_some_and(|(_, status)| !status.over());
        let serial = self.sessions.next_wait;
        self.sessions.next_wait += 1;
        self.sessions.waiting.push(Waiting { host, failures, seen, saw_tab, serial, done: Box::new(done) });
        self.check_waiting();
        self.be.after(WAIT, move |s, _| {
            if let Some(i) = s.sessions.waiting.iter().position(|w| w.serial == serial) {
                (s.sessions.waiting.remove(i).done)(s, None);
            }
        });
    }

    /// Call after a tab came, went or changed its status
    fn check_waiting(&mut self) {
        let mut over = vec![];
        for mut w in std::mem::take(&mut self.sessions.waiting) {
            match self.sessions.outcome(&mut w) {
                Some(id) => over.push((w.done, id)),
                None => self.sessions.waiting.push(w),
            }
        }
        over.into_iter().for_each(|(done, id)| done(self, id));
        crate::views::logs::sessions_changed(self);
        crate::views::sftp::sessions_changed(self);
    }

    /// A terminal on this computer: `command` instead of the default shell
    fn spawn_local(&mut self, kind: Kind, label: String, address: String, command: Option<String>, split: Option<SplitTarget>) {
        self.call(
            move |c: Core| async move { cmd::spawn_local(&c.state, command).await },
            move |s, result, tx| match result {
                Ok(id) => s.attach(id, kind, None, label, address, split, false, tx),
                Err(e) => {
                    tx.animated();
                    let what = if label == "Local" { "local terminal" } else { &label };
                    s.error(format!("Could not open {what}: {e}"));
                }
            },
        );
    }

    pub fn connect_local(&mut self) {
        self.spawn_local(Kind::Local, "Local".into(), THIS_COMPUTER_LOWER.into(), None, None);
    }
    pub fn connect_herdr(&mut self) {
        self.spawn_local(Kind::Herdr, "herdr".into(), "agent multiplexer".into(), Some("herdr.exe".into()), None);
    }

    /// Open a second pane in this session's tab, with a fresh session to the
    /// same host (or a new local terminal). A tab holds two at most.
    pub fn split_pane(&mut self, id: u32, dir: Dir) {
        let Some(root) = self.sessions.tab(self.sessions.root_of(id)).cloned() else { return };
        if root.split.is_some() {
            return self.info("This tab is already split in two");
        }
        let target = SplitTarget { parent: root.id, dir, ratio: 0.5 };
        match (root.kind, root.host_id) {
            // The port is held by this pane; a second one could not open it
            (Kind::Serial, _) => self.info("A serial port takes one connection at a time"),
            (Kind::Ssh | Kind::Telnet, Some(host)) => {
                self.connect(host, None, Connect { split: Some(target), silent: false });
            }
            _ => {
                let command = (root.kind == Kind::Herdr).then(|| "herdr.exe".to_string());
                self.spawn_local(root.kind, root.label, root.address, command, Some(target));
            }
        }
    }

    // ---- closing ----

    /// Close a whole tab: both panes when it is split
    pub fn close_tab(&mut self, id: u32) {
        let root = self.sessions.root_of(id);
        if let Some(split) = self.sessions.tab(root).and_then(|t| t.split) {
            self.disconnect(split.child);
        }
        self.disconnect(root);
    }

    pub fn disconnect(&mut self, id: u32) {
        self.be.spawn(move |c| async move {
            // It may already be gone
            let _ = cmd::disconnect_session(&c.state, id).await;
        });
        self.sessions.writers.borrow_mut().remove(&id);
        self.sessions.early_status.remove(&id);
        self.sessions.early_keys.remove(&id);
        self.sessions.transfers.retain(|t| t.session != id);
        crate::views::sftp::transfers_moved(self);
        self.terms.close(id);
        let on_screen = self.pane_visible(id);
        let Some(i) = self.sessions.tabs.iter().position(|t| t.id == id) else { return };
        let gone = self.sessions.tabs.remove(i);
        self.sessions.keep_awake(&self.settings, &self.be);
        self.check_waiting();

        // The other pane of a split stays, as a tab of its own if need be
        let survivor = gone.parent.or(gone.split.map(|s| s.child));
        if let Some(stays) = survivor.and_then(|s| self.sessions.tab_mut(s)) {
            stays.split = None;
            stays.parent = None;
            let stays = stays.id;
            if self.sessions.active == Some(id) {
                self.sessions.active = Some(stays);
            }
            if on_screen {
                self.open_view(View::Session(stays));
            }
            return;
        }
        if self.sessions.active == Some(id) {
            self.sessions.active = self.sessions.roots().last().map(|t| t.id);
        }
        if on_screen {
            let next = self.sessions.active.map(|a| self.sessions.root_of(a));
            self.open_view(next.map_or(View::Hosts, View::Session));
        }
    }

    /// A fresh session for a pane whose session ended. In a split it comes
    /// back as the tab's second pane.
    pub fn reconnect_pane(&mut self, id: u32) {
        let Some(tab) = self.sessions.tab(id).cloned() else { return };
        let Some(host) = tab.host_id else { return };
        let root = self.sessions.root_of(id);
        let Some(split) = self.sessions.tab(root).and_then(|t| t.split) else {
            return self.connect(host, None, Connect::default());
        };
        let keep = if id == root { split.child } else { root };
        self.disconnect(id);
        let target = SplitTarget { parent: keep, dir: split.dir, ratio: split.ratio };
        self.connect(host, None, Connect { split: Some(target), silent: false });
    }

    /// Skip the wait before the next try
    pub fn reconnect_now(&self, id: u32) {
        self.be.spawn(move |c| async move {
            let _ = cmd::reconnect_now(&c.state, id).await;
        });
    }

    /// Stop retrying. The tab stays, with a button to start a fresh session.
    pub fn stop_reconnecting(&mut self, id: u32) {
        self.be.spawn(move |c| async move {
            let _ = cmd::disconnect_session(&c.state, id).await;
        });
        if let Some(t) = self.sessions.tab_mut(id) {
            t.status = Status::Closed;
            t.retry = None;
            t.error = Some("Connection lost".into());
        }
    }

    pub fn answer_host_key(&mut self, id: u32, accept: bool, remember: bool) {
        if let Some(t) = self.sessions.tab_mut(id) {
            t.host_key = None;
            if t.status == Status::HostKey {
                t.status = Status::Connecting;
            }
        }
        self.call(
            move |c: Core| async move { cmd::confirm_host_key(&c.state, id, accept, remember).await },
            |s, result, tx| {
                if let Err(e) = result {
                    tx.animated();
                    s.error(e);
                }
            },
        );
    }

    // ---- typing ----

    /// Everything sent to a session passes here: keys, pastes, snippets, a
    /// note's Run
    pub fn write_session(&mut self, id: u32, data: impl Into<String>) {
        let data = data.into();
        self.terminal_sent(id, &data);
        self.sessions.write(&self.be, id, data);
    }

    // ---- titles and notices ----

    pub fn set_title(&mut self, id: u32, raw: &str) {
        if let Some(t) = self.sessions.tab_mut(id) {
            t.title = clean_title(raw);
        }
    }

    pub fn set_busy(&mut self, id: u32, busy: bool) {
        if let Some(t) = self.sessions.tab_mut(id)
            && t.busy != busy
        {
            t.busy = busy;
            self.sessions.keep_awake(&self.settings, &self.be);
        }
    }

    /// A long command finished, or a program rang the bell (agents do when
    /// they need an answer), in a tab nobody is looking at: a toast that
    /// jumps to it, and a desktop notice when LiteTerm isn't in front
    pub fn notify_activity(&mut self, id: u32, what: Activity, tx: &mut Tx) {
        if !self.settings.notify_command_done || (self.ui.window_focused && self.pane_visible(id)) {
            return;
        }
        let Some(label) = self.sessions.tab(id).map(|t| t.label.clone()) else { return };
        let (toast, notice) = match what {
            Activity::Done(ms) => {
                (format!("finished a command after {}", took(ms)), format!("Command finished after {}", took(ms)))
            }
            Activity::Bell => {
                let now = self.now();
                if now - self.sessions.last_bell.get(&id).copied().unwrap_or(0) < BELL_EVERY_MS {
                    return;
                }
                self.sessions.last_bell.insert(id, now);
                ("needs your attention".into(), "Needs your attention".into())
            }
        };
        tx.animated();
        let show = act(move |s, _| s.show_session(id));
        self.toast_with(ToastKind::Info, format!("{label} {toast}"), Some(("Show", show)), 8000);
        if !self.ui.window_focused {
            // The notice is outside the window: privacy mode holds there too
            crate::notice::show(&self.be, self.pv(&label), notice);
        }
    }

    // ---- what the core reports ----

    pub fn session_status(&mut self, e: StatusEvent, tx: &mut Tx) {
        let (id, status) = (e.session_id, Status::parse(&e.status));
        let now = self.now();
        let visible = self.pane_visible(id);
        let Some(tab) = self.sessions.tab_mut(id) else {
            self.sessions.early_status.insert(id, (status, e.error));
            return;
        };
        let before = std::mem::replace(&mut tab.status, status);
        if status != Status::HostKey {
            tab.host_key = None;
        }
        if e.error.is_some() {
            tab.error.clone_from(&e.error);
        } else if status == Status::Connected {
            tab.error = None;
        }
        let label = tab.label.clone();
        tab.retry = (status == Status::Reconnecting).then(|| Retry {
            attempt: e.attempt.unwrap_or(1),
            max: e.max_attempts.unwrap_or(1),
            at: e.retry_in_ms.filter(|ms| *ms > 0).map_or(0, |ms| now + ms as i64),
        });
        tx.animated();
        match status {
            // The banner says it on the visible tab; elsewhere a toast does
            Status::Reconnecting if before == Status::Connected && !visible => {
                self.toast_with(ToastKind::Info, format!("{label}: connection lost — reconnecting…"), None, 3000);
            }
            Status::Connected if before == Status::Reconnecting => {
                self.toast_with(ToastKind::Success, format!("Reconnected to {label}"), None, 2500);
            }
            Status::Error => {
                if let Some(e) = &e.error {
                    self.error(format!("{label}: {e}"));
                }
            }
            _ => {}
        }
        self.sessions.keep_awake(&self.settings, &self.be);
        self.terminal_status(id, before, status, tx);
        self.check_waiting();
    }

    pub fn host_key_pending(&mut self, e: HostKeyEvent) {
        match self.sessions.tab_mut(e.session_id) {
            Some(tab) => {
                tab.status = Status::HostKey;
                tab.host_key = Some(e);
            }
            None => {
                self.sessions.early_keys.insert(e.session_id, e);
            }
        }
    }

    pub fn sudo_filled(&mut self, e: SudoFilledEvent, tx: &mut Tx) {
        let who = self.sessions.tab(e.session_id).map(|t| format!(" for {}", t.label)).unwrap_or_default();
        tx.animated();
        self.toast_with(ToastKind::Info, format!("Sudo password filled automatically{who}"), None, 2500);
    }

    // ---- transfers ----

    /// Progress can come before the command that started the transfer hands
    /// back its id: one that fails at once reports within microseconds
    pub fn track_transfer(&mut self, t: Transfer, tx: &mut Tx) {
        let early = self.sessions.early_transfers.remove(&t.id);
        self.sessions.transfers.push(t);
        crate::views::sftp::transfers_moved(self);
        if let Some(e) = early {
            self.transfer_progress(e, tx);
        }
    }

    pub fn transfer_progress(&mut self, e: TransferEvent, tx: &mut Tx) {
        let Some(t) = self.sessions.transfers.iter_mut().find(|t| t.id == e.transfer_id) else {
            let early = &mut self.sessions.early_transfers;
            early.insert(e.transfer_id, e);
            if early.len() > MAX_EARLY_TRANSFERS
                && let Some(oldest) = early.keys().min().copied()
            {
                early.remove(&oldest);
            }
            return;
        };
        (t.transferred, t.size, t.done, t.error) = (e.transferred, e.size, e.done, e.error);
        (t.files_done, t.files_total, t.skipped) = (e.files_done, e.files_total, e.skipped);
        let over = (t.done || t.error.is_some()).then_some((t.id, t.error.is_none()));
        tx.animated();
        crate::views::sftp::transfers_moved(self);
        if let Some((id, ok)) = over {
            crate::views::sftp::transfer_over(self, id, ok);
        }
    }

    pub fn remove_transfer(&mut self, id: u32) {
        self.sessions.transfers.retain(|t| t.id != id);
        crate::views::sftp::transfers_moved(self);
    }

    pub fn cancel_transfer(&self, id: u32) {
        let Some(session) = self.sessions.transfers.iter().find(|t| t.id == id).map(|t| t.session) else { return };
        self.be.spawn(move |c| async move {
            let _ = sftp::sftp_cancel_transfer(&c.state, session, id).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_leaves_out_what_the_tab_already_says() {
        assert_eq!(clean_title("deploy@web-01: ~/app").as_deref(), Some("~/app"));
        assert_eq!(clean_title("  opencode ").as_deref(), Some("opencode"));
        assert_eq!(clean_title("C:\\Program Files\\PowerShell\\7\\pwsh.exe"), None);
        assert_eq!(clean_title("vim: notes.md").as_deref(), Some("vim: notes.md"));
        assert_eq!(clean_title(""), None);
    }

    #[test]
    fn durations_read_short() {
        assert_eq!(took(41_600), "42s");
        assert_eq!(took(185_000), "3m 5s");
        assert_eq!(took(4_320_000), "1h 12m");
    }

    fn tab(id: u32) -> Tab {
        Tab {
            id,
            kind: Kind::Ssh,
            host_id: Some(id.into()),
            label: format!("host {id}"),
            address: String::new(),
            status: Status::Connected,
            error: None,
            host_key: None,
            retry: None,
            title: None,
            busy: false,
            parent: None,
            split: None,
        }
    }

    #[test]
    fn closing_the_first_pane_of_a_split_leaves_the_second_as_a_tab() {
        let mut s = State::default();
        let mut first = tab(1);
        first.split = Some(Split { child: 2, dir: Dir::Right, ratio: 0.5 });
        let mut second = tab(2);
        second.parent = Some(1);
        s.sessions.tabs = vec![first, second];
        s.show_session(1);
        s.disconnect(1);
        assert_eq!(s.ui.view, View::Session(2));
        assert_eq!(s.sessions.active, Some(2));
        assert_eq!(s.sessions.roots().count(), 1);
    }

    #[test]
    fn a_command_goes_to_the_host_asked_for_or_the_terminal_in_use() {
        let mut s = Sessions { tabs: vec![tab(1), tab(2), tab(3)], active: Some(2), ..Sessions::default() };
        assert_eq!(s.run_target(Some(1)).map(|t| t.id), Some(1));
        assert_eq!(s.run_target(Some(9)).map(|t| t.id), Some(2));
        s.tabs[1].status = Status::Closed;
        assert_eq!(s.run_target(None).map(|t| t.id), Some(3));
    }

    #[test]
    fn waiting_for_a_connection_ends_with_it_or_its_failure() {
        let heard = std::rc::Rc::new(RefCell::new(vec![]));
        let wait = |s: &mut State| {
            let heard = heard.clone();
            s.when_connected(1, 0, move |_, id| heard.borrow_mut().push(id));
        };
        let mut s = State::default();
        // What an earlier attempt left goes away first: no answer yet
        s.sessions.tabs = vec![Tab { status: Status::Error, ..tab(1) }];
        wait(&mut s);
        s.sessions.tabs.clear();
        s.check_waiting();
        assert!(heard.borrow().is_empty());
        s.sessions.tabs = vec![Tab { id: 7, status: Status::Connecting, ..tab(1) }];
        s.check_waiting();
        assert!(heard.borrow().is_empty());
        s.sessions.tabs[0].status = Status::Connected;
        s.check_waiting();
        assert_eq!(*heard.borrow(), [Some(7)]);

        wait(&mut s);
        assert_eq!(*heard.borrow(), [Some(7), Some(7)]);
        s.sessions.tabs[0].status = Status::Connecting;
        wait(&mut s);
        s.disconnect(7);
        assert_eq!(heard.borrow().last(), Some(&None));
        wait(&mut s);
        s.sessions.connect_failures.insert(1, 1);
        s.check_waiting();
        assert_eq!(heard.borrow().len(), 4);
    }

    #[test]
    fn closing_the_last_tab_goes_back_to_the_hosts() {
        let mut s = State::default();
        s.sessions.tabs = vec![tab(1), tab(2)];
        s.show_session(2);
        assert!(s.ui.rail_collapsed);
        s.disconnect(2);
        assert_eq!(s.ui.view, View::Session(1));
        s.disconnect(1);
        assert_eq!(s.ui.view, View::Hosts);
        assert!(!s.ui.rail_collapsed);
    }
}
