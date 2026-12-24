//! One side of the SFTP page: this computer or a server, the folder it is in,
//! what is selected there, and the operations on it.

use super::fs::{self, Paths, SortKey};
use super::path_bar::PathBar;
use super::side_picker::SidePicker;
use crate::logic::platform::{IS_WINDOWS, THIS_COMPUTER};
use crate::sessions::{Connect, Kind, Status};
use crate::state::State;
use liteterm_core::commands::{local_fs, sftp};
use liteterm_core::store::models::FileEntry;
use rune::{TextEdit, Tx};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Which pane: 0 on the left, 1 on the right
pub type Side = usize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    Local,
    #[default]
    Ssh,
}

/// What an operation is started on, to tell whether it still shows
pub type Here = (Place, Option<u32>, String);

#[derive(Default)]
pub struct Pane {
    pub place: Place,
    pub session: Option<u32>,
    /// None on a server's side while it still offers a choice of hosts
    pub host: Option<i64>,
    pub host_label: String,
    pub connecting: bool,
    pub connect_error: Option<String>,
    pub path: String,
    entries: Rc<Vec<FileEntry>>,
    /// How many of them are hidden files
    pub hidden: usize,
    pub loading: bool,
    /// The folder being read, and how it was opened
    pub wanted: Option<(String, Go)>,
    pub error: Option<String>,
    pub selected: HashSet<String>,
    /// Where a Shift selection starts
    anchor: Option<String>,
    pub cursor: Option<String>,
    pub filter: TextEdit,
    pub sort: SortKey,
    pub descending: bool,
    pub renaming: Option<Renaming>,
    pub creating: Option<Creating>,
    pub back: Vec<String>,
    pub fwd: Vec<String>,
    /// The load or connect that counts; the answer to an older one is dropped
    pub token: u64,
    /// The letters typed to jump to a file, and when the last one came
    typed: Option<(String, Instant)>,
    /// The list has the keyboard
    pub focused: bool,
    /// Its focus shows as a ring: it came with a key, or one was pressed since
    pub ring: bool,
    /// The choice of locations under the switcher, while it is open
    pub picker: Option<SidePicker>,
    /// The one on the page of a pane with no host
    pub chooser: SidePicker,
    pub path_bar: PathBar,
    shown: RefCell<Option<(Looks, Rc<Shown>)>>,
}

pub struct Renaming {
    pub from: String,
    pub name: TextEdit,
}
pub struct Creating {
    pub name: TextEdit,
    busy: bool,
}
pub const NEW_FOLDER: &str = "New folder";

/// What decides which files show, and in which order
#[derive(PartialEq)]
struct Looks {
    query: String,
    hidden: bool,
    sort: SortKey,
    descending: bool,
}

/// The files on screen, in their order
pub struct Shown {
    entries: Rc<Vec<FileEntry>>,
    order: Vec<usize>,
    /// No two of these are alike
    pub version: u64,
}
impl Shown {
    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn get(&self, i: usize) -> Option<&FileEntry> {
        self.entries.get(*self.order.get(i)?)
    }
    pub fn iter(&self) -> impl Iterator<Item = &FileEntry> {
        self.order.iter().filter_map(|&i| self.entries.get(i))
    }
    pub fn position(&self, name: &str) -> Option<usize> {
        self.iter().position(|e| e.name == name)
    }
    /// From one name to the other, in either direction
    fn range(&self, from: &str, to: &str) -> HashSet<String> {
        let (Some(a), Some(b)) = (self.position(from), self.position(to)) else { return [to.to_string()].into() };
        (a.min(b)..=a.max(b)).filter_map(|i| self.get(i)).map(|e| e.name.clone()).collect()
    }
}

/// Where the keyboard's cursor goes
#[derive(Clone, Copy)]
pub enum Move {
    By(isize),
    First,
    Last,
}

