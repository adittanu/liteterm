//! One module per page. Each keeps its own state and draws itself.

pub mod fetched;
pub mod forwards;
pub mod host_details;
pub mod hosts;
pub mod hosts_classic;
pub mod keychain;
pub mod known;
pub mod logs;
pub mod notes;
pub mod session;
pub mod sftp;
pub mod snippets;

use crate::state::{State, View};
use rune::{KeyEvent, Tx};

/// The view was just opened: what the page loads when it appears
pub fn entered(s: &mut State, view: View) {
    match view {
        View::Hosts => {
            hosts::entered(s);
            hosts_classic::entered(s);
            s.avatars_wanted();
        }
        View::Keychain => keychain::entered(s),
        View::Forwards => forwards::entered(s),
        View::Snippets => snippets::entered(s),
        View::Notes => notes::entered(s),
        View::Known => known::entered(s),
        View::Logs => logs::entered(s),
        View::Sftp => sftp::entered(s),
        View::Session(id) => session::entered(s, id),
    }
}

/// A key nothing on screen took: the page's own shortcuts ("/" to search)
pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.covered() {
        return false;
    }
    match s.ui.view {
        View::Hosts if s.settings.hosts_layout != "classic" => hosts::on_key(s, e, tx),
        View::Notes => notes::on_key(s, e, tx),
        View::Sftp => sftp::on_key(s, e, tx),
        _ => false,
    }
}
