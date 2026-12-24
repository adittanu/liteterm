//! `CommandPalette`: find and do anything. Opened a hundred times a day, so
//! it comes and goes at once, and all of it works from the keyboard.

use crate::dialogs::host::NewHost;
use crate::icons::{self, Lucide};
use crate::logic::by_name;
use crate::logic::fuzzy::{fuzzy, highlight};
use crate::logic::hosts::{host_target, is_ssh, suggest_hosts};
use crate::logic::platform::{LOCAL_SHELL_NAME, THIS_COMPUTER_LOWER};
use crate::logic::shortcuts::{combo_for, combo_parts, key_label, view_shortcut};
use crate::logic::target::{From, SmartTarget, target_display};
use crate::sessions::{Connect, Dir, Kind, Status, Tab};
use crate::smart::{Reason, Smart};
use crate::state::{State, View};
use crate::theme::{Layer, MD, SM, StyleExt, Theme, XS, fade};
use crate::ui::avatar::planet;
use crate::ui::{herdr_logo, lucide, pv, scroll, shadowed};
use crate::views::hosts::Live;
use liteterm_core::store::models::Host;
use rune::{
    Align, BackdropBlur, Color, Cursor, Cx, El, Key, KeyEvent, PointerPress, Span, TextEdit, TextStyle, Tx, col, el, rich, row,
    text, text_input,
};

pub struct Palette {
    query: TextEdit,
    active: usize,
}

/// What the palette reads as a server's address. Kept while it is closed: an
/// answer may still be on its way.
#[derive(Default)]
pub struct Targets {
    pub typed: Smart,
    /// An address or ssh command copied from a chat, a ticket or a terminal
    /// is offered before anything is typed
    copied: Smart,
}

impl State {
    pub fn open_palette(&mut self, tx: &mut Tx) {
        self.dialogs.palette = Some(Palette { query: TextEdit::new(""), active: 0 });
        self.palette_copied("");
        self.palette_typed();
        tx.focus_when_shown("palette-query", false);
        tx.read_clipboard(|s: &mut State, content, _| {
            if s.dialogs.palette.is_some() {
                s.palette_copied(may_be_target(content.text()));
            }
        });
    }

    /// Never looked up in DNS: nobody asked for that
    fn palette_copied(&mut self, content: &str) {
        self.smart_typed(|s| &mut s.dialogs.palette_targets.copied, content, false);
    }

    fn palette_typed(&mut self) {
        let Some(p) = &mut self.dialogs.palette else { return };
        p.active = 0;
        let query = p.query.text.clone();
        self.smart_typed(|s| &mut s.dialogs.palette_targets.typed, &query, true);
    }
}

/// Longest text that can still be an address or a pasted `ssh` command
const MAX_COPIED: usize = 512;

/// Only a short single line can be a target: the rest of the clipboard is left alone
fn may_be_target(copied: &str) -> &str {
    let copied = copied.trim();
    if copied.len() > MAX_COPIED || copied.contains(['\n', '\r']) { "" } else { copied }
}

pub fn close(s: &mut State, _: &mut Tx) {
    s.dialogs.palette = None;
    s.dialogs.palette_targets.typed = Smart::default();
}

// ---- what is listed ----

/// In the order shown
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    QuickConnect,
    Clipboard,
    DidYouMean,
    Sessions,
    Actions,
    Hosts,
    Snippets,
    GoTo,
}
impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::QuickConnect => "Quick connect",
            Section::Clipboard => "From clipboard",
            Section::DidYouMean => "Did you mean",
            Section::Sessions => "Open sessions",
            Section::Actions => "Actions",
            Section::Hosts => "Hosts",
            Section::Snippets => "Snippets",
            Section::GoTo => "Go to",
        }
    }
}

#[derive(Clone, Copy)]
enum Do {
    Show(u32),
    Connect(i64),
    Files(i64),
    /// Add the server typed, or the one on the clipboard, and connect
    Add(Section),
    Send { tab: u32, snippet: i64, run: bool },
    View(View),
    NewLocal,
    NewHost,
    Herdr,
    Import,
    QuickNote,
    Settings,
    Split(u32, Dir),
}

