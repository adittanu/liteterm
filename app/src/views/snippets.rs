//! Saved commands.

use crate::icons;
use crate::logic::{matches_query, plural};
use crate::sessions::{Status, Tab};
use crate::state::{State, ToastKind, act};
use crate::theme::{BASE, R_MD, R_SM, SM, StyleExt};
use crate::ui::form::search_field;
use crate::ui::menu::{At, Item};
use crate::ui::page::{self, ROW_TITLE};
use crate::ui::select::{Choice, select_small};
use crate::ui::{Btn, HOVER, InkExt, PRESS, Tone, break_all, btn, btn_icon, button, chip, enabled, lucide, pv};
use liteterm_core::store::models::Snippet;
use rune::{Color, Cx, El, TextEdit, Tx, col, el, row, text};

#[derive(Default)]
pub struct Snippets {
    query: TextEdit,
    /// The terminal picked to run in
    chosen: Option<u32>,
}

pub fn entered(s: &mut State) {
    s.snippets = Snippets::default();
}

fn connected(s: &State) -> impl Iterator<Item = &Tab> {
    s.sessions.tabs.iter().filter(|t| t.status == Status::Connected)
}

/// Where a command goes, always on show: the terminal picked while it stays
/// connected, else the one used last, else the newest
fn target(s: &State) -> Option<&Tab> {
    let picked = s.snippets.chosen.and_then(|id| connected(s).find(|t| t.id == id));
    picked.or_else(|| s.sessions.run_target(None))
}

// ---- actions ----

fn send(s: &mut State, id: i64, run: bool, tx: &mut Tx) {
    let Some(tab) = target(s) else {
        tx.animated();
        return s.info("Connect to a host or open a local terminal first");
    };
    let (tab, label) = (tab.id, tab.label.clone());
    let Some(snippet) = s.data.snippets.iter().find(|x| x.id == id).cloned() else { return };
    let name = snippet.name.clone();
    let done = move |s: &mut State, command: String, tx: &mut Tx| {
        s.write_session(tab, if run { format!("{command}\n") } else { command });
        let did = if run { "Ran" } else { "Inserted" };
        let show = act(move |s, tx| {
            s.show_session(tab);
            s.focus_terminal(tab, tx);
        });
        tx.animated();
        s.toast_with(ToastKind::Success, format!("{did} “{name}” in {label}"), Some(("Show", show)), 4000);
    };
    s.fill_snippet(&snippet, if run { "Run" } else { "Insert" }, done, tx);
}

fn menu(s: &mut State, id: i64, at: At, tx: &mut Tx) {
    let Some(snippet) = s.data.snippets.iter().find(|x| x.id == id) else { return };
    let read_only = !s.can_edit(snippet.team_id.as_deref());
    let nowhere = target(s).is_none();
    let command = snippet.command.clone();
    let mut items = vec![
        Item::new("Run", &icons::PLAY, move |s, tx| send(s, id, true, tx)).disabled(nowhere),
        Item::new("Insert without running", &icons::TEXT_CURSOR_INPUT, move |s, tx| send(s, id, false, tx))
            .disabled(nowhere),
        Item::new("Copy command", &icons::COPY, move |s, tx| s.copy(tx, command.clone(), "Command copied")),
        Item::new("Edit", &icons::PENCIL, move |s, tx| s.open_snippet(Some(id), tx)).disabled(read_only),
    ];
    items.extend(s.move_items(snippet.team_id.as_deref(), move |s, to, _| {
        let vault = s.team_name(to.as_deref()).to_string();
        s.move_snippet(id, to, move |s, result, tx| {
            tx.animated();
            match result {
                Ok(snippet) => s.ok(format!("Moved “{}” to {vault}", snippet.name)),
                Err(e) => s.error(format!("Could not move: {e}")),
            }
        });
    }));
    let snippet = snippet.clone();
    items.push(
        Item::new("Delete", &icons::TRASH_2, move |s, _| remove(s, &snippet)).danger().disabled(read_only),
    );
    s.open_menu(at, items, tx);
}

