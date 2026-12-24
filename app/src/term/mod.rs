//! The terminals: one screen per session, kept while its tab is open.

mod draw;
mod emu;
mod find;
mod glyphs;
mod keys;
mod links;
mod menu;
mod mouse;
mod paste;
mod prompt;
mod select;
#[cfg(all(test, feature = "fixtures"))]
mod tests;
mod view;

pub use view::pane;

use crate::backend::Backend;
use crate::sessions::{Activity, Kind, Size, Status};
use crate::state::State;
use crate::theme::Theme;
use alacritty_terminal::term::TermMode;
use draw::{Cache, Ghost, Metrics};
use emu::{Emu, Out, Palette};
use find::Find;
use liteterm_core::commands::history;
use prompt::PromptLine;
use rune::{Live, Tx};
use select::Selection;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use view::Pointer;

/// Output that came before the session's tab did
const MAX_EARLY: usize = 1 << 20;

/// Output stopped for this long with the cursor at a prompt: the command is done
const QUIET_MS: i64 = 1200;
const LONG_COMMAND_MS: i64 = 10_000;
/// A command that prints nothing for this long no longer counts as busy:
/// shorter for full-screen programs (an idle opencode), long for a quiet build
const IDLE_MS: i64 = 30 * 60_000;
const IDLE_ALT_MS: i64 = 2 * 60_000;

/// Marks follow new output this much later
const FIND_AGAIN: Duration = Duration::from_millis(200);

const BLINK: Duration = Duration::from_millis(600);
/// Nobody is there: the cursor stops blinking until the next key
const BLINK_FOR: Duration = Duration::from_secs(5 * 60);

/// What a shell that is gone may have left on: the alternate screen, mouse
/// reports, a hidden cursor, kitty keys
const RESET_MODES: &str =
    "\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[=0u\x1b[?25h\x1b[0m";

const MAX_HISTORY: usize = 2000;
const MAX_COMMAND: usize = 1000;

#[derive(Default)]
pub struct Terms {
    panes: HashMap<u32, Pane>,
    early: HashMap<u32, Vec<u8>>,
    /// Sessions whose last words may still arrive
    closed: HashSet<u32>,
    /// All that went to a session
    #[cfg(test)]
    sent: Vec<(u32, String)>,
}

/// When the running command started and last printed something
#[derive(Default)]
struct Work {
    /// Milliseconds since 1970; 0 with no command running
    started: i64,
    last_output: i64,
    /// A timer is on its way
    quiet_check: bool,
    busy_check: bool,
}

struct Blink {
    shown: Live<f32>,
    /// The cursor last moved, or a key was pressed
    from: Instant,
    running: bool,
}

pub struct Pane {
    kind: Kind,
    /// Whose command history this terminal reads and adds to: a host's, or
    /// this computer's. herdr keeps none.
    scope: Option<Option<i64>>,
    emu: Emu,
    metrics: Metrics,
    /// Its size on screen, once it was shown
    area: Option<[f32; 2]>,
    /// It has the keyboard, and had it at some time
    focused: bool,
    was_focused: bool,
    /// It was on screen at some time
    was_shown: bool,

    selection: Selection,
    find: Find,
    find_refresh: bool,
    menu: Option<menu::Menu>,
    pointer: Pointer,
    blink: Blink,
    /// What an input method is composing
    preedit: String,
    pasting_image: bool,

    prompt: PromptLine,
    history: Vec<String>,
    /// The suggestion was just taken; the screen doesn't show it yet
    ghost_taken: bool,
    work: Work,
    /// A held frame gets let through by a timer
    release_check: bool,
    /// The connection dropped and isn't back
    lost: bool,
    import_asked: bool,

    cache: RefCell<Cache>,
}