enum Lead<'a> {
    Host(&'a Host),
    Icon(&'static Lucide),
    Herdr,
}

struct Item<'a> {
    key: String,
    section: Section,
    label: String,
    hits: Vec<usize>,
    sub: Option<String>,
    score: f64,
    lead: Lead<'a>,
    status: Live,
    /// The shortcut that does the same
    shortcut: Option<&'static str>,
    /// What Enter does, for the hints
    verb: String,
    run: Do,
    /// And Shift+Enter
    alt: Option<(&'static str, Do)>,
}

fn host_sub(h: &Host) -> String {
    if is_ssh(h) && h.port != 22 { format!("{}:{}", host_target(h), h.port) } else { host_target(h) }
}

fn host_item<'a>(s: &State, h: &'a Host, section: Section, score: f64, hits: Vec<usize>) -> Item<'a> {
    let open = s.sessions.tabs.iter().find(|t| t.host_id == Some(h.id) && !t.status.over());
    Item {
        key: format!("{}:{}", section.title(), h.id),
        section,
        label: h.label.clone(),
        hits,
        sub: Some(host_sub(h)),
        score,
        lead: Lead::Host(h),
        status: Live::of(s, h.id),
        shortcut: None,
        verb: if open.is_some() { "Switch to" } else { "Connect" }.into(),
        run: open.map_or(Do::Connect(h.id), |t| Do::Show(t.id)),
        alt: is_ssh(h).then_some(("Browse files", Do::Files(h.id))),
    }
}

fn plain_item(key: String, section: Section, label: String, lead: Lead<'static>, verb: &str, run: Do) -> Item<'static> {
    Item {
        key,
        section,
        label,
        hits: vec![],
        sub: None,
        score: 0.0,
        lead,
        status: Live::Idle,
        shortcut: None,
        verb: verb.into(),
        run,
        alt: None,
    }
}

/// The saved hosts a target matches, else one row that opens the host dialog
/// filled in (key and jump host too, for a pasted ssh command)
fn target_items<'a>(s: &'a State, smart: &Smart, t: &SmartTarget, section: Section, ids: &mut Vec<i64>) -> Vec<Item<'a>> {
    let hosts = &s.data.hosts;
    let matches = smart.matches(hosts);
    if !matches.is_empty() {
        return matches
            .into_iter()
            .map(|m| {
                ids.push(m.host.id);
                let mut item = host_item(s, m.host, section, 0.0, vec![]);
                if let (Reason::Ip, Some(ip)) = (m.reason, m.ip) {
                    item.sub = Some(format!("{} · via {ip}", host_sub(m.host)));
                }
                item
            })
            .collect();
    }
    let state = if smart.resolving {
        "Resolving…"
    } else if smart.resolve_failed {
        "Address didn’t resolve — try anyway"
    } else {
        "Not saved yet · adds it to Hosts"
    };
    let mut notes = vec![state.to_string()];
    if let Some(key) = &t.key_path {
        notes.push(format!("key {}", key.rsplit(['/', '\\']).next().unwrap_or(key)));
    }
    match smart.jump(hosts) {
        Some((_, Some(host))) => notes.push(format!("via {}", host.label)),
        Some((spec, None)) => notes.push(format!("jump host {spec} isn’t saved")),
        None => {}
    }
    let icon = if section == Section::Clipboard { &icons::CLIPBOARD_PASTE } else { &icons::PLUG_ZAP };
    let label = format!("Connect to {}", target_display(t));
    let mut item = plain_item(format!("{}:new", section.title()), section, label, Lead::Icon(icon), "Add & connect", Do::Add(section));
    item.sub = Some(notes.join(" · "));
    vec![item]
}

/// What the clipboard holds, if it looks meant. A bare `notes.txt` could be
/// any copied word: it is offered only when it is a saved host.
fn copied_target(s: &State) -> Option<SmartTarget> {
    let smart = &s.dialogs.palette_targets.copied;
    let t = smart.target(&s.data.hosts)?;
    let meant = t.is_ip || t.from != From::Plain || t.username.is_some();
    (meant || !smart.matches(&s.data.hosts).is_empty()).then_some(t)
}

/// The session tab on screen behind the palette, if it can still be split
fn tab_to_split(s: &State) -> Option<&Tab> {
    let View::Session(id) = s.ui.view else { return None };
    s.sessions.tab(id).filter(|t| t.parent.is_none() && t.split.is_none())
}

