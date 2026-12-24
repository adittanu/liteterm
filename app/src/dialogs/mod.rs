//! The dialogs. Each file holds one: its state, how it opens, how it looks.
//! `None` in [`Dialogs`] means closed.

pub mod confirm;
pub mod credential;
pub mod forward;
pub mod generate_key;
pub mod group;
pub mod host;
pub mod host_key;
pub mod import_export;
pub mod install_key;
pub mod palette;
pub mod password;
pub mod quick_note;
pub mod settings;
pub mod snippet;
pub mod snippet_vars;

use crate::state::State;
use rune::{Cx, El};

#[derive(Default)]
pub struct Dialogs {
    pub host: Option<host::HostDialog>,
    pub group: Option<group::GroupDialog>,
    pub password: Option<password::PasswordPrompt>,
    pub host_key: host_key::HostKey,
    pub import: Option<import_export::Import>,
    pub import_skips: import_export::Skips,
    pub export: Option<import_export::Export>,
    pub settings: Option<settings::Settings>,
    /// The section the settings open at: the last one looked at
    pub settings_tab: settings::Tab,
    pub palette: Option<palette::Palette>,
    pub palette_targets: palette::Targets,
    pub quick_note: Option<quick_note::QuickNote>,
    pub credential: Option<credential::CredentialDialog>,
    pub generate_key: Option<generate_key::GenerateKey>,
    pub install_key: Option<install_key::InstallKey>,
    pub forward: Option<forward::ForwardDialog>,
    pub snippet: Option<snippet::SnippetDialog>,
    pub snippet_vars: Option<snippet_vars::SnippetVars>,
}

impl Dialogs {
    pub fn any(&self) -> bool {
        self.host.is_some()
            || self.group.is_some()
            || self.password.is_some()
            || self.import.is_some()
            || self.export.is_some()
            || self.settings.is_some()
            || self.palette.is_some()
            || self.quick_note.is_some()
            || self.credential.is_some()
            || self.generate_key.is_some()
            || self.install_key.is_some()
            || self.forward.is_some()
            || self.snippet.is_some()
            || self.snippet_vars.is_some()
    }
}

impl State {
    /// Another page opens: what this one had open closes with it. A dialog
    /// that isn't a page's own stays.
    pub fn close_page_overlays(&mut self) {
        let d = &mut self.dialogs;
        (d.credential, d.generate_key, d.install_key) = (None, None, None);
        (d.forward, d.snippet) = (None, None);
        self.ui.select = None;
        if !self.in_field_menu() {
            self.ui.menu = None;
        }
    }
}

/// Every open dialog, the topmost last
pub fn layers(s: &State, cx: &mut Cx<State>) -> Vec<El> {
    let mut out = vec![];
    out.extend(host::view(s, cx));
    out.extend(group::view(s, cx));
    out.extend(host_key::view(s, cx));
    out.extend(password::view(s, cx));
    out.extend(import_export::view(s, cx));
    out.extend(settings::view(s, cx));
    out.extend(palette::view(s, cx));
    out.extend(quick_note::view(s, cx));
    out.extend(credential::view(s, cx));
    out.extend(generate_key::view(s, cx));
    out.extend(install_key::view(s, cx));
    out.extend(forward::view(s, cx));
    out.extend(snippet::view(s, cx));
    out.extend(snippet_vars::view(s, cx));
    out.extend(confirm::view(s, cx));
    out
}
