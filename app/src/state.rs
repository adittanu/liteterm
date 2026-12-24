//! Everything the interface shows, in one place, and the small actions every
//! view uses. Each view keeps its own part (query, selection, open dialog) in
//! its own module.

use crate::backend::Backend;
use crate::cloud::CloudState;
use crate::data::Data;
use crate::dialogs::Dialogs;
use crate::logic::privacy::Privacy;
use crate::prefs::Prefs;
use crate::sessions::Sessions;
use crate::term::Terms;
use crate::theme::{self, Theme};
use crate::ui::avatar::Avatars;
use crate::ui::menu::Menu;
use crate::ui::select::Select;
use crate::updater::Updater;
use crate::views;
use liteterm_core::Core;
use liteterm_core::commands::settings;
use liteterm_core::store::models::AppSettings;
use rune::{TextEdit, Tx};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Something a button, a menu entry or a toast does
pub type Act = Rc<dyn Fn(&mut State, &mut Tx)>;
pub fn act(f: impl Fn(&mut State, &mut Tx) + 'static) -> Act {
    Rc::new(f)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Hosts,
    Keychain,
    Forwards,
    Snippets,
    Notes,
    Known,
    Logs,
    Sftp,
    /// A tab's session; the first pane's when the tab is split
    Session(u32),
}
impl View {
    /// Views that need the width: the navigation makes room for them
    fn immersive(self) -> bool {
        matches!(self, View::Sftp | View::Session(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Info,
}

pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub message: String,
    pub action: Option<(String, Act)>,
}

/// Asks before something that can't be undone
pub struct Confirm {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub danger: bool,
    pub on_confirm: Act,
}

pub struct Ui {
    pub view: View,
    pub rail_collapsed: bool,
    /// The rail made room for an immersive view, so leaving it opens it again
    rail_auto: bool,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    /// The open context menu
    pub menu: Option<Menu>,
    /// The open dropdown
    pub select: Option<Select>,
    pub confirm: Option<Confirm>,
    pub system_dark: Cell<bool>,
    pub window_focused: bool,
    /// The session tab under the pointer, which makes room for its X
    pub hover_tab: Option<u32>,
    /// The key of the list row that holds the focus, itself or something in it
    pub focus_row: Option<String>,
    /// Edits that arrive for a field that just closed land here
    pub spare_edit: TextEdit,
}

impl Default for Ui {
    fn default() -> Self {
        Ui {
            view: View::Hosts,
            rail_collapsed: false,
            rail_auto: false,
            toasts: vec![],
            next_toast: 1,
            menu: None,
            select: None,
            confirm: None,
            system_dark: Cell::new(true),
            window_focused: true,
            hover_tab: None,
            focus_row: None,
            spare_edit: TextEdit::new(""),
        }
    }
}

/// Settings on their way to the database. Saves run side by side; each writes
/// what is newest by then, so an older one never comes last.
#[derive(Default)]
pub struct Unsaved {
    newest: Mutex<Option<AppSettings>>,
    writing: Mutex<()>,
}
impl Unsaved {
    fn put(&self, settings: AppSettings) {
        *self.newest.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings);
    }
    fn write(&self, save: impl FnOnce(AppSettings) -> Result<(), String>) -> Result<(), String> {
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let newest = self.newest.lock().unwrap_or_else(PoisonError::into_inner).take();
        newest.map_or(Ok(()), save)
    }
}

#[derive(Default)]
pub struct State {
    pub be: Backend,
    pub prefs: Prefs,
    pub settings: AppSettings,
    pub settings_unsaved: Arc<Unsaved>,
    pub data: Data,
    pub ui: Ui,
    pub privacy: Privacy,
    pub sessions: Sessions,
    pub terms: Terms,
    pub cloud: CloudState,
    pub updater: Updater,
    pub avatars: Avatars,
    pub dialogs: Dialogs,

    pub hosts: views::hosts::Hosts,
    pub hosts_classic: views::hosts_classic::Classic,
    pub details: views::host_details::Details,
    pub keychain: views::keychain::Keychain,
    pub forwards: views::forwards::Forwards,
    pub snippets: views::snippets::Snippets,
    pub notes: views::notes::Notes,
    pub known: views::known::Known,
    pub logs: views::logs::Logs,
    pub sftp: views::sftp::Sftp,

