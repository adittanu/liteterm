//! The page as a person uses it. Without a core nothing is really read or
//! changed: the tests answer what a pane asked for.

use super::pane::{Creating, Pane};
use super::*;
use crate::testing::Ui;
use rune::{Key, Mods, PhysicalInput, PointerButton};

const CTRL: Mods = Mods { ctrl: true, cmd: true, shift: false, alt: false, logo: false };

pub fn open() -> Ui {
    let mut ui = Ui::new(|s| sample(s, None, &mut Tx::default()));
    // The right pane shows a server without a terminal of its own
    act(&mut ui, |s, tx| {
        let p = &mut s.sftp.panes[1];
        (p.host, p.host_label, p.session) = (Some(1), "web-01".into(), Some(7));
        pane::home_found(s, 1, s.sftp.panes[1].token, "/home/deploy".into());
        answer(s, 1, Ok(crate::fixtures::command("sftp_list")), tx);
    });
    ui
}

pub fn act(ui: &mut Ui, f: impl FnOnce(&mut State, &mut Tx)) {
    ui.0.update(f);
    ui.settle();
}

fn reply(ui: &mut Ui, side: Side, files: Result<&[&str], &str>) {
    let files = files.map(|names| names.iter().map(|n| file(n)).collect()).map_err(String::from);
    act(ui, |s, tx| answer(s, side, files, tx));
}

/// A folder when its name ends with "/"
fn file(name: &str) -> FileEntry {
    let kind = if name.ends_with('/') { "dir" } else { "file" };
    let name = name.trim_end_matches('/').to_string();
    FileEntry { name, kind: kind.into(), size: 1, mtime: 0, permissions: None }
}

fn pane(ui: &Ui, side: Side) -> &Pane {
    &ui.s().sftp.panes[side]
}

fn selected(ui: &Ui, side: Side) -> Vec<String> {
    pane(ui, side).selection().iter().map(|e| e.name.clone()).collect()
}

/// The folder a pane is reading
pub fn wanted(ui: &Ui, side: Side) -> Option<&str> {
    pane(ui, side).wanted.as_ref().map(|(path, _)| path.as_str())
}

fn said(ui: &Ui) -> &str {
    ui.s().ui.toasts.last().map_or("", |t| &t.message)
}

fn hold(ui: &mut Ui, mods: Mods) {
    ui.0.physical_input(PhysicalInput::Modifiers(mods));
}

fn middle(ui: &Ui, name: &str) -> (f32, f32) {
    let all = ui.0.elements();
    let e = all.iter().rfind(|e| e.label.as_deref() == Some(name)).expect(name);
    (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0)
}

fn drag(ui: &mut Ui, from: &str, (x, y): (f32, f32)) {
    let (a, b) = middle(ui, from);
    ui.0.pointer_move(a, b);
    ui.0.pointer_down(a, b);
    ui.0.pointer_move(a + 4.0, b);
    ui.settle();
    assert!(ui.s().sftp.drag.is_none(), "a small movement is still a click");
    for i in 1..=4 {
        let part = i as f32 / 4.0;
        ui.0.pointer_move(a + (x - a) * part, b + (y - b) * part);
        ui.settle();
    }
}

#[test]
fn the_mouse_selects_as_in_a_file_manager() {
    let mut ui = open();
    ui.click("Projects");
    hold(&mut ui, Mods { shift: true, ..Mods::default() });
    ui.click("notes.md");
    assert_eq!(selected(&ui, 0), ["Projects", "backup.tar.gz", "notes.md"]);
    hold(&mut ui, CTRL);
    ui.click("backup.tar.gz");
    ui.click("todo.txt");
    hold(&mut ui, Mods::default());
    assert_eq!(selected(&ui, 0), ["Projects", "notes.md", "todo.txt"]);
    assert!(ui.sees("of 7 selected"));

    // Beside the files: nothing
    ui.click_at(300.0, 600.0);
    assert!(selected(&ui, 0).is_empty() && ui.sees("7 items"));
}

#[test]
fn the_keyboard_walks_selects_and_finds() {
    let mut ui = open();
    ui.click("Downloads");
    let shift = Mods { shift: true, ..Mods::default() };
    ui.key(Key::Down);
    assert_eq!(selected(&ui, 0), ["Projects"]);
    ui.press(Key::Down, shift);
    ui.press(Key::Down, shift);
    assert_eq!(selected(&ui, 0), ["Projects", "backup.tar.gz", "notes.md"]);
    ui.key(Key::End);
    assert_eq!(selected(&ui, 0), ["todo.txt"]);
    ui.type_text("ph");
    assert_eq!(selected(&ui, 0), ["photo.png"]);
    ui.press(Key::Command('a'), CTRL);
    assert_eq!(selected(&ui, 0).len(), 7);
    ui.key(Key::Escape);
    assert!(selected(&ui, 0).is_empty());
    ui.key(Key::Up);
    assert_eq!(selected(&ui, 0), ["todo.txt"], "from nowhere, up starts at the end");
}