struct Action {
    key: &'static str,
    label: &'static str,
    sub: Option<String>,
    lead: Lead<'static>,
    shortcut: Option<&'static str>,
    /// Listed before anything is typed
    always: bool,
    run: Do,
}

fn actions(s: &State) -> Vec<Action> {
    let of = |key, label, sub: &str, icon, shortcut, always, run| Action {
        key,
        label,
        sub: (!sub.is_empty()).then(|| sub.to_string()),
        lead: Lead::Icon(icon),
        shortcut,
        always,
        run,
    };
    let shell = format!("{LOCAL_SHELL_NAME} on {THIS_COMPUTER_LOWER}");
    let sftp = Some(view_shortcut(View::Sftp));
    let mut out = vec![
        of("local", "New local terminal", &shell, &icons::SQUARE_TERMINAL, Some("newLocal"), true, Do::NewLocal),
        of("sftp", "Browse files (SFTP)", "Dual-pane file transfer", &icons::FOLDER_TREE, sftp, true, Do::View(View::Sftp)),
        of("newhost", "New host…", "Save a server", &icons::PLUS, None, true, Do::NewHost),
        Action { lead: Lead::Herdr, ..of("herdr", "Open herdr", "Agent multiplexer", &icons::PLUS, None, true, Do::Herdr) },
        of("import", "Import hosts…", "~/.ssh/config or Termius", &icons::DOWNLOAD, None, false, Do::Import),
        of("note", "Quick note", "", &icons::STICKY_NOTE, Some("quickNote"), false, Do::QuickNote),
        of("settings", "Settings", "", &icons::SETTINGS, Some("openSettings"), false, Do::Settings),
    ];
    if let Some(t) = tab_to_split(s) {
        let (right, down) = (Do::Split(t.id, Dir::Right), Do::Split(t.id, Dir::Down));
        out.push(of("splitRight", "Split pane right", &t.label, &icons::COLUMNS_2, Some("splitRight"), false, right));
        out.push(of("splitDown", "Split pane down", &t.label, &icons::ROWS_2, Some("splitDown"), false, down));
    }
    out
}

const VIEWS: [(View, &str, &Lucide); 7] = [
    (View::Hosts, "Hosts", &icons::MONITOR_COG),
    (View::Keychain, "Keychain", &icons::KEY_ROUND),
    (View::Forwards, "Port Forwarding", &icons::ARROW_LEFT_RIGHT),
    (View::Snippets, "Snippets", &icons::SCROLL_TEXT),
    (View::Notes, "Notes", &icons::STICKY_NOTE),
    (View::Known, "Known Hosts", &icons::SHIELD_CHECK),
    (View::Logs, "Logs", &icons::CLOCK),
];

