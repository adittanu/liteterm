//! Two panes of files and the transfers between them.

mod fs;
pub mod pane;
mod pane_view;
mod path_bar;
mod side_picker;
#[cfg(test)]
mod tests;
mod tray;

use crate::icons;
use crate::logic::platform::IS_WINDOWS;
use crate::logic::shortcuts::is_command;
use crate::sessions::{Kind, Status, Transfer};
use crate::state::State;
use crate::theme::{ElTheme, R_MD, RAIL, RAIL_COLLAPSED, SM, StyleExt};
use crate::ui::{HOVER, lucide, pv};
use fs::Paths;
use liteterm_core::Core;
use liteterm_core::commands::{local_fs, sftp};
use liteterm_core::store::models::FileEntry;
use pane::{Pane, Roots, Side};
use rune::el::{Drag, Phase};
use rune::{Cursor, Cx, El, Key, KeyEvent, Shadow, Tx, el, row};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tray::Tray;

#[derive(Default)]
pub struct Sftp {
    /// A host to open on the server side, asked for by another page
    pub request: Option<i64>,
    pub panes: [Pane; 2],
    /// The pane the keyboard drives
    active: Side,
    roots: Roots,
    /// Counts loads, connects and timers, so the answer to an old one can be told
    serial: u64,
    drag: Option<Dragged>,
    /// Where the dragged files would go
    hover: Option<Spot>,
    /// Where files from another app would go
    os_hover: Option<Spot>,
    /// Where each transfer goes, in words, by its id
    pub destinations: HashMap<u32, String>,
    landings: HashMap<u32, Landing>,
    /// The refresh each pane has coming
    refresh_due: [u64; 2],
    tray: Tray,
    /// The left pane's part of the width since the line was moved; before, it
    /// is what the last visit left
    split: Option<f32>,
    resizing: bool,
}

impl Sftp {
    fn next_token(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
}

/// Files of a pane on their way with the pointer
#[derive(Clone)]
struct Dragged {
    from: Side,
    names: Vec<String>,
}
impl Dragged {
    /// The pane they come from takes them on a folder's row only, and a folder
    /// can't go into itself
    fn fits(&self, spot: &Spot) -> bool {
        spot.side != self.from || spot.folder.as_ref().is_some_and(|f| !self.names.contains(f))
    }
}

/// A place files can be dropped: a pane's folder, or one in it
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    side: Side,
    folder: Option<String>,
}

/// What a transfer changes: the pane is read again if it still shows it
struct Landing {
    side: Side,
    session: Option<u32>,
    dir: String,
}

// ---- coming and going ----

/// The page starts afresh: this computer on the left, and on the right the
/// host someone asked for, else the terminal that was just in use
pub fn entered(s: &mut State) {
    let old = std::mem::take(&mut s.sftp);
    s.sftp = Sftp { roots: old.roots, serial: old.serial, ..Sftp::default() };
    s.sftp.tray.visit = s.sftp.next_token();
    tray::entered(s);
    pane::bind_local(s, 0);
    let live = || s.sessions.tabs.iter().filter(|t| t.kind == Kind::Ssh && t.status == Status::Connected);
    let used = live().find(|t| Some(t.id) == s.sessions.active).or_else(|| live().next()).and_then(|t| t.host_id);
    if let Some(host) = old.request.or(used) {
        pane::bind_host(s, 1, host);
    }
}

/// A host was asked for: show it, if the page was open already
pub fn requested(s: &mut State) {
    let Some(host) = s.sftp.request.take() else { return };
    let [left, right] = &s.sftp.panes;
    let side = if right.local() && !left.local() { 0 } else { 1 };
    let p = &s.sftp.panes[side];
    if p.host != Some(host) || p.session.is_none() {
        pane::bind_host(s, side, host);
    }
}

/// A tab came, went or changed its status
pub fn sessions_changed(s: &mut State) {
    for side in 0..2 {
        pane::session_gone(s, side);
    }
}

pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let path = is_command(e, 'l') && !e.mods.alt;
    if path {
        path_bar::begin(s, s.sftp.active, tx);
    }
    path
}

// ---- transfers ----

