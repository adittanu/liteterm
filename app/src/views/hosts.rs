//! The hosts page: search that doubles as quick connect, groups, cards or a
//! list, and the details of the one picked.

use super::host_details::{self, Slots};
use crate::dialogs::host::NewHost;
use crate::icons;
use crate::logic::fuzzy::{fuzzy, highlight};
use crate::logic::hosts::{Protocol, host_target, is_ssh, protocol, shell_command};
use crate::logic::platform::THIS_COMPUTER_LOWER;
use crate::logic::target::target_display;
use crate::logic::when::relative_age;
use crate::logic::{by_name, shortcuts};
use crate::sessions::{Connect, Status};
use crate::smart::Smart;
use crate::state::{State, View};
use crate::theme::{BASE, ElTheme, MD, R_LG, R_SM, SM, StyleExt, Theme, XS, fade, mix};
use crate::ui::avatar::planet;
use crate::ui::form::clear_button;
use crate::ui::menu::{At, Item};
use crate::ui::page::{COUNT, HERO_TITLE, TITLE};
use crate::ui::{self, BTN_FONT, Btn, HOVER, Ink, InkExt, PRESS, btn, btn_icon, button, kbd, lucide, pv, scroll, shadowed};
use liteterm_core::store::models::{Host, HostGroup, HostInput};
use rune::{Align, Color, Cursor, Cx, El, Key, KeyEvent, Span, TextEdit, TextStyle, Tx, col, el, rich, row, text, text_input};
use std::cell::Cell;

#[derive(Default)]
pub struct Hosts {
    pub query: TextEdit,
    pub selected: Option<i64>,
    /// The card the keyboard is on
    focus: Option<i64>,
    pub smart: Smart,
    /// How many cards fit side by side
    columns: Cell<usize>,
}

/// It starts over each time the page opens
pub fn entered(s: &mut State) {
    s.hosts = Hosts::default();
}

// ---- what's listed ----

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Ungrouped,
    Group(i64),
}

fn filter(s: &State) -> Filter {
    match s.prefs.get("hosts.group") {
        Some("ungrouped") => Filter::Ungrouped,
        // A remembered group that no longer exists falls back to All
        Some(id) => id.parse().ok().filter(|&id| s.data.group(id).is_some()).map_or(Filter::All, Filter::Group),
        None => Filter::All,
    }
}

fn pick_group(s: &mut State, f: Filter, tx: &mut Tx) {
    let value = match f {
        Filter::All => "all".into(),
        Filter::Ungrouped => "ungrouped".into(),
        Filter::Group(id) => id.to_string(),
    };
    s.prefs.set("hosts.group", value);
    tx.scroll_to("hosts-scroll", 0.0, 0.0);
}

fn current_group(s: &State) -> Option<&HostGroup> {
    match filter(s) {
        Filter::Group(id) => s.data.group(id),
        _ => None,
    }
}

fn is_list(s: &State) -> bool {
    s.prefs.is("hosts.layout", "list")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Live {
    Connected,
    Connecting,
    Failed,
    Idle,
}
impl Live {
    pub fn of(s: &State, host: i64) -> Live {
        match s.sessions.of_host(host).map(|t| t.status) {
            Some(Status::Connected) => Live::Connected,
            Some(st) if st.pending() => Live::Connecting,
            Some(Status::Error) => Live::Failed,
            _ => Live::Idle,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Live::Connected => "Connected",
            Live::Connecting => "Connecting…",
            Live::Failed => "Connection failed",
            Live::Idle => "",
        }
    }
    pub fn color(self, t: &Theme) -> Color {
        match self {
            Live::Connected => t.success,
            Live::Connecting => t.warning,
            Live::Failed => t.danger,
            Live::Idle => t.text_4,
        }
    }
}

struct Row<'a> {
    host: &'a Host,
    live: Live,
    label: Vec<(String, bool)>,
    score: f64,
}

struct Section<'a> {
    key: String,
    title: String,
    rows: Vec<Row<'a>>,
    team: Option<String>,
}

fn searching(s: &State) -> bool {
    !s.hosts.query.text.trim().is_empty()
}

fn rows(s: &State) -> Vec<Row<'_>> {
    let q = s.hosts.query.text.trim();
    let filter = filter(s);
    let mut out: Vec<Row> = s
        .data
        .hosts
        .iter()
        .filter(|h| match filter {
            Filter::All => true,
            Filter::Ungrouped => h.group_id.is_none(),
            Filter::Group(id) => h.group_id == Some(id),
        })
        .filter_map(|host| {
            let (mut score, mut hits) = (0.0, vec![]);
            if !q.is_empty() {
                let of = |text: &str| fuzzy(q, text);
                let label = of(&host.label);
                let l = label.as_ref().map_or(f64::NEG_INFINITY, |h| h.score);
                let a = of(&format!("{}@{}", host.username, host.address)).map_or(f64::NEG_INFINITY, |h| h.score * 0.85);
                let g = of(s.data.group_name(host.group_id)).map_or(f64::NEG_INFINITY, |h| h.score * 0.5);
                score = l.max(a).max(g);
                if score == f64::NEG_INFINITY {
                    return None;
                }
                if l >= a {
                    hits = label.map(|h| h.hits).unwrap_or_default();
                }
            }
            Some(Row { live: Live::of(s, host.id), label: highlight(&host.label, &hits), score, host })
        })
        .collect();
    if q.is_empty() {
        out.sort_by(|a, b| {
            let used = |r: &Row| r.host.last_used_at.unwrap_or(0);
            used(b).cmp(&used(a)).then_with(|| by_name(&a.host.label, &b.host.label))
        });
    } else {
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
    }
    out
}