/// Gone at once; Undo puts it back
fn remove(s: &mut State, snippet: &Snippet) {
    let gone = snippet.clone();
    s.remove_snippet(snippet.id, move |s, result, tx| {
        tx.animated();
        if let Err(e) = result {
            return s.error(format!("Could not delete: {e}"));
        }
        let message = format!("Deleted “{}”", gone.name);
        let undo = act(move |s, _| {
            let Snippet { name, command, team_id, .. } = gone.clone();
            s.save_snippet(None, name, command, team_id, |s, result, tx| {
                if let Err(e) = result {
                    tx.animated();
                    s.error(e);
                }
            });
        });
        s.toast_with(ToastKind::Info, message, Some(("Undo", undo)), 6000);
    });
}

// ---- drawing ----

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let all = &s.data.snippets;
    let new = || {
        button(t, Btn::Primary, Some((&icons::PLUS, 14.0, 2.0)), "New snippet")
            .on_press(|s: &mut State, tx: &mut Tx| s.open_snippet(None, tx))
    };
    let mut page = page::page().child(page::header(
        t,
        "Snippets",
        all.len(),
        Some("Commands you type often, one click from any connected terminal."),
        vec![new()],
    ));
    if !all.is_empty() {
        page = page.child(toolbar(s));
    }
    let query = &s.snippets.query.text;
    let mut listed: Vec<_> = all.iter().filter(|x| matches_query(query, &[&x.name, &x.command])).collect();
    listed.sort_by_key(|x| (x.sort, x.id));
    let content = if all.is_empty() {
        page::empty_hero(
            t,
            &icons::SCROLL_TEXT,
            "No snippets yet",
            "Save the commands you keep retyping — restarts, log tails, deploys — and send them to a terminal in one click.",
            vec![new()],
        )
    } else if listed.is_empty() {
        page::no_results(t, format!("No snippets match “{}”", query.trim()))
    } else {
        let target = target(s);
        let width = cx.layout(COMMAND).map_or(743.0, |r| r[2]) - 20.0;
        let row = |(i, x)| snippet_row(s, x, target, (i == 0).then_some(COMMAND), width);
        page::inset_list(t, 14.0, listed.into_iter().enumerate().map(row))
    };
    page.child(page::page_scroll(t, "snippets-scroll", content))
}

fn toolbar(s: &State) -> El {
    let t = s.theme();
    let search = search_field(
        s,
        "snippets-search",
        &s.snippets.query,
        "Search names and commands",
        "Search snippets",
        |s| &mut s.snippets.query,
    );
    let live: Vec<_> = connected(s).collect();
    let target = target(s);
    let fixed = || row().h(32.0).max_w(220.0).shrink().items_center().gap(7.0).px(10.0).radius(R_MD);
    let run_in = match target {
        Some(tab) if live.len() > 1 => {
            let choices = live.iter().map(|t| Choice::new(t.id, &t.label).hint(&t.address)).collect();
            let pick = |s: &mut State, id, _: &mut Tx| s.snippets.chosen = Some(id);
            select_small(s, "snippets-target", choices, &tab.id, pick).label("Run in").w(200.0)
        }
        Some(tab) => fixed()
            .fill(t.bg_surface)
            .border(1.0, t.border)
            .border_layout()
            .help(s.pv(&tab.address))
            .child(el().size(7.0, 7.0).radius(3.5).fill(t.success))
            .child(pv(s, &tab.label, BASE, t.text_1)),
        None => fixed()
            .fill(Color::TRANSPARENT)
            .hover_fill(t.bg_hover)
            .border(1.0, t.border)
            .border_layout()
            .border_dash(3.0, 2.0)
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .press_scale(0.97)
            .press_motion(PRESS, PRESS)
            .role("button")
            .label("No terminal — open local")
            .help("Open a local terminal")
            .focusable(true)
            .on_press(|s: &mut State, _: &mut Tx| s.connect_local())
            .child(lucide(&icons::SQUARE_TERMINAL, 13.0, 1.5).ink((t.text_3, t.text_1)))
            .child(text("No terminal — open local").font(BASE).ink((t.text_3, t.text_1))),
    };
    page::toolbar(vec![
        search.w(320.0).shrink(),
        el().grow(1.0),
        text("Run in").font(SM).color(t.text_3),
        run_in,
    ])
}

/// The first command's box: they are all as wide
const COMMAND: &str = "snippets-command";