/// `items` go from one pane to a folder of the other
#[derive(Clone)]
struct Plan {
    from: Side,
    to: Side,
    dir: String,
    items: Vec<(String, u64)>,
    /// Devices and sockets left out
    skipped: usize,
}

/// Send files of a pane somewhere: moved on the same computer, copied to
/// another one
fn transfer(s: &mut State, from: Side, names: &[String], to: Spot, tx: &mut Tx) {
    let (a, b) = (&s.sftp.panes[from], &s.sftp.panes[to.side]);
    let names: HashSet<&str> = names.iter().map(String::as_str).collect();
    let picked: Vec<&FileEntry> = a.entries().iter().filter(|e| names.contains(e.name.as_str())).collect();
    if picked.is_empty() || !b.ready() {
        return;
    }
    let dir = to.folder.as_ref().map_or_else(|| b.path.clone(), |f| b.join(f));
    let same_disk = if a.local() { from == to.side } else { !b.local() && a.session == b.session };
    if same_disk {
        if from == to.side && to.folder.as_ref().is_some_and(|f| names.contains(f.as_str())) {
            return;
        }
        let moves = picked.iter().map(|e| (e.name.clone(), a.join(&e.name), a.paths().join(&dir, &e.name)));
        let moves = moves.filter(|(_, old, new)| old != new).collect();
        return move_within(s, from, to.side, dir, moves);
    }
    tx.animated();
    if a.local() && b.local() {
        return s.info("Copying between local folders isn’t supported — use Explorer for that");
    }

    // Folders go as a whole, and a link as what it points to
    let items: Vec<&FileEntry> = picked.iter().copied().filter(|e| e.kind != "other").collect();
    if items.is_empty() {
        return s.info("Nothing here can be transferred: select files or folders");
    }
    let plan = Plan {
        from,
        to: to.side,
        skipped: picked.len() - items.len(),
        items: items.iter().map(|e| (e.name.clone(), if e.kind == "file" { e.size.max(0) as u64 } else { 0 })).collect(),
        dir,
    };
    // What a folder's row holds isn't known here
    let there: HashSet<&str> = b.entries().iter().map(|e| e.name.as_str()).collect();
    let taken = |name: &str| if b.local() { there.contains(&*Paths::LOCAL.safe_name(name)) } else { there.contains(name) };
    let clash: Vec<&FileEntry> = items.into_iter().filter(|e| to.folder.is_none() && taken(&e.name)).collect();
    if clash.is_empty() {
        return start(s, &plan, tx);
    }
    let question = Clash::of(&clash, b, &plan.dir);
    let here = (a.here(), b.here());
    question.ask(s, move |s, tx| {
        if (s.sftp.panes[plan.from].here(), s.sftp.panes[plan.to].here()) == here {
            start(s, &plan, tx);
        }
    });
}

/// Names that are taken where files go
struct Clash {
    title: String,
    message: String,
    label: &'static str,
}
impl Clash {
    fn of(clash: &[&FileEntry], to: &Pane, dir: &str) -> Clash {
        const LISTED: usize = 3;
        let n = clash.len();
        let first = clash.first().map_or("", |e| e.name.as_str());
        let mut list = clash.iter().take(LISTED).map(|e| format!("“{}”", e.name)).collect::<Vec<_>>().join(", ");
        if n > LISTED {
            list += &format!(" and {} more", n - LISTED);
        }
        let place = format!("{} · {}", to.label(), to.paths().base_name(dir));
        let exist = if n == 1 { "exists" } else { "exist" };
        if clash.iter().any(|e| fs::opens(e)) {
            // A folder that exists isn't wiped: say what really happens
            return Clash {
                title: if n == 1 { format!("“{first}” is already there") } else { format!("{n} items are already there") },
                message: format!(
                    "{list} already {exist} in {place}. Folders are merged: files with the same name inside are replaced, and the rest are kept."
                ),
                label: "Merge and replace",
            };
        }
        let them = if n == 1 { "it" } else { "them" };
        Clash {
            title: if n == 1 { format!("Replace “{first}”?") } else { format!("Replace {n} files?") },
            message: format!("{list} already {exist} in {place}. Replacing overwrites {them}."),
            label: "Replace",
        }
    }
    fn ask(self, s: &mut State, go_on: impl Fn(&mut State, &mut Tx) + 'static) {
        s.confirm(self.title, self.message, self.label, true, go_on);
    }
}