fn items<'a>(s: &'a State, p: &Palette) -> Vec<Item<'a>> {
    let q = p.query.text.trim();
    let hosts = &s.data.hosts;
    let typed = &s.dialogs.palette_targets.typed;
    let mut out = vec![];

    // A target typed, or found on the clipboard
    let target = typed.target(hosts);
    let mut listed = vec![];
    if let Some(t) = &target {
        out.extend(target_items(s, typed, t, Section::QuickConnect, &mut listed));
    }
    if q.is_empty()
        && let Some(t) = copied_target(s)
    {
        out.extend(target_items(s, &s.dialogs.palette_targets.copied, &t, Section::Clipboard, &mut listed));
    }

    // Open sessions, local terminals included
    let open = || s.sessions.tabs.iter().filter(|t| t.status != Status::Closed);
    for tab in open() {
        let label = fuzzy(q, &tab.label);
        let Some(score) = label.as_ref().map(|h| h.score).or_else(|| fuzzy(q, &tab.address).map(|h| h.score)) else {
            continue;
        };
        let host = tab.host_id.and_then(|id| s.data.host(id));
        if host.is_some_and(|h| listed.contains(&h.id)) {
            continue;
        }
        out.push(Item {
            key: format!("tab:{}", tab.id),
            section: Section::Sessions,
            label: tab.label.clone(),
            hits: label.map(|h| h.hits).unwrap_or_default(),
            sub: Some(tab.address.clone()),
            score,
            lead: match host {
                Some(h) => Lead::Host(h),
                None if tab.kind == Kind::Herdr => Lead::Herdr,
                None => Lead::Icon(&icons::SQUARE_TERMINAL),
            },
            status: match tab.status {
                Status::Connected => Live::Connected,
                Status::Error => Live::Failed,
                _ => Live::Connecting,
            },
            shortcut: None,
            verb: "Switch to".into(),
            run: Do::Show(tab.id),
            alt: None,
        });
    }

    // Saved hosts: the best match first, else the last used
    let mut rows = vec![];
    for h in hosts {
        if listed.contains(&h.id) || open().any(|t| t.host_id == Some(h.id)) {
            continue;
        }
        if q.is_empty() {
            rows.push(host_item(s, h, Section::Hosts, h.last_used_at.unwrap_or(0) as f64, vec![]));
            continue;
        }
        let label = fuzzy(q, &h.label);
        let address = fuzzy(q, &format!("{}@{}", h.username, h.address)).map(|a| a.score * 0.85);
        match (label, address) {
            (Some(l), a) if a.is_none_or(|a| l.score >= a) => rows.push(host_item(s, h, Section::Hosts, l.score, l.hits)),
            (_, Some(a)) => rows.push(host_item(s, h, Section::Hosts, a, vec![])),
            _ => {}
        }
    }
    rows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| by_name(&a.label, &b.label)));
    out.extend(rows);

    // Nothing found: a saved host a typo or two away ("prdo" → prod)
    let typo = match &target {
        Some(t) => (typed.matches(hosts).is_empty() && typed.resolve_failed).then(|| t.host.clone()),
        None if q.is_empty() || out.iter().any(|i| matches!(i.section, Section::Hosts | Section::Sessions)) => None,
        None => Some(typed.parsed().filter(|t| t.alias).map_or(q.to_string(), |t| t.host)),
    };
    if let Some(typo) = typo {
        let near = suggest_hosts(hosts, &typo, &listed, 3);
        out.extend(near.into_iter().map(|h| host_item(s, h, Section::DidYouMean, 0.0, vec![])));
    }

    if !q.is_empty() {
        // Snippets run in the current terminal
        if let Some(tab) = s.sessions.run_target(None) {
            let mut found: Vec<_> = s
                .data
                .snippets
                .iter()
                .filter_map(|sn| {
                    let name = fuzzy(q, &sn.name);
                    let score = name.as_ref().map(|h| h.score).or_else(|| fuzzy(q, &sn.command).map(|h| h.score))?;
                    (score > 0.0).then(|| (sn, score, name.map(|h| h.hits).unwrap_or_default()))
                })
                .collect();
            found.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (sn, score, hits) in found.into_iter().take(5) {
                let send = |run| Do::Send { tab: tab.id, snippet: sn.id, run };
                let verb = format!("Run in {}", tab.label);
                let lead = Lead::Icon(&icons::PLAY);
                out.push(Item {
                    hits,
                    score,
                    sub: sn.command.lines().next().map(Into::into),
                    alt: Some(("Insert without running", send(false))),
                    ..plain_item(format!("snip:{}", sn.id), Section::Snippets, sn.name.clone(), lead, &verb, send(true))
                });
            }
        }
        // Going somewhere only when asked for
        for (view, label, icon) in VIEWS {
            let name = fuzzy(q, label);
            let Some(score) = name.as_ref().map(|h| h.score).or_else(|| fuzzy(q, &format!("go {label}")).map(|h| h.score))
            else {
                continue;
            };
            out.push(Item {
                hits: name.map(|h| h.hits).unwrap_or_default(),
                score,
                shortcut: Some(view_shortcut(view)),
                ..plain_item(format!("view:{label}"), Section::GoTo, label.into(), Lead::Icon(icon), "Open", Do::View(view))
            });
        }
    }
    for a in actions(s) {
        let Some(hit) = fuzzy(q, a.label).filter(|_| a.always || !q.is_empty()) else { continue };
        out.push(Item {
            hits: hit.hits,
            score: hit.score,
            sub: a.sub,
            shortcut: a.shortcut,
            ..plain_item(format!("act:{}", a.key), Section::Actions, a.label.into(), a.lead, "Run", a.run)
        });
    }

    // Sections keep their order, and the best match leads inside each.
    // Hosts and suggestions are already sorted.
    out.sort_by(|a, b| {
        let sorted = q.is_empty() || matches!(a.section, Section::Hosts | Section::DidYouMean);
        a.section.cmp(&b.section).then_with(|| if sorted { std::cmp::Ordering::Equal } else { b.score.total_cmp(&a.score) })
    });
    out
}

