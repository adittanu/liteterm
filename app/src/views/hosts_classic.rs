//! The classic hosts page (Settings > Appearance): groups as folders to open,
//! and every host as a card.

use super::host_details::{self, Slots};
use super::hosts::Live;
use crate::dialogs::host::NewHost;
use crate::icons;
use crate::logic::hosts::{Protocol, protocol};
use crate::logic::target::target_display;
use crate::logic::{by_name, plural};
use crate::sessions::Connect;
use crate::smart::{Reason, Smart};
use crate::state::State;
use crate::theme::{BASE, ElTheme, MD, R_LG, R_MD, R_SM, SM, StyleExt, Theme, XS, heading};
use crate::ui::avatar::planet;
use crate::ui::menu::{At, Item};
use crate::ui::page::{knows_focus, stay_with_focus};
use crate::ui::{
    BTN_FONT, Btn, EASE_OUT, HOVER, InkExt, Part, btn, btn_icon, button, enabled, icon_button, lucide, pv, pv_lines,
    pv_rich, scroll,
};
use liteterm_core::store::models::{Host, HostGroup};
use rune::{
    Align, Color, Cursor, Curve, Cx, El, Key, KeyEvent, TextEdit, TextStyle, Transition, Tx, col, el, row, text,
    text_input,
};

#[derive(Default)]
pub struct Classic {
    query: TextEdit,
    pub smart: Smart,
    pub selected: Option<i64>,
    /// The open folder; `None` at the root
    group: Option<i64>,
}

/// It starts over each time the page opens
pub fn entered(s: &mut State) {
    s.hosts_classic = Classic::default();
}

// ---- what's listed ----

fn current_group(s: &State) -> Option<&HostGroup> {
    s.hosts_classic.group.and_then(|id| s.data.group(id))
}

/// The search, in small letters
fn query(s: &State) -> String {
    s.hosts_classic.query.text.trim().to_lowercase()
}

/// The folders at the root; inside one there are none
fn folders(s: &State) -> Vec<&HostGroup> {
    if current_group(s).is_some() {
        return vec![];
    }
    let q = query(s);
    s.data.groups.iter().filter(|g| g.name.to_lowercase().contains(&q)).collect()
}

/// Every host at the root, or those of the open folder; the last used first,
/// then by name
fn hosts(s: &State) -> Vec<&Host> {
    let group = current_group(s).map(|g| g.id);
    let q = query(s);
    let hit = |text: &str| text.to_lowercase().contains(&q);
    let mut out: Vec<&Host> = s
        .data
        .hosts
        .iter()
        .filter(|h| group.is_none() || h.group_id == group)
        .filter(|h| hit(&h.label) || hit(&h.address) || hit(&h.username))
        .collect();
    let used = |h: &Host| h.last_used_at.unwrap_or(0);
    out.sort_by(|a, b| used(b).cmp(&used(a)).then_with(|| by_name(&a.label, &b.label)));
    out
}

/// The teams this computer is in, and any a host or a group still names
fn teams(s: &State) -> Vec<&str> {
    let mut ids: Vec<&str> = vec![];
    let known = s.cloud.teams.iter().map(|t| t.id.as_str());
    let named = s.data.hosts.iter().filter_map(|h| h.team_id.as_deref());
    for id in known.chain(named).chain(s.data.groups.iter().filter_map(|g| g.team_id.as_deref())) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

// ---- actions ----

fn connect(s: &mut State, id: i64) {
    s.connect(id, None, Connect::default());
}

fn clear_search(s: &mut State) {
    s.hosts_classic.query.replace_text("");
    s.smart_typed(|s| &mut s.hosts_classic.smart, "", true);
}

/// Going in or out of a folder ends the search: from here on it is browsing
pub fn open_group(s: &mut State, id: i64) {
    s.hosts_classic.group = Some(id);
    s.hosts_classic.selected = None;
    clear_search(s);
}

fn go_root(s: &mut State, _: &mut Tx) {
    s.hosts_classic.group = None;
    clear_search(s);
}

/// A typed target wins over the filtered list
fn connect_first(s: &mut State, tx: &mut Tx) {
    if let Some(id) = s.hosts_classic.smart.matches(&s.data.hosts).first().map(|m| m.host.id) {
        return connect(s, id);
    }
    if let Some(prefill) = s.hosts_classic.smart.prefill(&s.data.hosts) {
        let group_id = current_group(s).map(|g| g.id);
        return s.new_host(NewHost { group_id, prefill: Some(prefill), connect_after: true, team_id: None }, tx);
    }
    if let Some(id) = hosts(s).first().map(|h| h.id) {
        connect(s, id);
    }
}

fn new_host(s: &mut State, tx: &mut Tx) {
    let group_id = current_group(s).map(|g| g.id);
    s.new_host(NewHost { group_id, ..NewHost::default() }, tx);
}

fn host_menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
    let Some(host) = s.data.host(id).cloned() else { return };
    host_details::turn_to(s, id, tx);
    s.hosts_classic.selected = Some(id);
    let read_only = !s.can_edit(host.team_id.as_deref());
    let mut items = vec![
        Item::new("Connect", &icons::PLAY, move |s, _| connect(s, id)),
        Item::new("Edit", &icons::PENCIL, move |s, tx| s.edit_host(id, tx)).disabled(read_only),
    ];
    items.extend(s.host_move_items(&host));
    items.push(Item::new("Delete", &icons::TRASH_2, move |s, tx| ask_delete(s, id, tx)).danger().disabled(read_only));
    s.open_menu(at, items, tx);
}

