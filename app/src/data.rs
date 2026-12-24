//! What is saved, as the views show it: a copy of the database's rows, kept
//! in step with every change made here and with what a sync brings.

use crate::logic::notes::extract_tags;
use crate::logic::platform::{IS_MAC, IS_WINDOWS, SECRET_STORE};
use crate::state::{State, ToastKind, View};
use liteterm_core::Core;
use liteterm_core::commands::{credentials, forwards, hosts, notes, settings, snippets, vaults};
use liteterm_core::store::models::*;
use liteterm_core::store::vaults::Moved;
use rune::Tx;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Default)]
pub struct Data {
    pub hosts: Vec<Host>,
    pub groups: Vec<HostGroup>,
    pub credentials: Vec<Credential>,
    pub snippets: Vec<Snippet>,
    pub forwards: Vec<PortForward>,
    /// Port forwards that are up
    pub active_forwards: Vec<i64>,
    pub notes: Vec<Note>,
    /// The first read of each table has finished
    pub hosts_loaded: bool,
    pub credentials_loaded: bool,
    pub snippets_loaded: bool,
    pub forwards_loaded: bool,
    pub notes_loaded: bool,
    note_saves: Arc<NoteSaves>,
    note_epoch: u64,
}

/// An edit that is not in the database yet: it waits for the typing to pause,
/// for its turn, or to be tried again
#[derive(Clone)]
struct PendingNote {
    epoch: u64,
    title: String,
    body: String,
    tags: Vec<String>,
}

/// Saves run side by side. Each has to wait for its turn and then looks what is
/// newest, so that an older text never comes last.
#[derive(Default)]
struct NoteSaves {
    waiting: Mutex<HashMap<i64, PendingNote>>,
    turn: Mutex<()>,
}

/// An edit by its note and epoch, and the note as it is in the database now
type Saved = (i64, u64, Result<Note, String>);

impl NoteSaves {
    fn waiting(&self) -> MutexGuard<'_, HashMap<i64, PendingNote>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_newest(&self, id: i64, epoch: u64) -> bool {
        self.waiting().get(&id).is_some_and(|edit| edit.epoch == epoch)
    }

    /// Writes everything that waits, or only the edit asked for. They go on
    /// waiting until [`State::notes_saved`], so no list read before can undo them.
    fn write(&self, c: &Core, only: Option<(i64, u64)>) -> Vec<Saved> {
        let _turn = self.turn();
        let mut edits = self.waiting().clone();
        edits.retain(|id, edit| only.is_none_or(|it| it == (*id, edit.epoch)));
        edits.into_iter().map(|(id, edit)| (id, edit.epoch, write_note(c, id, edit))).collect()
    }
}

fn write_note(c: &Core, id: i64, edit: PendingNote) -> Result<Note, String> {
    let saved = notes::update_note(&c.db, id, edit.title, edit.body).map_err(|e| format!("Could not save note: {e}"))?;
    if saved.tags == edit.tags {
        return Ok(saved);
    }
    notes::set_note_tags(&c.db, id, edit.tags).map_err(|e| format!("Could not tag note: {e}"))
}

const NOTE_SAVE_AFTER: Duration = Duration::from_millis(500);

impl Data {
    pub fn host(&self, id: i64) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == id)
    }
    pub fn group(&self, id: i64) -> Option<&HostGroup> {
        self.groups.iter().find(|g| g.id == id)
    }
    pub fn group_name(&self, id: Option<i64>) -> &str {
        id.and_then(|id| self.group(id)).map_or("", |g| &g.name)
    }
    pub fn credential(&self, id: i64) -> Option<&Credential> {
        self.credentials.iter().find(|c| c.id == id)
    }
    pub fn note(&self, id: i64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }
    fn note_mut(&mut self, id: i64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }
}

/// Replace the row with this id, or add it at the end
fn put<T>(rows: &mut Vec<T>, row: T, same: impl Fn(&T, &T) -> bool) {
    match rows.iter().position(|r| same(r, &row)) {
        Some(i) => rows[i] = row,
        None => rows.push(row),
    }
}

