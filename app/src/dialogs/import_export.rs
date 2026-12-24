//! `ImportDialog` and `ExportDialog`: hosts from `~/.ssh/config` or an export
//! file, and an export file of one's own.

use crate::icons::{self, Lucide};
use crate::logic::host_form::file_name;
use crate::logic::plural;
use crate::state::{State, ToastKind, act};
use crate::theme::{BASE, R_LG, R_MD, SM, StyleExt, Theme, XS};
use crate::ui::form::{check, check_with};
use crate::ui::modal::{Modal, actions};
use crate::ui::page::section_label;
use crate::ui::{Btn, HOVER, InkExt, Tone, badge, btn, btn_icon, button, enabled, lucide, scroll, spinner};
use liteterm_core::commands::import::{self, FileImportPreview};
use liteterm_core::import::{ImportPreview, ImportResult, ParsedHost};
use rune::{Align, Color, Cx, El, FileDialogOptions, Key, KeyEvent, Span, Tx, col, el, rich, row, text};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// The hosts found in a source, and which of them to bring in
pub struct Found {
    hosts: Vec<ParsedHost>,
    /// By [`Found::id`]
    ticked: HashSet<String>,
}
impl Found {
    fn id(h: &ParsedHost) -> String {
        format!("{}|{}|{}", h.alias, h.hostname, h.port)
    }
    /// Hosts already saved start unticked: importing them again would make
    /// second copies
    fn new(hosts: Vec<ParsedHost>) -> Found {
        let ticked = hosts.iter().filter(|h| !h.exists).map(Found::id).collect();
        Found { hosts, ticked }
    }
    fn chosen(&self) -> impl Iterator<Item = &ParsedHost> {
        self.hosts.iter().filter(|h| self.ticked.contains(&Found::id(h)))
    }
    /// How many of them are new
    fn fresh(&self) -> usize {
        self.chosen().filter(|h| !h.exists).count()
    }
    fn passwords(&self) -> usize {
        self.chosen().filter(|h| h.password.as_ref().is_some_and(|p| !p.is_empty())).count()
    }
    /// In the order the groups first appear
    fn grouped(&self) -> Vec<(&str, Vec<&ParsedHost>)> {
        let mut groups: Vec<(&str, Vec<&ParsedHost>)> = vec![];
        for h in &self.hosts {
            let name = h.group.as_deref().unwrap_or("Ungrouped");
            match groups.iter_mut().find(|(g, _)| *g == name) {
                Some((_, hosts)) => hosts.push(h),
                None => groups.push((name, vec![h])),
            }
        }
        groups
    }
}

/// `~/.ssh/config`. Loading holds which reading it is, so that a late answer
/// to an earlier one isn't taken for it.
enum Config {
    Loading(u64),
    Failed(String),
    Missing,
    Read { found: Found, known_hosts: usize },
}