/// `moves`: name, old path and new path
fn move_within(s: &mut State, from: Side, to: Side, dir: String, moves: Vec<(String, String, String)>) {
    type Moved = (Vec<String>, Vec<(String, String)>);
    let p = &s.sftp.panes[from];
    let (here, there) = (p.here(), s.sftp.panes[to].here());
    let place = p.paths().base_name(&dir).to_string();
    let done = move |s: &mut State, result: Result<Moved, String>, tx: &mut Tx| {
        let Ok((moved, failed)) = result else { return };
        tx.animated();
        for (name, e) in failed {
            s.error(format!("Couldn’t move “{name}”: {e}"));
        }
        pane::refresh_if_here(s, from, &here, None);
        if to != from {
            pane::refresh_if_here(s, to, &there, None);
        }
        match &*moved {
            [] => {}
            [one] => s.ok(format!("Moved “{one}” to {place}")),
            many => s.ok(format!("Moved {} items to {place}", many.len())),
        }
    };
    match p.session {
        Some(id) => s.call(
            move |c| async move {
                let mut out = Moved::default();
                for (name, old, new) in moves {
                    match sftp::sftp_rename(&c.state, id, old, new).await {
                        Ok(()) => out.0.push(name),
                        Err(e) => out.1.push((name, e)),
                    }
                }
                Ok(out)
            },
            done,
        ),
        None => s.db(
            move |_| {
                let mut out = Moved::default();
                for (name, old, new) in moves {
                    match local_fs::local_rename(old, new) {
                        Ok(()) => out.0.push(name),
                        Err(e) => out.1.push((name, e)),
                    }
                }
                Ok(out)
            },
            done,
        ),
    }
}

fn start(s: &mut State, plan: &Plan, tx: &mut Tx) {
    let Plan { from, to, dir, items, skipped } = plan;
    let (a, b) = (&s.sftp.panes[*from], &s.sftp.panes[*to]);
    let mut renamed = 0;
    for (name, size) in items {
        let (source, size) = (a.join(name), *size);
        match (a.session, b.session) {
            (None, Some(id)) if a.local() => {
                let target = Paths::Posix.join(dir, name);
                let t = Transfer { session: id, upload: true, name: name.clone(), size, ..Transfer::default() };
                track(s, *to, dir, t, move |c| async move { sftp::sftp_upload(&c.state, id, source, target).await });
            }
            (Some(id), None) if b.local() => {
                // Linux allows names that Windows doesn't
                let safe = Paths::LOCAL.safe_name(name);
                renamed += usize::from(safe != *name);
                let target = b.paths().join(dir, &safe);
                let t = Transfer { session: id, upload: false, name: name.clone(), size, ..Transfer::default() };
                track(s, *to, dir, t, move |c| async move { sftp::sftp_download(&c.state, id, source, target).await });
            }
            (Some(id), Some(other)) => {
                let name = format!("{name} ({} → {})", a.host_label, b.host_label);
                let t = Transfer { session: id, upload: true, name, size, ..Transfer::default() };
                let target = dir.clone();
                track(s, *to, dir, t, move |c| async move {
                    sftp::sftp_cross_transfer(&c.state, id, source, other, target).await
                });
            }
            _ => {}
        }
    }
    tx.animated();
    if *skipped > 0 {
        let were = if *skipped == 1 { "1 item was".into() } else { format!("{skipped} items were") };
        s.info(format!("{were} skipped: devices and sockets can’t be copied"));
    }
    if renamed > 0 {
        let were = if renamed == 1 { "1 file name was".into() } else { format!("{renamed} file names were") };
        let why = if IS_WINDOWS {
            "adjusted for Windows (characters like : ? * are not allowed)"
        } else {
            "adjusted so it can be saved here"
        };
        s.info(format!("{were} {why}"));
    }
}