/// What to do with the result of a change
pub trait Then<T>: FnOnce(&mut State, Result<T, String>, &mut Tx) + Send + 'static {}
impl<T, F: FnOnce(&mut State, Result<T, String>, &mut Tx) + Send + 'static> Then<T> for F {}

impl State {
    /// Read everything the app opens with
    pub fn load_all(&mut self) {
        self.db(|c| settings::get_settings(&c.db), |s, result, _| {
            if let Ok(settings) = result {
                s.settings = settings;
                s.restyle_terminals();
            }
        });
        self.load_hosts();
        self.load_credentials();
        self.load_snippets();
        self.load_forwards();
        self.load_notes();
    }

    // ---- hosts and groups ----

    pub fn load_hosts(&self) {
        self.db(
            |c| Ok((hosts::list_hosts(&c.db)?, hosts::list_groups(&c.db)?)),
            |s, result, _| match result {
                Ok((hosts, groups)) => {
                    s.data.hosts = hosts;
                    s.data.groups = groups;
                    s.data.hosts_loaded = true;
                    s.relearn_privacy();
                    s.avatars_wanted();
                    s.smart_again();
                    // Hosts but no choices: updated from the version in a web
                    // view, which kept them where only a browser can read
                    if s.prefs.first_start() && !s.data.hosts.is_empty() {
                        let note = "This update resets privacy mode and how pages are shown";
                        s.toast_with(ToastKind::Info, note, None, 0);
                    }
                }
                Err(e) => s.error(format!("Could not read the hosts: {e}")),
            },
        );
    }

    /// The names privacy mode hides are the saved ones
    pub fn relearn_privacy(&mut self) {
        self.privacy.learn(&self.data.hosts, &self.data.groups, &self.data.credentials);
    }

    pub fn save_host(&mut self, input: HostInput, done: impl Then<Host>) {
        let own_login = input.credential_id.is_none() && input.create_credential.is_none();
        let made_credential = input.create_credential.is_some();
        let asked = input.save_password == Some(true) && input.password.as_deref().is_some_and(|p| !p.is_empty());
        self.db(
            move |c| hosts::upsert_host(&c.db, input),
            move |s, result, tx| {
                if let Ok(host) = &result {
                    let new = s.data.hosts.iter().all(|h| h.id != host.id);
                    put(&mut s.data.hosts, host.clone(), |a, b| a.id == b.id);
                    s.relearn_privacy();
                    s.avatars_wanted();
                    if new {
                        s.smart_again();
                    }
                    // With a credential attached the host's own password is not the one in play
                    if own_login && asked && !host.has_password {
                        s.password_not_kept();
                    }
                    if made_credential {
                        s.load_credentials();
                    }
                }
                done(s, result, tx);
            },
        );
    }

    /// Passwords go in the system's keyring, and only a log says when that
    /// fails (no Secret Service running, a locked keychain). Say it here
    /// rather than leave it to be found out at the next connect.
    pub fn password_not_kept(&mut self) {
        let hint = if IS_WINDOWS || IS_MAC {
            ""
        } else {
            " Is a keyring service (GNOME Keyring or KWallet) running and unlocked?"
        };
        self.error(format!("Couldn’t save the password to the {SECRET_STORE}.{hint} It will be asked for on connect."));
    }

