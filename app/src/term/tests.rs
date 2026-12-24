//! The terminals as a person uses them, and how fast they are.

use super::*;
use crate::sessions::{Dir, SplitTarget};
use crate::testing::Ui;
use liteterm_core::ssh::pool::StatusEvent;
use rune::{Key, Mods};

const PROMPT: &str = "deploy@web-01:~$ ";
const CTRL: Mods = Mods { shift: false, cmd: true, alt: false, ctrl: true, logo: false };

fn attach(ui: &mut Ui, id: u32, split: Option<SplitTarget>) {
    ui.0.update(|s, tx| {
        s.attach(id, Kind::Ssh, Some(1), format!("web-0{id}"), "192.0.2.10".into(), split, false, tx);
    });
    ui.settle();
}

fn status(ui: &mut Ui, id: u32, status: &str, error: Option<&str>, retry_in_ms: Option<u64>) {
    let e = StatusEvent {
        session_id: id,
        status: status.into(),
        error: error.map(Into::into),
        attempt: retry_in_ms.map(|_| 2),
        max_attempts: retry_in_ms.map(|_| 8),
        retry_in_ms,
        reason: None,
    };
    ui.0.update(|s, tx| s.session_status(e, tx));
    ui.settle();
}

fn print(ui: &mut Ui, id: u32, output: &str) {
    ui.0.update(|s, tx| s.terminal_output(id, output.as_bytes(), tx));
    ui.settle();
}

/// A connected session on screen, at its prompt
fn open() -> Ui {
    let mut ui = Ui::new(|_| {});
    attach(&mut ui, 1, None);
    status(&mut ui, 1, "connected", None, None);
    print(&mut ui, 1, PROMPT);
    sent(&mut ui);
    ui
}

/// What went out since the last look
fn sent(ui: &mut Ui) -> String {
    ui.0.state.terms.sent.drain(..).map(|(_, text)| text).collect()
}

fn pane(ui: &Ui, id: u32) -> &Pane {
    &ui.s().terms.panes[&id]
}

/// The rows with something on them
fn screen(ui: &Ui, id: u32) -> Vec<String> {
    let emu = &pane(ui, id).emu;
    let rows = (emu.first()..emu.end()).filter_map(|r| emu.row(r));
    rows.map(|r| emu::text_of(&r[..]).trim_end().to_string()).filter(|r| !r.is_empty()).collect()
}

/// The middle of a cell, in the window
fn cell(ui: &Ui, id: u32, col: usize, row: usize) -> (f32, f32) {
    let label = format!("Terminal for web-0{id}");
    let all = ui.0.elements();
    let at = all.iter().find(|e| e.label.as_deref() == Some(&label)).expect("a terminal").rect;
    let m = &pane(ui, id).metrics;
    (at[0] + 10.0 + (col as f32 + 0.5) * m.w(), at[1] + view::TOP + (row as f32 + 0.5) * m.h())
}

fn ghost(ui: &Ui) -> Option<String> {
    pane(ui, 1).ghost(ui.s()).map(|(g, _)| g.text.to_string())
}

#[test]
fn what_came_before_the_tab_is_shown_and_the_real_size_is_told() {
    let mut ui = Ui::new(|_| {});
    print(&mut ui, 1, "Welcome\r\n");
    attach(&mut ui, 1, None);
    assert!(ui.sees("Connecting to"));
    status(&mut ui, 1, "connected", None, None);
    assert!(!ui.sees("Connecting to"));
    assert_eq!(screen(&ui, 1), ["Welcome"]);
    let (cols, rows) = (pane(&ui, 1).emu.cols(), pane(&ui, 1).emu.rows());
    assert!(cols > 120 && rows > 30, "{cols} by {rows}");
}