fn sections(s: &State) -> Vec<Section<'_>> {
    let rows = rows(s);
    // Live sessions get their own section in the unfiltered view
    let split = !searching(s) && rows.iter().any(|r| r.live != Live::Idle);
    let (active, rest): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| split && r.live != Live::Idle);
    let title = match filter(s) {
        _ if searching(s) => "Matching hosts".to_string(),
        Filter::Group(_) => current_group(s).map(|g| g.name.clone()).unwrap_or_default(),
        Filter::Ungrouped => "Ungrouped".into(),
        Filter::All if split => "All hosts".into(),
        Filter::All => "Hosts".into(),
    };
    let mut out = vec![];
    if split {
        out.push(Section { key: "active".into(), title: "Active".into(), rows: active, team: None });
    }
    // The teams this computer is in, and any a host still names
    let mut teams: Vec<&str> = s.cloud.teams.iter().map(|t| t.id.as_str()).collect();
    for h in &s.data.hosts {
        if let Some(id) = h.team_id.as_deref()
            && !teams.contains(&id)
        {
            teams.push(id);
        }
    }
    if teams.is_empty() {
        out.push(Section { key: "rest".into(), title, rows: rest, team: None });
        return out;
    }
    // Empty teams show too, as somewhere to add to, unless a filter is on
    let everything = filter(s) == Filter::All && !searching(s);
    let mut by_team: Vec<(Option<&str>, Vec<Row>)> =
        std::iter::once(None).chain(teams.into_iter().map(Some)).map(|t| (t, vec![])).collect();
    for r in rest {
        if let Some((_, rows)) = by_team.iter_mut().find(|(t, _)| *t == r.host.team_id.as_deref()) {
            rows.push(r);
        }
    }
    for (team, rows) in by_team {
        let Some(id) = team else {
            let title = if everything { "Personal".into() } else { title.clone() };
            out.push(Section { key: "personal".into(), title, rows, team: None });
            continue;
        };
        if !rows.is_empty() || everything {
            let name = s.team_name(Some(id));
            let title = if everything { name.to_string() } else { format!("{name} · {title}") };
            out.push(Section { key: id.into(), title, rows, team: Some(id.into()) });
        }
    }
    out
}
/// Every listed host, in the order shown
fn ordered(s: &State) -> Vec<i64> {
    sections(s).iter().flat_map(|sec| sec.rows.iter().map(|r| r.host.id)).collect()
}

// ---- actions ----

fn connect(s: &mut State, id: i64) {
    s.connect(id, None, Connect::default());
}

fn new_host(s: &mut State, tx: &mut Tx) {
    let group_id = current_group(s).map(|g| g.id);
    s.new_host(NewHost { group_id, ..NewHost::default() }, tx);
}

/// A team section's "New host": starts in that team
fn new_host_in(s: &mut State, team: String, tx: &mut Tx) {
    let group_id = current_group(s).filter(|g| g.team_id.as_deref() == Some(&team)).map(|g| g.id);
    s.new_host(NewHost { group_id, team_id: Some(team), ..NewHost::default() }, tx);
}

/// Enter in the search box: a quick-connect target wins, else the top match
fn connect_first(s: &mut State, tx: &mut Tx) {
    if let Some(id) = s.hosts.smart.matches(&s.data.hosts).first().map(|m| m.host.id) {
        return connect(s, id);
    }
    if let Some(prefill) = s.hosts.smart.prefill(&s.data.hosts) {
        let group_id = current_group(s).map(|g| g.id);
        return s.new_host(NewHost { group_id, prefill: Some(prefill), connect_after: true, team_id: None }, tx);
    }
    if let Some(&id) = ordered(s).first() {
        connect(s, id);
    }
}

fn duplicate(s: &mut State, id: i64) {
    let Some(h) = s.data.host(id).cloned() else { return };
    let copied = if h.has_password && h.credential_id.is_none() { " — the password isn’t copied" } else { "" };
    let done = format!("Duplicated “{}”{copied}", h.label);
    let input = HostInput {
        id: None,
        group_id: h.group_id,
        label: format!("{} copy", h.label),
        protocol: Some(protocol(&h).id().into()),
        address: h.address,
        port: h.port,
        username: h.username,
        auth_method: h.auth_method,
        password: None,
        save_password: Some(false),
        key_path: h.key_path,
        key_passphrase: None,
        credential_id: h.credential_id,
        create_credential: None,
        jump_host_id: h.jump_host_id,
        startup_command: h.startup_command,
        agent_forwarding: Some(h.agent_forwarding),
        baud_rate: h.baud_rate,
        team_id: h.team_id,
    };
    s.save_host(input, move |s, result, tx| {
        tx.animated();
        match result {
            Ok(copy) => {
                s.hosts.selected = Some(copy.id);
                s.ok(done);
            }
            Err(e) => s.error(format!("Could not duplicate: {e}")),
        }
    });
}