    /// Fixture mode: the time every "3 min ago" is counted from
    pub fixed_now: Option<i64>,
}

impl State {
    /// Milliseconds since 1970
    pub fn now(&self) -> i64 {
        self.fixed_now.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })
    }

    pub fn theme(&self) -> &'static Theme {
        match self.settings.theme.as_str() {
            "system" if self.ui.system_dark.get() => theme::by_id("dark"),
            "system" => theme::by_id("light"),
            id => theme::by_id(id),
        }
    }

    // ---- views ----

    pub fn open_view(&mut self, view: View) {
        if view.immersive() {
            if !self.ui.rail_collapsed {
                self.ui.rail_collapsed = true;
                self.ui.rail_auto = true;
            }
        } else if self.ui.rail_auto {
            self.ui.rail_collapsed = false;
            self.ui.rail_auto = false;
        }
        let changed = self.ui.view != view;
        self.ui.view = view;
        if changed {
            self.close_page_overlays();
            views::entered(self, view);
        }
    }

    /// The button in the top bar
    pub fn toggle_rail(&mut self) {
        self.ui.rail_collapsed = !self.ui.rail_collapsed;
    }

    pub fn toggle_privacy(&mut self) {
        self.privacy.enabled = !self.privacy.enabled;
        self.save_privacy();
    }
    pub fn save_privacy(&mut self) {
        let saved = serde_json::json!({ "enabled": self.privacy.enabled, "style": self.privacy.style });
        self.prefs.set("privacy", saved.to_string());
    }
    /// What `save_privacy` stored
    pub fn load_privacy(&mut self) {
        let Some(saved) = self.prefs.get("privacy").and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
        else {
            return;
        };
        self.privacy.enabled = saved["enabled"].as_bool().unwrap_or(false);
        self.privacy.style = serde_json::from_value(saved["style"].clone()).unwrap_or_default();
    }

    // ---- toasts ----

    pub fn toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.toast_with(kind, message, None, 4000);
    }
    pub fn ok(&mut self, message: impl Into<String>) {
        self.toast(ToastKind::Success, message);
    }
    pub fn info(&mut self, message: impl Into<String>) {
        self.toast(ToastKind::Info, message);
    }
    pub fn error(&mut self, message: impl Into<String>) {
        self.toast(ToastKind::Error, message);
    }
    /// `ms` 0 keeps it up until it is closed
    pub fn toast_with(&mut self, kind: ToastKind, message: impl Into<String>, action: Option<(&str, Act)>, ms: u64) {
        let id = self.ui.next_toast;
        self.ui.next_toast += 1;
        let action = action.map(|(label, act)| (label.to_string(), act));
        self.ui.toasts.push(Toast { id, kind, message: message.into(), action });
        if ms > 0 {
            self.be.after(Duration::from_millis(ms), move |s, tx| {
                tx.animated();
                s.dismiss_toast(id);
            });
        }
    }
    /// Stays up until its id goes to [`State::dismiss_toast`]
    pub fn hold_toast(&mut self, kind: ToastKind, message: impl Into<String>) -> u64 {
        let id = self.ui.next_toast;
        self.toast_with(kind, message, None, 0);
        id
    }
    pub fn dismiss_toast(&mut self, id: u64) {
        self.ui.toasts.retain(|t| t.id != id);
    }

    // ---- questions and the clipboard ----

    /// A dialog, menu or question is open: page shortcuts wait
    pub fn covered(&self) -> bool {
        self.ui.confirm.is_some() || self.ui.menu.is_some() || self.ui.select.is_some() || self.dialogs.any()
    }

    pub fn confirm(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm_label: &str,
        danger: bool,
        on_confirm: impl Fn(&mut State, &mut Tx) + 'static,
    ) {
        self.ui.confirm = Some(Confirm {
            title: title.into(),
            message: message.into(),
            confirm_label: confirm_label.into(),
            danger,
            on_confirm: act(on_confirm),
        });
    }

    /// Copy, and say so
    pub fn copy(&mut self, tx: &mut Tx, text: impl Into<String>, what: &str) {
        let what = what.to_string();
        tx.copy_then(text, move |s: &mut State, result, tx| {
            tx.animated();
            match result {
                Ok(()) => s.toast_with(ToastKind::Success, what, None, 1800),
                Err(_) => s.error("Could not access the clipboard"),
            }
        });
    }

    // ---- settings ----

    /// Change settings and store them
    pub fn update_settings(&mut self, change: impl FnOnce(&mut AppSettings)) {
        change(&mut self.settings);
        self.save_settings();
        self.sessions.keep_awake(&self.settings, &self.be);
        self.restyle_terminals();
    }

    fn save_settings(&mut self) {
        let unsaved = self.settings_unsaved.clone();
        unsaved.put(self.settings.clone());
        let save = move |c: &Core| unsaved.write(|settings| settings::set_settings(&c.db, settings));
        self.db(save, |s, result, _| {
            if let Err(e) = result {
                s.error(format!("Could not save the settings: {e}"));
            }
        });
    }

    /// The app ends: write now what waits a moment (a note being typed) or
    /// for its turn (the settings)
    pub fn flush(&mut self) {
        self.flush_notes();
        if let Some(c) = self.be.core() {
            let _ = self.settings_unsaved.write(|settings| settings::set_settings(&c.db, settings));
        }
    }

    /// The privacy mode's view of a text: names and addresses replaced
    pub fn pv(&self, text: &str) -> String {
        self.privacy.t(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_settings_are_written() {
        let (unsaved, mut written) = (Unsaved::default(), Vec::new());
        for size in [14, 15] {
            unsaved.put(AppSettings { terminal_font_size: size, ..AppSettings::default() });
        }
        for _ in 0..2 {
            unsaved.write(|s| Ok(written.push(s.terminal_font_size))).unwrap();
        }
        assert_eq!(written, [15]);
    }
}