#[test]
fn typing_goes_out_and_a_suggestion_can_be_taken() {
    let mut ui = open();
    ui.0.state.terms.panes.get_mut(&1).unwrap().history = vec!["git status --short".into()];
    ui.type_text("gi");
    assert_eq!(sent(&mut ui), "gi");
    // Nothing is suggested before the shell has echoed it
    assert_eq!(ghost(&ui), None);
    print(&mut ui, 1, "gi");
    assert_eq!(ghost(&ui).as_deref(), Some("t status --short"));
    ui.press(Key::Right, CTRL);
    assert_eq!(sent(&mut ui), "t");
    print(&mut ui, 1, "t");
    ui.key(Key::End);
    assert_eq!(sent(&mut ui), " status --short");
    print(&mut ui, 1, " status --short");
    // Nothing left to take: the key is the shell's again
    ui.key(Key::Right);
    assert_eq!(sent(&mut ui), "\x1b[C");
    ui.key(Key::Enter);
    assert_eq!(sent(&mut ui), "\r");
    assert!(ui.s().sessions.tab(1).unwrap().busy);
    assert_eq!(pane(&ui, 1).history, ["git status --short"]);
}

#[test]
fn a_command_is_remembered_unless_it_starts_with_a_space() {
    let mut ui = open();
    for (typed, kept) in [("ls -la", vec!["ls -la"]), (" secret", vec!["ls -la"]), ("top", vec!["top", "ls -la"])] {
        print(&mut ui, 1, typed);
        ui.key(Key::Enter);
        assert_eq!(pane(&ui, 1).history, kept);
        print(&mut ui, 1, &format!("\r\n{PROMPT}"));
    }
}

#[test]
fn ctrl_c_copies_a_selection_and_interrupts_without_one() {
    let mut ui = open();
    ui.press(Key::Command('c'), CTRL);
    assert_eq!(sent(&mut ui), "\x03");
    let (x, y) = cell(&ui, 1, 3, 0);
    for _ in 0..2 {
        ui.0.pointer_move(x, y);
        ui.0.pointer_down(x, y);
        ui.0.pointer_up(x, y);
    }
    ui.settle();
    assert_eq!(ui.s().terms.selected_text(1), "deploy@web-01:~$");
    ui.press(Key::Command('c'), CTRL);
    assert_eq!(sent(&mut ui), "");
    // It stays until something is typed
    assert!(pane(&ui, 1).has_selection());
    ui.type_text("x");
    assert!(!pane(&ui, 1).has_selection());
}

#[test]
fn the_menu_has_the_keyboard_until_it_closes() {
    let mut ui = open();
    ui.right_click("Terminal for web-01");
    assert!(ui.sees("Select All") && ui.sees("Split right"));
    ui.type_text("x");
    assert_eq!(sent(&mut ui), "");
    ui.key(Key::Escape);
    assert!(!ui.sees("Select All"));
    ui.type_text("x");
    assert_eq!(sent(&mut ui), "x");
    ui.right_click("Terminal for web-01");
    ui.click("Select All");
    assert!(!ui.sees("Split right"));
    assert_eq!(ui.s().terms.selected_text(1).trim_end(), PROMPT.trim_end());
}

#[test]
fn the_find_bar_counts_marks_and_gives_the_keyboard_back() {
    let mut ui = open();
    print(&mut ui, 1, "error one\r\nfine\r\nError two");
    ui.0.update(|s, tx| s.terminal_find(1, tx));
    ui.settle();
    ui.type_text("error");
    assert!(ui.sees("1 of 2"));
    ui.key(Key::Enter);
    assert!(ui.sees("2 of 2"));
    ui.click("Match case");
    assert!(ui.sees("1 of 1"));
    ui.click("Find in terminal");
    ui.key(Key::Escape);
    assert!(!ui.sees("Match case") && !pane(&ui, 1).find.marking());
    assert_eq!(sent(&mut ui), "");
    ui.type_text("x");
    assert_eq!(sent(&mut ui), "x");
}