impl Pane {
    fn new(kind: Kind, host: Option<i64>, metrics: Metrics) -> Pane {
        Pane {
            kind,
            scope: (kind != Kind::Herdr).then_some(host),
            emu: Emu::new(80, 24),
            metrics,
            area: None,
            focused: false,
            was_focused: false,
            was_shown: false,
            selection: Selection::default(),
            find: Find::default(),
            find_refresh: false,
            menu: None,
            pointer: Pointer::default(),
            blink: Blink { shown: Live::new(1.0), from: Instant::now(), running: false },
            preedit: String::new(),
            pasting_image: false,
            prompt: PromptLine::default(),
            history: vec![],
            ghost_taken: false,
            work: Work::default(),
            release_check: false,
            lost: false,
            import_asked: false,
            cache: RefCell::default(),
        }
    }

    fn has_selection(&self) -> bool {
        self.selection.range(&self.emu).is_some()
    }

    /// Give the emulator the size the pane has room for. True when that
    /// changed it.
    fn fit(&mut self) -> bool {
        let Some([w, h]) = self.area else { return false };
        let cols = ((w - view::RIGHT) / self.metrics.w()).floor().max(2.0) as usize;
        let rows = ((h - view::TOP) / self.metrics.h()).floor().max(1.0) as usize;
        if (cols, rows) == (self.emu.cols(), self.emu.rows()) {
            return false;
        }
        if rows == self.emu.rows() {
            self.find.keep_place();
        }
        let typed = self.prompt.distance(&self.emu);
        self.emu.resize(cols, rows);
        self.prompt.restore(&self.emu, typed);
        self.selection.clear();
        self.pointer.link = None;
        true
    }

    /// The rows changed: look for what is marked once more, shortly
    fn find_again(&mut self, id: u32, be: &Backend) {
        if self.find.marking() && !std::mem::replace(&mut self.find_refresh, true) {
            be.after(FIND_AGAIN, move |s, _| s.refresh_find(id));
        }
    }

    /// The rest of a command from history or a snippet, to show after the cursor
    fn ghost<'a>(&'a self, s: &'a State) -> Option<(Ghost<'a>, &'a str)> {
        if !s.settings.autosuggest || self.scope.is_none() || self.ghost_taken {
            return None;
        }
        // Scrolled back: the cursor's row isn't on screen
        if !self.prompt.active() || self.emu.alt() || !self.emu.at_bottom() {
            return None;
        }
        let typed = self.prompt.current(&self.emu)?;
        if !typed.free || typed.room == 0 {
            return None;
        }
        let snippets = s.data.snippets.iter().map(|s| s.command.as_str());
        let full = prompt::suggestion(&typed.text, self.history.iter().map(String::as_str), snippets)?;
        let end = full.char_indices().nth(typed.room).map_or(full.len(), |(i, _)| i);
        let (row, col) = self.emu.cursor();
        Some((Ghost { row, col, text: &full[..end] }, full))
    }
}

fn palette(t: &Theme) -> Palette {
    let c = &t.terminal;
    Palette {
        ansi: c.ansi.map(|c| c >> 8),
        fg: c.fg >> 8,
        bg: c.bg >> 8,
        cursor: c.cursor >> 8,
        cursor_accent: c.cursor_accent >> 8,
        dark: t.dark,
    }
}

fn ms(n: i64) -> Duration {
    Duration::from_millis(n.max(0) as u64)
}

impl Terms {
    /// The session ended and its tab is gone
    pub fn close(&mut self, id: u32) {
        self.panes.remove(&id);
        self.early.remove(&id);
        self.closed.insert(id);
    }
    /// A terminal's menu is open: the keyboard belongs to it
    pub fn menu_open(&self) -> bool {
        self.panes.values().any(|p| p.menu.is_some())
    }
    fn selected_text(&self, id: u32) -> String {
        self.panes.get(&id).map(|p| p.selection.text(&p.emu)).unwrap_or_default()
    }
}

impl State {
    /// Whether bold text is drawn bold, not only in its colour
    pub fn real_bold(&self) -> bool {
        self.prefs.is("terminal.realBold", "true")
    }
    pub fn set_real_bold(&mut self, on: bool) {
        self.prefs.set("terminal.realBold", on.to_string());
    }

    // ---- a session comes and goes ----

