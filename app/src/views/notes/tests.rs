use super::*;
use crate::editor::Which;
use crate::testing::Ui;
use rune::Mods;

fn page() -> Ui {
    Ui::new(|s| s.open_view(View::Notes))
}

fn cards() -> Ui {
    Ui::new(|s| {
        s.prefs.set("notes.layout", "gallery");
        s.open_view(View::Notes);
    })
}

fn listed(ui: &Ui) -> Vec<i64> {
    matches(ui.s()).iter().map(|n| n.id).collect()
}

fn open(ui: &Ui) -> Option<i64> {
    ui.s().notes.open.as_ref().map(|open| open.id)
}

fn middle_of(ui: &Ui, key: &str) -> [f32; 2] {
    let all = ui.0.elements();
    let [x, y, w, h] = all.iter().find(|e| e.key.as_deref() == Some(key)).expect("it is drawn").rect;
    [x + w / 2.0, y + h / 2.0]
}

fn middle(ui: &Ui, id: i64) -> [f32; 2] {
    middle_of(ui, &key_of(id))
}

/// Presses a note, takes it along these points and holds it there
fn hold(ui: &mut Ui, id: i64, points: &[[f32; 2]]) {
    let [x, y] = middle(ui, id);
    ui.0.pointer_move(x, y);
    ui.0.pointer_down(x, y);
    for [x, y] in points {
        ui.0.pointer_move(*x, *y);
        ui.settle();
    }
}

fn let_go(ui: &mut Ui, [x, y]: [f32; 2]) {
    ui.0.pointer_up(x, y);
    ui.settle();
}

#[test]
fn the_arrows_walk_the_list_and_the_editor_follows() {
    let mut ui = page();
    assert_eq!((listed(&ui), open(&ui)), (vec![1, 2, 3, 4, 5], Some(1)));
    ui.click("Postgres tuning");
    assert_eq!(open(&ui), Some(2));
    ui.key(Key::Down);
    ui.key(Key::Down);
    assert_eq!(open(&ui), Some(4));
    for _ in 0..5 {
        ui.key(Key::Up);
    }
    assert_eq!(open(&ui), Some(1));
    // From the search too, to the picked note
    ui.click("Search notes");
    ui.key(Key::Down);
    ui.key(Key::Down);
    assert_eq!(open(&ui), Some(2));
}

#[test]
fn title_and_text_are_kept_as_they_are_typed() {
    let mut ui = page();
    ui.click("Ideas");
    ui.click("Note title");
    ui.key(Key::End);
    ui.type_text(" for 2027");
    ui.key(Key::Enter);
    ui.key(Key::Enter);
    ui.type_text("[ ] ask #ops");
    let note = ui.s().data.note(5).unwrap();
    assert_eq!(note.title, "Ideas for 2027");
    assert_eq!(note.body, "Automate certificate renewal.\n\n- [ ] ask #ops");
    assert_eq!(note.tags, ["ops"]);
    // The list says the same
    assert!(ui.sees("Ideas for 2027") && ui.sees("Automate certificate renewal. ask #ops"));
}

#[test]
fn each_note_has_its_own_undo() {
    let mut ui = page();
    ui.click("Ideas");
    ui.click("Note body");
    ui.type_text("x");
    ui.click("Homelab IP list");
    let before = ui.s().data.note(3).unwrap().body.clone();
    ui.click("Note body");
    ui.press(Key::Command('z'), Mods { cmd: true, ctrl: true, ..Mods::default() });
    assert_eq!(ui.s().data.note(3).unwrap().body, before);
}

#[test]
fn a_search_a_tag_or_the_archive_lists_fewer() {
    let mut ui = page();
    ui.click("ops");
    assert_eq!(listed(&ui), [1, 4]);
    ui.click("ops");
    ui.click("Archive");
    assert_eq!(listed(&ui), [6]);
    // An editor never shows by itself what the list does not
    assert_eq!(open(&ui), Some(1));
    ui.click("All Notes");
    ui.click("Search notes");
    ui.type_text("192.0.2.5");
    assert_eq!(listed(&ui), [3]);
    ui.type_text("x");
    assert!(ui.sees("No notes match “192.0.2.5x”"));
    ui.key(Key::Escape);
    assert_eq!(listed(&ui).len(), 5);
}

#[test]
fn a_tag_that_is_gone_does_not_hide_the_notes() {
    let mut ui = page();
    ui.click("homelab");
    assert_eq!(listed(&ui), [3]);
    ui.0.update(|s, _| {
        s.edit_note(3, "Homelab IP list".into(), "nothing".into());
        s.notes_changed();
    });
    ui.settle();
    assert_eq!(listed(&ui).len(), 5);
}