pub fn host_menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
    let Some(host) = s.data.host(id).cloned() else { return };
    host_details::turn_to(s, id, tx);
    s.hosts.selected = Some(id);
    let read_only = !s.can_edit(host.team_id.as_deref());
    let open = if Live::of(s, id) == Live::Connected { "Open terminal" } else { "Connect" };
    let mut items = vec![Item::new(open, &icons::PLAY, move |s, _| connect(s, id))];
    if is_ssh(&host) {
        items.push(Item::new("Browse files (SFTP)", &icons::FOLDER_TREE, move |s, tx| s.open_sftp_for(id, tx)));
    }
    items.push(Item::new("Edit", &icons::PENCIL, move |s, tx| s.edit_host(id, tx)).disabled(read_only));
    items.push(Item::new("Duplicate", &icons::COPY, move |s, _| duplicate(s, id)).disabled(read_only));
    if protocol(&host) != Protocol::Serial {
        let (label, done) = if is_ssh(&host) {
            ("Copy SSH command", "SSH command copied")
        } else {
            ("Copy telnet command", "Telnet command copied")
        };
        let command = shell_command(&host);
        items.push(Item::new(label, &icons::CLIPBOARD_COPY, move |s, tx| s.copy(tx, command.clone(), done)));
    }
    items.extend(s.host_move_items(&host));
    items.push(Item::new("Delete", &icons::TRASH_2, move |s, _| s.ask_remove_host(id)).danger().disabled(read_only));
    s.open_menu(at, items, tx);
}

fn group_menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
    let Some(g) = s.data.group(id).cloned() else { return };
    let read_only = !s.can_edit(g.team_id.as_deref());
    let mut items = vec![
        Item::new("New host here", &icons::PLUS, move |s, tx| {
            s.new_host(NewHost { group_id: Some(id), ..NewHost::default() }, tx);
        })
        .disabled(read_only),
        Item::new("Rename group", &icons::PENCIL, move |s, tx| s.rename_group(id, tx)).disabled(read_only),
    ];
    items.extend(s.group_move_items(&g));
    items.push(
        Item::new("Delete group", &icons::TRASH_2, move |s, _| s.ask_remove_group(id)).danger().disabled(read_only),
    );
    s.open_menu(at, items, tx);
}

fn more_menu(s: &mut State, tx: &mut Tx) {
    s.open_menu(
        At::Under("hosts-more".into(), true),
        vec![
            Item::new("New group", &icons::FOLDER_PLUS, |s, tx| s.new_group(None, tx)),
            Item::new("Import hosts…", &icons::DOWNLOAD, |s, tx| s.open_import(tx)),
            Item::new("Export hosts…", &icons::UPLOAD, |s, tx| s.open_export(tx)),
        ],
        tx,
    );
}

// ---- keyboard: arrows move across the grid, Enter connects ----

fn card_key(id: i64) -> String {
    format!("host-{id}")
}

fn focus_card(s: &mut State, id: i64, tx: &mut Tx) {
    s.hosts.focus = Some(id);
    tx.focus(card_key(id), true);
    tx.scroll_into_view(card_key(id));
}

/// The card under (or over) the `i`th: in the next row of its section, or of
/// the section after it. `None` past the ends.
fn row_of_cards(s: &State, i: usize, down: bool) -> Option<usize> {
    let cols = if is_list(s) { 1 } else { s.hosts.columns.get().max(1) };
    let mut rows: Vec<(usize, usize)> = vec![];
    let mut start = 0;
    for section in sections(s) {
        let n = section.rows.len();
        rows.extend((0..n).step_by(cols).map(|at| (start + at, cols.min(n - at))));
        start += n;
    }
    let at = rows.iter().position(|(first, n)| (*first..first + n).contains(&i))?;
    let col = i - rows[at].0;
    let (first, n) = if down { *rows.get(at + 1)? } else { rows[at.checked_sub(1)?] };
    Some(first + col.min(n - 1))
}

fn card_keys(s: &mut State, id: i64, e: &KeyEvent, tx: &mut Tx) -> bool {
    let list = ordered(s);
    let Some(i) = list.iter().position(|h| *h == id) else { return false };
    let last = list.len() - 1;
    let to = match &e.key {
        Key::Right => (i + 1).min(last),
        Key::Left => i.saturating_sub(1),
        Key::Down => row_of_cards(s, i, true).unwrap_or(last),
        Key::Up => match row_of_cards(s, i, false) {
            Some(above) => above,
            None => {
                tx.focus("hosts-search", false);
                return true;
            }
        },
        Key::Home => 0,
        Key::End => last,
        Key::Enter => {
            connect(s, id);
            return true;
        }
        Key::Text(c) if c == " " => {
            s.hosts.selected = if s.hosts.selected == Some(id) { None } else { Some(id) };
            return true;
        }
        Key::Delete => {
            tx.animated();
            s.ask_remove_host(id);
            return true;
        }
        Key::Function(2) => {
            if s.data.host(id).is_some_and(|h| s.can_edit(h.team_id.as_deref())) {
                s.edit_host(id, tx);
            }
            return true;
        }
        _ => return false,
    };
    focus_card(s, list[to], tx);
    true
}

fn search_keys(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    match e.key {
        Key::Enter => connect_first(s, tx),
        Key::Down => {
            if let Some(&first) = ordered(s).first() {
                focus_card(s, first, tx);
            }
        }
        Key::Escape if !s.hosts.query.text.is_empty() => clear_search(s),
        _ => return false,
    }
    true
}

fn clear_search(s: &mut State) {
    s.hosts.query.replace_text("");
    s.smart_typed(|s| &mut s.hosts.smart, "", true);
}

/// "/" or Ctrl+F (Cmd+F on a Mac) goes to the search box
pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let find = shortcuts::is_char(e, '/') || shortcuts::is_find(e);
    if find {
        let end = s.hosts.query.text.len();
        s.hosts.query.set_selection(0, end);
        tx.focus("hosts-search", false);
    }
    find
}