    /// A session's tab just appeared
    pub fn terminal_opened(&mut self, id: u32, tx: &mut Tx) {
        let Some(tab) = self.sessions.tab(id) else { return };
        let (kind, host, connected) = (tab.kind, tab.host_id, tab.status == Status::Connected);
        let metrics = Metrics::new(self.settings.terminal_font_size as f32, tx.scale());
        self.terms.panes.insert(id, Pane::new(kind, host, metrics));
        self.load_history(id);
        if let Some(early) = self.terms.early.remove(&id) {
            self.terminal_output(id, &early, tx);
        }
        if connected {
            self.import_history(id);
        }
    }

    pub fn terminal_status(&mut self, id: u32, before: Status, now: Status, tx: &mut Tx) {
        if let Some(retry) = self.sessions.tab(id).and_then(|t| t.retry) {
            self.count_down(id, retry.at);
        }
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        match now {
            // The core redials on the same session, so the screen and its
            // scrollback stay. The old shell is gone, and with it its title
            // and the command it ran.
            Status::Reconnecting if before == Status::Connected => {
                p.lost = true;
                p.work.started = 0;
                p.prompt.clear();
                self.change_screen(id, |emu| {
                    emu.feed(format!("{RESET_MODES}\r\n\x1b[2m── connection lost ──\x1b[0m\r\n").as_bytes());
                });
                self.update_busy(id);
                self.set_title(id, "");
            }
            Status::Connected => {
                let find_open = p.find.open;
                if std::mem::take(&mut p.lost) {
                    self.change_screen(id, |emu| emu.feed("\x1b[2m── reconnected ──\x1b[0m\r\n".as_bytes()));
                }
                self.import_history(id);
                // A fresh shell starts at 80 by 24: tell it the real size
                // even when that didn't change
                self.push_size(id);
                if !find_open && self.has_keyboard(id) {
                    self.focus_terminal(id, tx);
                }
            }
            _ => {}
        }
    }

    /// This pane is on screen and is the one typing goes to
    fn has_keyboard(&self, id: u32) -> bool {
        self.pane_visible(id) && self.sessions.focused_pane(self.sessions.root_of(id)) == id
    }

    /// Give the keyboard to this session's terminal
    pub fn focus_terminal(&mut self, id: u32, tx: &mut Tx) {
        tx.focus_when_shown(view::screen_key(id), false);
    }

    /// For sample screens, drawn before anything is laid out: this size, at
    /// two pixels a point, and whether it has the keyboard or had it before
    /// (an open find bar has it now)
    #[cfg(feature = "fixtures")]
    pub fn terminal_sample(&mut self, id: u32, area: [f32; 2], focused: bool) {
        let size = self.settings.terminal_font_size as f32;
        if let Some(p) = self.terms.panes.get_mut(&id) {
            (p.metrics, p.area) = (Metrics::new(size, 2.0), Some(area));
            (p.focused, p.was_focused) = (focused, true);
            p.find.query.focused = p.find.open;
            p.fit();
        }
    }