/// Files or folders from outside the app, dropped or picked, go to a server
fn upload(s: &mut State, paths: &[PathBuf], to: Spot, tx: &mut Tx) {
    let p = &s.sftp.panes[to.side];
    let Some(id) = p.session.filter(|_| !p.local()) else { return };
    let dir = to.folder.as_ref().map_or_else(|| p.path.clone(), |f| p.join(f));
    let named = |path: &PathBuf| {
        let path = path.to_string_lossy().into_owned();
        let name = Some(Paths::LOCAL.base_name(&path)).filter(|n| !n.is_empty()).unwrap_or("file").to_string();
        (path, name)
    };
    let items: Vec<(String, String)> = paths.iter().map(named).collect();
    let names: HashSet<&str> = items.iter().map(|(_, name)| name.as_str()).collect();
    let clash: Vec<&FileEntry> =
        p.entries().iter().filter(|e| to.folder.is_none() && names.contains(e.name.as_str())).collect();
    let question = (!clash.is_empty()).then(|| Clash::of(&clash, p, &dir));

    let here = p.here();
    let go = move |s: &mut State, _: &mut Tx| {
        // The pane may have been pointed elsewhere while the question was open
        if s.sftp.panes[to.side].here() != here {
            return;
        }
        for (path, name) in items.clone() {
            let target = Paths::Posix.join(&dir, &name);
            let t = Transfer { session: id, upload: true, name, ..Transfer::default() };
            track(s, to.side, &dir, t, move |c| async move { sftp::sftp_upload(&c.state, id, path, target).await });
        }
    };
    tx.animated();
    match question {
        Some(question) => question.ask(s, go),
        None => go(s, tx),
    }
}