#[test]
fn a_dragged_note_takes_the_place_it_is_held_over() {
    let mut ui = page();
    let over = middle(&ui, 4);
    let end = [over[0], over[1] + 20.0];
    hold(&mut ui, 2, &[[over[0], over[1] - 60.0], end]);
    assert!(ui.sees("Drop here to archive"));
    let_go(&mut ui, end);
    assert_eq!((listed(&ui), Sort::of(ui.s()) == Sort::Manual), (vec![1, 3, 4, 2, 5], true));
    // The press picked it, and letting it go pressed nothing else
    assert_eq!(open(&ui), Some(2));

    // A pinned note stays with the pinned ones
    let end = middle(&ui, 1);
    hold(&mut ui, 3, &[end]);
    let_go(&mut ui, end);
    assert_eq!(listed(&ui), [1, 3, 4, 2, 5]);
}

#[test]
fn a_note_dropped_on_the_archive_goes_there() {
    let mut ui = page();
    let end = middle_of(&ui, drag::ZONE);
    hold(&mut ui, 3, &[end]);
    assert!(ui.sees("Release to archive"));
    let_go(&mut ui, end);
    assert_eq!(listed(&ui), [1, 2, 4, 5]);
    assert!(ui.s().data.note(3).unwrap().archived);
}

#[test]
fn a_filtered_list_says_why_nothing_can_be_dragged() {
    let mut ui = page();
    ui.click("ops");
    let end = middle(&ui, 1);
    hold(&mut ui, 4, &[end]);
    let_go(&mut ui, end);
    assert!(ui.sees("Clear the search or tag filter to drag notes"));
    assert_eq!(listed(&ui), [1, 4]);
}

#[test]
fn alt_and_an_arrow_move_a_note() {
    let mut ui = page();
    let alt = Mods { alt: true, ..Mods::default() };
    ui.click("Postgres tuning");
    ui.press(Key::Down, alt);
    ui.press(Key::Down, alt);
    assert_eq!(listed(&ui), [1, 3, 4, 2, 5]);
    ui.press(Key::Up, alt);
    assert_eq!(listed(&ui), [1, 3, 2, 4, 5]);
    // Not over the pinned one
    ui.press(Key::Up, alt);
    ui.press(Key::Up, alt);
    assert_eq!(listed(&ui), [1, 2, 3, 4, 5]);
}

#[test]
fn a_card_opens_over_the_gallery_and_closes_again() {
    let mut ui = cards();
    assert_eq!(open(&ui), None);
    ui.click("Homelab IP list");
    assert_eq!(open(&ui), Some(3));
    ui.click("All notes");
    assert_eq!(open(&ui), None);
    // Its card has the keyboard again
    ui.key(Key::Enter);
    assert_eq!(open(&ui), Some(3));
    ui.click("Note body");
    let escape = KeyEvent { key: Key::Escape, mods: Mods::default() };
    ui.0.update(|s, tx| assert!(crate::views::on_key(s, &escape, tx)));
    ui.settle();
    assert_eq!(open(&ui), None);
}

#[test]
fn a_dragged_card_does_not_open() {
    let mut ui = cards();
    let over = middle(&ui, 4);
    let end = [over[0] + 20.0, over[1]];
    hold(&mut ui, 2, &[[over[0] - 80.0, over[1]], end]);
    let_go(&mut ui, end);
    assert_eq!((listed(&ui), open(&ui)), (vec![1, 3, 4, 2, 5], None));
}

#[test]
fn the_picked_note_is_back_with_the_list() {
    let mut ui = page();
    ui.click("Ideas");
    ui.click("Gallery layout");
    assert_eq!(open(&ui), None);
    ui.click("List layout");
    assert_eq!(open(&ui), Some(5));
}

#[test]
fn the_toolbar_shapes_what_the_caret_is_in() {
    let mut ui = page();
    ui.click("Ideas");
    ui.click("Note body");
    ui.click("Heading 2");
    let body = |ui: &Ui| ui.s().data.note(5).unwrap().body.clone();
    assert_eq!(body(&ui), "## Automate certificate renewal.");
    ui.click("Heading 2");
    ui.click("Checklist");
    assert_eq!(body(&ui), "- [ ] Automate certificate renewal.");
    ui.click("Task item checkbox for Automate certificate renewal.");
    assert_eq!(body(&ui), "- [x] Automate certificate renewal.");
    ui.press(Key::Command('a'), Mods { cmd: true, ctrl: true, ..Mods::default() });
    ui.click("Bold");
    assert_eq!(body(&ui), "- [x] **Automate certificate renewal.**");
    // The buttons for rows come with a table
    assert!(!ui.sees("Add row"));
    ui.key(Key::End);
    ui.click("Insert table");
    ui.click("Add row");
    let table = "- [x] **Automate certificate renewal.**\n\n  |  |  |\n  | --- | --- |\n  |  |  |\n  |  |  |\n";
    assert_eq!(body(&ui), table);
    ui.click("Delete table");
    assert_eq!(body(&ui), "- [x] **Automate certificate renewal.**");
}