fn snippet_row(s: &State, x: &Snippet, target: Option<&Tab>, command_key: Option<&str>, width: f32) -> El {
    let t = s.theme();
    let id = x.id;
    let row_key = format!("snippet-{id}");
    let mut title = row().min_w(0.0).items_center().gap(8.0).child(
        text(x.name.clone()).font(ROW_TITLE).color(t.text_1).shrink().truncate(),
    );
    let lines = x.command.split('\n').count();
    if lines > 1 {
        title = title.child(chip(t, Tone::Quiet, plural(lines, "line")));
    }
    let code = SM.leading(1.5).mono();
    let mut command = col()
        .w_full()
        .px(9.0)
        .py(6.0)
        .radius(R_SM)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .child(text(break_all(&x.command, code, width)).font(code).color(t.text_2).wrap_anywhere().max_lines(3));
    if let Some(key) = command_key {
        command = command.key(key.to_string());
    }
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .radius(R_SM)
        .role("button")
        .label(format!("Edit {}", x.name))
        .focusable(true)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            // A team snippet this account only views can't be changed here
            let team = s.data.snippets.iter().find(|x| x.id == id).and_then(|x| x.team_id.as_deref());
            if s.can_edit(team) {
                s.open_snippet(Some(id), tx);
            }
        })
        .child(title.children(page::vault_chip(s, x.team_id.as_deref())))
        .child(command);

    let copy = x.command.clone();
    let more_key = format!("snippet-more-{id}");
    let insert = btn_icon(t, &icons::TEXT_CURSOR_INPUT, 14.0, 1.5, format!("Insert {} without running", x.name))
        .help("Insert without running")
        .on_press(move |s: &mut State, tx: &mut Tx| send(s, id, false, tx));
    let actions = page::row_actions([
        if target.is_some() { insert } else { insert.disabled(true).inert().opacity(0.35) },
        btn_icon(t, &icons::COPY, 14.0, 1.5, format!("Copy {}", x.name))
            .help("Copy command")
            .on_press(move |s: &mut State, tx: &mut Tx| s.copy(tx, copy.clone(), "Command copied")),
        btn_icon(t, &icons::MORE_HORIZONTAL, 15.0, 1.5, format!("Options for {}", x.name)).key(more_key.clone()).on_press(
            move |s: &mut State, tx: &mut Tx| {
                let at = At::pressed(tx, more_key.clone());
                menu(s, id, at, tx);
            },
        ),
    ]);

    let (label, help) = match target {
        Some(tab) => (s.pv(&format!("Run {} in {}", x.name, tab.label)), s.pv(&format!("Run in {}", tab.label))),
        None => (format!("Run {}", x.name), "No connected terminal".into()),
    };
    let ink = (t.text_1, t.accent);
    let run = btn(t, Btn::Secondary)
        .gap(5.0)
        .py(4.0)
        .pl(8.0)
        .pr(9.0)
        .mt(1.0)
        .hover_fill(t.accent_bg)
        .hover_border(t.accent.alpha(0.35))
        .label(label)
        .help(help)
        .child(lucide(&icons::PLAY, 12.0, 2.0).ink(ink))
        .child(text("Run").font(SM.w(500.0)).ink(ink))
        .on_press(move |s: &mut State, tx: &mut Tx| send(s, id, true, tx));

    let actions = page::stay_with_focus(s, actions, &row_key);
    page::knows_focus(page::list_row(t), row_key)
        .items_start()
        .py(12.0)
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| menu(s, id, at.into(), tx))
        .child(main)
        .child(actions.mt(1.0))
        .child(enabled(run, target.is_some()))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::sessions::Kind;
    use crate::state::View;
    use crate::testing::Ui;
    use rune::{Key, Mods};

    fn connect(s: &mut State, id: u32, label: &str) {
        s.attach(id, Kind::Ssh, Some(1), label.into(), "192.0.2.10".into(), None, true, &mut Tx::default());
        s.sessions.tab_mut(id).unwrap().status = Status::Connected;
    }

    #[test]
    fn a_command_runs_with_the_values_typed_and_starts_from_them_next_time() {
        let mut ui = Ui::new(|s| {
            connect(s, 1, "web-01");
            s.open_view(View::Snippets);
        });
        ui.click("Run Tail service log in web-01");
        // The first value has the keyboard, the second has its default
        ui.type_text("nginx");
        assert!(ui.sees("journalctl -u nginx -f --since \"10 min ago\""));
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.snippet_vars.is_some());
        ui.type_text("1h");
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.snippet_vars.is_none() && ui.sees("Ran “Tail service log” in web-01"));
        ui.click("Insert Tail service log without running");
        assert!(ui.sees("journalctl -u nginx -f --since \"1h\""));
        // A label takes the keyboard to its field
        let [x, y, ..] = ui.0.elements().iter().find(|e| e.text.as_deref() == Some("Since")).unwrap().rect;
        ui.click_at(x + 4.0, y + 4.0);
        ui.type_text("5m");
        assert!(ui.sees("--since \"1h5m\""));
        ui.click("Cancel");
        // Nothing to ask for: it goes at once
        ui.click("Insert Disk usage without running");
        assert!(ui.sees("Inserted “Disk usage” in web-01"));
    }

    #[test]
    fn it_runs_where_the_toolbar_says() {
        let mut ui = Ui::new(|s| {
            connect(s, 1, "web-01");
            connect(s, 2, "web-02");
            s.open_view(View::Snippets);
        });
        assert!(ui.sees("Run Disk usage in web-02"));
        ui.click("Run in");
        ui.click("web-01");
        assert!(ui.sees("Run Disk usage in web-01"));
        ui.0.update(|s, _| s.sessions.tab_mut(1).unwrap().status = Status::Closed);
        ui.settle();
        assert!(ui.sees("Run Disk usage in web-02"));
        ui.0.update(|s, _| s.sessions.tab_mut(2).unwrap().status = Status::Closed);
        ui.settle();
        assert!(ui.sees("No terminal — open local"));
    }

    #[test]
    fn a_new_one_takes_its_name_from_the_command() {
        let mut ui = Ui::new(|s| s.open_view(View::Snippets));
        ui.click("New snippet");
        let ctrl = Mods { ctrl: true, cmd: !cfg!(target_os = "macos"), ..Mods::default() };
        ui.press(Key::Enter, ctrl);
        assert!(ui.sees("Enter a command"));
        ui.type_text("uptime");
        ui.key(Key::Enter);
        ui.type_text("free -m");
        let command = |ui: &Ui| ui.s().dialogs.snippet.as_ref().unwrap().command.text.clone();
        assert_eq!(command(&ui), "uptime\nfree -m");
        assert!(ui.sees("uptime") && !ui.sees("Enter a command") && !ui.sees("Saving…"));
        ui.press(Key::Enter, ctrl);
        assert!(ui.sees("Saving…"));
        assert_eq!(command(&ui), "uptime\nfree -m");
    }

    #[test]
    fn the_command_box_grows_with_its_lines_not_with_a_long_one() {
        let mut ui = Ui::new(|s| s.open_view(View::Snippets));
        ui.click("New snippet");
        let height = |ui: &Ui| {
            let all = ui.0.elements();
            // Between the labels: what is in the box scrolls
            let y = |label| all.iter().rfind(|e| e.text.as_deref() == Some(label)).expect("a label").rect[1];
            y("Name") - y("Command")
        };
        let empty = height(&ui);
        ui.type_text(&"echo long ".repeat(40));
        assert_eq!(height(&ui), empty);
        for _ in 0..4 {
            ui.key(Key::Enter);
        }
        assert!(height(&ui) > empty);
    }

    #[test]
    fn a_team_snippet_that_can_only_be_viewed_does_not_open() {
        let mut ui = Ui::new(|s| {
            s.cloud.teams.iter_mut().for_each(|t| t.role = "viewer".into());
            s.open_view(View::Snippets);
        });
        ui.click("Edit Restart deployment");
        assert!(ui.s().dialogs.snippet.is_none());
        ui.click("Edit Disk usage");
        assert!(ui.sees("Edit Snippet") && ui.sees("df -h | sort -k5 -r"));
    }

    #[test]
    fn the_options_open_from_the_keyboard_too() {
        let mut ui = Ui::new(|s| s.open_view(View::Snippets));
        ui.0.update(|_, tx| tx.focus("snippet-more-1", true));
        ui.settle();
        ui.key(Key::Enter);
        assert!(ui.sees("Copy command"));
    }
}