#[test]
fn a_dropped_connection_keeps_the_screen_and_says_what_happens() {
    let mut ui = open();
    print(&mut ui, 1, "\x1b[?1000h\x1b[?25l");
    status(&mut ui, 1, "reconnecting", None, Some(4_200));
    assert!(ui.sees("Connection lost.") && ui.sees("Reconnecting in 5s") && ui.sees("attempt 2 of 8"));
    let p = pane(&ui, 1);
    assert!(!p.emu.has(TermMode::MOUSE_MODE) && p.emu.has(TermMode::SHOW_CURSOR));
    status(&mut ui, 1, "reconnecting", None, Some(0));
    assert!(ui.sees("Reconnecting…"));
    status(&mut ui, 1, "connected", None, None);
    assert!(!ui.sees("Connection lost."));
    assert_eq!(screen(&ui, 1), [PROMPT.trim_end(), "── connection lost ──", "── reconnected ──"]);
}

#[test]
fn a_session_that_ended_says_why_and_can_start_again() {
    let mut ui = open();
    status(&mut ui, 1, "error", Some("HOST KEY changed"), None);
    assert!(ui.sees("HOST KEY changed") && ui.sees("Reconnect") && ui.sees("Reset host key & reconnect"));
    // Nothing to type into behind that
    ui.type_text("x");
    assert_eq!(sent(&mut ui), "");
}

#[test]
fn two_panes_share_the_page_and_the_keyboard_follows_a_click() {
    let mut ui = open();
    attach(&mut ui, 2, Some(SplitTarget { parent: 1, dir: Dir::Right, ratio: 0.5 }));
    status(&mut ui, 2, "connected", None, None);
    print(&mut ui, 2, "\x1b[?1004h$ ");
    let ratio = |ui: &Ui| ui.s().sessions.tab(1).unwrap().split.unwrap().ratio;
    let wide = pane(&ui, 1).emu.cols();
    sent(&mut ui);

    let (x, y) = cell(&ui, 1, 2, 5);
    ui.click_at(x, y);
    assert_eq!(ui.s().sessions.active, Some(1));
    assert_eq!(sent(&mut ui), "\x1b[O");
    ui.type_text("x");
    assert_eq!(ui.0.state.terms.sent, [(1, "x".to_string())]);
    // A right click takes the pane into use too
    ui.right_click("Terminal for web-02");
    assert_eq!(ui.s().sessions.active, Some(2));
    ui.key(Key::Escape);

    let line = ui.0.elements().into_iter().find(|e| e.label.as_deref() == Some("Resize panes")).unwrap().rect;
    let (x, y) = (line[0] + line[2] / 2.0, line[1] + 50.0);
    ui.0.pointer_move(x, y);
    ui.0.pointer_down(x, y);
    ui.0.pointer_move(x + 100.0, y);
    ui.settle();
    assert!(ratio(&ui) > 0.55 && pane(&ui, 1).emu.cols() > wide);
    ui.0.pointer_move(x + 900.0, y);
    ui.settle();
    assert_eq!(ratio(&ui), 0.85);
    ui.0.pointer_up(x + 900.0, y);
    ui.settle();
    ui.double_click("Resize panes");
    assert_eq!(ratio(&ui), 0.5);
}

#[test]
fn a_program_that_takes_the_mouse_gets_it() {
    let mut ui = open();
    print(&mut ui, 1, "\x1b[?1000h\x1b[?1006h");
    let (x, y) = cell(&ui, 1, 4, 2);
    ui.click_at(x, y);
    assert_eq!(sent(&mut ui), "\x1b[<0;5;3M\x1b[<0;5;3m");
    assert!(!pane(&ui, 1).has_selection());
}

#[test]
fn the_menu_key_opens_the_menu_at_the_cursor_and_is_no_click() {
    let mut ui = open();
    print(&mut ui, 1, "\x1b[?1000h\x1b[?1006h");
    ui.key(Key::ContextMenu);
    assert!(ui.s().terms.menu_open());
    assert_eq!(sent(&mut ui), "");
}