fn folder_menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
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
        Item::new("Delete group", &icons::TRASH_2, move |s, tx| ask_delete_group(s, id, tx))
            .danger()
            .disabled(read_only),
    );
    s.open_menu(at, items, tx);
}

fn ask_delete(s: &mut State, id: i64, tx: &mut Tx) {
    let Some(host) = s.data.host(id) else { return };
    if !s.can_edit(host.team_id.as_deref()) {
        return;
    }
    let title = format!("Delete “{}”?", host.label);
    let message = "The saved connection will be removed. Active sessions stay open.";
    tx.animated();
    s.confirm(title, message, "Delete", true, move |s, _| {
        s.hosts_classic.selected = None;
        s.remove_host(id, |s, result, tx| {
            tx.animated();
            match result {
                Ok(()) => s.info("Host deleted"),
                Err(e) => s.error(e),
            }
        });
    });
}

fn ask_delete_group(s: &mut State, id: i64, tx: &mut Tx) {
    let Some(g) = s.data.group(id) else { return };
    let title = format!("Delete “{}”?", g.name);
    let message = "The group is removed. Its hosts are kept and become ungrouped.";
    tx.animated();
    s.confirm(title, message, "Delete group", true, move |s, _| {
        s.hosts_classic.group = s.hosts_classic.group.filter(|open| *open != id);
        s.remove_group(id, |s, result, tx| {
            tx.animated();
            match result {
                Ok(()) => s.info("Group deleted"),
                Err(e) => s.error(e),
            }
        });
    });
}

// ---- drawing ----

/// `h3` at 14 points
const SECTION: TextStyle = heading(14.0, 600.0);

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let group = current_group(s);
    let mut list = col().w_full().grow(1.0).min_h(0.0).px(16.0).pb(24.0);
    if let Some(g) = group {
        list = list.child(crumbs(s, g));
    }
    // Opening a folder slides its hosts in from the right, going back slides
    // the root in from the left; what is left goes out the other way first
    let side = if group.is_some() { 1.0 } else { -1.0 };
    let slide = |x: f32| Transition::offset(side * x, 0.0).combined(Transition::opacity());
    list = list.child(
        col()
            .key(group.map_or("root".into(), |g| format!("group-{}", g.id)))
            .w_full()
            .animated_changes()
            .transition(Transition::asymmetric(slide(14.0), slide(10.0)))
            .transition_motion(Curve::tween(0.18, EASE_OUT), Curve::tween(0.12, EASE_OUT))
            .enter_delay(0.12)
            .child(body(s).instant_changes()),
    );
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(find_bar(s))
        .child(toolbar(s))
        .child(scroll(t, "classic-scroll", list));

    let mut page = row().key("hosts-classic").w_full().h_full().items_stretch().clip_soft(0.0).mount_whole().child(main);
    if let Some(host) = s.hosts_classic.selected.and_then(|id| s.data.host(id)) {
        page = page.child(host_details::view(s, cx, host, slots(s, host)));
    }
    page
}