impl Pane {
    pub fn local(&self) -> bool {
        self.place == Place::Local
    }
    /// The files can be listed right now
    pub fn ready(&self) -> bool {
        if self.local() { !self.path.is_empty() } else { self.session.is_some() && !self.connecting }
    }
    pub fn label(&self) -> &str {
        match self.place {
            Place::Local => THIS_COMPUTER,
            Place::Ssh if self.host_label.is_empty() => "Remote",
            Place::Ssh => &self.host_label,
        }
    }
    pub fn paths(&self) -> Paths {
        if self.local() { Paths::LOCAL } else { Paths::Posix }
    }
    pub fn join(&self, name: &str) -> String {
        self.paths().join(&self.path, name)
    }
    pub fn parent(&self) -> Option<String> {
        self.paths().parent(&self.path)
    }
    /// The open folder's name; the whole path at the root
    pub fn folder(&self) -> &str {
        self.paths().base_name(&self.path)
    }

    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }
    fn set_entries(&mut self, entries: Vec<FileEntry>) {
        self.hidden = entries.iter().filter(|e| fs::is_hidden(e)).count();
        self.entries = Rc::new(entries);
        self.shown.take();
    }
    pub fn entry(&self, name: &str) -> Option<&FileEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The files that pass the filter, sorted; `hidden` ones too or not
    pub fn shown(&self, hidden: bool) -> Rc<Shown> {
        static VERSION: AtomicU64 = AtomicU64::new(0);
        let query = self.filter.text.trim().to_lowercase();
        let looks = Looks { query, hidden, sort: self.sort, descending: self.descending };
        let mut kept = self.shown.borrow_mut();
        if let Some((old, shown)) = &*kept
            && *old == looks
        {
            return shown.clone();
        }
        let e = &self.entries;
        let fits = |e: &FileEntry| {
            (hidden || !fs::is_hidden(e)) && (looks.query.is_empty() || e.name.to_lowercase().contains(&looks.query))
        };
        let mut order: Vec<usize> = (0..e.len()).filter(|&i| fits(&e[i])).collect();
        order.sort_by(|&a, &b| fs::compare(&e[a], &e[b], self.sort, self.descending));
        let shown = Rc::new(Shown { entries: e.clone(), order, version: VERSION.fetch_add(1, Relaxed) });
        *kept = Some((looks, shown.clone()));
        shown
    }

    pub fn sort_by(&mut self, key: SortKey) {
        if self.sort == key {
            self.descending = !self.descending;
        } else {
            self.sort = key;
            // Newest or largest first is what people look for
            self.descending = key != SortKey::Name;
        }
    }

    // ---- selection ----

    pub fn select_only(&mut self, name: &str) {
        self.selected = [name.to_string()].into();
        self.cursor = Some(name.to_string());
        self.anchor = self.cursor.clone();
    }
    pub fn select_all(&mut self, hidden: bool) {
        self.selected = self.shown(hidden).iter().map(|e| e.name.clone()).collect();
    }
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
    }
    pub fn selection(&self) -> Vec<&FileEntry> {
        if self.selected.is_empty() {
            return vec![];
        }
        self.entries.iter().filter(|e| self.selected.contains(&e.name)).collect()
    }

    /// A click, with the keys that add to the selection or stretch it
    pub fn click(&mut self, name: &str, toggle: bool, stretch: bool, hidden: bool) {
        match self.anchor.clone() {
            _ if toggle => {
                if !self.selected.remove(name) {
                    self.selected.insert(name.to_string());
                }
                self.cursor = Some(name.to_string());
                self.anchor = self.cursor.clone();
            }
            Some(anchor) if stretch => self.stretch(&anchor, name, hidden),
            _ => self.select_only(name),
        }
    }
    fn stretch(&mut self, anchor: &str, to: &str, hidden: bool) {
        self.selected = self.shown(hidden).range(anchor, to);
        self.cursor = Some(to.to_string());
    }

    pub fn move_cursor(&mut self, to: Move, stretch: bool, hidden: bool) {
        let shown = self.shown(hidden);
        let Some(last) = shown.len().checked_sub(1) else { return };
        let at = self.cursor.as_deref().and_then(|c| shown.position(c));
        let next = match (to, at) {
            (Move::First, _) => 0,
            (Move::Last, _) => last,
            (Move::By(by), Some(i)) => i.saturating_add_signed(by).min(last),
            (Move::By(by), None) => if by > 0 { 0 } else { last },
        };
        let Some(next) = shown.get(next) else { return };
        match self.anchor.clone() {
            Some(anchor) if stretch => self.stretch(&anchor, &next.name, hidden),
            _ => self.select_only(&next.name),
        }
    }

    /// Letters typed one after the other jump to the first name that starts
    /// with them
    pub fn type_ahead(&mut self, text: &str, hidden: bool) {
        const TOGETHER: Duration = Duration::from_millis(700);
        let before = self.typed.take().filter(|(_, at)| at.elapsed() < TOGETHER).map(|(t, _)| t).unwrap_or_default();
        let typed = before + &text.to_lowercase();
        let hit = self.shown(hidden).iter().find(|e| e.name.to_lowercase().starts_with(&typed)).map(|e| e.name.clone());
        self.typed = Some((typed, Instant::now()));
        if let Some(name) = hit {
            self.select_only(&name);
        }
    }

    // ---- where the pane points ----

    /// The same pane pointed at something else: only the sorting stays
    fn turned_to(&mut self, new: Pane) {
        *self = Pane { sort: self.sort, descending: self.descending, ..new };
    }

    fn mark_disconnected(&mut self) {
        self.session = None;
        self.connecting = false;
        self.connect_error = Some(if self.host_label.is_empty() {
            "Disconnected".into()
        } else {
            format!("Disconnected from {}", self.host_label)
        });
    }

    fn last_path_key(&self) -> Option<String> {
        match self.place {
            Place::Local => Some("sftp.lastPath.local".into()),
            Place::Ssh => self.host.map(|id| format!("sftp.lastPath.{id}")),
        }
    }

    pub fn here(&self) -> Here {
        (self.place, self.session, self.path.clone())
    }
}