#[test]
fn a_program_can_fill_the_clipboard_but_not_with_everything() {
    let mut ui = open();
    ui.0.update(|s, tx| s.copy_from_terminal("x".repeat(1 << 20), tx));
    ui.settle();
    assert!(!ui.sees("Could not copy"));
    ui.0.update(|s, tx| s.copy_from_terminal("x".repeat((1 << 20) + 1), tx));
    ui.settle();
    assert!(ui.sees("Could not copy to the clipboard"));
}

#[test]
fn a_link_in_the_text_is_marked_under_the_pointer_and_a_hidden_one_asks_first() {
    let mut ui = open();
    print(&mut ui, 1, "\r\nsee https://example.com/a \x1b]8;;https://example.com/b\x1b\\here\x1b]8;;\x1b\\");
    let (x, y) = cell(&ui, 1, 10, 1);
    ui.0.pointer_move(x, y);
    ui.settle();
    assert_eq!(pane(&ui, 1).pointer.link.as_ref().map(|l| l.uri.as_str()), Some("https://example.com/a"));
    let (x, y) = cell(&ui, 1, 27, 1);
    ui.click_at(x, y);
    assert!(ui.sees("Do you want to navigate to https://example.com/b?"));
}

/// What a build prints, 40,000 lines of it
fn build_log() -> String {
    (0..40_000)
        .map(|i| {
            let part = i % 97;
            format!(
                "\x1b[1;32m   Compiling\x1b[0m crate-{i} v0.{part}.3 \x1b[2m(/home/deploy/app/crates/{i:05x})\x1b[0m \
                \x1b[38;5;{part}mwarning\x1b[0m: unused `value` 日本 ✓\r\n"
            )
        })
        .collect()
}

/// `cargo test --features fixtures how_fast -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn how_fast() {
    let log = build_log();
    let mb = log.len() as f64 / 1e6;
    let mut emu = Emu::new(150, 40);
    let start = Instant::now();
    log.as_bytes().chunks(8 << 10).for_each(|chunk| emu.feed(chunk));
    println!("parsing alone: {:.0} MB/s", mb / start.elapsed().as_secs_f64());

    let mut ui = open();
    let start = Instant::now();
    log.as_bytes().chunks(8 << 10).for_each(|chunk| {
        ui.0.update(|s, tx| s.terminal_output(1, chunk, tx));
    });
    println!("into a session: {:.0} MB/s", mb / start.elapsed().as_secs_f64());
    ui.settle();

    let mut frames = |what: &str, output: &dyn Fn(usize) -> String| {
        let (mut spent, mut rows) = (Duration::ZERO, Duration::ZERO);
        for i in 0..200 {
            let output = output(i);
            ui.0.update(|s, tx| s.terminal_output(1, output.as_bytes(), tx));
            // What the frame then finds ready
            let start = Instant::now();
            let p = pane(&ui, 1);
            p.cache.borrow_mut().rows(&view::look(ui.s(), p));
            rows += start.elapsed();
            ui.0.frame(1.0 / 60.0);
            spent += start.elapsed();
        }
        let each = |all: Duration| all.as_secs_f64() * 1e3 / 200.0;
        println!("a frame, {what}: {:.2} ms, the terminal's rows {:.2} ms of it", each(spent), each(rows));
    };
    let lines: Vec<&str> = log.split_inclusive('\n').collect();
    frames("every row new", &|i| lines[i * 40..(i + 1) * 40].concat());
    frames("one line further", &|i| lines[i].to_string());
    frames("one letter typed", &|i| if i % 100 == 99 { "\r\x1b[K".into() } else { "x".into() });

    let start = Instant::now();
    let idle = (0..200).filter(|_| ui.0.frame(1.0 / 60.0)).count();
    println!("nothing new: {idle} of 200 frames wanted, {:.3} ms each", start.elapsed().as_secs_f64() * 1e3 / 200.0);
}