fn slots(s: &State, host: &Host) -> Slots {
    let t = s.theme();
    let id = host.id;
    let close = |s: &mut State| s.hosts_classic.selected = None;
    if !s.can_edit(host.team_id.as_deref()) {
        return Slots { actions: vec![], danger: None, close };
    }
    let edit = btn_icon(t, &icons::PENCIL, 14.0, 1.5, "Edit host")
        .help("Edit host")
        .on_press(move |s: &mut State, tx: &mut Tx| s.edit_host(id, tx));
    let delete = button(t, Btn::Danger, Some((&icons::TRASH_2, 14.0, 1.5)), "Delete host")
        .w_full()
        .mt(12.0)
        .on_press(move |s: &mut State, tx: &mut Tx| ask_delete(s, id, tx));
    Slots { actions: vec![edit], danger: Some(delete), close }
}

fn find_bar(s: &State) -> El {
    let t = s.theme();
    let c = &s.hosts_classic;
    let focused = c.query.focused;
    let input = text_input(&c.query, MD)
        .key("classic-search")
        .single_line()
        .grow(1.0)
        .pl(34.0)
        .pr(12.0)
        .py(9.0)
        .placeholder("Find a host or ssh user@hostname…", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Find a host")
        .on_edit(|s: &mut State| &mut s.hosts_classic.query)
        .on_submit(connect_first)
        .on_input_change(|s: &mut State, _: &mut Tx| {
            let typed = s.hosts_classic.query.text.clone();
            s.smart_typed(|s| &mut s.hosts_classic.smart, &typed, true);
        });
    let find = row()
        .grow(1.0)
        .items_center()
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, if focused { t.accent } else { t.border })
        .border_layout()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Text)
        .child(input)
        .child(
            row()
                .pin(Some(11.0), Some(0.0), None, Some(0.0))
                .items_center()
                .child(lucide(&icons::SEARCH, 15.0, 1.5).color(t.text_4)),
        );
    let find = if focused { find.outline(3.0, 0.0, t.accent_bg) } else { find.hover_border(t.border_strong) };
    let can = c.smart.target(&s.data.hosts).is_some() || !hosts(s).is_empty();
    row()
        .w_full()
        .items_stretch()
        .gap(8.0)
        .px(16.0)
        .py(12.0)
        .child(find)
        .child(enabled(button(t, Btn::Primary, None, "Connect"), can).on_press(connect_first))
}

fn toolbar(s: &State) -> El {
    let t = s.theme();
    let tool = |icon, stroke, label: &'static str| button(t, Btn::Secondary, Some((icon, 14.0, stroke)), label);
    let add = if current_group(s).is_some() { "New host in group" } else { "New host" };
    row()
        .w_full()
        .gap(8.0)
        .px(16.0)
        .pb(12.0)
        .child(tool(&icons::PLUS, 2.0, add).on_press(new_host))
        .child(
            tool(&icons::SQUARE_TERMINAL, 1.5, "Local terminal")
                .on_press(|s: &mut State, _: &mut Tx| s.connect_local()),
        )
        .child(el().grow(1.0))
        .child(tool(&icons::DOWNLOAD, 1.5, "Import").on_press(|s: &mut State, tx: &mut Tx| s.open_import(tx)))
        .child(tool(&icons::UPLOAD, 1.5, "Export").on_press(|s: &mut State, tx: &mut Tx| s.open_export(tx)))
}

/// Inside a folder: the way back
fn crumbs(s: &State, g: &HostGroup) -> El {
    let t = s.theme();
    let id = g.id;
    let quiet = (t.text_3, t.text_1);
    let back = row()
        .px(6.0)
        .py(3.0)
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label("Hosts")
        .focusable(true)
        .on_press(go_root)
        .child(text("Hosts").font(BASE).ink(quiet));
    let here = row()
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(7.0)
        .px(6.0)
        .py(3.0)
        .child(lucide(&icons::FOLDER, 14.0, 1.5).color(t.accent))
        .child(pv(s, &g.name, BASE.w(600.0), t.text_1));
    row()
        .key("crumbs")
        .sticky_top(0.0)
        .mx(-16.0)
        .mb(8.0)
        .items_center()
        .gap(6.0)
        .px(16.0)
        .py(8.0)
        .fill(t.bg)
        .child(btn_icon(t, &icons::CHEVRON_LEFT, 16.0, 1.5, "Back to all hosts").on_press(go_root))
        .child(back)
        .child(lucide(&icons::CHEVRON_RIGHT, 13.0, 1.5).color(t.text_4))
        .child(here)
        .child(text(plural(hosts(s).len(), "host")).font(XS).color(t.text_4).ml(4.0))
        .child(el().grow(1.0))
        .child(
            btn_icon(t, &icons::MORE_HORIZONTAL, 16.0, 1.5, "Group options").key("crumbs-more").on_press(
                move |s: &mut State, tx: &mut Tx| {
                    let at = At::pressed(tx, "crumbs-more");
                    folder_menu(s, id, at, tx);
                },
            ),
        )
}