// ---- the keyboard ----

/// The key of what scrolls in a pane
pub fn files(side: Side) -> String {
    format!("files-{side}")
}
/// The key of the list around it, which has the keyboard
pub fn list_key(side: Side) -> String {
    format!("list-{side}")
}

/// The key of a file's row, which no other part of the list can have
pub fn row_key(name: &str) -> String {
    format!("file {name}")
}

pub fn focus_list(side: Side, tx: &mut Tx) {
    tx.focus(list_key(side), tx.by_keys());
}

/// Keep the row with the cursor on screen
pub fn reveal(s: &State, side: Side, tx: &mut Tx) {
    if let Some(name) = &s.sftp.panes[side].cursor {
        tx.scroll_into_view_in(files(side), row_key(name));
    }
}

// ---- reading folders ----

/// How a folder is opened
#[derive(Default)]
pub struct Go {
    /// A step back or forward, or the first folder: nothing to go back to
    pub no_history: bool,
    /// What to select there
    pub select: Option<String>,
    /// Where to go instead if it can't be read
    pub otherwise: Option<String>,
}

/// Read a folder of the pane's computer, then `done` with its files
pub fn list(
    s: &State,
    side: Side,
    dir: String,
    done: impl FnOnce(&mut State, Result<Vec<FileEntry>, String>, &mut Tx) + Send + 'static,
) {
    let p = &s.sftp.panes[side];
    match (p.place, p.session) {
        (Place::Local, _) => s.db(move |_| local_fs::local_list(dir), done),
        (Place::Ssh, Some(id)) => s.call(
            move |c| async move {
                sftp::sftp_open(&c.state, id).await?;
                sftp::sftp_list(&c.state, id, dir).await
            },
            done,
        ),
        (Place::Ssh, None) => {}
    }
}