// ---- doing it ----

fn choose(s: &mut State, at: impl Fn(usize, &Item) -> bool, alt: bool, tx: &mut Tx) {
    let Some(p) = &s.dialogs.palette else { return };
    let all = items(s, p);
    let Some(item) = all.iter().enumerate().find(|(i, item)| at(*i, item)).map(|(_, item)| item) else { return };
    let what = item.alt.filter(|_| alt).map_or(item.run, |(_, run)| run);
    close(s, tx);
    s.palette_do(what, tx);
}

/// The row lit up: the list may have become shorter under it
fn active(p: &Palette, count: usize) -> usize {
    p.active.min(count.max(1) - 1)
}

impl State {
    fn palette_do(&mut self, what: Do, tx: &mut Tx) {
        match what {
            Do::Show(id) => {
                self.show_session(id);
                self.focus_terminal(id, tx);
            }
            Do::Connect(id) => self.connect(id, None, Connect::default()),
            Do::Files(id) => self.open_sftp_for(id, tx),
            Do::Add(section) => {
                let targets = &self.dialogs.palette_targets;
                let smart = if section == Section::Clipboard { &targets.copied } else { &targets.typed };
                let prefill = smart.prefill(&self.data.hosts);
                self.new_host(NewHost { prefill, connect_after: true, ..NewHost::default() }, tx);
            }
            Do::Send { tab, snippet, run } => {
                let Some(snippet) = self.data.snippets.iter().find(|sn| sn.id == snippet).cloned() else { return };
                let send = move |s: &mut State, command: String, tx: &mut Tx| {
                    s.write_session(tab, if run { format!("{command}\n") } else { command });
                    s.show_session(tab);
                    s.focus_terminal(tab, tx);
                };
                self.fill_snippet(&snippet, if run { "Run" } else { "Insert" }, send, tx);
            }
            Do::View(view) => self.open_view(view),
            Do::NewLocal => self.connect_local(),
            Do::NewHost => self.new_host(NewHost::default(), tx),
            Do::Herdr => self.connect_herdr(),
            Do::Import => self.open_import(tx),
            Do::QuickNote if self.dialogs.quick_note.is_some() => {}
            Do::QuickNote => self.toggle_quick_note(tx),
            Do::Settings => self.open_settings(tx),
            Do::Split(id, dir) => self.split_pane(id, dir),
        }
    }
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(p) = &s.dialogs.palette else { return false };
    let count = items(s, p).len();
    let at = active(p, count);
    let ctrl = |c: char| {
        e.mods.ctrl && !e.mods.shift && !e.mods.alt && match &e.key {
            Key::Command(k) => k.eq_ignore_ascii_case(&c),
            // As macOS says it
            Key::Text(k) => k.chars().eq([c]),
            _ => false,
        }
    };
    let next = match e.key {
        Key::Down => at + 1,
        Key::Up => at + count.max(1) - 1,
        _ if ctrl('n') => at + 1,
        _ if ctrl('p') => at + count.max(1) - 1,
        Key::PageDown => (at + 8).min(count.max(1) - 1),
        Key::PageUp => at.saturating_sub(8),
        Key::Enter => {
            choose(s, |i, _| i == at, e.mods.shift, tx);
            return true;
        }
        Key::Escape => {
            match &mut s.dialogs.palette {
                Some(p) if !p.query.text.is_empty() => {
                    p.query.replace_text("");
                    s.palette_typed();
                }
                _ => close(s, tx),
            }
            return true;
        }
        _ => return false,
    };
    if let Some(p) = s.dialogs.palette.as_mut().filter(|_| count > 0) {
        p.active = next % count;
        tx.instant();
        tx.scroll_into_view(row_key(p.active));
    }
    true
}

// ---- drawing ----

/// By place, not by item: what is lit up is a place too
fn row_key(i: usize) -> String {
    format!("palette-{i}")
}

const SHADOW: &[Layer] = &[
    Layer { x: 0.0, y: 24.0, blur: 64.0, spread: 0.0, inset: false, color: [0.0, 0.0, 0.0, 0.4] },
    Layer { x: 0.0, y: 4.0, blur: 16.0, spread: 0.0, inset: false, color: [0.0, 0.0, 0.0, 0.22] },
];