// ---- drawing ----

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let mut main = col().grow(1.0).min_w(0.0).h_full().child(header(s)).child(toolbar(s));
    if !s.data.groups.is_empty() {
        main = main.child(chips(s, cx).key("chips"));
    }
    let width = cx.layout("hosts-scroll").map_or(944.0, |r| r[2] - 48.0);
    s.hosts.columns.set((((width + 12.0) / 272.0).floor() as usize).max(1));
    let body = col().w_full().grow(1.0).min_h(0.0).pt(4.0).px(24.0).pb(32.0).child(body(s, width));
    main = main.child(scroll(t, "hosts-scroll", body));

    let mut page = row().w_full().h_full().items_stretch().clip_soft(0.0).child(main);
    if let Some(host) = s.hosts.selected.and_then(|id| s.data.host(id)) {
        page = page.child(host_details::view(s, cx, host, slots(s, host)));
    }
    page
}

fn slots(s: &State, host: &Host) -> Slots {
    let t = s.theme();
    let id = host.id;
    let close = |s: &mut State| s.hosts.selected = None;
    if !s.can_edit(host.team_id.as_deref()) {
        return Slots { actions: vec![], danger: None, close };
    }
    let edit = btn_icon(t, &icons::PENCIL, 14.0, 1.5, "Edit host")
        .help("Edit host")
        .on_press(move |s: &mut State, tx: &mut Tx| s.edit_host(id, tx));
    let delete = button(t, Btn::Danger, Some((&icons::TRASH_2, 14.0, 1.5)), "Delete host")
        .w_full()
        .mt(12.0)
        .on_press(move |s: &mut State, _: &mut Tx| s.ask_remove_host(id));
    Slots { actions: vec![edit], danger: Some(delete), close }
}

/// "New host", or "New host in <group>"
fn new_host_button(s: &State, kind: Btn) -> El {
    let t = s.theme();
    let what = current_group(s).map_or("New host".into(), |g| format!("New host in {}", g.name));
    btn(t, kind)
        .label(s.pv(&what))
        .on_press(new_host)
        .child(lucide(&icons::PLUS, 14.0, 2.0).ink(kind.ink(t)))
        .child(pv(s, &what, BTN_FONT, kind.ink(t)))
}

fn header(s: &State) -> El {
    let t = s.theme();
    let n = s.data.hosts.len();
    let mut title = row().items_baseline().gap(8.0).child(text("Hosts").font(TITLE).color(t.text_1));
    if n > 0 {
        title = title.child(text(n.to_string()).font(COUNT).color(t.text_4));
    }
    let local = button(t, Btn::Secondary, Some((&icons::SQUARE_TERMINAL, 14.0, 1.5)), "Local terminal")
        .help(format!("Open a terminal on {THIS_COMPUTER_LOWER} ({})", shortcuts::keys("newLocal", &s.settings)))
        .on_press(|s: &mut State, _: &mut Tx| s.connect_local());
    let more = btn_icon(t, &icons::MORE_HORIZONTAL, 16.0, 1.5, "More host actions")
        .key("hosts-more")
        .size(32.0, 32.0)
        .help("Groups, import & export")
        .on_press(more_menu);
    row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .px(24.0)
        .pt(24.0)
        .pb(12.0)
        .child(title)
        .child(row().items_center().gap(8.0).child(local).child(new_host_button(s, Btn::Primary)).child(more))
}

fn toolbar(s: &State) -> El {
    let t = s.theme();
    let edit = &s.hosts.query;
    let focused = edit.focused;
    let input = text_input(edit, MD)
        .key("hosts-search")
        .single_line()
        .px(2.0)
        .grow(1.0)
        .placeholder("Search hosts, or type user@host to connect", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Search hosts or quick connect")
        .on_edit(|s: &mut State| &mut s.hosts.query)
        .on_input_key(search_keys)
        .on_input_change(|s: &mut State, _: &mut Tx| {
            let typed = s.hosts.query.text.clone();
            s.smart_typed(|s| &mut s.hosts.smart, &typed, true);
        });
    let mut find = row()
        .grow(1.0)
        .h(38.0)
        .items_center()
        .gap(9.0)
        .pl(12.0)
        .pr(10.0)
        .radius(10.0)
        .fill(t.bg_input)
        .border(1.0, if focused { t.accent } else { t.border })
        .border_layout()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Text)
        .on_background_press(|_: &mut State, tx: &mut Tx| tx.focus("hosts-search", false))
        .child(lucide(&icons::SEARCH, 15.0, 1.5).color(if focused { t.text_3 } else { t.text_4 }))
        .child(input);
    find = if focused { find.outline(3.0, 0.0, t.accent_bg) } else { find.hover_border(t.border_strong) };
    find = if edit.text.is_empty() {
        find.child(kbd(t, "/"))
    } else {
        find.child(clear_button(t).on_press(|s: &mut State, tx: &mut Tx| {
            clear_search(s);
            tx.focus("hosts-search", false);
        }))
    };

    let list = is_list(s);
    let layout = |icon, label: &'static str, on: bool, value: &'static str| {
        let ink: Ink = if on { t.text_1.into() } else { (t.text_3, t.text_1).into() };
        let b = row()
            .size(30.0, 30.0)
            .items_center()
            .justify_center()
            .radius(7.0)
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .role("button")
            .label(label)
            .help(label)
            .checked(on)
            .focusable(true)
            .on_press(move |s: &mut State, _: &mut Tx| s.prefs.set("hosts.layout", value))
            .child(lucide(icon, 14.0, 1.75).ink(ink));
        if on { b.fill(t.bg_surface_3).elevation(t.shadow_1) } else { b }
    };
    let seg = row()
        .padding(2.0)
        .gap(2.0)
        .radius(9.0)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .role("group")
        .label("Layout")
        .child(layout(&icons::LAYOUT_GRID, "Grid", !list, "grid"))
        .child(layout(&icons::ROWS_3, "List", list, "list"));
    row().w_full().items_center().gap(8.0).px(24.0).pb(12.0).child(find).child(seg)
}

