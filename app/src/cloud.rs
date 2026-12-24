//! The optional account, and the team vaults it opens. The core owns the
//! keys and the sync; this keeps what it last said and reads again whatever a
//! sync changed.

use crate::state::State;
use crate::ui::select::Choice;
use liteterm_core::Core;
use liteterm_core::cloud::engine::{Status, TeamSummary, TeamsView};
use liteterm_core::commands::{cloud, vaults};

#[derive(Default)]
pub struct CloudState {
    pub status: Option<Status>,
    /// Counts syncs that brought data, for views that keep their own copy
    pub data_version: u32,
    /// The teams this computer is in, as of its last sync
    pub teams: Vec<TeamSummary>,
    /// The invites and the safety code, which only the server knows: read
    /// when Settings > Teams asks
    pub teams_view: Option<TeamsView>,
    pub teams_loading: bool,
    pub teams_error: Option<String>,
    /// A recovery key just made. Nothing can show it again, so it stays until
    /// its owner says it is saved, also when the settings close.
    pub recovery_key: Option<String>,
}

impl CloudState {
    /// "signedOut", "noVault", "locked" or "ready"
    pub fn state(&self) -> &str {
        self.status.as_ref().map_or("signedOut", |s| s.state)
    }
    /// Teams this account can add to and move into
    pub fn writable(&self) -> impl Iterator<Item = &TeamSummary> {
        self.teams.iter().filter(|t| t.role != "viewer")
    }
}

impl State {
    /// The personal vault always; a team's unless this account only views it
    pub fn can_edit(&self, team: Option<&str>) -> bool {
        team.is_none_or(|id| self.cloud.writable().any(|t| t.id == id))
    }

    pub fn team_name(&self, team: Option<&str>) -> &str {
        match team {
            None => "Personal",
            Some(id) => self.cloud.teams.iter().find(|t| t.id == id).map_or("A team", |t| &t.name),
        }
    }

    /// The vaults a new item can go in; only one means there is no choice
    pub fn vault_choices(&self) -> Vec<Choice<Option<String>>> {
        let mut out = vec![Choice::new(None, "Personal").hint("only you")];
        out.extend(self.cloud.writable().map(|t| Choice::new(Some(t.id.clone()), &t.name).hint("team")));
        out
    }

    pub fn load_cloud(&mut self) {
        self.db(|c| cloud::cloud_status(&c.app, &c.cloud), |s, result, _| {
            if let Ok(status) = result {
                s.cloud_status(status);
            }
        });
        self.load_team_list();
    }

    pub fn cloud_status(&mut self, status: Status) {
        let changed = self.cloud.state() != status.state;
        let ready = status.state == "ready";
        let known = self.cloud.status.as_ref().and_then(|s| s.email.as_ref()) == status.email.as_ref();
        self.cloud.status = Some(status);
        if !known {
            crate::dialogs::settings::account::email_known(self);
        }
        // Signing out drops the teams on this computer
        if changed {
            if !ready {
                self.cloud.teams_view = None;
            }
            self.load_team_list();
            self.cloud_state_changed();
        }
    }

    /// Something in the vault changed: `kinds` names the tables
    pub fn cloud_changed(&mut self, kinds: &[&str]) {
        let has = |k: &str| kinds.contains(&k);
        // Hosts show their group and their credential's login
        if has("host") || has("group") || has("credential") {
            self.load_hosts();
        }
        if has("credential") {
            self.load_credentials();
        }
        if has("snippet") {
            self.load_snippets();
        }
        if has("port_forward") || has("host") {
            self.load_forwards();
        }
        if has("note") || has("host") {
            self.reload_notes();
        }
        self.cloud.data_version += 1;
        crate::views::known::refresh(self);
    }

    pub fn teams_changed(&mut self) {
        self.load_team_list();
        if self.cloud.teams_view.is_some() {
            self.load_teams();
        }
    }

    pub fn load_team_list(&self) {
        self.db(|c| vaults::list_teams(&c.db), |s, result, _| {
            // The database may be busy; the next event reads it again
            if let Ok(teams) = result {
                s.cloud.teams = teams;
            }
        });
    }

    /// Ask the server for the teams, the invites and this account's code
    pub fn load_teams(&mut self) {
        self.cloud.teams_loading = true;
        self.call(
            |c: Core| async move { cloud::cloud_teams(&c.app, &c.cloud).await },
            |s, result, _| {
                s.cloud.teams_loading = false;
                match result {
                    Ok(view) => s.teams_view(view),
                    Err(e) => s.cloud.teams_error = Some(e),
                }
            },
        );
    }

    pub fn teams_view(&mut self, view: TeamsView) {
        self.cloud.teams.clone_from(&view.teams);
        self.cloud.teams_view = Some(view);
        self.cloud.teams_error = None;
        crate::dialogs::settings::teams::listed(self);
    }
}
