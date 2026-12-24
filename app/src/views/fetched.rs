//! Rows a page reads from the core each time it opens.

use crate::state::State;
use crate::theme::{Theme, XS};
use crate::ui::page::HERO_TITLE;
use crate::ui::{Btn, button, spinner};
use liteterm_core::Core;
use rune::{Align, El, Tx, col, text};
use std::time::Duration;

pub struct Fetched<T> {
    pub rows: Vec<T>,
    pub ready: bool,
    reading: bool,
    /// It takes long enough to say so
    slow: bool,
    error: Option<String>,
}

impl<T> Default for Fetched<T> {
    fn default() -> Self {
        Fetched { rows: vec![], ready: false, reading: false, slow: false, error: None }
    }
}

/// Read them again. What was there stays until the new ones are in.
pub fn read<T: Send + 'static>(
    s: &mut State,
    at: fn(&mut State) -> &mut Fetched<T>,
    job: impl FnOnce(&Core) -> Result<Vec<T>, String> + Send + 'static,
) {
    let f = at(s);
    f.reading = true;
    f.error = None;
    s.be.after(Duration::from_millis(160), move |s, _| {
        let f = at(s);
        f.slow = f.reading;
    });
    s.db(job, move |s, result, _| at(s).arrived(result));
}

impl<T> Fetched<T> {
    pub fn arrived(&mut self, result: Result<Vec<T>, String>) {
        self.reading = false;
        self.slow = false;
        match result {
            Ok(rows) => {
                self.rows = rows;
                self.ready = true;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// What the page shows instead of its list while there is none
    pub fn stand_in(&self, t: &Theme, failed: &str, retry: fn(&mut State)) -> Option<El> {
        let hero = || col().w_full().items_center().gap(8.0).px(24.0).py(48.0);
        if self.slow && !self.ready {
            return Some(hero().child(spinner(t, false).label("Loading")));
        }
        if let Some(e) = self.error.as_ref().filter(|_| self.rows.is_empty()) {
            let again = button(t, Btn::Secondary, None, "Try again").mt(12.0);
            return Some(
                hero()
                    .child(text(failed.to_string()).font(HERO_TITLE).color(t.text_1))
                    .child(text(e.clone()).font(XS.mono()).color(t.danger).align(Align::Center).wrap_anywhere().selectable(true))
                    .child(again.on_press(move |s: &mut State, _: &mut Tx| retry(s))),
            );
        }
        (!self.ready).then(col)
    }
}