fn chip(t: &Theme, on: bool) -> El {
    let b = row()
        .items_center()
        .gap(6.0)
        .h(28.0)
        .px(11.0)
        .radius(14.0)
        .border_layout()
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.96)
        .press_motion(PRESS, PRESS)
        .role("button")
        .focusable(true);
    if on {
        b.fill(t.accent_bg).border(1.0, fade(t.accent, 0.4))
    } else {
        b.fill(Color::TRANSPARENT).hover_fill(t.bg_hover).border(1.0, t.border)
    }
}

fn chips(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let now = filter(s);
    let font = SM.w(500.0);
    let ink = |on: bool| -> Ink { if on { t.accent.into() } else { (t.text_2, t.text_1).into() } };
    let count = |n: usize, on: bool| text(n.to_string()).font(XS.w(500.0).tnum()).ink(ink(on)).opacity(0.65);
    let plain = |label: &'static str, f: Filter, n: usize| {
        let on = now == f;
        chip(t, on)
            .key(label)
            .label(label)
            .checked(on)
            .on_press(move |s: &mut State, tx: &mut Tx| pick_group(s, f, tx))
            .child(text(label).font(font).ink(ink(on)))
            .child(count(n, on))
    };

    let mut list = row().gap(6.0).px(24.0).pb(12.0).child(plain("All", Filter::All, s.data.hosts.len()));
    // Personal groups first, then each team's
    let mut groups: Vec<&HostGroup> = s.data.groups.iter().collect();
    groups.sort_by(|a, b| a.team_id.cmp(&b.team_id));
    for g in groups {
        let (id, f) = (g.id, Filter::Group(g.id));
        let on = now == f;
        let n = s.data.hosts.iter().filter(|h| h.group_id == Some(id)).count();
        let icon = if g.team_id.is_some() { &icons::USERS } else { &icons::FOLDER };
        let mut c = chip(t, on)
            .key(format!("group-{id}"))
            .label(s.pv(&g.name))
            .checked(on)
            .on_press(move |s: &mut State, tx: &mut Tx| pick_group(s, f, tx))
            .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| group_menu(s, id, at.into(), tx))
            .child(lucide(icon, 12.0, 1.75).ink(ink(on)))
            .child(pv(s, &g.name, font, ink(on)))
            .child(count(n, on));
        if let Some(team) = &g.team_id {
            c = c.help(format!("In {}", s.team_name(Some(team))));
        }
        list = list.child(c);
    }
    let ungrouped = s.data.hosts.iter().filter(|h| h.group_id.is_none()).count();
    if ungrouped > 0 {
        list = list.child(plain("Ungrouped", Filter::Ungrouped, ungrouped));
    }
    list = list.child(
        chip(t, false)
            .key("add")
            .border_dash(3.0, 3.0)
            .label("New group")
            .help("New group")
            .on_press(|s: &mut State, tx: &mut Tx| s.new_group(None, tx))
            .child(lucide(&icons::PLUS, 12.0, 2.0).color(t.text_3))
            .child(text("Group").font(font).color(t.text_3)),
    );
    let w = cx.layout("hosts-chips").map_or(992.0, |r| r[2]).max(25.0);
    row()
        .key("hosts-chips")
        .w_full()
        .scroll_x()
        .role("navigation")
        .label("Groups")
        .mask_linear(90.0, [(0.0, 1.0), (1.0 - 24.0 / w, 1.0), (1.0, 0.0)])
        .child(list)
}

fn body(s: &State, width: f32) -> El {
    let t = s.theme();
    let mut out = col().w_full();
    let target = s.hosts.smart.target(&s.data.hosts);
    if target.is_some() {
        out = out.child(smart_card(s));
    }
    if s.data.hosts.is_empty() {
        return if s.data.hosts_loaded { out.child(first_host(s)) } else { out };
    }

    let sections = sections(s);
    let total: usize = sections.iter().map(|sec| sec.rows.len()).sum();
    if total == 0 && !searching(s) {
        let what = match current_group(s) {
            Some(g) => format!("No hosts in “{}”", g.name),
            None => "No hosts in this view".into(),
        };
        return out.child(
            col()
                .w_full()
                .items_center()
                .gap(8.0)
                .px(24.0)
                .pt(32.0)
                .pb(48.0)
                .child(pv(s, &what, HERO_TITLE, t.text_1))
                .child(new_host_button(s, Btn::Secondary).mt(8.0)),
        );
    }
    if total == 0 && target.is_none() {
        let mut line = format!("No hosts match “{}”", s.hosts.query.text.trim());
        let narrowed = filter(s) != Filter::All;
        if narrowed {
            line.push_str(" in this group ·\u{a0}");
        }
        let mut b = row()
            .w_full()
            .flex_wrap()
            .justify_center()
            .py(32.0)
            .child(text(line).font(SM).color(t.text_4).align(Align::Center).shrink().wrap());
        if narrowed {
            b = b.child(
                ui::link(t, "search all", SM).on_press(|s: &mut State, tx: &mut Tx| pick_group(s, Filter::All, tx)),
            );
        }
        return out.child(b);
    }

    let focus = s.hosts.focus.filter(|f| sections.iter().any(|sec| sec.rows.iter().any(|r| r.host.id == *f)));
    let first = sections.iter().flat_map(|sec| &sec.rows).next().map(|r| r.host.id);
    let tab_stop = focus.or(first);
    for (i, sec) in sections.iter().enumerate() {
        let mut b = col().key(sec.key.clone()).w_full();
        if i > 0 {
            b = b.mt(24.0);
        }
        if !sec.rows.is_empty() || sec.team.is_some() {
            b = b.child(section_title(s, sec));
        }
        if sec.team.is_some() && sec.rows.is_empty() {
            let more = if s.can_edit(sec.team.as_deref()) {
                " Add a host with +, or move one here from its menu."
            } else {
                ""
            };
            let line = text(format!("Nothing shared yet.{more}")).font(SM).color(t.text_3).wrap().mb(8.0);
            b = b.child(line.key("empty"));
        }
        let cards = sec.rows.iter().enumerate().map(|(n, r)| card(s, r, n, width, tab_stop == Some(r.host.id)));
        b = b.child(if is_list(s) {
            let list = col().w_full().radius(R_LG).fill(t.bg_surface).clip_rounded(R_LG);
            shadowed(R_LG, t.shadow_1, list.border(1.0, t.border).border_layout().children(cards))
        } else {
            el().w_full().auto_fill_columns(260.0).gaps(12.0, 12.0).children(cards)
        });
        out = out.child(b);
    }
    if total > 3 && !searching(s) {
        let part = |s: &'static str| text(s).font(XS).color(t.text_4);
        out = out.child(
            row()
                .w_full()
                .justify_center()
                .items_center()
                .gap(3.0)
                .mt(24.0)
                // The key is taller than its line and does not stretch it
                .h(15.95)
                .child(part("Double-click or press"))
                .child(kbd(t, "Enter"))
                .child(part("to connect · right-click for more")),
        );
    }
    out
}