#[test]
fn a_team_note_this_account_only_views_cannot_be_changed() {
    let mut ui = Ui::new(|s| {
        s.cloud.teams[0].role = "viewer".into();
        s.open_view(View::Notes);
    });
    ui.click("On-call handover");
    assert!(!ui.sees("Heading 1") && !ui.sees("Delete note"));
    let before = ui.s().data.note(4).unwrap().body.clone();
    ui.click("Note title");
    ui.type_text("x");
    ui.click("Note body");
    ui.type_text("x");
    let note = ui.s().data.note(4).unwrap();
    assert_eq!((&*note.title, &note.body), ("On-call handover", &before));
}

#[test]
fn a_sync_changes_the_open_note_but_never_what_was_just_typed() {
    let mut ui = page();
    ui.click("Ideas");
    ui.click("Note body");
    ui.type_text("a");
    ui.type_text("b");
    let typed = ui.s().data.note(5).unwrap().body.clone();
    // Read before the last letter was saved
    let read = |ui: &mut Ui, body: &str| {
        ui.0.update(|s, _| {
            s.data.notes.iter_mut().find(|n| n.id == 5).unwrap().body = body.into();
            s.notes_changed();
        });
        ui.settle();
    };
    read(&mut ui, &typed.replace("ab", "a"));
    assert_eq!(ui.s().data.note(5).unwrap().body, typed);
    // Written on another device
    read(&mut ui, "Something else");
    assert_eq!(ui.s().body(Which::Page).unwrap().markdown(), "Something else");
    // The caret stays, between whole letters
    ui.key(Key::Home);
    ui.key(Key::Right);
    read(&mut ui, "Één ding");
    ui.type_text("x");
    assert_eq!(ui.s().body(Which::Page).unwrap().markdown(), "xÉén ding");
}

#[test]
fn a_note_another_page_asks_for_shows_whatever_is_filtered() {
    let mut ui = page();
    ui.click("Search notes");
    ui.type_text("zzz");
    ui.0.update(|s, _| {
        s.notes.request = Some(4);
        s.notes_changed();
    });
    ui.settle();
    assert_eq!((open(&ui), listed(&ui).len()), (Some(4), 5));
}

#[test]
fn when_the_open_note_goes_the_one_under_it_opens() {
    let mut ui = page();
    ui.click("Homelab IP list");
    let next = beside(ui.s(), 3);
    assert_eq!((next, beside(ui.s(), 5)), (Some(4), Some(4)));
    ui.0.update(|s, tx| {
        s.data.notes.retain(|n| n.id != 3);
        left(s, 3, next, tx);
    });
    ui.settle();
    assert_eq!(open(&ui), Some(4));
}

// ---- the editor on screen ----

const LONG: &str = "A line that goes on and on until it has to wrap to the next one, because the page is only so wide, \
    and then a little more";

/// A note of this text, with the keyboard at its start
fn text(body: &str) -> Ui {
    let mut ui = Ui::new(|s| {
        s.data.notes[0].body = body.into();
        s.open_view(View::Notes);
    });
    ui.0.update(|s, tx| s.focus_end(Which::Page, tx));
    ui.press(Key::Home, Mods { ctrl: true, ..Mods::default() });
    ui
}

fn caret(ui: &Ui) -> usize {
    ui.s().body(Which::Page).unwrap().draft.sel.caret().expect("one caret")
}

fn body(ui: &Ui) -> &str {
    &ui.s().data.notes[0].body
}

fn with_ctrl(ui: &mut Ui, c: char) {
    ui.press(Key::Command(c), Mods { cmd: true, ctrl: true, ..Mods::default() });
}

/// In the window: the place in the middle of a text's first line, `x` from its left
fn on(ui: &Ui, key: &str, x: f32) -> [f32; 2] {
    let all = ui.0.elements();
    let [left, top, ..] = all.iter().find(|e| e.key.as_deref() == Some(key)).expect("it is drawn").rect;
    [left + x, top + 11.0]
}