pub fn navigate(s: &mut State, side: Side, target: String, go: Go) {
    let token = s.sftp.next_token();
    let p = &mut s.sftp.panes[side];
    if !p.local() && p.session.is_none() {
        return p.mark_disconnected();
    }
    p.token = token;
    p.loading = true;
    p.error = None;
    p.wanted = Some((target.clone(), go));
    list(s, side, target, move |s, result, tx| arrived(s, side, token, result, tx));
}

pub fn arrived(s: &mut State, side: Side, token: u64, result: Result<Vec<FileEntry>, String>, tx: &mut Tx) {
    const MAX_BACK: usize = 60;
    let p = &mut s.sftp.panes[side];
    let Some((target, go)) = p.wanted.take_if(|_| p.token == token) else { return };
    p.loading = false;
    let refresh = p.paths().same(&p.path, &target);
    let entries = match result {
        Ok(entries) => entries,
        Err(e) if !p.local() && (e.contains("Session not found") || e.contains("Not connected")) => {
            return p.mark_disconnected();
        }
        Err(e) => {
            if !p.entries.is_empty() && !refresh {
                // A folder that can't be opened (permissions, a broken link):
                // stay in this one and say why
                tx.animated();
                let name = p.paths().base_name(&target).to_string();
                s.error(format!("Couldn’t open “{name}”: {e}"));
            } else {
                p.error = Some(e);
            }
            if let Some(other) = go.otherwise.filter(|o| *o != target) {
                navigate(s, side, other, Go { no_history: go.no_history, ..Go::default() });
            }
            return;
        }
    };

    if !refresh {
        if !go.no_history && !p.path.is_empty() {
            p.back.push(std::mem::take(&mut p.path));
            if p.back.len() > MAX_BACK {
                p.back.remove(0);
            }
            p.fwd.clear();
        }
        p.renaming = None;
        p.creating = None;
    }
    p.set_entries(entries);
    p.path = target;
    if let Some(name) = go.select {
        p.select_only(&name);
        reveal(s, side, tx);
    } else if refresh {
        // What is still there stays selected
        let there: HashSet<&str> = p.entries.iter().map(|e| e.name.as_str()).collect();
        p.selected.retain(|n| there.contains(n.as_str()));
        p.cursor.take_if(|c| !there.contains(c.as_str()));
    } else {
        p.clear_selection();
        p.filter.replace_text("");
        tx.scroll_to_instant(files(side), 0.0, 0.0);
    }

    let p = &s.sftp.panes[side];
    if let Some(key) = p.last_path_key() {
        s.prefs.set(&key, p.path.clone());
    }
}

pub fn refresh(s: &mut State, side: Side) {
    let p = &s.sftp.panes[side];
    if p.ready() {
        let path = p.path.clone();
        navigate(s, side, path, Go::default());
    }
}

/// Read the folder again after something was done in it, if it is still the
/// one that shows
pub fn refresh_if_here(s: &mut State, side: Side, here: &Here, select: Option<String>) {
    let p = &s.sftp.panes[side];
    if p.ready() && p.here() == *here {
        navigate(s, side, here.2.clone(), Go { select, ..Go::default() });
    }
}

pub fn go_back(s: &mut State, side: Side) {
    let p = &mut s.sftp.panes[side];
    if let Some(prev) = p.back.pop() {
        p.fwd.push(p.path.clone());
        navigate(s, side, prev, Go { no_history: true, ..Go::default() });
    }
}

pub fn go_forward(s: &mut State, side: Side) {
    let p = &mut s.sftp.panes[side];
    if let Some(next) = p.fwd.pop() {
        p.back.push(p.path.clone());
        navigate(s, side, next, Go { no_history: true, ..Go::default() });
    }
}