/// A keycap in the interface's own font
fn key(t: &Theme, label: &str) -> El {
    row()
        .items_center()
        .justify_center()
        .min_w(18.0)
        .h(18.0)
        .px(5.0)
        .radius(5.0)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
        .child(text(label.to_string()).font(TextStyle::new(10.5, 500.0).lh(10.5)).color(t.text_3))
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let p = s.dialogs.palette.as_ref()?;
    let t = s.theme();
    let (w, h) = cx.window_size();
    let all = items(s, p);
    let at = active(p, all.len());
    let query = p.query.text.trim();

    let input = text_input(&p.query, TextStyle::new(16.0, 400.0).lh(23.2).tracking(-0.08))
        .key("palette-query")
        .single_line()
        .grow(1.0)
        .px(2.0)
        .py(1.0)
        .placeholder("Connect to a host, run a command, or type user@host", t.text_4)
        .color(t.text_1)
        .caret(t.accent, t.accent_bg_hover)
        .label("Search hosts and commands")
        .on_edit(|s: &mut State| match &mut s.dialogs.palette {
            Some(p) => &mut p.query,
            None => &mut s.ui.spare_edit,
        })
        .on_input_key(on_key)
        .on_input_change(|s: &mut State, _| s.palette_typed());
    let input = if all.is_empty() { input } else { input.active_descendant(row_key(at)) };
    let search = row()
        .w_full()
        .h(56.0)
        .items_center()
        .gap(11.0)
        .pl(18.0)
        .pr(16.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .border_layout()
        .child(lucide(&icons::SEARCH, 17.0, 1.6).color(t.text_3))
        .child(input)
        .child(key(t, "Esc"));

    let mut list = col().w_full().shrink().min_h(0.0).pt(4.0).px(8.0).pb(8.0).role("listbox").label("Results");
    if all.is_empty() {
        let (before, address) = ("Type an address like ", "root@10.0.0.5");
        let mono = Span::new(before.len(), before.len() + address.len()).mono();
        list = list.child(
            col()
                .items_center()
                .gap(4.0)
                .px(16.0)
                .py(32.0)
                .child(text(format!("No results for “{query}”")).font(MD.w(600.0)).color(t.text_2).align(Align::Center).wrap())
                .child(
                    rich(format!("{before}{address} to connect directly."), vec![mono])
                        .font(SM)
                        .color(t.text_4)
                        .align(Align::Center)
                        .wrap(),
                ),
        );
    }
    for (i, item) in all.iter().enumerate() {
        if i == 0 || all[i - 1].section != item.section {
            let title = text(item.section.title()).font(XS.w(600.0)).color(t.text_4);
            list = list.child(row().px(10.0).pt(10.0).pb(4.0).child(title));
        }
        list = list.child(item_row(s, t, i, item, i == at));
    }

    let hint = |keys: &[&str], what: String| {
        row()
            .items_center()
            .gap(4.0)
            .children(keys.iter().map(|k| key(t, k)))
            .child(text(what).font(XS).color(t.text_4))
    };
    let mut foot = row()
        .w_full()
        .h(36.0)
        .items_center()
        .gap(14.0)
        .px(14.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(hint(&["↑", "↓"], "Navigate".into()));
    if let Some(item) = all.get(at) {
        foot = foot.child(hint(&["↵"], s.pv(&item.verb)));
        if let Some((verb, _)) = item.alt {
            foot = foot.child(hint(&["Shift", "↵"], verb.into()));
        }
    }
    let escape = if p.query.text.is_empty() { "Close" } else { "Clear" };
    let foot = foot.child(el().grow(1.0)).child(hint(&["Esc"], escape.into()));

    let height = 560f32.min(h * 0.7);
    let glass = col()
        .w_full()
        .max_h(height)
        .radius(14.0)
        .clip_rounded(14.0)
        .border(1.0, t.border_strong)
        .border_layout()
        .child(search)
        .child(scroll(t, "palette-list", list))
        .child(foot);
    let glass = if cx.system_reduced_transparency() {
        glass.fill(t.bg_surface)
    } else {
        glass.fill(fade(t.bg_surface, 0.88)).backdrop_blur(BackdropBlur::new(24.0).saturate(1.8))
    };
    let palette = shadowed(14.0, SHADOW, glass)
        .key("palette")
        .w(620f32.min(w - 48.0))
        .max_h(height)
        .role("dialog")
        .label("Quick connect and commands")
        .on_key(on_key)
        .modal_tx(true, close);
    Some(
        col()
            .key("palette-place")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .items_center()
            .pt(h * 0.13)
            .fill(fade(t.scrim, 0.7))
            .child(palette),
    )
}

fn item_row(s: &State, t: &Theme, i: usize, item: &Item, active: bool) -> El {
    let tile = |lit: bool, mark: El| {
        row()
            .size(28.0, 28.0)
            .items_center()
            .justify_center()
            .radius(7.0)
            .fill(if lit { t.accent } else { t.bg_surface_3 })
            .child(mark.color(if lit { t.accent_text } else { t.text_2 }))
    };
    let lead = match item.lead {
        Lead::Host(h) => {
            let avatar = el().size(28.0, 28.0).child(planet(s, h, 28.0).radius(7.0));
            if item.status == Live::Idle {
                avatar
            } else {
                let dot = el().size(9.0, 9.0).radius(4.5).fill(item.status.color(t)).border(2.0, t.bg_surface);
                avatar.child(dot.absolute(21.0, 21.0))
            }
        }
        Lead::Herdr => tile(false, herdr_logo(15.0)),
        Lead::Icon(icon) => {
            tile(matches!(item.section, Section::QuickConnect | Section::Clipboard), lucide(icon, 15.0, 1.6))
        }
    };

    let label_font = TextStyle::new(14.0, 500.0).lh(18.2);
    // Lit letters would trace the real name
    let label = if s.privacy.enabled || item.hits.is_empty() {
        pv(s, &item.label, label_font, t.text_1)
    } else {
        let (mut from, mut spans) = (0, vec![]);
        for (part, hit) in highlight(&item.label, &item.hits) {
            if hit {
                spans.push(Span::new(from, from + part.len()).color(t.accent).weight(650.0));
            }
            from += part.len();
        }
        rich(item.label.clone(), spans).font(label_font).color(t.text_1).shrink().truncate()
    };
    let mut words = col().grow(1.0).min_w(0.0).gap(1.0).child(label);
    if let Some(sub) = item.sub.as_ref().filter(|sub| !sub.is_empty()) {
        let mono = matches!(item.lead, Lead::Host(_)) || matches!(item.section, Section::Snippets | Section::Sessions);
        let font = XS.lh(14.3);
        words = words.child(pv(s, sub, if mono { font.mono() } else { font }, t.text_3));
    }

    let mut trail = row().items_center().gap(8.0);
    if item.status == Live::Connected && item.section != Section::Sessions {
        let open = text("Open").font(XS.w(500.0)).color(t.success);
        trail = trail.child(row().px(7.0).py(1.0).radius(999.0).fill(t.success_bg).child(open));
    }
    if active {
        let verb = pv(s, &item.verb, XS, t.text_2);
        trail = trail.child(row().items_center().gap(6.0).child(verb).child(key(t, "↵")));
    } else if let Some(id) = item.shortcut {
        let combo = combo_for(id, &s.settings);
        trail = trail.child(row().gap(3.0).children(combo_parts(&combo).into_iter().map(|k| key(t, key_label(k)))));
    }

    let name = item.key.clone();
    row()
        .key(row_key(i))
        .w_full()
        .items_center()
        .gap(11.0)
        .min_h(44.0)
        .px(10.0)
        .py(6.0)
        .radius(9.0)
        .fill(if active { t.accent_bg_hover } else { Color::TRANSPARENT })
        .cursor(Cursor::Default)
        .role("option")
        .label(s.pv(&item.label))
        // Not while the keyboard scrolls the list under a resting pointer
        .on_pointer_move(move |s: &mut State, _: PointerPress| {
            if let Some(p) = &mut s.dialogs.palette {
                p.active = i;
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let alt = tx.mods().shift;
            choose(s, |_, item| item.key == name, alt, tx);
        })
        .child(lead)
        .child(words)
        .child(trail)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Mods;

    fn open() -> Ui {
        let mut ui = Ui::new(|_| {});
        ui.0.update(|s, tx| s.open_palette(tx));
        ui.settle();
        ui
    }
    fn listed(ui: &Ui) -> Vec<String> {
        let s = ui.s();
        items(s, s.dialogs.palette.as_ref().unwrap()).into_iter().map(|i| i.key).collect()
    }

    #[test]
    fn actions_come_first_then_the_hosts_last_used() {
        let ui = open();
        assert_eq!(listed(&ui)[..6], ["act:local", "act:sftp", "act:newhost", "act:herdr", "Hosts:1", "Hosts:2"]);
        assert!(ui.sees("New local terminal") && !ui.sees("Import hosts…"));
    }

    #[test]
    fn ctrl_n_and_ctrl_p_move_like_the_arrows() {
        let mut ui = open();
        let at = |ui: &Ui| ui.s().dialogs.palette.as_ref().unwrap().active;
        ui.press(Key::Command('n'), Mods::CTRL);
        ui.press(Key::Command('n'), Mods::CTRL);
        assert_eq!(at(&ui), 2);
        ui.press(Key::Command('p'), Mods::CTRL);
        assert_eq!(at(&ui), 1);
    }

    #[test]
    fn a_typed_address_is_looked_up_again_when_hosts_arrive() {
        let mut ui = open();
        ui.0.update(|s, _| s.data.hosts.retain(|h| h.address.starts_with("192.")));
        ui.type_text("203.0.113.7");
        assert!(!ui.s().dialogs.palette_targets.typed.resolving);
        ui.0.update(|s, _| {
            let mut host = s.data.hosts[0].clone();
            (host.id, host.address) = (99, "web.example.com".into());
            s.data.hosts.push(host);
            s.smart_again();
        });
        assert!(ui.s().dialogs.palette_targets.typed.resolving);
    }

    #[test]
    fn typing_finds_hosts_actions_and_views() {
        let mut ui = open();
        ui.type_text("web");
        assert_eq!(listed(&ui), ["Hosts:1", "Hosts:2"]);
        ui.key(Key::Escape);
        ui.type_text("sett");
        assert_eq!(listed(&ui), ["act:settings"]);
        ui.key(Key::Escape);
        ui.type_text("known");
        ui.key(Key::Enter);
        assert!(ui.s().ui.view == View::Known && ui.s().dialogs.palette.is_none());
    }

    #[test]
    fn an_address_offers_to_connect_and_a_typo_the_host_it_meant() {
        let mut ui = open();
        ui.type_text("root@203.0.113.77");
        assert!(ui.sees("Connect to root@203.0.113.77") && ui.sees("Add & connect"));
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.host.is_some());

        let mut ui = open();
        ui.type_text("macbok2");
        assert_eq!(listed(&ui), ["Did you mean:8"]);
        ui.key(Key::Escape);
        ui.type_text("zzzz");
        assert!(ui.sees("No results for “zzzz”"));
    }

    #[test]
    fn a_copied_address_is_offered_but_a_copied_word_is_not() {
        let mut ui = open();
        ui.0.update(|s, _| s.palette_copied("ssh -p 2200 ops@198.51.100.99"));
        assert_eq!(listed(&ui)[0], "From clipboard:new");
        ui.0.update(|s, _| s.palette_copied("notes.txt"));
        assert_eq!(listed(&ui)[0], "act:local");
        ui.0.update(|s, _| s.palette_copied("192.0.2.10"));
        assert_eq!(listed(&ui)[0], "From clipboard:1");
        assert_eq!(may_be_target(" ssh ops@198.51.100.99\n"), "ssh ops@198.51.100.99");
        assert_eq!(may_be_target("ssh ops@198.51.100.99\nuptime"), "");
        assert_eq!(may_be_target(&"a".repeat(600)), "");
    }

    #[test]
    fn arrows_wrap_and_shift_enter_does_the_other_thing() {
        let mut ui = open();
        ui.key(Key::Up);
        let last = listed(&ui).len() - 1;
        assert_eq!(ui.s().dialogs.palette.as_ref().unwrap().active, last);
        ui.key(Key::Down);
        ui.type_text("web-02");
        ui.press(Key::Enter, Mods { shift: true, ..Mods::default() });
        assert!(ui.s().ui.view == View::Sftp && ui.s().sftp.panes[1].host == Some(2));
    }

    #[test]
    fn escape_clears_then_closes() {
        let mut ui = open();
        ui.type_text("web");
        ui.key(Key::Escape);
        assert!(ui.s().dialogs.palette.as_ref().is_some_and(|p| p.query.text.is_empty()));
        ui.key(Key::Escape);
        assert!(ui.s().dialogs.palette.is_none());
    }
}