/// An export of Termius or LiteTerm, or a copy of an ssh config
enum File {
    None,
    Loading(u64),
    Failed(String),
    Read { found: Found, name: String, format: &'static str },
}

pub struct Import {
    /// The "File" side is up
    from_file: bool,
    config: Config,
    /// Trust the host keys in `known_hosts` as well
    trust_known: bool,
    file: File,
    save_passwords: bool,
    /// A file is held over the window
    dragging: bool,
    /// Under way: a second press must not import twice
    importing: bool,
}

impl Import {
    pub fn config_read(&mut self, result: Result<ImportPreview, String>) {
        self.config = match result {
            Err(e) => Config::Failed(e),
            Ok(p) if !p.config_found => Config::Missing,
            Ok(p) => Config::Read { found: Found::new(p.hosts), known_hosts: p.known_host_count },
        };
    }
    pub fn file_read(&mut self, name: String, result: Result<FileImportPreview, String>) {
        self.file = match result {
            Ok(p) => File::Read { found: Found::new(p.hosts), name, format: p.format },
            Err(e) => File::Failed(e),
        };
    }
}

/// What was unticked in the import dialog: it stays so until the app closes
#[derive(Default)]
pub struct Skips {
    known: bool,
    passwords: bool,
}

pub struct Export {
    passwords: bool,
    busy: bool,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl State {
    pub fn open_import(&mut self, tx: &mut Tx) {
        tx.animated();
        self.dialogs.import = Some(Import {
            from_file: false,
            config: Config::Missing,
            trust_known: !self.dialogs.import_skips.known,
            file: File::None,
            save_passwords: !self.dialogs.import_skips.passwords,
            dragging: false,
            importing: false,
        });
        read_config(self, tx);
    }

    /// Files from another app are held over the window, or no longer
    pub fn files_dragged(&mut self, over: bool, _: &mut Tx) {
        if let Some(d) = &mut self.dialogs.import {
            d.dragging = over && d.from_file;
        }
    }

    pub fn open_export(&mut self, tx: &mut Tx) {
        tx.animated();
        self.dialogs.export = Some(Export { passwords: false, busy: false });
    }
}

fn close_import(s: &mut State, tx: &mut Tx) {
    tx.animated();
    if let Some(d) = &s.dialogs.import {
        s.dialogs.import_skips = Skips { known: !d.trust_known, passwords: !d.save_passwords };
    }
    s.dialogs.import = None;
    crate::views::known::refresh(s);
}

fn close_export(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.export = None;
}

/// Change the open import dialog
fn set(change: impl Fn(&mut Import) + 'static) -> impl Fn(&mut State, &mut Tx) {
    move |s, _| {
        if let Some(d) = &mut s.dialogs.import {
            change(d);
        }
    }
}

// ---- importing ----

fn read_config(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.import else { return };
    let id = next_id();
    d.from_file = false;
    d.config = Config::Loading(id);
    s.db(|c| import::import_ssh_preview(&c.db), move |s, result, _| {
        let Some(d) = &mut s.dialogs.import else { return };
        if !matches!(d.config, Config::Loading(i) if i == id) {
            return;
        }
        d.config_read(result);
    });
}

fn choose_file(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Choose a host export".into(), ..FileDialogOptions::new() }
        .filter("Host exports", &["json", "txt"])
        .filter("All files", &["*"]);
    tx.open_file(options, |s: &mut State, result, _| match result {
        Ok(Some(path)) => read_file(s, path),
        Ok(None) => {}
        Err(e) => s.error(format!("Could not open the file picker: {e}")),
    });
}

fn read_file(s: &mut State, path: PathBuf) {
    let Some(d) = &mut s.dialogs.import else { return };
    let path = path.to_string_lossy().into_owned();
    let name = file_name(&path).to_string();
    // A second file dropped before the first was read takes its place
    let id = next_id();
    d.from_file = true;
    d.file = File::Loading(id);
    s.db(move |c| import::import_file_preview(&c.db, path), move |s, result, _| {
        let Some(d) = &mut s.dialogs.import else { return };
        if !matches!(d.file, File::Loading(i) if i == id) {
            return;
        }
        d.file_read(name, result);
    });
}

fn import_config(s: &mut State, _: &mut Tx) {
    let Some(d) = s.dialogs.import.as_mut().filter(|d| !d.importing) else { return };
    let Config::Read { found, .. } = &d.config else { return };
    let hosts: Vec<ParsedHost> = found.chosen().cloned().collect();
    let known = d.trust_known;
    if hosts.is_empty() && !known {
        return;
    }
    d.importing = true;
    s.db(move |c| import::import_ssh_apply(&c.db, hosts, known), |s, result, tx| {
        imported(s, result, |r| {
            let hosts = plural(r.host_ids.len(), "host");
            format!("Imported {hosts} and {} known host keys", r.known_imported)
        }, tx);
    });
}

fn import_file(s: &mut State, _: &mut Tx) {
    let Some(d) = s.dialogs.import.as_mut().filter(|d| !d.importing) else { return };
    let File::Read { found, .. } = &d.file else { return };
    let hosts: Vec<ParsedHost> = found.chosen().cloned().collect();
    if hosts.is_empty() {
        return;
    }
    let keys = hosts.iter().any(|h| h.key_pem.as_ref().is_some_and(|k| !k.is_empty()));
    let save_passwords = d.save_passwords;
    d.importing = true;
    s.db(move |c| import::import_file_apply(&c.db, hosts, save_passwords), move |s, result, tx| {
        imported(s, result, |r| {
            let note = if keys { " · keys saved to ~/.ssh/liteterm-keys" } else { "" };
            format!("Imported {}{note}", plural(r.host_ids.len(), "host"))
        }, tx);
    });
}

fn imported(
    s: &mut State,
    result: Result<ImportResult, String>,
    say: impl FnOnce(&ImportResult) -> String,
    tx: &mut Tx,
) {
    tx.animated();
    let done = match result {
        Ok(done) => done,
        Err(e) => {
            if let Some(d) = &mut s.dialogs.import {
                d.importing = false;
            }
            return s.error(format!("Import failed: {e}"));
        }
    };
    close_import(s, tx);
    s.load_hosts();
    let said = say(&done);
    let undo = act(move |s, _| {
        for &id in &done.host_ids {
            s.remove_host(id, |_, _, _| {});
        }
    });
    s.toast_with(ToastKind::Success, said, Some(("Undo", undo)), 8000);
}

// ---- exporting ----

fn export(s: &mut State, tx: &mut Tx) {
    let Some(d) = s.dialogs.export.as_mut().filter(|d| !d.busy) else { return };
    d.busy = true;
    let passwords = d.passwords;
    let options = FileDialogOptions {
        title: "Export hosts".into(),
        file_name: Some("liteterm-hosts.json".into()),
        ..FileDialogOptions::new()
    };
    tx.save_file(options, move |s: &mut State, result, _| {
        let path = match result {
            Ok(Some(path)) => path.to_string_lossy().into_owned(),
            other => {
                exporting(s, false);
                if let Err(e) = other {
                    s.error(format!("Export failed: {e}"));
                }
                return;
            }
        };
        s.db(move |c| import::export_hosts(&c.db, path, passwords), |s, result, tx| {
            tx.animated();
            exporting(s, false);
            match result {
                Ok(done) => {
                    s.dialogs.export = None;
                    s.ok(format!("Exported {} hosts to {}", done.host_count, file_name(&done.path)));
                }
                Err(e) => s.error(format!("Export failed: {e}")),
            }
        });
    });
}

fn exporting(s: &mut State, on: bool) {
    if let Some(d) = &mut s.dialogs.export {
        d.busy = on;
    }
}

// ---- drawing ----

pub fn view(s: &State, cx: &mut Cx<State>) -> Vec<El> {
    let mut out = vec![];
    if let Some(d) = &s.dialogs.import {
        out.push(import_view(s, cx, d));
        if d.dragging {
            out.push(drop_catcher());
        }
    }
    if let Some(d) = &s.dialogs.export {
        out.push(export_view(s, cx, d));
    }
    out
}

/// A file may be dropped anywhere on the window, not just on the dialog: this
/// lies over everything for as long as one is held there
fn drop_catcher() -> El {
    el().key("import-drop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .hit()
        .modal_exempt(true)
        .on_drop_files(|s: &mut State, files: &[PathBuf], _: &mut Tx| {
            if let Some(d) = &mut s.dialogs.import {
                d.dragging = false;
            }
            if let Some(path) = files.first() {
                read_file(s, path.clone());
            }
        })
}

fn import_view(s: &State, cx: &mut Cx<State>, d: &Import) -> El {
    let t = s.theme();
    let sources = row()
        .w_full()
        .gap(2.0)
        .padding(3.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .role("tablist")
        .label("Import source")
        .child(source(t, &icons::TERMINAL, "SSH config", !d.from_file, |d| d.from_file = false))
        .child(source(t, &icons::FILE_JSON, "File", d.from_file, |d| d.from_file = true));
    let pane = if d.from_file { file_pane(t, d) } else { config_pane(t, d) };
    let source = if d.from_file { "file" } else { "config" };
    let pane = pane.into_iter().enumerate().map(|(i, e)| e.key(format!("{source}-{i}")));
    let body = col().w_full().gap(12.0).min_h(220.0).child(sources.key("sources")).children(pane);
    Modal::new("import", "Import hosts", 560.0).view(s, cx, close_import, body)
}

fn source(t: &Theme, icon: &'static Lucide, label: &'static str, on: bool, pick: fn(&mut Import)) -> El {
    let ink = if on { (t.text_1, t.text_1) } else { (t.text_3, t.text_2) };
    row()
        .grow(1.0)
        .items_center()
        .justify_center()
        .gap(6.0)
        .px(10.0)
        .py(6.0)
        .radius(R_MD - 3.0)
        .fill(if on { t.bg_surface_3 } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("tab")
        .label(label)
        .checked(on)
        .focusable(true)
        .on_press(set(pick))
        .child(lucide(icon, 13.0, 1.5).ink(ink))
        .child(text(label).font(BASE.w(500.0)).ink(ink))
}

fn state_box() -> El {
    col().w_full().items_center().justify_center().gap(12.0).px(16.0).py(32.0)
}

fn note(t: &Theme, content: &'static str) -> El {
    state_box().child(text(content).font(BASE).color(t.text_2))
}

fn failure(t: &Theme, e: &str) -> El {
    text(e.to_string()).font(XS.mono()).color(t.danger).align(Align::Center).wrap_anywhere().selectable(true)
}

fn config_pane(t: &Theme, d: &Import) -> Vec<El> {
    let (found, known) = match &d.config {
        Config::Loading(_) => return vec![state_box().child(spinner(t, false))],
        Config::Failed(e) => {
            let retry = button(t, Btn::Secondary, None, "Retry").on_press(read_config);
            return vec![state_box().child(failure(t, e)).child(retry)];
        }
        Config::Missing => return vec![no_config(t)],
        Config::Read { found, .. } if found.hosts.is_empty() => {
            return vec![note(t, "No hosts found in your config.")];
        }
        Config::Read { found, known_hosts } => (found, *known_hosts),
    };
    let keys = format!("Trust {} from", plural(known, "host key"));
    let (file, note) = ("known_hosts", "(skips the first-connect prompt)");
    let trust = format!("{keys} {file} {note}");
    let words = row()
        .shrink()
        .items_center()
        .gap(7.0)
        .child(text(keys).font(SM).color(t.text_2).shrink().wrap())
        .child(text(file).font(XS.mono()).color(t.text_2))
        .child(text(note).font(SM).color(t.text_2).shrink().wrap());
    let fresh = found.fresh();
    let none = found.chosen().next().is_none();
    let label = match fresh {
        0 if none && d.trust_known => "Import known hosts only".to_string(),
        0 => "Import".into(),
        n => format!("Import {}", plural(n, "host")),
    };
    vec![
        host_list(t, "import-config", found, |d| match &mut d.config {
            Config::Read { found, .. } => Some(found),
            _ => None,
        }),
        check_with(t, d.trust_known, true, trust, words)
            .w_full()
            .padding(4.0)
            .on_press(set(|d| d.trust_known = !d.trust_known)),
        footer(t, label, fresh > 0 || d.trust_known, import_config),
    ]
}

fn footer(t: &Theme, label: String, on: bool, go: fn(&mut State, &mut Tx)) -> El {
    actions([
        button(t, Btn::Ghost, None, "Cancel").on_press(close_import),
        enabled(button(t, Btn::Primary, None, label), on).on_press(go),
    ])
    .pt(4.0)
}

fn no_config(t: &Theme) -> El {
    let parts = [
        ("No SSH config found at ", 0),
        ("~/.ssh/config", 1),
        (".\nCreate one (or connect with ", 0),
        ("ssh", 1),
        (" once) and come back — or switch to ", 0),
        ("File", 2),
        (" to import an export from Termius or LiteTerm.", 0),
    ];
    let (mut all, mut spans) = (String::new(), vec![]);
    for (part, kind) in parts {
        let span = Span::new(all.len(), all.len() + part.len());
        all.push_str(part);
        match kind {
            1 => spans.push(span.mono()),
            2 => spans.push(span.bold()),
            _ => {}
        }
    }
    state_box()
        .child(lucide(&icons::FILE_WARNING, 20.0, 1.5).color(t.text_2))
        .child(rich(all, spans).font(BASE).color(t.text_2).wrap().align(Align::Center))
}

fn file_pane(t: &Theme, d: &Import) -> Vec<El> {
    let (found, name, format) = match &d.file {
        File::None => return vec![dropzone(t, d.dragging)],
        File::Loading(_) => return vec![state_box().child(spinner(t, false))],
        File::Failed(e) => {
            return vec![
                state_box()
                    .child(lucide(&icons::FILE_WARNING, 20.0, 1.5).color(t.text_2))
                    .child(failure(t, e))
                    .child(button(t, Btn::Secondary, None, "Choose another file").on_press(other_file())),
            ];
        }
        File::Read { found, name, format } => (found, name, *format),
    };
    let format = match format {
        "termius" => "Termius export",
        "liteterm" => "LiteTerm export",
        "ssh-config" => "SSH config",
        _ => "File",
    };
    let about = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(badge(t, Tone::Neutral, format))
        .child(text(name.clone()).font(XS.mono()).color(t.text_3).grow(1.0).min_w(0.0).truncate_head())
        .child(btn_icon(t, &icons::ROTATE_CCW, 14.0, 1.5, "Choose another file").on_press(other_file()));
    if found.hosts.is_empty() {
        return vec![about, note(t, "No hosts found in this file.")];
    }
    let fresh = found.fresh();
    let label = if fresh > 0 { format!("Import {}", plural(fresh, "host")) } else { "Import".into() };
    let mut out = vec![
        about,
        host_list(t, "import-file", found, |d| match &mut d.file {
            File::Read { found, .. } => Some(found),
            _ => None,
        }),
    ];
    let passwords = found.passwords();
    if passwords > 0 {
        let save = format!("Save {} from the file to your OS keychain", plural(passwords, "password"));
        out.push(
            check(t, d.save_passwords, save)
                .w_full()
                .padding(4.0)
                .on_press(set(|d| d.save_passwords = !d.save_passwords)),
        );
    }
    out.push(footer(t, label, fresh > 0, import_file));
    out
}

fn other_file() -> impl Fn(&mut State, &mut Tx) {
    set(|d| d.file = File::None)
}

fn dropzone(t: &Theme, dragging: bool) -> El {
    let ink = if dragging { (t.text_2, t.text_2) } else { (t.text_3, t.text_2) };
    let title = if dragging { "Drop to import" } else { "Drop a host export here" };
    col()
        .w_full()
        .items_center()
        .gap(6.0)
        .px(16.0)
        .py(32.0)
        .radius(R_LG)
        .fill(if dragging { t.accent_bg } else { Color::TRANSPARENT })
        .border(1.5, if dragging { t.border_focus } else { t.border_strong })
        .border_layout()
        .border_dash(3.0, 1.5)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label("Choose or drop a host export file")
        .focusable(true)
        .on_press(choose_file)
        .on_key(|s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            let enter = e.key == Key::Enter;
            if enter {
                choose_file(s, tx);
            }
            enter
        })
        .child(lucide(&icons::FILE_UP, 22.0, 1.5).ink(ink))
        .child(text(title).font(BASE.w(500.0)).color(t.text_1).mt(4.0))
        .child(text("Termius or LiteTerm JSON · SSH config file").font(XS).ink(ink).mb(6.0))
        .child(button(t, Btn::Secondary, None, "Choose file").on_press(choose_file))
}

/// The hosts by group, each with its tick
fn host_list(t: &Theme, key: &str, found: &Found, get: fn(&mut Import) -> Option<&mut Found>) -> El {
    let groups = found.grouped().into_iter().map(|(name, hosts)| {
        let label = row()
            .w_full()
            .items_center()
            .gap(5.0)
            .px(4.0)
            .pb(4.0)
            .child(lucide(&icons::FOLDER_OPEN, 12.0, 1.5).color(t.text_3))
            .child(section_label(t, name));
        let rows = hosts.into_iter().map(|h| {
            let id = Found::id(h);
            host_row(t, h, found.ticked.contains(&id)).on_press(set(move |d| {
                if let Some(found) = get(d)
                    && !found.ticked.remove(&id)
                {
                    found.ticked.insert(id.clone());
                }
            }))
        });
        col().w_full().child(label).children(rows)
    });
    scroll(t, key, col().w_full().max_h(320.0).gap(12.0).pr(2.0).children(groups))
}

fn host_row(t: &Theme, h: &ParsedHost, on: bool) -> El {
    let mut name =
        row().items_center().gap(6.0).child(text(h.alias.clone()).font(BASE.w(500.0)).color(t.text_1).shrink().wrap());
    if h.exists {
        name = name.child(badge(t, Tone::Neutral, "saved"));
    }
    let mut address = h.user.as_ref().filter(|u| !u.is_empty()).map(|u| format!("{u}@")).unwrap_or_default();
    address.push_str(&h.hostname);
    if h.port != 22 {
        address.push_str(&format!(":{}", h.port));
    }
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(name)
        .child(text(address).font(XS.mono()).color(t.text_3).wrap_anywhere());
    let filled = |v: &Option<String>| v.as_ref().is_some_and(|v| !v.is_empty());
    let mark = |icon, help: &str| lucide(icon, 12.0, 1.5).color(t.text_4).help(help.to_string());
    let mut marks = vec![];
    if filled(&h.key_pem) {
        marks.push(mark(&icons::KEY_ROUND, "Private key embedded — saved to ~/.ssh/liteterm-keys"));
    } else if filled(&h.identity_file) {
        marks.push(mark(&icons::KEY_ROUND, "Uses this private key"));
    }
    if filled(&h.password) {
        marks.push(mark(&icons::LOCK, "Includes a saved password"));
    }
    let mut b = check_with(t, on, true, h.alias.clone(), words)
        .w_full()
        .gap(10.0)
        .px(8.0)
        .py(6.0)
        .radius(R_MD)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_motion(HOVER, HOVER);
    if !marks.is_empty() {
        b = b.child(row().items_center().gap(5.0).children(marks));
    }
    b
}

fn export_view(s: &State, cx: &mut Cx<State>, d: &Export) -> El {
    let t = s.theme();
    let hosts = plural(s.data.hosts.len(), "host");
    let groups = plural(s.data.groups.len(), "group");
    let summary =
        format!("Exports {hosts} across {groups} as a LiteTerm JSON file you can import on another machine.");
    let strong = Span::new(8, 8 + hosts.len()).bold().color(t.text_1);
    let mut body =
        col().w_full().gap(12.0).child(rich(summary, vec![strong]).font(BASE).color(t.text_2).wrap());

    let passwords = s.data.hosts.iter().filter(|h| h.has_password).count();
    if passwords > 0 {
        let ink = if d.passwords { t.danger } else { t.text_3 };
        let words = if d.passwords {
            "Passwords are written to the file in plain text — share it carefully."
        } else {
            "Without this, passwords stay only in your OS keychain."
        };
        let include = format!("Include {}", plural(passwords, "saved password"));
        body = body.child(
            col()
                .w_full()
                .gap(4.0)
                .padding(8.0)
                .radius(R_MD)
                .fill(if d.passwords { t.danger_bg } else { Color::TRANSPARENT })
                .border(1.0, t.border)
                .border_layout()
                .child(check(t, d.passwords, include).w_full().on_press(|s: &mut State, tx: &mut Tx| {
                    tx.animated();
                    if let Some(d) = &mut s.dialogs.export {
                        d.passwords = !d.passwords;
                    }
                }))
                .child(aside(&icons::SHIELD_ALERT, words.into(), ink).pl(21.0)),
        );
    }
    let keys = s.data.hosts.iter().filter(|h| h.auth_method == "key").count();
    if keys > 0 {
        let words = format!(
            "{} — key files are referenced by path, not copied into the export.",
            plural(keys, "key-based host")
        );
        body = body.child(aside(&icons::KEY_ROUND, words, t.text_3));
    }
    let lead = if d.busy {
        spinner(t, false)
    } else {
        lucide(&icons::FILE_DOWN, 14.0, 1.5).ink(Btn::Primary.ink(t))
    };
    let go = btn(t, Btn::Primary)
        .label("Export")
        .child(lead)
        .child(text("Export").font(crate::ui::BTN_FONT).ink(Btn::Primary.ink(t)));
    let body = body.child(
        actions([
            enabled(button(t, Btn::Ghost, None, "Cancel"), !d.busy).on_press(close_export),
            enabled(go, !d.busy && !s.data.hosts.is_empty()).on_press(export),
        ])
        .pt(4.0),
    );
    Modal::new("export", "Export hosts", 460.0).view(s, cx, close_export, body)
}

/// A small icon and what it says
fn aside(icon: &'static Lucide, words: String, ink: Color) -> El {
    row()
        .w_full()
        .items_start()
        .gap(6.0)
        .child(lucide(icon, 12.0, 1.5).color(ink))
        .child(text(words).font(XS).color(ink).wrap().shrink())
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;

    fn host(alias: &str, group: Option<&str>, exists: bool, password: bool) -> ParsedHost {
        ParsedHost {
            alias: alias.into(),
            hostname: format!("{alias}.example.com"),
            group: group.map(Into::into),
            exists,
            password: password.then(|| "x".into()),
            ..Default::default()
        }
    }
    fn hosts() -> Vec<ParsedHost> {
        vec![host("mail", Some("Office"), false, true), host("nas", None, true, false), host("vpn", Some("Office"), false, false)]
    }
    fn import(ui: &Ui) -> &Import {
        ui.s().dialogs.import.as_ref().expect("the dialog is open")
    }

    #[test]
    fn saved_hosts_wait_to_be_ticked() {
        let mut ui = Ui::new(|s| {
            s.open_import(&mut Tx::default());
            let read = ImportPreview { config_found: true, hosts: hosts(), known_host_count: 1 };
            s.dialogs.import.as_mut().expect("open").config_read(Ok(read));
        });
        assert!(ui.sees("Trust 1 host key from known_hosts") && ui.sees("UNGROUPED") && ui.sees("Import 2 hosts"));
        ui.click("mail");
        assert!(ui.sees("Import 1 host"));
        ui.click("vpn");
        assert!(ui.sees("Import known hosts only"));
        ui.click("Trust 1 host key from known_hosts (skips the first-connect prompt)");
        ui.click("Import");
        assert!(!import(&ui).importing);
        ui.click("vpn");
        ui.click("Import 1 host");
        assert!(import(&ui).importing);
    }

    #[test]
    fn a_file_is_chosen_or_dropped_anywhere() {
        let mut ui = Ui::new(|s| s.open_import(&mut Tx::default()));
        // The other side has no use for a file
        ui.0.update(|s, tx| s.files_dragged(true, tx));
        assert!(!import(&ui).dragging);
        ui.click("File");
        ui.click("Choose file");
        assert!(ui.0.file_dialog().is_some());
        let _ = ui.0.resolve_file_dialog(Some("/tmp/hosts.json".into()));
        ui.settle();
        let File::Loading(first) = import(&ui).file else { panic!("nothing is being read") };
        ui.0.update(|s, tx| s.files_dragged(true, tx));
        ui.settle();
        ui.0.drop_files(vec!["/tmp/other.json".into()], Some((5.0, 5.0)));
        ui.settle();
        assert!(matches!(import(&ui).file, File::Loading(second) if second != first));

        ui.0.update(|s, _| {
            let read = FileImportPreview { format: "liteterm", hosts: hosts() };
            s.dialogs.import.as_mut().expect("open").file_read("other.json".into(), Ok(read));
        });
        ui.settle();
        assert!(ui.sees("LiteTerm export") && ui.sees("Save 1 password from the file to your OS keychain"));
        // No password among what is left to import
        ui.click("mail");
        assert!(!ui.sees("to your OS keychain") && ui.sees("Import 1 host"));
    }

    #[test]
    fn an_import_can_be_undone() {
        let mut ui = Ui::new(|s| s.open_import(&mut Tx::default()));
        ui.0.update(|s, tx| imported(s, Err("disk full".into()), |_| String::new(), tx));
        assert!(ui.s().dialogs.import.is_some());
        assert_eq!(ui.s().ui.toasts[0].message, "Import failed: disk full");
        ui.0.update(|s, tx| {
            imported(s, Ok(ImportResult { host_ids: vec![1], known_imported: 0 }), |r| plural(r.host_ids.len(), "host"), tx);
        });
        assert!(ui.s().dialogs.import.is_none());
        assert!(ui.s().ui.toasts[1].action.is_some());
    }

    #[test]
    fn an_export_warns_of_passwords_and_waits_for_a_place() {
        let mut ui = Ui::new(|s| s.open_export(&mut Tx::default()));
        assert!(ui.sees("Without this, passwords stay only in your OS keychain."));
        ui.click("Include 2 saved passwords");
        assert!(ui.sees("in plain text — share it carefully."));
        ui.click("Export");
        assert!(ui.s().dialogs.export.as_ref().is_some_and(|d| d.busy));
        let _ = ui.0.resolve_file_dialog(None);
        ui.settle();
        assert!(ui.s().dialogs.export.as_ref().is_some_and(|d| !d.busy));
    }

    #[test]
    fn enter_presses_only_what_tab_has_reached() {
        let mut ui = Ui::new(|s| s.open_export(&mut Tx::default()));
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.export.is_some());
        // The X comes first
        ui.key(Key::Tab);
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.export.is_none());
    }
}