/// The folder above, with the one it came from selected
pub fn go_up(s: &mut State, side: Side) {
    let p = &s.sftp.panes[side];
    if let Some(parent) = p.parent() {
        let from = p.folder().to_string();
        navigate(s, side, parent, Go { select: Some(from), ..Go::default() });
    }
}

pub fn open_dir(s: &mut State, side: Side, name: &str) {
    let target = s.sftp.panes[side].join(name);
    navigate(s, side, target, Go::default());
}

// ---- what the pane shows: this computer or a host ----

/// The drives of this computer and its Home, Desktop and so on
#[derive(Default)]
pub struct Roots {
    pub loaded: bool,
    pub drives: Vec<String>,
    /// Label and path
    pub places: Vec<(String, String)>,
}

pub fn bind_local(s: &mut State, side: Side) {
    let token = s.sftp.next_token();
    s.sftp.panes[side].turned_to(Pane { place: Place::Local, loading: true, token, ..Pane::default() });
    if s.sftp.roots.loaded {
        return start_local(s, side);
    }
    s.db(
        |_| {
            let places = local_fs::local_places().into_iter().map(|p| (p.label, p.path)).collect();
            Ok((local_fs::local_drives(), places))
        },
        move |s, result, _| {
            if let Ok((drives, places)) = result {
                s.sftp.roots = Roots { loaded: true, drives, places };
            }
            if s.sftp.panes[side].token == token {
                start_local(s, side);
            }
        },
    );
}

/// The folder it was in last, else the home folder
fn start_local(s: &mut State, side: Side) {
    let Roots { drives, places, .. } = &s.sftp.roots;
    let drive = drives.first().cloned();
    let home = || places.iter().find(|(label, _)| label == "Home").map(|(_, path)| path.clone());
    let root = || if IS_WINDOWS { "C:\\".to_string() } else { "/".to_string() };
    let last = s.prefs.get("sftp.lastPath.local").map(str::to_string);
    let start = last.or_else(home).or_else(|| drive.clone()).unwrap_or_else(root);
    navigate(s, side, start, Go { no_history: true, otherwise: drive, ..Go::default() });
}

/// Point the pane at a host, connecting to it if need be. The view stays.
pub fn bind_host(s: &mut State, side: Side, id: i64) {
    let Some(host) = s.data.host(id) else { return };
    let host_label = host.label.clone();
    let token = s.sftp.next_token();
    s.sftp.panes[side].turned_to(Pane { host: Some(id), host_label, connecting: true, token, ..Pane::default() });
    let live = |t: &&crate::sessions::Tab| t.host_id == Some(id) && t.kind == Kind::Ssh && t.status == Status::Connected;
    if let Some(session) = s.sessions.tabs.iter().find(live).map(|t| t.id) {
        return connected(s, side, token, Some(session));
    }
    // A connect that fails before any session exists makes no tab: the count
    // from before it tells that apart from one still on its way
    let failures = s.sessions.connect_failures.get(&id).copied().unwrap_or(0);
    s.connect(id, None, Connect { silent: true, split: None });
    s.when_connected(id, failures, move |s, session| connected(s, side, token, session));
}

fn connected(s: &mut State, side: Side, token: u64, session: Option<u32>) {
    let p = &mut s.sftp.panes[side];
    if p.token != token {
        // The user picked something else meanwhile
        return;
    }
    let Some(id) = session else {
        p.connecting = false;
        p.connect_error = Some(format!("Couldn’t connect to {}", p.host_label));
        return;
    };
    p.session = session;
    s.call(
        move |c| async move {
            sftp::sftp_open(&c.state, id).await?;
            sftp::sftp_home(&c.state, id).await
        },
        // Older servers may refuse to say: the root will do
        move |s, home, _| home_found(s, side, token, home.unwrap_or_else(|_| "/".into())),
    );
}