#[test]
fn up_and_down_go_by_the_lines_on_screen() {
    let mut ui = text(&format!("{LONG}\n\nshort"));
    assert_eq!(caret(&ui), 1);
    ui.key(Key::End);
    let wrap = caret(&ui);
    assert!(wrap > 40 && wrap < LONG.len());
    ui.key(Key::Home);
    assert_eq!(caret(&ui), 1);
    ui.key(Key::Down);
    // The second line starts where the first one ended
    assert_eq!(caret(&ui), wrap);
    ui.key(Key::End);
    assert_eq!(caret(&ui), 1 + LONG.len());
    ui.key(Key::Down);
    assert_eq!(caret(&ui), LONG.len() + 3 + "short".len());
    ui.key(Key::Down);
    ui.type_text("!");
    assert!(body(&ui).ends_with("short!"));
}

#[test]
fn a_drag_over_the_text_selects_it() {
    let mut ui = text("one\n\ntwo\n\nthree");
    let ([x, y], [to, down]) = (on(&ui, "note-body.0", 1.0), on(&ui, "note-body.1", 200.0));
    ui.0.pointer_move(x, y);
    ui.0.pointer_down(x, y);
    ui.0.pointer_move(to, down);
    ui.settle();
    let_go(&mut ui, [to, down]);
    ui.type_text("x");
    assert_eq!(body(&ui), "x\n\nthree");
}

#[test]
fn two_clicks_take_the_word() {
    let mut ui = text("one two");
    let [x, y] = on(&ui, "note-body.0", 35.0);
    for _ in 0..2 {
        ui.click_at(x, y);
    }
    ui.type_text("three");
    assert_eq!(body(&ui), "one three");
}

#[test]
fn what_is_copied_pastes_with_its_shape() {
    let mut ui = text("- one **two**\n- three");
    with_ctrl(&mut ui, 'a');
    with_ctrl(&mut ui, 'c');
    let (copied, _) = ui.s().body(Which::Page).unwrap().draft.copied().unwrap();
    ui.press(Key::End, Mods { ctrl: true, ..Mods::default() });
    ui.key(Key::Enter);
    ui.key(Key::Enter);
    ui.0.update(|s, tx| crate::editor::body::pasted(s, Which::Page, None, &copied, false, tx));
    assert_eq!(body(&ui), "- one **two**\n- three\n\n\n* one **two**\n* three");
}

#[test]
fn the_page_scrolls_to_what_the_keys_lead_to() {
    let mut ui = text(&format!("{}---", "line\n\n".repeat(60)));
    let in_window = |ui: &Ui, key: &str| {
        let all = ui.0.elements();
        let [_, y, ..] = all.iter().find(|e| e.key.as_deref() == Some(key)).expect("it is drawn").rect;
        (80.0..760.0).contains(&y)
    };
    assert!(in_window(&ui, "note-body.0") && !in_window(&ui, "note-body.59"));
    ui.press(Key::End, Mods { ctrl: true, ..Mods::default() });
    assert!(in_window(&ui, "note-body.59"));
    ui.key(Key::Right);
    assert!(ui.s().body(Which::Page).unwrap().draft.sel.caret().is_none() && in_window(&ui, "note-body.60-block"));
    ui.press(Key::Home, Mods { ctrl: true, ..Mods::default() });
    assert!(in_window(&ui, "note-body.0"));
}

#[test]
fn a_right_click_keeps_what_is_selected() {
    let mut ui = text("one two");
    with_ctrl(&mut ui, 'a');
    let [x, y] = on(&ui, "note-body.0", 20.0);
    ui.0.pointer_move(x, y);
    ui.0.secondary_down(x, y);
    ui.0.secondary_up(x, y);
    ui.settle();
    ui.click("Cut");
    assert_eq!(body(&ui), "");
    ui.type_text("x");
    assert_eq!(body(&ui), "x");
}

#[test]
fn a_quick_note_is_kept_with_its_first_letter() {
    let mut ui = Ui::new(|_| {});
    let quick = |ui: &Ui| ui.s().dialogs.quick_note.is_some();
    ui.0.update(|s, tx| s.toggle_quick_note(tx));
    ui.settle();
    ui.type_text("Router");
    ui.key(Key::Enter);
    ui.type_text("# Ports");
    let q = ui.s().body(Which::Quick).unwrap();
    assert_eq!(q.markdown(), "# Ports");
    assert!(ui.sees("Saves automatically to Notes"));
    ui.0.update(|s, tx| s.toggle_quick_note(tx));
    ui.settle();
    assert!(!quick(&ui));
}
