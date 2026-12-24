//! The app's own shortcuts, heard before anything on screen sees the key.

use crate::dialogs::palette;
use crate::logic::platform::IS_MAC;
use crate::logic::shortcuts::{FONT_SIZE_MAX, FONT_SIZE_MIN, action_for};
use crate::sessions::Dir;
use crate::state::{State, View};
use rune::{KeyEvent, KeyFallback, Tx};

pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::dialogs::settings::shortcuts::on_key(s, e, tx) {
        return true;
    }
    // The settings own the keyboard while they are open: neither recording a
    // new combo nor a stray press may act on the app behind. So does a
    // terminal's menu.
    let waits = tx.key_repeat() || s.dialogs.settings.is_some() || s.terms.menu_open();
    match action_for(e, tx.physical_key(), &s.settings) {
        Some(id) if !waits => {
            s.run_action(id, tx);
            true
        }
        // macOS closes the window on a Cmd+W nothing takes. Here it closes a
        // session, so it must not end them all when there is none to close.
        _ => IS_MAC && tx.key_fallback() == Some(KeyFallback::Close),
    }
}

impl State {
    /// The tabs of the top bar in order: SFTP first, then the sessions
    fn tab_views(&self) -> Vec<View> {
        std::iter::once(View::Sftp).chain(self.sessions.roots().map(|t| View::Session(t.id))).collect()
    }

    /// The pane with the keyboard in the open tab, if a session tab is open
    pub fn focused_session(&self) -> Option<u32> {
        match self.ui.view {
            View::Session(root) => Some(self.sessions.focused_pane(root)),
            _ => None,
        }
    }

    fn cycle_tab(&mut self, forward: bool) {
        let views = self.tab_views();
        let n = views.len();
        let next = match views.iter().position(|v| *v == self.ui.view) {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        self.open_view(views[next]);
    }

    fn bump_font_size(&mut self, by: i64) {
        let next = (self.settings.terminal_font_size + by).clamp(FONT_SIZE_MIN, FONT_SIZE_MAX);
        if next != self.settings.terminal_font_size {
            self.update_settings(|s| s.terminal_font_size = next);
        }
    }

    /// Do what the shortcut `id` names
    pub fn run_action(&mut self, id: &str, tx: &mut Tx) {
        let session = self.focused_session();
        match id {
            "viewHosts" => self.open_view(View::Hosts),
            "viewKeychain" => self.open_view(View::Keychain),
            "viewForwards" => self.open_view(View::Forwards),
            "viewSnippets" => self.open_view(View::Snippets),
            "viewNotes" => self.open_view(View::Notes),
            "viewKnown" => self.open_view(View::Known),
            "viewLogs" => self.open_view(View::Logs),
            "viewSftp" => self.open_view(View::Sftp),
            "palette" if self.dialogs.palette.is_some() => palette::close(self, tx),
            "palette" => self.open_palette(tx),
            "newLocal" => self.connect_local(),
            "quickNote" => self.toggle_quick_note(tx),
            "openSettings" => self.open_settings(tx),
            "fontSizeUp" => self.bump_font_size(1),
            "fontSizeDown" => self.bump_font_size(-1),
            "privacyMode" => self.toggle_privacy(),
            // In a split, the pane with the keyboard; else the whole tab
            "closeTab" => {
                if let Some(id) = session {
                    self.disconnect(id);
                }
            }
            "terminalFind" => {
                if let Some(id) = session {
                    self.terminal_find(id, tx);
                }
            }
            "splitRight" | "splitDown" => {
                if let Some(pane) = session {
                    self.split_pane(pane, if id == "splitRight" { Dir::Right } else { Dir::Down });
                }
            }
            "focusOtherPane" => {
                let View::Session(root) = self.ui.view else { return };
                let Some(split) = self.sessions.tab(root).and_then(|t| t.split) else { return };
                let next = if session == Some(root) { split.child } else { root };
                self.sessions.active = Some(next);
                self.focus_terminal(next, tx);
            }
            "nextTab" => self.cycle_tab(true),
            "prevTab" => self.cycle_tab(false),
            _ => {
                let n = id.strip_prefix("tab").and_then(|n| n.parse::<usize>().ok());
                if let Some(view) = n.and_then(|n| self.tab_views().get(n.wrapping_sub(1)).copied()) {
                    self.open_view(view);
                }
            }
        }
    }
}