/// `h3`: 14 points, tight
const SECTION: TextStyle = crate::theme::heading(14.0, 600.0);
const SECTION_NOTE: TextStyle = TextStyle::new(11.0, 500.0).lh(12.65).tracking(-0.28);

fn section_title(s: &State, sec: &Section) -> El {
    let t = s.theme();
    let mut b = row().w_full().gap(6.0).mb(12.0).items_baseline();
    if sec.team.is_some() {
        b = b.child(lucide(&icons::USERS, 14.0, 1.75).color(t.text_3).self_center());
    }
    b = b
        .child(pv(s, &sec.title, SECTION, t.text_1))
        .child(text(sec.rows.len().to_string()).font(SECTION_NOTE.tnum()).color(t.text_4));
    let Some(team) = sec.team.clone() else { return b };
    if !s.can_edit(Some(&team)) {
        return b.child(text("View only").font(SECTION_NOTE).color(t.text_3));
    }
    let label = format!("New host in {}", sec.title);
    b.child(
        btn_icon(t, &icons::PLUS, 14.0, 1.75, label.clone())
            .size(24.0, 24.0)
            .self_center()
            .help(label)
            .on_press(move |s: &mut State, tx: &mut Tx| new_host_in(s, team.clone(), tx)),
    )
}

/// Quick connect: the search box read as a target
fn smart_card(s: &State) -> El {
    let t = s.theme();
    let smart = &s.hosts.smart;
    let matches = smart.matches(&s.data.hosts);
    let shown = smart.target(&s.data.hosts).map(|t| target_display(&t)).unwrap_or_default();
    let sub = match matches.first() {
        Some(m) => {
            let ip = m.ip.as_ref().map(|ip| format!(" · resolves to {ip}")).unwrap_or_default();
            let more = if matches.len() > 1 { format!(" · +{} more", matches.len() - 1) } else { String::new() };
            format!("Saved as “{}”{ip}{more}", m.host.label)
        }
        None if smart.resolving => "Resolving address…".into(),
        None if smart.resolve_failed => "Address didn’t resolve — you can still try".into(),
        None => "Not saved yet — it will be added to your hosts".into(),
    };
    let (title, go) =
        if matches.is_empty() { ("New connection to ", "Add & connect") } else { ("Connect to ", "Connect") };
    let bold = BASE.w(600.0);
    let ink = t.accent_text;
    row()
        .w_full()
        .items_center()
        .gap(12.0)
        .pl(14.0)
        .pr(12.0)
        .py(12.0)
        .mb(24.0)
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, mix(t.accent, t.border, 0.35))
        .border_layout()
        .outline(3.0, 0.0, t.accent_bg)
        .child(
            row()
                .size(34.0, 34.0)
                .items_center()
                .justify_center()
                .radius(10.0)
                .fill(t.accent_bg)
                .child(lucide(&icons::PLUG_ZAP, 16.0, 1.6).color(t.accent)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .items_baseline()
                        .child(text(title).font(bold).color(t.text_1))
                        .child(pv(s, &shown, bold.mono(), t.text_1)),
                )
                .child(pv(s, &sub, XS, t.text_3)),
        )
        .child(
            btn(t, Btn::Primary)
                .label(go)
                .on_press(connect_first)
                .child(text(go).font(BTN_FONT).color(ink))
                .child(
                    row()
                        .ml(2.0)
                        .px(7.0)
                        .py(4.0)
                        .radius(5.0)
                        .fill(Color::WHITE.alpha(0.16))
                        .child(text("↵").font(TextStyle::new(10.5, 500.0).lh(10.5).mono()).color(ink)),
                ),
        )
}