    /// The keyboard came to a terminal or left it
    fn terminal_focus(&mut self, id: u32, on: bool) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        if p.focused == on {
            return;
        }
        p.focused = on;
        p.was_focused |= on;
        p.preedit.clear();
        if on && self.sessions.tab(id).is_some() {
            self.sessions.active = Some(id);
        }
        self.restart_blink(id);
        self.report_focus(id, on);
    }

    /// The window came to the front or went behind
    pub fn terminals_window_focus(&mut self, on: bool, tx: &mut Tx) {
        let ids = |f: fn(&Pane) -> bool| self.terms.panes.iter().filter(|(_, p)| f(p)).map(|(id, _)| *id).collect();
        let (focused, menus): (Vec<u32>, Vec<u32>) = (ids(|p| p.focused), ids(|p| p.menu.is_some()));
        for id in focused {
            self.restart_blink(id);
            self.report_focus(id, on);
        }
        if !on {
            menus.into_iter().for_each(|id| self.close_terminal_menu(id, true, tx));
        }
    }

    fn report_focus(&mut self, id: u32, on: bool) {
        if self.terms.panes.get(&id).is_some_and(|p| p.emu.has(TermMode::FOCUS_IN_OUT)) {
            self.write_session(id, if on { "\x1b[I" } else { "\x1b[O" });
        }
    }

    // ---- what comes out ----

    /// The session printed something
    pub fn terminal_output(&mut self, id: u32, data: &[u8], tx: &mut Tx) {
        let now = self.now();
        let palette = palette(self.theme());
        let Some(p) = self.terms.panes.get_mut(&id) else {
            tx.live_only();
            if !self.terms.closed.contains(&id) {
                let early = self.terms.early.entry(id).or_default();
                early.extend_from_slice(data);
                early.drain(..early.len().saturating_sub(MAX_EARLY));
            }
            return;
        };
        p.emu.set_palette(palette);
        p.work.last_output = now;
        self.change_screen(id, |emu| emu.feed(data));
        let busier = self.watch_command(id);
        let told = self.handle_out(id, tx);
        if !busier && !told && !self.pane_visible(id) {
            tx.live_only();
        }
    }

    /// Change what the screen shows, and bring what hangs on it up to date
    fn change_screen(&mut self, id: u32, change: impl FnOnce(&mut Emu)) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let (cursor, alt) = (p.emu.cursor(), p.emu.alt());
        change(&mut p.emu);
        p.prompt.track(&p.emu);
        p.ghost_taken = false;
        if p.pointer.link.as_ref().is_some_and(|l| links::link_at(&p.emu, l.start).as_ref() != Some(l)) {
            p.pointer.link = None;
        }
        if p.emu.alt() != alt {
            p.selection.clear();
        }
        p.find_again(id, &self.be);
        // A program holds its output back until a frame is whole, but not for ever
        if let Some(until) = p.emu.held_until()
            && !std::mem::replace(&mut p.release_check, true)
        {
            self.be.after(until.saturating_duration_since(Instant::now()), move |s, tx| s.release_frame(id, tx));
        }
        if p.emu.cursor() != cursor {
            self.restart_blink(id);
        }
    }

    fn release_frame(&mut self, id: u32, tx: &mut Tx) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        p.release_check = false;
        if p.emu.held_until().is_some_and(|until| until <= Instant::now()) {
            self.change_screen(id, Emu::release);
            self.handle_out(id, tx);
        } else {
            // Another frame is being held by now
            self.change_screen(id, |_| {});
        }
    }

    /// Do what the program asked for. True when there was something.
    fn handle_out(&mut self, id: u32, tx: &mut Tx) -> bool {
        let out = self.terms.panes.get(&id).map(|p| p.emu.take_out()).unwrap_or_default();
        let any = !out.is_empty();
        for out in out {
            match out {
                Out::Reply(text) => self.write_session(id, text),
                Out::Title(title) => self.set_title(id, &title),
                Out::Bell => self.notify_activity(id, Activity::Bell, tx),
                Out::Copy(text) => self.copy_from_terminal(text, tx),
            }
        }
        any
    }

    fn copy_from_terminal(&mut self, text: String, tx: &mut Tx) {
        // The text comes from the other end, which need not mean well
        if text.len() > 1 << 20 {
            tx.animated();
            return self.error("Could not copy to the clipboard");
        }
        tx.copy_then(text, |s: &mut State, result, tx| {
            if result.is_err() {
                tx.animated();
                s.error("Could not copy to the clipboard");
            }
        });
    }

    // ---- what goes in ----

    /// Keys, a paste: the screen shows where it lands, and a selection is over
    fn type_into(&mut self, id: u32, text: impl Into<String>) {
        if let Some(p) = self.terms.panes.get_mut(&id) {
            p.emu.scroll_to_bottom();
            p.pointer.scroll_rest = 0.0;
            p.selection.clear();
        }
        self.restart_blink(id);
        self.write_session(id, text);
    }

    /// Everything sent to a session passes here before it goes out. An Enter
    /// at the prompt starts a command.
    pub fn terminal_sent(&mut self, id: u32, data: &str) {
        #[cfg(test)]
        self.terms.sent.push((id, data.into()));
        let now = self.now();
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        if p.emu.alt() || !data.contains(['\r', '\n']) {
            return;
        }
        p.prompt.track(&p.emu);
        if !p.prompt.active() {
            return;
        }
        // The Enter may travel with keys the shell hasn't echoed yet (a
        // paste, a suggestion just taken): add those to what the screen shows
        let typed = p.prompt.current(&p.emu).filter(|_| !data.contains('\x1b'));
        p.prompt.clear();
        (p.work.started, p.work.last_output) = (now, now);
        if let Some(typed) = typed {
            let head = data.split(['\r', '\n']).next().unwrap_or("");
            self.record_command(id, &format!("{}{head}", typed.text));
        }
        self.update_busy(id);
    }

    // ---- the running command: a notice when it is done, awake while it runs ----
    //
    // A command counts from an Enter at the prompt until the output goes
    // quiet with the cursor at a prompt again. Those started any other way
    // (a prompt we don't recognise) are simply not tracked.

    /// True when the session's tab turned busy or idle
    fn watch_command(&mut self, id: u32) -> bool {
        let Some(p) = self.terms.panes.get_mut(&id).filter(|p| p.work.started > 0) else { return false };
        if !std::mem::replace(&mut p.work.quiet_check, true) {
            self.be.after(ms(QUIET_MS), move |s, tx| s.check_quiet(id, tx));
        }
        !p.work.busy_check && self.update_busy(id)
    }

    fn check_quiet(&mut self, id: u32, tx: &mut Tx) {
        let now = self.now();
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let left = p.work.last_output + QUIET_MS - now;
        p.work.quiet_check = p.work.started > 0 && left > 0;
        if p.work.quiet_check {
            tx.live_only();
            return self.be.after(ms(left), move |s, tx| s.check_quiet(id, tx));
        }
        if p.work.started == 0 || p.emu.alt() || !prompt::at_prompt(&p.emu) {
            return tx.live_only();
        }
        let took = p.work.last_output - std::mem::take(&mut p.work.started);
        self.update_busy(id);
        if took >= LONG_COMMAND_MS {
            self.notify_activity(id, Activity::Done(took), tx);
        }
    }

    /// True when that changed something
    fn update_busy(&mut self, id: u32) -> bool {
        let now = self.now();
        let Some(p) = self.terms.panes.get_mut(&id) else { return false };
        let idle = if p.emu.alt() { IDLE_ALT_MS } else { IDLE_MS };
        let left = p.work.last_output + idle - now;
        let busy = p.work.started > 0 && left > 0;
        if busy && !std::mem::replace(&mut p.work.busy_check, true) {
            self.be.after(ms(left + 50), move |s, _| {
                if let Some(p) = s.terms.panes.get_mut(&id) {
                    p.work.busy_check = false;
                    s.update_busy(id);
                }
            });
        }
        let was = self.sessions.tab(id).is_some_and(|t| t.busy);
        self.set_busy(id, busy);
        was != busy
    }

    // ---- command history, for suggestions ----

    fn load_history(&mut self, id: u32) {
        let Some(scope) = self.terms.panes.get(&id).and_then(|p| p.scope) else { return };
        self.db(move |c| history::history_list(&c.db, scope), move |s, list, _| {
            if let Some(p) = s.terms.panes.get_mut(&id) {
                p.history = list.unwrap_or_default();
            }
        });
    }

    /// The stored history was cleared: open terminals forget theirs
    pub fn reload_histories(&mut self) {
        let ids: Vec<u32> = self.terms.panes.keys().copied().collect();
        ids.into_iter().for_each(|id| self.load_history(id));
    }

    fn record_command(&mut self, id: u32, typed: &str) {
        let on = self.settings.autosuggest;
        let Some(p) = self.terms.panes.get_mut(&id).filter(|_| on) else { return };
        let Some(scope) = p.scope else { return };
        let command = typed.trim_end().to_string();
        // A leading space keeps a command out of history, as in bash and zsh
        if command.is_empty() || command.starts_with(' ') || command.chars().count() > MAX_COMMAND {
            return;
        }
        p.history.retain(|c| *c != command);
        p.history.insert(0, command.clone());
        p.history.truncate(MAX_HISTORY);
        // A suggestion that isn't there next time is not worth an error
        self.db(move |c| history::history_add(&c.db, scope, command), |_, _, tx| tx.live_only());
    }

    /// The server's own shell history, read once on the first connect
    fn import_history(&mut self, id: u32) {
        let on = self.settings.autosuggest && self.settings.autosuggest_import;
        let Some(p) = self.terms.panes.get_mut(&id).filter(|_| on) else { return };
        if p.kind != Kind::Ssh || p.scope.flatten().is_none() || std::mem::replace(&mut p.import_asked, true) {
            return;
        }
        self.call(
            move |c| async move { history::history_import(&c.state, &c.db, id).await },
            move |s, added, _| {
                if added.is_ok_and(|n| n > 0) {
                    s.load_history(id);
                }
            },
        );
    }

    // ---- size and colours ----

    /// The settings changed: the font may have another size, the theme other
    /// colours
    pub fn restyle_terminals(&mut self) {
        let palette = palette(self.theme());
        let size = self.settings.terminal_font_size as f32;
        let mut resized = vec![];
        for (id, p) in &mut self.terms.panes {
            p.emu.set_palette(palette);
            p.metrics = Metrics::new(size, p.metrics.scale());
            if p.fit() {
                p.find_again(*id, &self.be);
                resized.push(*id);
            }
        }
        resized.into_iter().for_each(|id| self.push_size(id));
    }

    /// The pane was laid out
    fn terminal_laid_out(&mut self, id: u32, area: [f32; 2], tx: &mut Tx) {
        let size = self.settings.terminal_font_size as f32;
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        if p.metrics.scale() != tx.scale() {
            p.metrics = Metrics::new(size, tx.scale());
        }
        p.area = Some(area);
        if p.fit() {
            p.find_again(id, &self.be);
            self.push_size(id);
        }
    }

    fn push_size(&self, id: u32) {
        let connected = self.sessions.tab(id).is_some_and(|t| t.status == Status::Connected);
        let Some(p) = self.terms.panes.get(&id).filter(|_| connected) else { return };
        let (cols, rows, m) = (p.emu.cols(), p.emu.rows(), &p.metrics);
        let pixels = |n: usize, size: f32| (n as f32 * size * m.scale()).round() as u32;
        let size = Size { cols: cols as u32, rows: rows as u32, width: pixels(cols, m.w()), height: pixels(rows, m.h()) };
        self.sessions.resize(&self.be, id, size);
    }

    // ---- the cursor's blink ----

    fn restart_blink(&mut self, id: u32) {
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        p.blink.from = Instant::now();
        p.blink.shown.set(1.0);
        if p.focused && self.ui.window_focused && !std::mem::replace(&mut p.blink.running, true) {
            self.be.after(BLINK, move |s, tx| s.blink(id, tx));
        }
    }

    fn blink(&mut self, id: u32, tx: &mut Tx) {
        tx.live_only();
        let on = self.ui.window_focused && self.pane_visible(id);
        let Some(p) = self.terms.panes.get_mut(&id) else { return };
        let still = p.blink.from.elapsed();
        p.blink.running = on && p.focused && still < BLINK_FOR && p.emu.cursor_style().blinking;
        if !p.blink.running {
            p.blink.shown.set(1.0);
            return;
        }
        let turns = (still.as_millis() / BLINK.as_millis()) as u32;
        p.blink.shown.set(if turns.is_multiple_of(2) { 1.0 } else { 0.0 });
        self.be.after(BLINK * (turns + 1) - still, move |s, tx| s.blink(id, tx));
    }
}