pub fn home_found(s: &mut State, side: Side, token: u64, home: String) {
    let p = &mut s.sftp.panes[side];
    if p.token != token {
        return;
    }
    p.connecting = false;
    let last = p.last_path_key().and_then(|key| s.prefs.get(&key)).map(str::to_string);
    let start = last.unwrap_or_else(|| home.clone());
    navigate(s, side, start, Go { no_history: true, otherwise: Some(home), ..Go::default() });
}

/// Back to the choice of hosts
pub fn unbind(s: &mut State, side: Side) {
    let token = s.sftp.next_token();
    s.sftp.panes[side].turned_to(Pane { token, ..Pane::default() });
}

pub fn choose_local(s: &mut State, side: Side, tx: &mut Tx) {
    close_picker(s, side, tx);
    s.sftp.active = side;
    if !s.sftp.panes[side].local() {
        bind_local(s, side);
    }
}

pub fn choose_host(s: &mut State, side: Side, id: i64, tx: &mut Tx) {
    close_picker(s, side, tx);
    s.sftp.active = side;
    let p = &s.sftp.panes[side];
    if p.host != Some(id) || p.session.is_none() {
        bind_host(s, side, id);
    }
}

pub fn close_picker(s: &mut State, side: Side, tx: &mut Tx) {
    tx.animated();
    s.sftp.panes[side].picker = None;
}

/// A session ended or its tab was closed
pub fn session_gone(s: &mut State, side: Side) {
    let Some(id) = s.sftp.panes[side].session else { return };
    if s.sessions.tab(id).is_none_or(|t| t.status.over()) {
        s.sftp.panes[side].mark_disconnected();
    }
}

// ---- changing files ----

pub fn start_create(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    if !p.ready() {
        return;
    }
    let mut name = TextEdit::new(NEW_FOLDER);
    name.set_selection(0, NEW_FOLDER.len());
    p.creating = Some(Creating { name, busy: false });
    s.sftp.active = side;
    tx.scroll_to_instant(files(side), 0.0, 0.0);
    tx.focus(create_field(side), false);
}
pub fn create_field(side: Side) -> String {
    format!("new-folder-{side}")
}

pub fn commit_create(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    if !p.ready() {
        // The field goes away with its server
        return;
    }
    let (here, taken) = (p.here(), |name: &str| p.entries.iter().any(|e| e.name == name));
    let Some(new) = p.creating.as_mut().filter(|c| !c.busy) else { return };
    let name = new.name.text.trim().to_string();
    let problem = if name.is_empty() {
        return;
    } else if name.contains(['/', '\\']) {
        "Folder names can’t contain slashes".to_string()
    } else if taken(&name) {
        format!("“{name}” already exists here")
    } else {
        new.busy = true;
        let (path, keys) = (p.join(&name), tx.by_keys());
        let session = p.session;
        let done = move |s: &mut State, result: Result<(), String>, tx: &mut Tx| {
            let p = &mut s.sftp.panes[side];
            match result {
                Ok(()) => {
                    if p.here() == here {
                        p.creating = None;
                        if keys {
                            focus_list(side, tx);
                        }
                    }
                    refresh_if_here(s, side, &here, Some(name));
                }
                Err(e) => {
                    if let Some(new) = &mut p.creating {
                        new.busy = false;
                    }
                    tx.animated();
                    s.error(format!("Couldn’t create folder: {e}"));
                }
            }
        };
        return match session {
            Some(id) => s.call(move |c| async move { sftp::sftp_mkdir(&c.state, id, path).await }, done),
            None => s.db(move |_| local_fs::local_mkdir(path), done),
        };
    };
    tx.animated();
    s.error(problem);
}

/// Clicking elsewhere keeps a name that was typed; the untouched default is
/// dropped
pub fn leave_create(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    let Some(new) = &p.creating else { return };
    if new.name.text.trim().is_empty() || new.name.text == NEW_FOLDER {
        p.creating = None;
    } else {
        commit_create(s, side, tx);
    }
}