fn first_host(s: &State) -> El {
    let t = s.theme();
    let copy = "Save a server once and connect with a double-click. Or just type user@host in the search box and press Enter.";
    let at = copy.find("user@host").unwrap_or(0);
    let mut code = Span::new(at, at + 9).mono().color(t.text_2);
    code.size = Some(11.4);
    col()
        .w_full()
        .items_center()
        .gap(8.0)
        .px(24.0)
        .py(48.0)
        .child(
            row()
                .size(52.0, 52.0)
                .mb(8.0)
                .items_center()
                .justify_center()
                .radius(15.0)
                .fill(t.accent_bg)
                .child(lucide(&icons::SERVER, 24.0, 1.5).color(t.accent)),
        )
        .child(text("Add your first host").font(HERO_TITLE).color(t.text_1))
        .child(rich(copy, vec![code]).font(SM).color(t.text_3).align(Align::Center).wrap().max_w(46.0 * 6.75))
        .child(
            row()
                .flex_wrap()
                .justify_center()
                .items_center()
                .gap(8.0)
                .mt(12.0)
                .child(button(t, Btn::Primary, Some((&icons::PLUS, 14.0, 2.0)), "New host").on_press(new_host))
                .child(
                    button(t, Btn::Secondary, Some((&icons::DOWNLOAD, 14.0, 1.5)), "Import from ~/.ssh or Termius")
                        .on_press(|s: &mut State, tx: &mut Tx| s.open_import(tx)),
                ),
        )
}

/// A round or square button at the end of a card
fn act(t: &Theme, icon: &'static icons::Lucide, size: f32, stroke: f32, label: String) -> El {
    row()
        .size(28.0, 28.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_active)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.92)
        .press_motion(PRESS, PRESS)
        .role("button")
        .label(label)
        .child(lucide(icon, size, stroke).ink((t.text_3, t.text_1)))
}

fn card(s: &State, r: &Row, n: usize, width: f32, tab_stop: bool) -> El {
    let t = s.theme();
    let list = is_list(s);
    let host = r.host;
    let id = host.id;
    let selected = s.hosts.selected == Some(id);
    let label = s.pv(&host.label);

    // ---- picture ----
    let size = if list { 30.0 } else { 40.0 };
    let mut avatar = el().size(size, size).child(planet(s, host, size));
    if r.live != Live::Idle {
        let dot = el()
            .absolute(size - 8.0, size - 8.0)
            .size(11.0, 11.0)
            .radius(5.5)
            .fill(r.live.color(t))
            .border(2.0, t.bg_surface)
            .help(r.live.label());
        avatar = avatar.child(if list { dot } else { dot.group_border(t.bg_hover) });
    }

    // ---- name and address ----
    let name_font = TextStyle::new(13.0, 600.0).lh(17.55);
    let name = if s.privacy.enabled || !r.label.iter().any(|(_, hit)| *hit) {
        pv(s, &host.label, name_font, t.text_1)
    } else {
        // Search hits, in the accent colour
        let mut at = 0;
        let mut spans = vec![];
        for (part, hit) in &r.label {
            if *hit {
                spans.push(Span::new(at, at + part.len()).color(t.accent));
            }
            at += part.len();
        }
        rich(host.label.clone(), spans).font(name_font).color(t.text_1).shrink().truncate()
    };
    let sub = match protocol(host) {
        Protocol::Ssh if host.port != 22 => format!("{}:{}", host_target(host), host.port),
        Protocol::Ssh => host_target(host),
        p => format!("{} · {}", p.id(), host_target(host)),
    };
    let names = col()
        .grow(if list { 1.4 } else { 1.0 })
        .min_w(0.0)
        .gap(1.0)
        .child(name)
        .child(pv(s, &sub, XS.leading(1.35).mono(), t.text_3));

    // ---- the end: what is known at rest, what to do when hovered ----
    let mut actions = row()
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        .gap(2.0)
        .group_opacity(if selected { 1.0 } else { 0.0 }, 1.0)
        .group_focus_within(card_key(id));
    if is_ssh(host) {
        actions = actions.child(
            act(t, &icons::FOLDER_TREE, 14.0, 1.6, format!("Browse files on {label}"))
                .help("Browse files (SFTP)")
                .on_press(move |s: &mut State, tx: &mut Tx| s.open_sftp_for(id, tx)),
        );
    }
    let connected = r.live == Live::Connected;
    let more_key = format!("host-more-{id}");
    actions = actions
        .child(
            act(t, &icons::MORE_HORIZONTAL, 15.0, 1.6, format!("More for {label}"))
                .key(more_key.clone())
                .help("More")
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let at = At::pressed(tx, more_key.clone());
                    host_menu(s, id, at, tx);
                }),
        )
        .child(
            row()
                .size(30.0, 30.0)
                .ml(2.0)
                .items_center()
                .justify_center()
                .radius(15.0)
                .fill(t.accent)
                .hover_fill(t.accent_hover)
                .hover_motion(HOVER, HOVER)
                .press_scale(0.92)
                .press_motion(PRESS, PRESS)
                .elevation(t.shadow_1)
                .role("button")
                .label(if connected { format!("Open terminal for {label}") } else { format!("Connect to {label}") })
                .help(if connected { "Open terminal" } else { "Connect (Enter)" })
                .on_press(move |s: &mut State, _: &mut Tx| connect(s, id))
                .child(lucide(&icons::PLAY, 12.0, 2.25).color(t.accent_text).ml(1.0)),
        );
    let mut trail = row().h(30.0).min_w(28.0).items_center().justify_end();
    if list {
        trail = trail.w(104.0);
    } else {
        let meta = match r.live {
            Live::Idle if filter(s) == Filter::All => s.data.group_name(host.group_id),
            live => live.label(),
        };
        if !meta.is_empty() {
            trail = trail.child(
                pv(s, meta, XS, r.live.color(t))
                    .max_w(96.0)
                    .group_opacity(if selected { 0.0 } else { 1.0 }, 0.0)
                    .group_focus_within(card_key(id)),
            );
        }
    }
    let trail = trail.child(actions.key("actions"));

    let status = if r.live == Live::Idle { String::new() } else { format!(", {}", r.live.label()) };
    let mut b = row()
        .key(card_key(id))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Default)
        .role("button")
        .label(format!("{label}, {}{status}. Enter to connect", s.pv(&host_target(host))))
        .focusable(true)
        .tab_index(if tab_stop { 0 } else { -1 })
        .on_press(move |s: &mut State, _: &mut Tx| {
            s.hosts.selected = Some(id);
            s.hosts.focus = Some(id);
        })
        .on_double_press(move |s: &mut State, _: &mut Tx| connect(s, id))
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| host_menu(s, id, at.into(), tx))
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| card_keys(s, id, e, tx))
        .child(avatar)
        .child(names);

    if !list {
        b = b
            .pl(14.0)
            .pr(12.0)
            .py(12.0)
            .radius(R_LG)
            .fill(t.bg_surface)
            .hover_fill(t.bg_hover)
            .border(1.0, if selected { t.accent } else { t.border })
            .border_layout()
            .focus_border(t.accent)
            .focus_ring(3.0, 0.0, t.accent_bg)
            .press_scale(0.985)
            .press_motion(PRESS, PRESS);
        b = if selected {
            b.outline(3.0, 0.0, t.accent_bg)
        } else {
            b.elevation(t.shadow_1).hover_border(t.border_strong)
        };
        return b.child(trail);
    }

    b = b.min_h(50.0).pl(14.0).pr(10.0).py(9.0).focus_ring(0.0, 0.0, Color::TRANSPARENT);
    b = if selected { b.fill(t.accent_bg) } else { b.focus_fill(t.accent_bg) };
    // Narrow: the columns between go
    if width > 592.0 {
        let mut group = row().grow(0.8).min_w(0.0).items_center().gap(5.0);
        if host.group_id.is_some() {
            group = group
                .child(lucide(&icons::FOLDER, 12.0, 1.75).color(t.text_3))
                .child(pv(s, s.data.group_name(host.group_id), XS, t.text_3));
        }
        let used = match r.live {
            Live::Idle => host.last_used_at.map_or("Never".into(), |at| relative_age(at, s.now())),
            live => live.label().into(),
        };
        let color = if matches!(r.live, Live::Connected | Live::Connecting) { r.live.color(t) } else { t.text_3 };
        b = b.child(group).child(row().w(110.0).child(text(used).font(XS.tnum()).color(color).shrink().truncate()));
    }
    b = b.child(trail);
    if n > 0 {
        b = b.child(el().pin(Some(56.0), Some(0.0), Some(0.0), None).h(1.0).fill(t.border));
    }
    b
}