fn body(s: &State) -> El {
    let t = s.theme();
    let group = current_group(s);
    let searching = !query(s).is_empty();
    let (folders, all) = (folders(s), hosts(s));
    let mut out = col().w_full();
    if s.hosts_classic.smart.target(&s.data.hosts).is_some() {
        out = out.child(smart_card(s));
    }

    let mut sections = vec![];
    // The personal vault's; each team's are in its own section
    let own: Vec<_> = folders.iter().filter(|g| g.team_id.is_none()).map(|g| folder(s, g)).collect();
    if group.is_none() && (!searching || !own.is_empty()) {
        let title = if searching { "Matching groups" } else { "Groups" };
        let add = (!searching).then(|| new_folder(t));
        sections.push(section(t, title).key("groups").child(grid().children(own).children(add)));
    }

    let title = match (group, searching) {
        (Some(_), true) => "Matches in this group",
        (None, true) => "Matching hosts",
        _ => "Hosts",
    };
    let shown: Vec<_> =
        all.iter().filter(|h| group.is_some() || h.team_id.is_none()).map(|h| card(s, h)).collect();
    let teams = if group.is_none() { teams(s) } else { vec![] };
    let below = if s.data.hosts.is_empty() && !searching {
        s.data.hosts_loaded.then(|| {
            let first = "No hosts yet — add your first one or import from ~/.ssh/config or a Termius export.";
            let import = button(t, Btn::Secondary, None, "Import hosts")
                .on_press(|s: &mut State, tx: &mut Tx| s.open_import(tx));
            empty(text(first).font(BASE).color(t.text_3).align(Align::Center).wrap(), import)
        })
    } else if let Some(g) = group.filter(|_| all.is_empty() && !searching) {
        let add = button(t, Btn::Secondary, Some((&icons::PLUS, 14.0, 2.0)), "Add host to this group");
        let nothing = pv_lines(s, &format!("Nothing in “{}” yet.", g.name), BASE, t.text_3);
        Some(empty(nothing, add.on_press(new_host)))
    } else if searching && all.is_empty() && folders.is_empty() {
        Some(quiet(t, format!("No matches for “{}”", s.hosts_classic.query.text)))
    } else if !shown.is_empty() {
        Some(grid().children(shown))
    } else if !teams.is_empty() && !searching {
        Some(quiet(t, "No personal hosts. Your teams’ hosts are below."))
    } else {
        None
    };
    sections.push(section(t, title).key("hosts").children(below));

    for id in teams {
        let mine = |team: &Option<String>| team.as_deref() == Some(id);
        let mut cards: Vec<El> = folders.iter().filter(|g| mine(&g.team_id)).map(|g| folder(s, g)).collect();
        cards.extend(all.iter().filter(|h| mine(&h.team_id)).map(|h| card(s, h)));
        if searching && cards.is_empty() {
            continue;
        }
        let below = if cards.is_empty() {
            let more = if s.can_edit(Some(id)) { " Add a host with +, or move one here from its menu." } else { "" };
            quiet(t, format!("Nothing shared yet.{more}"))
        } else {
            grid().children(cards)
        };
        sections.push(col().key(id).w_full().child(team_title(s, id)).child(below));
    }
    out.children(sections.into_iter().enumerate().map(|(i, b)| if i > 0 { b.mt(24.0) } else { b }))
}