#[test]
fn folders_open_and_lead_back() {
    let mut ui = open();
    ui.double_click("Projects");
    assert_eq!(wanted(&ui, 0), Some("/home/sari/Projects"));
    reply(&mut ui, 0, Ok(&["app/", "readme.md"]));
    assert!(ui.sees("readme.md") && !ui.sees("photo.png"));

    ui.click("readme.md");
    ui.key(Key::Backspace);
    reply(&mut ui, 0, Ok(&["Projects/", "photo.png"]));
    assert_eq!((pane(&ui, 0).path.as_str(), &*selected(&ui, 0)), ("/home/sari", &["Projects".to_string()][..]));
    ui.press(Key::Left, Mods { alt: true, ..Mods::default() });
    assert_eq!(wanted(&ui, 0), Some("/home/sari/Projects"));
    reply(&mut ui, 0, Ok(&["app/"]));
    ui.click_at(99.0, 100.0);
    assert_eq!(wanted(&ui, 0), Some("/home/sari"));
    // The mouse's side buttons
    reply(&mut ui, 0, Ok(&["Projects/"]));
    ui.0.button_down(300.0, 400.0, PointerButton::Back);
    ui.0.button_up(300.0, 400.0, PointerButton::Back);
    ui.settle();
    assert_eq!(wanted(&ui, 0), Some("/home/sari/Projects"));
}

#[test]
fn a_folder_that_cannot_be_opened_leaves_the_pane_where_it_is() {
    let mut ui = open();
    ui.double_click("Projects");
    reply(&mut ui, 0, Err("Permission denied"));
    assert!(ui.sees("photo.png"));
    assert_eq!(said(&ui), "Couldn’t open “Projects”: Permission denied");

    // The open one can't be read any more
    ui.click("photo.png");
    ui.key(Key::Function(5));
    reply(&mut ui, 0, Err("Gone"));
    assert!(ui.sees("Couldn’t open this folder") && ui.sees("Gone"));
    ui.click("Try again");
    reply(&mut ui, 0, Ok(&["photo.png"]));
    assert_eq!(selected(&ui, 0), ["photo.png"], "still there, so still selected");
}

#[test]
fn only_the_last_folder_asked_for_shows() {
    let mut ui = open();
    ui.double_click("Projects");
    let old = pane(&ui, 0).token;
    ui.double_click("Documents");
    act(&mut ui, |s, tx| pane::arrived(s, 0, old, Ok(vec![file("late.txt")]), tx));
    assert!(!ui.sees("late.txt"));
    assert_eq!(wanted(&ui, 0), Some("/home/sari/Documents"));

    // A server that goes away says so, and its answers no longer count
    ui.double_click("releases");
    let old = pane(&ui, 1).token;
    ui.click("More actions for web-01");
    ui.click("Close this server");
    act(&mut ui, |s, tx| pane::arrived(s, 1, old, Ok(vec![file("late.txt")]), tx));
    assert!(ui.sees("Browse a server") && !ui.sees("late.txt"));
}

#[test]
fn a_name_is_changed_in_place() {
    let mut ui = open();
    ui.click("backup.tar.gz");
    ui.key(Key::Function(2));
    ui.type_text("old.tar");
    assert_eq!(pane(&ui, 0).renaming.as_ref().map(|r| r.name.text.as_str()), Some("old.tar.gz"));
    ui.key(Key::Enter);
    assert!(pane(&ui, 0).renaming.is_none() && pane(&ui, 0).focused);

    // Taken by another file; and Escape keeps the name
    ui.key(Key::Function(2));
    ui.press(Key::Command('a'), CTRL);
    ui.type_text("notes.md");
    ui.key(Key::Enter);
    assert_eq!(said(&ui), "“notes.md” already exists here");
    ui.key(Key::Function(2));
    ui.type_text("x");
    ui.key(Key::Escape);
    assert!(pane(&ui, 0).renaming.is_none() && pane(&ui, 0).focused);
    assert_eq!(selected(&ui, 0), ["backup.tar.gz"]);

    // Clicking elsewhere takes what was typed
    ui.key(Key::Function(2));
    ui.type_text("a/b");
    ui.click("photo.png");
    assert!(pane(&ui, 0).focused);
    assert_eq!(said(&ui), "Names can’t contain slashes");
    assert_eq!(selected(&ui, 0), ["photo.png"]);
}