/// Start `job`, and follow the transfer it makes in the tray
fn track<Fut>(s: &State, to: Side, dir: &str, t: Transfer, job: impl FnOnce(Core) -> Fut + Send + 'static)
where
    Fut: Future<Output = Result<u32, String>> + Send + 'static,
{
    let p = &s.sftp.panes[to];
    let folder = p.paths().base_name(dir);
    let place = if p.local() { format!("to {folder}") } else { format!("to {}:{folder}", p.host_label) };
    let landing = Landing { side: to, session: p.session, dir: dir.to_string() };
    s.call(job, move |s, result, tx| {
        tx.animated();
        match result {
            Ok(id) => {
                s.sftp.destinations.insert(id, place);
                s.sftp.landings.insert(id, landing);
                s.track_transfer(Transfer { id, ..t }, tx);
            }
            Err(e) => {
                let kind = if t.upload { "upload" } else { "download" };
                s.error(format!("Couldn’t start {kind} of “{}”: {e}", t.name));
            }
        }
    });
}

/// A transfer came, went or got further
pub fn transfers_moved(s: &mut State) {
    s.sftp.tray.measure(&s.sessions.transfers, Instant::now());
}

/// A transfer ended: read its folder again if a pane shows it
pub fn transfer_over(s: &mut State, id: u32, ok: bool) {
    if ok {
        tray::dismiss_later(s, id);
    }
    let Some(Landing { side, session, dir }) = s.sftp.landings.remove(&id) else { return };
    let p = &s.sftp.panes[side];
    if !ok || p.session != session || !p.paths().same(&p.path, &dir) {
        return;
    }
    // Several often end one right after the other
    let due = s.sftp.next_token();
    s.sftp.refresh_due[side] = due;
    s.be.after(Duration::from_millis(250), move |s, _| {
        if s.sftp.refresh_due[side] == due {
            pane::refresh(s, side);
        }
    });
}

// ---- dragging ----

/// What letting go over a pane would do, in words
struct Zone {
    folder: Option<String>,
    label: String,
    ok: bool,
}

fn zone(s: &State, side: Side) -> Option<Zone> {
    let on = |spot: &Option<Spot>| spot.as_ref().filter(|h| h.side == side).map(|h| h.folder.clone());
    let to = &s.sftp.panes[side];
    if let Some(d) = &s.sftp.drag
        && let Some(folder) = on(&s.sftp.hover)
    {
        let from = &s.sftp.panes[d.from];
        let (label, ok) = describe(Some((d.from, from)), side, to, folder.as_deref());
        return Some(Zone { folder, label, ok });
    }
    let folder = on(&s.sftp.os_hover)?;
    let (label, ok) = describe(None, side, to, folder.as_deref());
    Some(Zone { folder, label, ok })
}

/// `from`: None for files from outside the app
fn describe(from: Option<(Side, &Pane)>, side: Side, to: &Pane, folder: Option<&str>) -> (String, bool) {
    let place = folder.unwrap_or(to.folder());
    match from {
        _ if !to.ready() => ("Open a location here first".into(), false),
        Some((_, from)) if !from.local() => {
            let label = if to.local() {
                format!("Download to {place}")
            } else if from.session == to.session {
                format!("Move to {place}")
            } else {
                format!("Copy to {} · {place}", to.host_label)
            };
            (label, true)
        }
        _ if !to.local() => (format!("Upload to {} · {place}", to.host_label), true),
        Some((from, _)) if from == side && folder.is_some() => (format!("Move into {place}"), true),
        Some(_) => ("Copying between local folders isn’t supported".into(), false),
        None => ("Drop on a server to upload".into(), false),
    }
}

/// The pointer came to `spot` with files, or left it. The next one may have
/// been entered before this one is left.
fn hovering(at: &mut Option<Spot>, spot: &Spot, on: bool, tx: &mut Tx) {
    let here = at.as_ref() == Some(spot);
    if on == here {
        // Moved within it: nothing to draw anew
        return tx.live_only();
    }
    if on || here {
        *at = on.then(|| spot.clone());
        tx.animated();
    }
}

fn drag_ended(s: &mut State, tx: &mut Tx) {
    s.sftp.drag = None;
    s.sftp.hover = None;
    tx.animated();
}

fn dropped(s: &mut State, dragged: &Dragged, spot: &Spot, tx: &mut Tx) {
    tx.animated();
    match zone(s, spot.side) {
        Some(zone) if !zone.ok => s.info(zone.label),
        _ => transfer(s, dragged.from, &dragged.names, spot.clone(), tx),
    }
}

fn dropped_files(s: &mut State, paths: &[PathBuf], spot: &Spot, tx: &mut Tx) {
    tx.animated();
    s.sftp.os_hover = None;
    let p = &s.sftp.panes[spot.side];
    if p.local() || p.session.is_none() {
        return s.info("Drop files or folders on a server pane to upload them");
    }
    upload(s, paths, spot.clone(), tx);
}

/// Files from another app can be dropped anywhere in the window while the page
/// is open: beside the lists of files they go to the right pane
pub fn takes_files(window: El) -> El {
    window.on_drop_files(|s: &mut State, paths, tx: &mut Tx| {
        dropped_files(s, paths, &Spot { side: 1, folder: None }, tx);
    })
}

/// What hangs at the pointer: a stack when it carries several files
fn ghost(s: &State) -> El {
    let t = s.theme();
    let names = s.sftp.drag.as_ref().map_or(&[][..], |d| &d.names);
    let (icon, label) = match names {
        [one] => (&icons::FILE, one.clone()),
        many => (&icons::FILES, format!("{} items", many.len())),
    };
    let mut card = row()
        .absolute(14.0, 12.0)
        .items_center()
        .gap(7.0)
        .max_w(260.0)
        .px(11.0)
        .py(6.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .border(1.0, t.border_strong)
        .border_layout()
        .child(lucide(icon, 13.0, 1.6).color(t.accent))
        .child(pv(s, &label, SM.w(500.0), t.text_1));
    if names.len() > 1 {
        // A second card behind
        let behind = |spread, color| Shadow { x: 4.0, y: 4.0, blur: 0.0, spread, color, inset: false };
        card = card.box_shadow(behind(0.0, t.border_strong)).box_shadow(behind(-1.0, t.bg_surface_2));
    }
    // Next to nothing, so that the card keeps its place beside the pointer
    // wherever the row was grabbed
    el().size(0.01, 0.01).child(card.elevation(t.shadow_pop))
}

/// The page over the sample data: this computer's files on the left, and a
/// host's on the right if one is connected
#[cfg(feature = "fixtures")]
pub fn sample(s: &mut State, host: Option<i64>, tx: &mut Tx) {
    use crate::fixtures::{all, command};
    let places = command::<Vec<HashMap<String, String>>>("local_places");
    let places = places.into_iter().map(|p| (p["label"].clone(), p["path"].clone())).collect();
    s.sftp.roots = Roots { loaded: true, drives: command("local_drives"), places };
    s.sftp.request = host;
    s.open_view(crate::state::View::Sftp);
    answer(s, 0, Ok(command("local_list")), tx);
    if host.is_some() {
        let home = all()["commands"]["sftp_home"].as_str().unwrap_or_default().to_string();
        pane::home_found(s, 1, s.sftp.panes[1].token, home);
        answer(s, 1, Ok(command("sftp_list")), tx);
    }
}

/// What the core would say to a pane that reads a folder
#[cfg(feature = "fixtures")]
fn answer(s: &mut State, side: Side, files: Result<Vec<FileEntry>, String>, tx: &mut Tx) {
    pane::arrived(s, side, s.sftp.panes[side].token, files, tx);
}

// ---- on screen ----

/// How much of the width the left pane can have
const SPLIT: RangeInclusive<f32> = 0.25..=0.75;

fn split(s: &State) -> f32 {
    let saved = || s.prefs.get("sftp.split").and_then(|v| v.parse().ok()).filter(|v| *v > 0.0);
    s.sftp.split.or_else(saved).unwrap_or(0.5)
}
fn set_split(s: &mut State, to: f32) {
    s.sftp.split = Some(to.clamp(*SPLIT.start(), *SPLIT.end()));
}
fn save_split(s: &mut State) {
    s.prefs.set("sftp.split", format!("{:.3}", split(s)));
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let (w, _) = cx.window_size();
    let rail = if s.ui.rail_collapsed { RAIL_COLLAPSED } else { RAIL };
    let both = w - rail - 1.0;
    let left = both * split(s);
    if s.sftp.drag.is_some() {
        cx.press_cursor(Cursor::Grabbing);
    }
    row()
        .w_full()
        .h_full()
        .items_stretch()
        .child(pane_view::view(s, cx, 0, left))
        .child(el().w(1.0).h_full().fill(t.border))
        .child(pane_view::view(s, cx, 1, both - left))
        .child(divider(s, rail, left, both + 1.0).paint_order(1))
        .children(tray::view(s, cx).map(|tray| tray.paint_order(2)))
}

/// The line between the panes, with room beside it to grab it: `left` points
/// into a page that is `width` wide and starts at `x`
fn divider(s: &State, x: f32, left: f32, width: f32) -> El {
    const GRAB: f32 = 4.0;
    let zero = Some(0.0);
    let line = el().pin(Some(GRAB - 1.0), zero, None, zero).w(3.0).fill(s.theme().accent);
    let line = if s.sftp.resizing { line.opacity(0.7) } else { line.group_opacity(0.0, 0.7).group_motion(HOVER, HOVER) };
    el().key("divider")
        .pin(Some(left - GRAB), zero, None, zero)
        .w(2.0 * GRAB + 1.0)
        .hover_group()
        .cursor(Cursor::ResizeColumn)
        .role("separator")
        .label("Resize panes")
        .range_value((split(s) * 100.0).round().into(), 25.0, 75.0)
        .help("Drag to resize · double-click to center")
        .focusable(true)
        .on_key(|s: &mut State, e: &KeyEvent, _: &mut Tx| {
            let now = split(s);
            match e.key {
                Key::Left => set_split(s, now - 0.02),
                Key::Right => set_split(s, now + 0.02),
                Key::Home | Key::Enter => set_split(s, 0.5),
                _ => return false,
            }
            save_split(s);
            true
        })
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| {
            s.sftp.resizing = d.phase != Phase::Up;
            match d.phase {
                Phase::Down => {}
                Phase::Move => set_split(s, (d.window[0] - x) / width),
                Phase::Up => {
                    if d.clicks == 2 {
                        set_split(s, 0.5);
                    }
                    save_split(s);
                }
            }
        })
        .child(line)
}