/// Quick connect: the search box read as a target
fn smart_card(s: &State) -> El {
    let t = s.theme();
    let smart = &s.hosts_classic.smart;
    let matches = smart.matches(&s.data.hosts);
    let shown = smart.target(&s.data.hosts).map(|t| target_display(&t)).unwrap_or_default();
    let sub = match matches.first() {
        Some(m) => {
            let ip = m.ip.as_ref().filter(|_| m.reason == Reason::Ip);
            let ip = ip.map(|ip| format!(" · resolves to {ip}")).unwrap_or_default();
            let more = if matches.len() > 1 { format!(" · +{} more", matches.len() - 1) } else { String::new() };
            format!("Matches “{}”{ip}{more}", m.host.label)
        }
        None if smart.resolving => "Resolving address…".into(),
        None if smart.resolve_failed => "Address didn’t resolve".into(),
        None => "Not saved yet".into(),
    };
    let go = if matches.is_empty() { "Add & connect" } else { "Connect" };
    let ink = t.accent_text;
    let mut button = btn(t, Btn::Primary).label(go).on_press(connect_first);
    if matches.is_empty() {
        button = button.child(lucide(&icons::PLUS, 14.0, 2.0).color(ink));
    }
    let title = pv_rich(s, SM.leading(1.35), &[Part::plain("Connect to ", t.text_1), Part::pv(&shown, t.text_1).mono()]);
    row()
        .w_full()
        .items_center()
        .gap(12.0)
        .px(12.0)
        .py(10.0)
        .mb(24.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .child(lucide(&icons::PLUG_ZAP, 15.0, 1.5).color(t.accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(title)
                .child(pv_lines(s, &sub, XS.leading(1.35), t.text_3)),
        )
        .child(button.child(text(go).font(BTN_FONT).color(ink)))
}

fn section(t: &Theme, title: &'static str) -> El {
    col().w_full().child(text(title).font(SECTION).color(t.text_1).mb(12.0))
}

fn team_title(s: &State, id: &str) -> El {
    let t = s.theme();
    let name = s.team_name(Some(id));
    let b = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .mb(12.0)
        .child(lucide(&icons::USERS, 14.0, 1.75).color(t.text_3))
        .child(pv(s, name, SECTION, t.text_1));
    if !s.can_edit(Some(id)) {
        let note = TextStyle::new(11.0, 500.0).lh(12.65).tracking(-0.28);
        return b.child(text("View only").font(note).color(t.text_3));
    }
    let (label, team) = (format!("New host in {name}"), id.to_string());
    b.child(btn_icon(t, &icons::PLUS, 14.0, 1.75, label.clone()).size(24.0, 24.0).help(label).on_press(
        move |s: &mut State, tx: &mut Tx| {
            s.new_host(NewHost { team_id: Some(team.clone()), ..NewHost::default() }, tx);
        },
    ))
}

fn grid() -> El {
    el().w_full().auto_fill_columns(250.0).gaps(12.0, 12.0)
}

fn quiet(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(SM).color(t.text_4).wrap().py(8.0)
}

fn empty(message: El, button: El) -> El {
    col().w_full().items_center().gap(12.0).padding(48.0).child(message).child(button)
}

/// `.folder-card`, `.host-card`
fn tile(t: &Theme) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .px(14.0)
        .py(12.0)
        .radius(R_LG)
        .hover_fill(t.bg_hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .border_layout()
        .focus_ring(2.0, 1.0, t.accent)
        .role("button")
        .focusable(true)
}
const NAME: TextStyle = TextStyle::new(13.0, 600.0).lh(16.9);
const SUB: TextStyle = TextStyle::new(11.0, 400.0).lh(14.3);

fn folder(s: &State, g: &HostGroup) -> El {
    let t = s.theme();
    let id = g.id;
    let key = format!("folder-{id}");
    let more = format!("folder-more-{id}");
    let count = s.data.hosts.iter().filter(|h| h.group_id == Some(id)).count();
    // The arrow gives way to a menu button under the pointer and while the focus is here
    let focused = s.ui.focus_row.as_ref() == Some(&key);
    let arrow = lucide(&icons::CHEVRON_RIGHT, 15.0, 1.5)
        .color(t.text_4)
        .pin(Some(0.0), Some(0.0), None, None)
        .group_opacity(if focused { 0.0 } else { 1.0 }, 0.0)
        .group_focus_within(key.clone());
    let options =
        icon_button(t, &icons::MORE_HORIZONTAL, 15.0, 1.5, "Group options", (t.text_3, t.text_1).into(), t.bg_active)
            .key(more.clone())
            .pin(Some(0.0), Some(0.0), None, None)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let at = At::pressed(tx, more.clone());
                folder_menu(s, id, at, tx);
            });
    let end = el().size(28.0, 28.0).child(arrow).child(stay_with_focus(s, options, &key));
    knows_focus(tile(t), key)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .hover_border(t.border_strong)
        .elevation(t.shadow_1)
        .label(format!("Open group {}", s.pv(&g.name)))
        .on_press(move |s: &mut State, _: &mut Tx| open_group(s, id))
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| folder_menu(s, id, at.into(), tx))
        .child(folder_tile(t.accent_bg, lucide(&icons::FOLDER, 19.0, 1.5).color(t.accent)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(pv(s, &g.name, NAME, t.text_1))
                .child(text(plural(count, "host")).font(SUB).color(t.text_3)),
        )
        .child(end)
}