#[test]
fn a_name_is_not_kept_for_a_server_that_is_gone() {
    let mut ui = open();
    ui.click("app.log");
    ui.key(Key::Function(2));
    ui.type_text("a/b");
    act(&mut ui, |s, _| pane::session_gone(s, 1));
    assert!(ui.sees("Disconnected from web-01") && ui.s().ui.toasts.is_empty());
}

#[test]
fn a_new_folder_gets_its_name_in_the_list() {
    let mut ui = open();
    let name = |ui: &Ui| pane(ui, 1).creating.as_ref().map(|c: &Creating| c.name.text.clone());
    ui.click_at(1146.0, 100.0);
    assert_eq!(name(&ui).as_deref(), Some("New folder"));
    // Untouched, it goes away with the keyboard
    ui.click("app.log");
    assert_eq!(name(&ui), None);

    ui.press(Key::Command('n'), Mods { shift: true, ..CTRL });
    act(&mut ui, |s, tx| {
        s.ui.view = crate::state::View::Sftp;
        pane::start_create(s, 1, tx);
    });
    ui.type_text("shared");
    ui.key(Key::Enter);
    assert_eq!(said(&ui), "“shared” already exists here");
    ui.type_text("2");
    ui.key(Key::Enter);
    ui.key(Key::Escape);
    assert_eq!(name(&ui), None);
    assert!(pane(&ui, 1).focused);
}

#[test]
fn a_menu_leaves_the_keyboard_with_the_list() {
    let mut ui = open();
    ui.right_click("notes.md");
    assert!(ui.sees("Rename") && pane(&ui, 0).focused);
    ui.key(Key::Escape);
    assert!(pane(&ui, 0).focused && !pane(&ui, 0).ring);
    ui.key(Key::Down);
    assert_eq!((&*selected(&ui, 0), pane(&ui, 0).ring), (&["photo.png".to_string()][..], true));

    // Tab stops at the list too, and shows where it is
    let mut ui = open();
    for _ in 0..30 {
        if !pane(&ui, 0).focused {
            ui.key(Key::Tab);
        }
    }
    assert!(pane(&ui, 0).focused && pane(&ui, 0).ring);
}

#[test]
fn deleting_is_for_servers_and_asks_first() {
    let mut ui = open();
    ui.click("photo.png");
    ui.key(Key::Delete);
    assert!(ui.s().ui.confirm.is_none());
    ui.right_click("photo.png");
    assert!(ui.sees("Rename") && ui.sees("Upload to web-01") && !ui.sees("Delete"));
    ui.key(Key::Escape);

    ui.click("releases");
    ui.press(Key::Down, Mods { shift: true, ..Mods::default() });
    ui.key(Key::Delete);
    let asked = ui.s().ui.confirm.as_ref().map(|c| (c.title.as_str(), c.message.as_str()));
    let message = "Folders and everything inside them will be deleted from web-01. This can’t be undone.";
    assert_eq!(asked, Some(("Delete 2 items?", message)));
}

#[test]
fn files_are_dragged_to_the_other_side() {
    let mut ui = open();
    let beside = (900.0, 600.0);
    drag(&mut ui, "notes.md", beside);
    assert!(ui.sees("Upload to web-01 · deploy"));
    let folder = middle(&ui, "releases");
    ui.0.pointer_move(folder.0, folder.1);
    ui.settle();
    assert_eq!(ui.s().sftp.hover, Some(Spot { side: 1, folder: Some("releases".into()) }));
    assert!(!ui.sees("Upload to web-01 · deploy"));
    // Over a file it is the pane again
    let log = middle(&ui, "app.log");
    ui.0.pointer_move(log.0, log.1);
    ui.settle();
    assert_eq!(ui.s().sftp.hover, Some(Spot { side: 1, folder: None }));
    ui.0.key(rune::KeyEvent { key: Key::Escape, mods: Mods::default() });
    ui.settle();
    assert!(ui.s().sftp.drag.is_none() && ui.s().sftp.hover.is_none());
    ui.0.pointer_up(log.0, log.1);
    ui.settle();

    // A name that is taken there
    act(&mut ui, |s, _| pane::refresh(s, 1));
    reply(&mut ui, 1, Ok(&["notes.md", "releases/"]));
    ui.click("todo.txt");
    hold(&mut ui, CTRL);
    ui.click_at(200.0, 165.0 + 4.0 * 30.0);
    hold(&mut ui, Mods::default());
    drag(&mut ui, "todo.txt", beside);
    assert!(ui.sees("2 items"));
    ui.0.pointer_up(beside.0, beside.1);
    ui.settle();
    assert!(ui.s().sftp.drag.is_none());
    let asked = ui.s().ui.confirm.as_ref().map(|c| (c.title.as_str(), c.message.as_str()));
    let message = "“notes.md” already exists in web-01 · deploy. Replacing overwrites it.";
    assert_eq!(asked, Some(("Replace “notes.md”?", message)));
}