    pub fn remove_host(&mut self, id: i64, done: impl Then<()>) {
        self.db(
            move |c| hosts::delete_host(&c.db, id),
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.hosts.retain(|h| h.id != id);
                    // The database cleared the links to this host; so does this
                    for h in &mut s.data.hosts {
                        h.jump_host_id = h.jump_host_id.filter(|j| *j != id);
                    }
                    for n in &mut s.data.notes {
                        n.host_id = n.host_id.filter(|h| *h != id);
                    }
                    s.relearn_privacy();
                    s.smart_again();
                    s.load_forwards();
                }
                done(s, result, tx);
            },
        );
    }

    /// `team_id` is the vault a new group goes in (`None`: personal)
    pub fn save_group(&mut self, id: Option<i64>, name: String, team_id: Option<String>, done: impl Then<HostGroup>) {
        self.db(
            move |c| hosts::upsert_group(&c.db, id, name, team_id),
            move |s, result, tx| {
                if let Ok(group) = &result {
                    put(&mut s.data.groups, group.clone(), |a, b| a.id == b.id);
                    s.relearn_privacy();
                }
                done(s, result, tx);
            },
        );
    }

    pub fn remove_group(&mut self, id: i64, done: impl Then<()>) {
        self.db(
            move |c| hosts::delete_group(&c.db, id),
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.groups.retain(|g| g.id != id);
                    for h in &mut s.data.hosts {
                        h.group_id = h.group_id.filter(|g| *g != id);
                    }
                    s.relearn_privacy();
                }
                done(s, result, tx);
            },
        );
    }

    /// Move hosts, or a group with every host in it, to another vault
    /// (`None`: personal). They come back as new rows, and take credentials
    /// and port forwards along, so everything that shows them reads again.
    pub fn move_hosts(&mut self, ids: Vec<i64>, group: Option<i64>, team_id: Option<String>, done: impl Then<Moved>) {
        self.call(
            move |c: Core| async move { vaults::move_hosts(&c.state, &c.db, ids, group, team_id).await },
            move |s, result, tx| {
                if result.is_ok() {
                    s.load_hosts();
                    s.load_credentials();
                    s.load_forwards();
                    s.reload_notes();
                }
                done(s, result, tx);
            },
        );
    }

    /// The core notes the access too; this keeps the list's order in step
    pub fn touch_host(&mut self, id: i64) {
        let now = self.now();
        if let Some(h) = self.data.hosts.iter_mut().find(|h| h.id == id) {
            h.last_used_at = Some(now);
        }
    }

    // ---- credentials ----

    pub fn load_credentials(&self) {
        self.db(|c| credentials::list_credentials(&c.db), |s, result, _| {
            if let Ok(rows) = result {
                s.data.credentials = rows;
                s.data.credentials_loaded = true;
                s.relearn_privacy();
            }
        });
    }

    pub fn save_credential(&mut self, id: Option<i64>, input: CredentialInput, done: impl Then<Credential>) {
        let asked = input.save_password == Some(true) && input.password.as_deref().is_some_and(|p| !p.is_empty());
        self.db(
            move |c| credentials::upsert_credential(&c.db, id, input),
            move |s, result, tx| {
                if let Ok(cred) = &result {
                    put(&mut s.data.credentials, cred.clone(), |a, b| a.id == b.id);
                    s.relearn_privacy();
                    if asked && !cred.has_password {
                        s.password_not_kept();
                    }
                    // Hosts show the login of the credential they use
                    if id.is_some() {
                        s.load_hosts();
                    }
                }
                done(s, result, tx);
            },
        );
    }

    pub fn remove_credential(&mut self, id: i64, done: impl Then<()>) {
        self.db(
            move |c| credentials::delete_credential(&c.db, id),
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.credentials.retain(|c| c.id != id);
                    s.load_hosts();
                }
                done(s, result, tx);
            },
        );
    }

    // ---- snippets ----

    pub fn load_snippets(&self) {
        self.db(|c| snippets::list_snippets(&c.db), |s, result, _| {
            if let Ok(rows) = result {
                s.data.snippets = rows;
                s.data.snippets_loaded = true;
            }
        });
    }

    pub fn save_snippet(
        &mut self,
        id: Option<i64>,
        name: String,
        command: String,
        team_id: Option<String>,
        done: impl Then<Snippet>,
    ) {
        self.db(
            move |c| snippets::upsert_snippet(&c.db, id, name, command, team_id),
            move |s, result, tx| {
                if let Ok(row) = &result {
                    put(&mut s.data.snippets, row.clone(), |a, b| a.id == b.id);
                }
                done(s, result, tx);
            },
        );
    }

    pub fn remove_snippet(&mut self, id: i64, done: impl Then<()>) {
        self.db(
            move |c| snippets::delete_snippet(&c.db, id),
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.snippets.retain(|x| x.id != id);
                }
                done(s, result, tx);
            },
        );
    }

    /// To another vault (`None`: personal); it comes back as a new row
    pub fn move_snippet(&mut self, id: i64, team_id: Option<String>, done: impl Then<Snippet>) {
        self.db(
            move |c| snippets::move_snippet(&c.db, id, team_id),
            move |s, result, tx| {
                if let Ok(row) = &result {
                    s.data.snippets.retain(|x| x.id != id);
                    s.data.snippets.push(row.clone());
                }
                done(s, result, tx);
            },
        );
    }

    // ---- port forwards ----

    pub fn load_forwards(&self) {
        self.db(
            |c| Ok((forwards::list_forwards(&c.db)?, forwards::list_active_forwards(&c.state)?)),
            |s, result, _| {
                if let Ok((rows, active)) = result {
                    s.data.forwards = rows;
                    s.data.active_forwards = active;
                    s.data.forwards_loaded = true;
                }
            },
        );
    }

    pub fn forward_started(&mut self, id: i64) {
        if !self.data.active_forwards.contains(&id) {
            self.data.active_forwards.push(id);
        }
    }

    pub fn forward_stopped(&mut self, id: i64, error: Option<String>, tx: &mut Tx) {
        tx.animated();
        self.data.active_forwards.retain(|x| *x != id);
        // The app stopped it by itself: say so, or it just goes quiet
        if let Some(e) = error {
            let name = self.data.forwards.iter().find(|f| f.id == id).map_or("A tunnel", |f| &f.name).to_string();
            self.error(format!("“{name}”: {e}"));
        }
    }

    /// A forward is in its host's vault, so there is no vault to pass.
    /// `row.id` 0 is a new one.
    pub fn save_forward(&mut self, row: PortForward, done: impl Then<PortForward>) {
        if !self.data.active_forwards.contains(&row.id) {
            return self.store_forward(row, done);
        }
        // A running tunnel keeps its old port and target whatever the saved
        // row says, so it stops first
        self.stop_forward(row.id, move |s, result, tx| match result {
            Ok(()) => {
                tx.animated();
                s.info(format!("“{}” was stopped to apply the changes — start it again", row.name));
                s.store_forward(row, done);
            }
            Err(e) => done(s, Err(e), tx),
        });
    }

    fn store_forward(&mut self, row: PortForward, done: impl Then<PortForward>) {
        self.db(
            move |c| {
                let id = (row.id != 0).then_some(row.id);
                forwards::upsert_forward(
                    &c.db,
                    id,
                    row.host_id,
                    row.name,
                    Some(row.kind),
                    row.local_port,
                    row.remote_host,
                    row.remote_port,
                    row.auto_start,
                )
            },
            move |s, result, tx| {
                if let Ok(f) = &result {
                    put(&mut s.data.forwards, f.clone(), |a, b| a.id == b.id);
                }
                done(s, result, tx);
            },
        );
    }

    pub fn remove_forward(&mut self, id: i64, done: impl Then<()>) {
        self.call(
            move |c: Core| async move { forwards::delete_forward(&c.state, &c.db, id).await },
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.forwards.retain(|f| f.id != id);
                    s.data.active_forwards.retain(|x| *x != id);
                }
                done(s, result, tx);
            },
        );
    }

    pub fn start_forward(&mut self, id: i64, done: impl Then<()>) {
        self.call(
            move |c: Core| async move { forwards::forward_start(&c.state, &c.db, id).await },
            move |s, result, tx| {
                if result.is_ok() {
                    s.forward_started(id);
                }
                done(s, result, tx);
            },
        );
    }

    pub fn stop_forward(&mut self, id: i64, done: impl Then<()>) {
        self.call(
            move |c: Core| async move { forwards::forward_stop(&c.state, id).await },
            move |s, result, tx| {
                if result.is_ok() {
                    s.data.active_forwards.retain(|x| *x != id);
                }
                done(s, result, tx);
            },
        );
    }

    // ---- notes ----

    pub fn load_notes(&self) {
        self.db(|c| notes::list_notes(&c.db), |s, result, _| match result {
            Ok(rows) => s.notes_arrived(rows),
            // Said where they are missing
            Err(e) if s.ui.view == View::Notes => s.error(format!("Could not load notes: {e}")),
            Err(_) => {}
        });
    }

    pub fn notes_arrived(&mut self, mut rows: Vec<Note>) {
        // What was typed since they were read
        for n in &mut rows {
            if let Some(edit) = self.data.note_saves.waiting().get(&n.id).cloned() {
                (n.title, n.body, n.tags) = (edit.title, edit.body, edit.tags);
            }
        }
        self.data.notes = rows;
        self.data.notes_loaded = true;
        // Tags come from the #words in the text; catch up notes saved before
        // that was so. A team note this account only views keeps the team's.
        let behind: Vec<(i64, Vec<String>)> = self
            .data
            .notes
            .iter()
            .filter(|n| self.can_edit(n.team_id.as_deref()))
            .map(|n| (n.id, n.tags.clone(), extract_tags(&n.body)))
            .filter(|(_, had, has)| had != has)
            .map(|(id, _, has)| (id, has))
            .collect();
        for (id, tags) in behind {
            if let Some(n) = self.data.note_mut(id) {
                n.tags = tags.clone();
            }
            self.db(move |c| notes::set_note_tags(&c.db, id, tags), |_, _, _| {});
        }
        self.notes_changed();
    }

    /// A sync brought edits from another device. What still waits to be
    /// saved goes first, so the list can't show it undone.
    pub fn reload_notes(&mut self) {
        if !self.data.notes_loaded {
            return;
        }
        let saves = self.data.note_saves.clone();
        self.db(
            move |c| Ok((saves.write(c, None), notes::list_notes(&c.db)?)),
            |s, result, _| {
                if let Ok((saved, rows)) = result {
                    s.notes_saved(saved);
                    s.notes_arrived(rows);
                }
            },
        );
    }

    /// `team_id` is the vault the note goes in (`None`: personal)
    pub fn create_note(&mut self, title: String, body: String, team_id: Option<String>, done: impl Then<Note>) {
        let saves = self.data.note_saves.clone();
        self.db(
            move |c| {
                let _turn = saves.turn();
                let tags = extract_tags(&body);
                let note = notes::create_note(&c.db, Some(title), Some(body), team_id)?;
                if tags.is_empty() {
                    return Ok(note);
                }
                // The note exists either way; its tags are saved again on the first edit
                Ok(notes::set_note_tags(&c.db, note.id, tags).unwrap_or(note))
            },
            move |s, result, tx| {
                if let Ok(note) = &result {
                    s.data.notes.insert(0, note.clone());
                }
                done(s, result, tx);
            },
        );
    }

    /// The list shows an edit at once; the database gets it when the typing pauses
    pub fn edit_note(&mut self, id: i64, title: String, body: String) {
        let Some(note) = self.data.note_mut(id) else { return };
        note.title = title.clone();
        note.body = body.clone();
        let tags = extract_tags(&body);
        note.tags = tags.clone();
        self.data.note_epoch += 1;
        let epoch = self.data.note_epoch;
        self.data.note_saves.waiting().insert(id, PendingNote { epoch, title, body, tags });
        self.be.after(NOTE_SAVE_AFTER, move |s, _| s.store_note(id, epoch));
    }

    fn store_note(&mut self, id: i64, epoch: u64) {
        let saves = self.data.note_saves.clone();
        if saves.is_newest(id, epoch) {
            self.db(
                move |c| Ok(saves.write(c, Some((id, epoch)))),
                |s, saved, tx| {
                    crate::views::notes::glide(tx);
                    s.notes_saved(saved.unwrap_or_default());
                },
            );
        }
    }

    /// What came of the saves. An edit that failed is tried again with the next
    /// sync and at the end, unless its note is gone or must not be changed any more.
    fn notes_saved(&mut self, saved: Vec<Saved>) {
        for (id, epoch, result) in saved {
            let may_edit = self.data.note(id).is_some_and(|n| self.can_edit(n.team_id.as_deref()));
            if (result.is_ok() || !may_edit) && self.data.note_saves.is_newest(id, epoch) {
                self.data.note_saves.waiting().remove(&id);
            }
            let Some(note) = self.data.note_mut(id) else { continue };
            match result {
                Ok(saved) => note.updated_at = saved.updated_at,
                Err(e) => self.error(e),
            }
        }
    }

    /// Write every edit still waiting, before the window closes or an update
    /// restarts the app. Returns once they are in the database.
    pub fn flush_notes(&mut self) {
        if let Some(c) = self.be.core() {
            let saved = self.data.note_saves.write(c, None);
            self.notes_saved(saved);
        }
    }

    pub fn pin_note(&mut self, id: i64, pinned: bool, done: impl Then<Note>) {
        self.change_note(id, move |n| n.pinned = pinned, move |c| notes::set_note_pinned(&c.db, id, pinned), done);
    }
    /// Archived notes leave All Notes and show under Archive
    pub fn archive_note(&mut self, id: i64, archived: bool, done: impl Then<Note>) {
        self.change_note(id, move |n| n.archived = archived, move |c| notes::set_note_archived(&c.db, id, archived), done);
    }
    /// Link a note to a host, whose details show it; `None` unlinks it
    pub fn link_note(&mut self, id: i64, host: Option<i64>, done: impl Then<Note>) {
        self.change_note(id, move |n| n.host_id = host, move |c| notes::set_note_host(&c.db, id, host), done);
    }

    /// Show a change at once, and take it back when it can't be saved
    fn change_note(
        &mut self,
        id: i64,
        change: impl FnOnce(&mut Note),
        save: impl FnOnce(&Core) -> Result<Note, String> + Send + 'static,
        done: impl Then<Note>,
    ) {
        let Some(note) = self.data.note_mut(id) else { return };
        let (pinned, archived, host_id) = (note.pinned, note.archived, note.host_id);
        change(note);
        self.db(save, move |s, result, tx| {
            if result.is_err()
                && let Some(n) = s.data.note_mut(id)
            {
                (n.pinned, n.archived, n.host_id) = (pinned, archived, host_id);
            }
            done(s, result, tx);
        });
    }

    /// `ids`: every note, top to bottom
    pub fn reorder_notes(&mut self, ids: Vec<i64>, done: impl Then<()>) {
        let mut before = vec![];
        for (i, id) in ids.iter().enumerate() {
            if let Some(n) = self.data.note_mut(*id) {
                before.push((*id, n.sort));
                n.sort = i as i64;
            }
        }
        self.db(
            move |c| notes::reorder_notes(&c.db, ids),
            move |s, result, tx| {
                if result.is_err() {
                    for (id, sort) in before {
                        if let Some(n) = s.data.note_mut(id) {
                            n.sort = sort;
                        }
                    }
                }
                done(s, result, tx);
            },
        );
    }

    /// Deletes at once. `done` gets the note, for [`State::restore_note`].
    pub fn remove_note(&mut self, id: i64, done: impl Then<Note>) {
        let Some(mut note) = self.data.note(id).cloned() else { return };
        self.db(
            move |c| notes::delete_note(&c.db, id),
            move |s, result, tx| {
                if result.is_ok() {
                    // A save still waiting would fail on the missing row
                    s.data.note_saves.waiting().remove(&id);
                    // As it is now: it may have been typed in since
                    if let Some(at) = s.data.notes.iter().position(|n| n.id == id) {
                        note = s.data.notes.remove(at);
                    }
                }
                done(s, result.map(|()| note), tx);
            },
        );
    }

    /// Undo a delete: the note comes back as a new row
    pub fn restore_note(&mut self, note: Note, done: impl Then<Note>) {
        self.db(
            move |c| {
                let mut back = notes::create_note(&c.db, Some(note.title), Some(note.body), note.team_id)?;
                let id = back.id;
                if !note.tags.is_empty() {
                    back = notes::set_note_tags(&c.db, id, note.tags)?;
                }
                // Each is its own column, which the new row starts without.
                // The host may be gone by now: the link stays only if it saves.
                if note.pinned {
                    back = notes::set_note_pinned(&c.db, id, true).unwrap_or(back);
                }
                if note.archived {
                    back = notes::set_note_archived(&c.db, id, true).unwrap_or(back);
                }
                if note.host_id.is_some() {
                    back = notes::set_note_host(&c.db, id, note.host_id).unwrap_or(back);
                }
                Ok(back)
            },
            move |s, result, tx| {
                match &result {
                    Ok(note) => s.data.notes.insert(0, note.clone()),
                    Err(e) => s.error(format!("Could not restore note: {e}")),
                }
                done(s, result, tx);
            },
        );
    }
}