pub fn start_rename(s: &mut State, side: Side, name: &str, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    let Some(is_file) = p.entry(name).map(|e| e.kind == "file") else { return };
    p.select_only(name);
    // The part before the extension is what people want to change
    let stem = name.rfind('.').filter(|dot| is_file && *dot > 0).unwrap_or(name.len());
    let mut edit = TextEdit::new(name);
    edit.set_selection(0, stem);
    // Its row may have to be scrolled to first
    edit.focused = true;
    p.renaming = Some(Renaming { from: name.to_string(), name: edit });
    reveal(s, side, tx);
}
pub fn rename_field(side: Side) -> String {
    format!("rename-{side}")
}

pub fn commit_rename(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    let Some(Renaming { from, name }) = p.renaming.take() else { return };
    let to = name.text.trim().to_string();
    // The field also goes away with its server
    if to.is_empty() || to == from || !p.ready() {
        return;
    }
    let problem = if to.contains(['/', '\\']) {
        "Names can’t contain slashes".to_string()
    } else if p.entry(&to).is_some() && to.to_lowercase() != from.to_lowercase() {
        format!("“{to}” already exists here")
    } else {
        let (here, a, b) = (p.here(), p.join(&from), p.join(&to));
        let session = p.session;
        let done = move |s: &mut State, result: Result<(), String>, tx: &mut Tx| match result {
            Ok(()) => refresh_if_here(s, side, &here, Some(to)),
            Err(e) => {
                tx.animated();
                s.error(format!("Rename failed: {e}"));
            }
        };
        return match session {
            Some(id) => s.call(move |c| async move { sftp::sftp_rename(&c.state, id, a, b).await }, done),
            None => s.db(move |_| local_fs::local_rename(a, b), done),
        };
    };
    tx.animated();
    s.error(problem);
}

/// Files on a server only: on this computer deleting stays with the system's
/// file manager, where the Recycle Bin is
pub fn ask_delete(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &s.sftp.panes[side];
    let picked = p.selection();
    if p.local() || picked.is_empty() {
        return;
    }
    let items: Vec<(String, bool)> = picked.iter().map(|e| (e.name.clone(), fs::is_dir(e))).collect();
    // The folder of now: another one may open while the question is there
    let here = p.here();
    if !s.settings.confirm_delete_file {
        return delete(s, side, here, items);
    }
    let one = items.len() == 1;
    let title = if one { format!("Delete “{}”?", items[0].0) } else { format!("Delete {} items?", items.len()) };
    let what = match (items.iter().any(|i| i.1), one) {
        (true, true) => "The folder and everything inside it",
        (true, false) => "Folders and everything inside them",
        (false, true) => "This file",
        (false, false) => "These files",
    };
    let message = format!("{what} will be deleted from {}. This can’t be undone.", p.host_label);
    tx.animated();
    s.confirm(title, message, "Delete", true, move |s, tx| {
        delete(s, side, here.clone(), items.clone());
        focus_list(side, tx);
    });
}

fn delete(s: &mut State, side: Side, here: Here, items: Vec<(String, bool)>) {
    let (_, Some(id), dir) = here.clone() else { return };
    s.call(
        move |c| async move {
            let (mut deleted, mut failed) = (vec![], vec![]);
            for (name, is_dir) in items {
                match sftp::sftp_remove(&c.state, id, Paths::Posix.join(&dir, &name), is_dir).await {
                    Ok(()) => deleted.push(name),
                    Err(e) => failed.push((name, e)),
                }
            }
            Ok((deleted, failed))
        },
        move |s, result, tx| {
            let Ok((deleted, failed)) = result else { return };
            tx.animated();
            for (name, e) in failed {
                s.error(format!("Couldn’t delete “{name}”: {e}"));
            }
            match &*deleted {
                [] => {}
                [one] => s.info(format!("Deleted “{one}”")),
                many => s.info(format!("Deleted {} items", many.len())),
            }
            refresh_if_here(s, side, &here, None);
        },
    );
}