#[test]
fn a_pane_takes_its_own_files_only_in_a_folder() {
    let mut ui = open();
    drag(&mut ui, "Projects", (300.0, 600.0));
    assert_eq!(ui.s().sftp.hover, None);
    let itself = middle(&ui, "Projects");
    ui.0.pointer_move(itself.0, itself.1);
    ui.settle();
    assert_eq!(ui.s().sftp.hover, None);
    let other = middle(&ui, "Documents");
    ui.0.pointer_move(other.0, other.1);
    ui.settle();
    assert_eq!(ui.s().sftp.hover, Some(Spot { side: 0, folder: Some("Documents".into()) }));
    ui.0.pointer_up(other.0, other.1);
    ui.settle();
    assert!(ui.s().sftp.drag.is_none() && ui.s().ui.toasts.is_empty());
}

#[test]
fn files_from_another_app_go_to_a_server() {
    let mut ui = open();
    let files = || vec![PathBuf::from("/tmp/app.log")];
    ui.0.drag_files(files(), Some((300.0, 600.0)));
    ui.settle();
    assert!(ui.sees("Drop on a server to upload"));
    ui.0.drag_files_to(Some((900.0, 600.0)));
    ui.settle();
    assert!(ui.sees("Upload to web-01 · deploy") && !ui.sees("Drop on a server to upload"));
    ui.0.drag_files_leave();
    ui.settle();
    assert_eq!(ui.s().sftp.os_hover, None);

    ui.0.drop_files(files(), Some((300.0, 600.0)));
    ui.settle();
    assert_eq!(said(&ui), "Drop files or folders on a server pane to upload them");
    // Beside the lists, and beside the page, it goes to the right pane
    for at in [(300.0, 60.0), (20.0, 600.0), (640.0, 10.0)] {
        let mut ui = open();
        ui.0.drop_files(files(), Some(at));
        ui.settle();
        assert_eq!(ui.s().ui.confirm.as_ref().map(|c| c.title.as_str()), Some("Replace “app.log”?"), "{at:?}");
    }
}

#[test]
fn a_big_folder_stays_quick() {
    let mut ui = open();
    act(&mut ui, |s, _| pane::refresh(s, 0));
    let files: Vec<FileEntry> = (0..50_000).map(|i| file(&format!("log-{i}.txt"))).collect();
    act(&mut ui, |s, tx| answer(s, 0, Ok(files), tx));
    assert!(ui.sees("log-3.txt") && !ui.sees("log-300.txt"));
    ui.click("log-3.txt");
    ui.key(Key::End);
    assert!(ui.sees("log-49999.txt") && !ui.sees("log-3.txt"));

    // Its field comes on screen with the row
    act(&mut ui, |_, tx| tx.scroll_to_instant(pane::files(0), 0.0, 0.0));
    assert!(ui.sees("log-3.txt"));
    ui.key(Key::Function(2));
    ui.type_text("last");
    assert_eq!(pane(&ui, 0).renaming.as_ref().map(|r| r.name.text.as_str()), Some("last.txt"));
}

// ---- the page around the panes ----

fn focused(ui: &Ui) -> Option<String> {
    ui.0.elements().iter().find(|e| e.focused).and_then(|e| e.label.clone())
}

#[test]
fn a_side_is_pointed_at_something_else() {
    let mut ui = open();
    ui.click("web-01");
    assert_eq!(focused(&ui).as_deref(), Some("Search hosts"));
    assert!(ui.sees("Choose a location") && ui.sees("SAVED HOSTS"));
    // Escape empties the search first, then closes
    ui.type_text("zzz");
    assert!(ui.sees("No hosts match “zzz”"));
    ui.key(Key::Escape);
    assert!(ui.sees("staging-api"));
    ui.key(Key::Escape);
    assert!(!ui.sees("Choose a location") && focused(&ui).is_none());

    // The arrows go round, Enter takes the one they are on
    ui.click("web-01");
    ui.type_text("staging");
    ui.key(Key::Down);
    ui.key(Key::Down);
    ui.key(Key::Down);
    ui.key(Key::Enter);
    assert!(ui.sees("Connecting to staging-worker…") && focused(&ui).is_none());
    assert_eq!((ui.s().sftp.active, pane(&ui, 1).host), (1, Some(5)));

    ui.click("Cancel");
    assert!(ui.sees("Browse a server"));
    ui.click("This computer");
    assert!(pane(&ui, 1).local() && !ui.sees("Browse a server"));
}