impl State {
    /// Browse a host's files: the SFTP page opens on it
    pub fn open_sftp_for(&mut self, host: i64, _tx: &mut Tx) {
        self.sftp.request = Some(host);
        self.open_view(View::Sftp);
        crate::views::sftp::requested(self);
    }
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::sessions::Kind;
    use crate::testing::Ui;

    #[test]
    fn typing_finds_hosts_and_escape_brings_them_back() {
        let mut ui = Ui::new(|_| {});
        ui.click("Search hosts or quick connect");
        ui.type_text("web");
        assert_eq!(ui.s().hosts.query.text, "web");
        assert!(ui.sees("web-01") && !ui.sees("macbook"));
        ui.click("web-01");
        ui.click("Search hosts or quick connect");
        ui.key(Key::Escape);
        assert!(ui.sees("macbook") && ui.s().hosts.selected.is_some());
        // With nothing to clear it closes the panel
        ui.key(Key::Escape);
        assert!(ui.s().hosts.selected.is_none());
    }

    #[test]
    fn arrows_walk_the_rows_as_they_are_on_screen() {
        // One card over a row of others: down goes to the first of them
        let mut ui = Ui::new(|s| {
            let keep: Vec<i64> = s.data.hosts.iter().filter(|h| h.team_id.is_none()).take(5).map(|h| h.id).collect();
            s.data.hosts.retain(|h| keep.contains(&h.id));
            let id = s.data.hosts[4].id;
            s.attach(9, Kind::Ssh, Some(id), "one".into(), "one".into(), None, true, &mut Tx::default());
        });
        let list = ordered(ui.s());
        ui.0.update(move |s, tx| focus_card(s, ordered(s)[0], tx));
        ui.settle();
        let walk = |ui: &mut Ui, key: Key| {
            ui.key(key);
            ui.s().hosts.focus.and_then(|id| list.iter().position(|h| *h == id))
        };
        assert_eq!(walk(&mut ui, Key::Down), Some(1));
        assert_eq!(walk(&mut ui, Key::Right), Some(2));
        assert_eq!(walk(&mut ui, Key::Up), Some(0));
        assert_eq!(walk(&mut ui, Key::End), Some(4));
        assert_eq!(walk(&mut ui, Key::Down), Some(4));
    }

    #[test]
    fn a_group_chip_narrows_the_list_and_is_remembered() {
        let mut ui = Ui::new(|_| {});
        ui.click("Homelab");
        assert!(ui.sees("nas") && !ui.sees("web-01"));
        assert!(ui.s().prefs.get("hosts.group").is_some());
        ui.click("All");
        assert!(ui.sees("web-01"));
    }

    #[test]
    fn a_right_click_offers_to_delete_and_asks_first() {
        let mut ui = Ui::new(|_| {});
        ui.right_click("staging-api");
        assert!(ui.sees("Copy SSH command"));
        ui.click("Delete");
        assert!(ui.s().ui.confirm.is_some());
        ui.click("Cancel");
        assert!(ui.s().ui.confirm.is_none());
        assert!(ui.sees("staging-api"));
    }
}