fn folder_tile(fill: Color, icon: El) -> El {
    row().size(40.0, 40.0).items_center().justify_center().radius(R_MD).fill(fill).child(icon)
}

fn new_folder(t: &Theme) -> El {
    tile(t)
        .key("folder-new")
        .fill(Color::TRANSPARENT)
        .border(1.0, t.border)
        .border_dash(3.0, 3.0)
        .hover_border(t.border_strong)
        .label("New group")
        .on_press(|s: &mut State, tx: &mut Tx| s.new_group(None, tx))
        .child(folder_tile(t.bg_surface_3, lucide(&icons::FOLDER_PLUS, 19.0, 1.5).color(t.text_3)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text("New group").font(NAME).ink((t.text_3, t.text_1)))
                .child(text("Organize hosts into folders").font(SUB).color(t.text_3)),
        )
}

fn card(s: &State, host: &Host) -> El {
    let t = s.theme();
    let id = host.id;
    let selected = s.hosts_classic.selected == Some(id);
    let (status, dot) = match Live::of(s, id) {
        Live::Connected => ("connected", t.success),
        Live::Connecting => ("connecting", t.warning),
        Live::Failed => ("error", t.danger),
        Live::Idle => ("idle", Color::TRANSPARENT),
    };
    let mut sub = match protocol(host) {
        Protocol::Ssh => format!("ssh, {}", host.username),
        p => format!("{}, {}", p.id(), host.address),
    };
    // Inside its folder there is no need to say so
    if host.group_id.is_some() && current_group(s).is_none() {
        sub = format!("{sub} · {}", s.data.group_name(host.group_id));
    }
    let b = tile(t)
        .key(format!("classic-host-{id}"))
        .fill(t.bg_surface)
        .border(1.0, if selected { t.accent } else { t.border })
        .label(format!("{} {}", s.pv(&host.label), s.pv(&sub)))
        .on_press(move |s: &mut State, _: &mut Tx| s.hosts_classic.selected = Some(id))
        .on_double_press(move |s: &mut State, _: &mut Tx| connect(s, id))
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| host_menu(s, id, at.into(), tx))
        // Enter connects, where a click only picks; Space does nothing
        .on_key(move |s: &mut State, e: &KeyEvent, _: &mut Tx| {
            if e.key == Key::Enter {
                connect(s, id);
            }
            e.key == Key::Enter || e.key == Key::Text(" ".into())
        })
        .child(planet(s, host, 40.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(pv(s, &host.label, NAME, t.text_1))
                .child(pv(s, &sub, SUB, t.text_3)),
        )
        .child(el().size(8.0, 8.0).radius(4.0).fill(dot).help(status));
    if selected {
        b.outline(3.0, 0.0, t.accent_bg)
    } else {
        b.hover_border(t.border_strong).elevation(t.shadow_1)
    }
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::state::View;
    use crate::testing::Ui;

    fn classic(prepare: impl FnOnce(&mut State)) -> Ui {
        Ui::new(|s| {
            s.settings.hosts_layout = "classic".into();
            prepare(s);
        })
    }
    fn labels<'a>(hosts: &[&'a Host]) -> Vec<&'a str> {
        hosts.iter().map(|h| &*h.label).collect()
    }

    #[test]
    fn a_folder_opens_on_its_hosts_and_the_way_back_leaves_it() {
        let mut ui = classic(|_| {});
        ui.click("Find a host");
        ui.type_text("prod");
        assert!(ui.sees("Matching groups") && !ui.sees("New group") && !ui.sees("macbook"));
        ui.click("Open group Production");
        assert_eq!(ui.s().hosts_classic.query.text, "");
        assert_eq!(labels(&hosts(ui.s())), ["web-01", "web-02", "db-primary"]);
        assert!(ui.sees("New host in group") && ui.sees("3 hosts") && !ui.sees("Groups") && !ui.sees("ssh, deploy · "));
        ui.click("Back to all hosts");
        assert!(ui.sees("Groups") && ui.sees("macbook") && ui.sees("ssh, deploy · Production"));
        // The folders slide in once the hosts have slid out
        for _ in 0..5 {
            ui.settle();
        }
        ui.right_click("Open group Homelab");
        ui.click("Rename group");
        assert_eq!(ui.s().dialogs.group.as_ref().map(|d| &*d.name.text), Some("Homelab"));
        assert!(current_group(ui.s()).is_none());
    }

    #[test]
    fn a_search_covers_every_host_or_the_open_folder() {
        let mut ui = classic(|_| {});
        ui.click("Find a host");
        ui.type_text("OPS");
        // By username, in a team
        assert_eq!(labels(&hosts(ui.s())), ["bastion"]);
        assert!(ui.sees("Nusantara Ops") && !ui.sees("Groups"));
        ui.type_text("zz");
        assert!(ui.sees("No matches for “OPSzz”") && !ui.sees("Nusantara Ops"));
        // Nothing to connect to
        ui.click("Connect");
        ui.key(Key::Enter);
        assert!(ui.s().ui.view == View::Hosts && ui.s().dialogs.host.is_none());
        ui.0.update(|s, _| open_group(s, 2));
        ui.settle();
        ui.click("Find a host");
        ui.type_text("web");
        assert!(hosts(ui.s()).is_empty() && ui.sees("Matches in this group"));
    }

    #[test]
    fn an_unknown_address_becomes_a_host_of_the_folder() {
        let mut ui = classic(|s| open_group(s, 1));
        ui.click("Find a host");
        ui.type_text("root@203.0.113.77");
        assert!(ui.sees("Resolving address…") && ui.sees("Add & connect"));
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.host.is_some() && ui.sees("203.0.113.77"));
    }

    #[test]
    fn a_click_picks_and_a_menu_asks_before_deleting() {
        let mut ui = classic(|_| {});
        ui.click("web-01");
        assert!(ui.s().hosts_classic.selected == Some(1) && ui.sees("Close details"));
        ui.key(Key::Escape);
        assert!(!ui.sees("Close details"));
        ui.right_click("web-02");
        assert_eq!(ui.s().hosts_classic.selected, Some(2));
        ui.click("Delete");
        assert!(ui.sees("Delete “web-02”?"));
        ui.click("Cancel");
        assert_eq!(ui.s().hosts_classic.selected, Some(2));
        // The page starts over when it is opened again
        ui.click("Keychain");
        ui.click("Hosts");
        assert!(ui.s().hosts_classic.selected.is_none());
    }

    #[test]
    fn a_double_click_connects() {
        // To the session that is already open: the sample data cannot open one
        let mut ui = classic(|s| {
            let kind = crate::sessions::Kind::Ssh;
            s.attach(7, kind, Some(1), "web-01".into(), "192.0.2.10".into(), None, false, &mut Tx::default());
            s.open_view(View::Hosts);
        });
        ui.double_click("web-01 ssh, deploy · Production");
        assert!(ui.s().ui.view == View::Session(7));
    }

    #[test]
    fn deleting_the_open_folder_leaves_it() {
        let mut ui = classic(|s| open_group(s, 1));
        ui.click("Group options");
        ui.click("Delete group");
        assert!(ui.sees("Its hosts are kept and become ungrouped."));
        ui.click("Delete group");
        assert!(ui.s().hosts_classic.group.is_none());
    }

    #[test]
    fn a_viewer_cannot_change_a_team() {
        let mut ui = classic(|s| s.cloud.teams[0].role = "viewer".into());
        assert!(ui.sees("View only") && !ui.sees("New host in Nusantara Ops"));
        ui.0.update(|s, _| s.hosts_classic.selected = Some(11));
        ui.settle();
        assert!(ui.sees("Close details") && !ui.sees("Delete host"));
    }

    #[test]
    fn it_says_why_a_list_is_empty() {
        let mut ui = classic(|s| s.data.hosts.retain(|h| h.team_id.is_some()));
        assert!(ui.sees("No personal hosts. Your teams’ hosts are below."));
        ui.0.update(|s, _| s.data.hosts.clear());
        ui.settle();
        assert!(ui.sees("No hosts yet") && ui.sees("Import hosts"));
        ui.0.update(|s, _| {
            s.data.hosts = crate::fixtures::state().data.hosts;
            s.data.hosts.retain(|h| h.group_id != Some(3));
            open_group(s, 3);
        });
        ui.settle();
        assert!(ui.sees("Nothing in “Homelab” yet.") && ui.sees("Add host to this group"));
    }
}