#[test]
fn a_press_elsewhere_closes_the_choice() {
    let mut ui = open();
    ui.click("This computer");
    assert!(ui.sees("Choose a location"));
    ui.click("app.log");
    assert!(!ui.sees("Choose a location"));
    assert_eq!(selected(&ui, 1), ["app.log"]);
    // On its button it only closes; and the place that shows already stays
    ui.click("web-01");
    ui.click_at(690.0, 63.0);
    assert!(!ui.sees("Choose a location"));
    ui.click("web-01");
    ui.type_text("web-01");
    ui.key(Key::Enter);
    assert!(!ui.sees("Choose a location") && ui.sees("app.log"));
}

#[test]
fn a_host_asked_for_goes_to_the_servers_side() {
    let mut ui = open();
    let ask = |ui: &mut Ui, id| act(ui, |s, tx| s.open_sftp_for(id, tx));
    ask(&mut ui, 1);
    assert_eq!(pane(&ui, 1).session, Some(7), "it is there already");
    ask(&mut ui, 2);
    assert_eq!((pane(&ui, 0).local(), pane(&ui, 1).host), (true, Some(2)));
    // The server may be on the left
    act(&mut ui, |s, tx| {
        pane::choose_host(s, 0, 3, tx);
        pane::choose_local(s, 1, tx);
        s.open_sftp_for(2, tx);
    });
    assert_eq!((pane(&ui, 0).host, pane(&ui, 1).local()), (Some(2), true));
}

#[test]
fn the_line_between_the_panes_moves() {
    let mut ui = open();
    let split = |ui: &Ui| (super::split(ui.s()) * 1000.0).round() / 1000.0;
    let drag = |ui: &mut Ui, from: f32, to: f32| {
        ui.0.pointer_move(from, 400.0);
        ui.0.pointer_down(from, 400.0);
        ui.0.pointer_move((from + to) / 2.0, 410.0);
        ui.0.pointer_move(to, 420.0);
        ui.settle();
        assert!(ui.s().sftp.resizing);
        assert_eq!(ui.0.cursor(), Cursor::ResizeColumn, "though the line stops at three quarters");
        ui.0.pointer_up(to, 420.0);
        ui.settle();
    };
    drag(&mut ui, 624.0, 768.0);
    assert_eq!((split(&ui), ui.s().sftp.resizing), (0.625, false));
    drag(&mut ui, 768.0, 1190.0);
    assert_eq!((split(&ui), ui.s().prefs.get("sftp.split")), (0.75, Some("0.750")));

    // The next visit finds it there; twice pressed it is in the middle again
    act(&mut ui, |s, _| {
        s.open_view(crate::state::View::Hosts);
        s.open_view(crate::state::View::Sftp);
    });
    assert_eq!(split(&ui), 0.75);
    ui.double_click("Resize panes");
    assert_eq!((split(&ui), ui.s().prefs.get("sftp.split")), (0.5, Some("0.500")));

    act(&mut ui, |_, tx| tx.focus("divider", true));
    ui.key(Key::Right);
    assert_eq!(split(&ui), 0.52);
    for _ in 0..20 {
        ui.key(Key::Left);
    }
    assert_eq!(split(&ui), 0.25);
    ui.key(Key::Home);
    assert_eq!(split(&ui), 0.5);
}

#[test]
fn what_lies_over_the_files_takes_nothing() {
    let mut ui = open();
    act(&mut ui, |s, tx| {
        s.track_transfer(Transfer { id: 1, session: 7, name: "big.iso".into(), size: 9, ..Transfer::default() }, tx);
    });
    let tray = middle(&ui, "Transfers");
    drag(&mut ui, "notes.md", tray);
    assert_eq!((ui.s().sftp.hover.as_ref(), ui.0.cursor()), (None, Cursor::Grabbing));
    ui.0.pointer_up(tray.0, tray.1);
    ui.settle();
    assert!(ui.s().ui.confirm.is_none() && ui.s().ui.toasts.is_empty());
    // Files from another app go to the right pane all the same
    ui.0.drag_files(vec![PathBuf::from("/tmp/app.log")], Some(tray));
    ui.settle();
    assert_eq!(ui.s().sftp.os_hover, None);
    ui.0.drop_files(vec![PathBuf::from("/tmp/app.log")], Some(tray));
    ui.settle();
    assert!(ui.s().ui.confirm.is_some());
}
