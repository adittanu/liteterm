//! Settings, the teams: this account's safety code and invites, and the
//! members of each team.

use super::account::valid_email;
use super::{Tab, Work, actions, desc, form, intro, notice, row_desc, row_text, setting};
use crate::icons;
use crate::logic::when::{parse_sql_date, short_date};
use crate::logic::plural;
use crate::state::State;
use crate::theme::{MD, R_MD, R_SM, SM, StyleExt, Theme, XS};
use crate::ui::form::{self as fields, Input, Tab as Choice, auth_option, auth_toggle_of, check, field_for, hint};
use crate::ui::menu::{At, Item};
use crate::ui::{BTN_FONT, Btn, HOVER, InkExt, btn, button, enabled, lucide};
use liteterm_core::Core;
use liteterm_core::cloud::engine::{InviteForMe, MemberView, PendingView, Status, TeamDetail, TeamSummary, TeamsView};
use liteterm_core::commands::cloud;
use rune::{Color, El, LoopSpec, Span, Spring, TextEdit, Tx, col, rich, row, text};
use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;
use std::future::Future;
use std::rc::Rc;

/// Id, label, what it may do
const ROLES: [(&str, &str, &str); 4] = [
    ("viewer", "Viewer", "Connects with what’s in the team, changes nothing"),
    ("editor", "Editor", "Also adds, changes and deletes items"),
    ("admin", "Admin", "Also invites and removes editors and viewers"),
    ("owner", "Owner", "Also manages admins, renames and deletes the team"),
];
fn role_label(role: &str) -> &str {
    ROLES.iter().find(|r| r.0 == role).map_or(role, |r| r.1)
}
fn can_manage(t: &TeamSummary) -> bool {
    matches!(t.role.as_str(), "owner" | "admin")
}
fn can_remove(t: &TeamSummary, m: &MemberView) -> bool {
    !m.is_me && (t.role == "owner" || t.role == "admin" && matches!(m.role.as_str(), "editor" | "viewer"))
}

/// What the section keeps while it is shown
pub struct Section {
    pub(super) work: Work,
    creating: bool,
    new_name: TextEdit,
    /// The team that is unfolded
    open: Option<Open>,
    invite_email: TextEdit,
    invite_role: &'static str,
}
impl Default for Section {
    fn default() -> Self {
        Section {
            work: Work::default(),
            creating: false,
            new_name: TextEdit::new(""),
            open: None,
            invite_email: TextEdit::new(""),
            invite_role: "editor",
        }
    }
}

#[derive(Default)]
struct Open {
    id: String,
    detail: Option<TeamDetail>,
    error: Option<String>,
    loading: bool,
    /// Who just left, and the hosts whose saved passwords they could read
    exposed: Option<(String, Vec<String>)>,
    renaming: Option<TextEdit>,
    /// The invites whose codes were compared out loud
    checked: HashSet<String>,
}

fn section(s: &mut State) -> Option<&mut Section> {
    s.dialogs.settings.as_mut().map(|d| &mut d.teams)
}
fn work(s: &mut State) -> Option<&mut Work> {
    section(s).map(|d| &mut d.work)
}
fn open_team<'a>(s: &'a mut State, id: &str) -> Option<&'a mut Open> {
    section(s)?.open.as_mut().filter(|o| o.id == id)
}

/// The section was just shown
pub fn entered(s: &mut State, _: &mut Tx) {
    if let Some(d) = section(s) {
        *d = Section { work: Work::new(), ..Section::default() };
    }
    if s.cloud.state() == "ready" {
        s.load_teams();
    }
}

/// A new state is a new form
pub fn state_changed(s: &mut State) {
    let ready = s.cloud.state() == "ready";
    let Some(d) = section(s) else { return };
    d.work.error = None;
    d.creating = false;
    d.close();
    if ready && s.dialogs.settings_tab == Tab::Teams {
        s.load_teams();
    }
}

/// The list of teams was read: one that was left or deleted closes
pub fn listed(s: &mut State) {
    let known = |id: &str| s.cloud.teams.iter().any(|t| t.id == id);
    let gone = s.dialogs.settings.as_ref().and_then(|d| d.teams.open.as_ref()).is_some_and(|o| !known(&o.id));
    if let Some(d) = section(s).filter(|_| gone) {
        d.close();
    }
}

impl Section {
    fn close(&mut self) {
        self.open = None;
        self.invite_email.replace_text("");
    }
}

// ---- actions ----

async fn load(c: &Core) -> Result<TeamsView, String> {
    cloud::cloud_teams(&c.app, &c.cloud).await
}

/// Run `job`, which answers with the teams as they are after it
fn change<Fut>(s: &mut State, job: impl FnOnce(Core) -> Fut + Send + 'static)
where
    Fut: Future<Output = Result<TeamsView, String>> + Send + 'static,
{
    Work::run(s, work, job, |s, view, _| s.teams_view(view));
}

/// The members of the open team, as the server has them
pub(super) fn read(s: &mut State, detail: Result<TeamDetail, String>) {
    let Some(o) = section(s).and_then(|d| d.open.as_mut()) else { return };
    o.loading = false;
    match detail {
        Ok(detail) => {
            o.detail = Some(detail);
            o.error = None;
        }
        Err(e) => o.error = Some(e),
    }
}

/// Read the members of the team `id` if it is open, `then` go on
fn load_detail(s: &mut State, id: String, then: impl FnOnce(&mut State) + Send + 'static) {
    let Some(o) = open_team(s, &id) else { return then(s) };
    o.loading = true;
    let team = id.clone();
    s.call(
        move |c| async move { cloud::cloud_team_detail(&c.app, &c.cloud, team).await },
        move |s, result, _| {
            if open_team(s, &id).is_some() {
                read(s, result);
            }
            then(s);
        },
    );
}

/// Run `job` on the open team, then read its members again: the buttons wait
/// for both
fn change_open<T, Fut>(
    s: &mut State,
    id: &str,
    job: impl FnOnce(Core, String) -> Fut + Send + 'static,
    done: impl FnOnce(&mut State, T, &mut Tx) + Send + 'static,
) where
    T: Send + 'static,
    Fut: Future<Output = Result<T, String>> + Send + 'static,
{
    let Some(run) = Work::start(s, work) else { return };
    let (id, team) = (id.to_string(), id.to_string());
    s.call(move |c| job(c, team), move |s, result, tx| match result {
        Ok(v) => {
            done(s, v, tx);
            load_detail(s, id, move |s| Work::end(s, work, run, None));
        }
        Err(e) => Work::end(s, work, run, Some(e)),
    });
}

fn unfold(s: &mut State, id: String, then: impl FnOnce(&mut State) + Send + 'static) {
    if let Some(d) = section(s) {
        d.close();
        d.open = Some(Open { id: id.clone(), ..Open::default() });
    }
    load_detail(s, id, then);
}

fn toggle(s: &mut State, id: String) {
    match section(s) {
        Some(d) if d.open.as_ref().is_some_and(|o| o.id == id) => d.close(),
        _ => unfold(s, id, |_| {}),
    }
}

fn create(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| !d.new_name.text.trim().is_empty()) else { return };
    let name = d.new_name.text.clone();
    let Some(run) = Work::start(s, work) else { return };
    let job = |c: Core| async move {
        let team = cloud::cloud_create_team(&c.app, &c.cloud, name).await?;
        Ok((team, load(&c).await?))
    };
    s.call(job, move |s, result, _| match result {
        Ok((team, view)) => {
            s.teams_view(view);
            if let Some(d) = section(s) {
                d.creating = false;
                d.new_name.replace_text("");
            }
            unfold(s, team.id, move |s| Work::end(s, work, run, None));
        }
        Err(e) => Work::end(s, work, run, Some(e)),
    });
}

fn accept(s: &mut State, id: String) {
    change(s, |c| async move {
        cloud::cloud_accept_invite(&c.app, &c.cloud, id).await?;
        load(&c).await
    });
}
fn decline(s: &mut State, id: String) {
    change(s, |c| async move {
        cloud::cloud_cancel_invite(&c.app, &c.cloud, id).await?;
        load(&c).await
    });
}

fn set_role(s: &mut State, team: &str, m: &MemberView, role: &'static str) {
    let Some(run) = Work::start(s, work) else { return };
    let (id, team, user, me) = (team.to_string(), team.to_string(), m.user_id.clone(), m.is_me);
    let job = move |c: Core| async move {
        cloud::cloud_set_member_role(&c.app, &c.cloud, team, user, role.into()).await?;
        if !me {
            return Ok(None);
        }
        // After an owner changed their own role the local one comes from a sync
        let status = cloud::cloud_sync_now(&c.app, &c.cloud).await?;
        Ok(Some((status, load(&c).await?)))
    };
    s.call(job, move |s, result: Result<Option<(Status, TeamsView)>, String>, _| {
        let error = match result {
            Ok(synced) => {
                if let Some((status, view)) = synced {
                    s.cloud_status(status);
                    s.teams_view(view);
                }
                None
            }
            Err(e) => Some(e),
        };
        // Shows the role the server kept, also when it refused
        load_detail(s, id, move |s| Work::end(s, work, run, error));
    });
}

fn remove_member(s: &mut State, team: &str, m: &MemberView) {
    let message = "They lose the team’s items on their next sync, and the team key changes. Passwords saved in the team \
                   were readable to them, so change those on the servers.";
    let (team, user, email) = (team.to_string(), m.user_id.clone(), m.email.clone());
    s.confirm(format!("Remove {}?", m.email), message, "Remove", true, move |s, _| {
        let (id, user, email) = (team.clone(), user.clone(), email.clone());
        let job = |c: Core, team| async move { cloud::cloud_remove_member(&c.app, &c.cloud, team, user).await };
        change_open(s, &team, job, move |s, labels: Vec<String>, tx| {
            tx.animated();
            if let Some(o) = open_team(s, &id) {
                o.exposed = (!labels.is_empty()).then(|| (email.clone(), labels));
            }
            s.ok(format!("Removed {email}"));
        });
    });
}

fn invite(s: &mut State, _: &mut Tx) {
    let Some(d) = section(s).filter(|d| valid_email(&d.invite_email.text)) else { return };
    let Some(team) = d.open.as_ref().map(|o| o.id.clone()) else { return };
    let (email, role) = (d.invite_email.text.trim().to_string(), d.invite_role);
    let to = email.clone();
    let job = move |c: Core, team| async move { cloud::cloud_invite(&c.app, &c.cloud, team, to, role.into()).await };
    change_open(s, &team, job, move |s, (), tx| {
        tx.animated();
        if let Some(d) = section(s) {
            d.invite_email.replace_text("");
        }
        s.ok(format!("Invited {email}"));
    });
}

fn withdraw(s: &mut State, team: &str, invite: String) {
    change_open(s, team, |c, _| async move { cloud::cloud_cancel_invite(&c.app, &c.cloud, invite).await }, |_, (), _| {});
}

/// Admitting needs the codes compared out loud first
fn admit(s: &mut State, team: &str, p: &PendingView) {
    let Some(code) = p.safety_code.clone() else { return };
    let (id, email, team_id) = (p.id.clone(), p.email.clone(), team.to_string());
    let invite = id.clone();
    change_open(
        s,
        team,
        |c, _| async move { cloud::cloud_admit(&c.app, &c.cloud, invite, code).await },
        move |s, (), tx| {
            tx.animated();
            if let Some(o) = open_team(s, &team_id) {
                o.checked.remove(&id);
            }
            s.ok(format!("{email} is in the team"));
        },
    );
}

fn rename(s: &mut State, _: &mut Tx) {
    let Some(o) = section(s).and_then(|d| d.open.as_ref()) else { return };
    let Some(name) = o.renaming.as_ref().map(|e| e.text.clone()).filter(|n| !n.trim().is_empty()) else { return };
    let (id, team) = (o.id.clone(), o.id.clone());
    let job = |c: Core| async move {
        cloud::cloud_rename_team(&c.app, &c.cloud, team, name).await?;
        load(&c).await
    };
    Work::run(s, work, job, move |s, view, _| {
        s.teams_view(view);
        if let Some(o) = open_team(s, &id) {
            o.renaming = None;
        }
    });
}

fn leave(s: &mut State, team: &TeamSummary) {
    let id = team.id.clone();
    let message = "Its items leave this computer, and you’ll need a new invite to come back.";
    s.confirm(format!("Leave “{}”?", team.name), message, "Leave team", true, move |s, _| {
        let id = id.clone();
        change(s, |c| async move {
            cloud::cloud_leave_team(&c.app, &c.cloud, id).await?;
            load(&c).await
        });
    });
}

fn delete(s: &mut State, team: &TeamSummary) {
    let id = team.id.clone();
    let message = "Everything in it is deleted for every member. This can’t be undone.";
    s.confirm(format!("Delete “{}”?", team.name), message, "Delete team", true, move |s, _| {
        let id = id.clone();
        change(s, |c| async move {
            cloud::cloud_delete_team(&c.app, &c.cloud, id).await?;
            load(&c).await
        });
    });
}

// ---- drawing ----

/// A button of this section: off while something runs
fn press(t: &Theme, kind: Btn, label: &str, on: bool, act: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    enabled(button(t, kind, None, label), on).on_press(act)
}
/// `.btn-small`
fn small(t: &Theme, label: &str, about: String, on: bool, act: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let b = btn(t, Btn::Ghost).px(8.0).py(4.0).label(about);
    enabled(b.child(text(label.to_string()).font(XS.w(500.0)).ink(Btn::Ghost.ink(t))), on).on_press(act)
}

fn code(t: &Theme, code: &str) -> El {
    row()
        .self_start()
        .mt(4.0)
        .px(10.0)
        .py(6.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .child(text(code.to_string()).font(MD.mono().tracking(0.56)).color(t.text_1).selectable(true))
}

fn name_form(s: &State, edit: &TextEdit, key: &'static str, buttons: [El; 2], submit: fn(&mut State, &mut Tx)) -> El {
    let t = s.theme();
    let input = Input::new(t, key, edit, move |s| {
        let d = match &mut s.dialogs.settings {
            Some(d) => &mut d.teams,
            None => return &mut s.ui.spare_edit,
        };
        match &mut d.open {
            Some(Open { renaming: Some(edit), .. }) if key == "team-rename" => edit,
            _ => &mut d.new_name,
        }
    });
    let mut input = input.label("Team name").with(|f| f.max_len(80).on_submit(submit));
    if key == "team-new" {
        input = input.placeholder(t, "Ops");
    }
    form([field_for(t, "Team name", key, input.view(s)), actions(buttons)])
}

pub fn view(s: &State, d: &Section) -> El {
    let t = s.theme();
    let out = col().gap(12.0);
    let out = match (&s.cloud.teams_view, &s.cloud.teams_error) {
        _ if s.cloud.state() != "ready" => out.children(needs_sync(t)),
        (None, None) => out.child(desc(t, "Loading teams…")),
        (None, Some(e)) => {
            let again = press(t, Btn::Secondary, "Try again", !s.cloud.teams_loading, |s, _| s.load_teams());
            out.child(fields::error(t, e).role("alert")).child(actions([again]))
        }
        (Some(v), _) => out.children(teams(s, d, v)),
    };
    out.children(d.work.error.as_deref().map(|e| fields::error(t, e).role("alert").key("error")))
}

fn needs_sync(t: &Theme) -> [El; 3] {
    [
        intro(
            t,
            "Share hosts with a team",
            "A team vault holds hosts, groups, credentials, snippets, notes and port forwards that every member gets. \
             It’s encrypted on each member’s computer, so the server can’t read it.",
        ),
        notice(t, "Teams need sync with a master password. Set it up under Account & sync first."),
        actions([press(t, Btn::Secondary, "Open Account & sync", true, |s, tx| s.open_settings_tab(Tab::Account, tx))]),
    ]
}

fn group_label(t: &Theme, label: &str) -> El {
    text(label.to_string()).font(SM.w(500.0)).color(t.text_2)
}

fn until(iso: &str) -> String {
    parse_sql_date(iso, true).map(short_date).unwrap_or_default()
}

fn teams(s: &State, d: &Section, v: &TeamsView) -> Vec<El> {
    let t = s.theme();
    let busy = d.work.busy;
    let own = v.safety_code.clone();
    let copy = button(t, Btn::Secondary, Some((&icons::COPY, 14.0, 1.5)), "Copy")
        .on_press(move |s: &mut State, tx: &mut Tx| s.copy(tx, own.clone(), "Safety code copied"));
    let about = "Read it out to whoever admits you to a team, so they know the invite reached you.";
    let words = row_text(t, "Your safety code", row_desc(t, about)).child(code(t, &v.safety_code));
    let mut out = vec![setting(t, false, words, Some(copy))];

    if !v.invites.is_empty() {
        out.push(group_label(t, "Invites").key("invites"));
        out.extend(v.invites.iter().enumerate().map(|(i, inv)| my_invite(t, inv, i > 0, busy).key(inv.id.clone())));
    }

    let head = row()
        .key("teams")
        .w_full()
        .items_center()
        .justify_between()
        .pt(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(group_label(t, "Teams"))
        .children((!d.creating).then(|| {
            button(t, Btn::Ghost, Some((&icons::PLUS, 14.0, 1.5)), "New team").on_press(|s: &mut State, _: &mut Tx| {
                if let Some(d) = section(s) {
                    d.creating = true;
                }
            })
        }));
    out.push(head);
    if d.creating {
        let cancel = |s: &mut State, _: &mut Tx| {
            if let Some(d) = section(s) {
                d.creating = false;
                d.new_name.replace_text("");
            }
        };
        let make = if busy { "Creating…" } else { "Create team" };
        let on = !busy && !d.new_name.text.trim().is_empty();
        let buttons = [press(t, Btn::Primary, make, on, create), press(t, Btn::Ghost, "Cancel", !busy, cancel)];
        out.push(name_form(s, &d.new_name, "team-new", buttons, create).key("creating"));
    } else if v.teams.is_empty() {
        let email = s.cloud.status.as_ref().and_then(|c| c.email.as_deref()).unwrap_or_default();
        out.push(desc(t, format!("No teams yet. Create one, or ask a teammate to invite {email}.")).key("none"));
    }
    out.extend(v.teams.iter().map(|team| {
        let open = d.open.as_ref().filter(|o| o.id == team.id);
        team_card(s, d, team, open).key(team.id.clone())
    }));
    out
}

/// An invite for this account
fn my_invite(t: &Theme, i: &InviteForMe, line: bool, busy: bool) -> El {
    let about = if i.accepted {
        format!("Accepted. Waiting for {} to admit you: read them your safety code.", i.invited_by)
    } else {
        let role = role_label(&i.role).to_lowercase();
        format!("From {}, as {role} · until {}", i.invited_by, until(&i.expires_at))
    };
    let (yes, no) = (i.id.clone(), i.id.clone());
    let take = (!i.accepted).then(|| press(t, Btn::Primary, "Accept", !busy, move |s, _| accept(s, yes.clone())));
    let label = if i.accepted { "Withdraw" } else { "Decline" };
    let buttons =
        row().gap(8.0).children(take).child(press(t, Btn::Ghost, label, !busy, move |s, _| decline(s, no.clone())));
    setting(t, line, row_text(t, &i.team_name, row_desc(t, about).wrap_anywhere()), Some(buttons))
}

fn team_card(s: &State, d: &Section, team: &TeamSummary, open: Option<&Open>) -> El {
    let t = s.theme();
    let id = team.id.clone();
    let head = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(10.0)
        .radius(R_MD)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_motion(HOVER, HOVER)
        .role("button")
        .label(team.name.clone())
        .expanded(open.is_some())
        .focusable(true)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.animated();
            toggle(s, id.clone());
        })
        .child(
            lucide(&icons::CHEVRON_RIGHT, 14.0, 1.5)
                .color(t.text_3)
                .animated_changes()
                .motion(Spring::new(0.15, 0.0))
                .rotate(if open.is_some() { FRAC_PI_2 } else { 0.0 }),
        )
        .child(text(team.name.clone()).font(SM.w(500.0)).color(t.text_1).grow(1.0).min_w(0.0).truncate())
        .child(text(role_label(&team.role).to_string()).font(XS).color(t.text_3));
    let card = col().w_full().radius(R_MD).border(1.0, t.border).border_layout().child(head);
    match open {
        Some(o) => card.child(team_body(s, d, team, o)),
        None => card,
    }
}

fn team_body(s: &State, d: &Section, team: &TeamSummary, o: &Open) -> El {
    let t = s.theme();
    let busy = d.work.busy;
    let mut out = col().w_full().gap(12.0).px(12.0).pt(4.0).pb(12.0);
    if team.role == "viewer" {
        out = out.child(desc(t, "You can connect with what’s in this team, but not change it.").key("viewer"));
    }
    if let Some((email, labels)) = &o.exposed {
        let told = format!(
            "{email} could read the passwords saved on {}. Change them on the servers.",
            labels.join(", ")
        );
        out = out.child(notice(t, told).key("exposed"));
    }
    if let Some(e) = &o.error {
        out = out.child(fields::error(t, e).role("alert").key("failed"));
    } else if o.detail.is_none() {
        out = out.child(desc(t, "Loading members…").key("loading"));
    }
    if let Some(detail) = &o.detail {
        let members = detail.members.iter().enumerate().map(|(i, m)| lined(t, i, member(t, team, m, busy)));
        out = out
            .child(sub_label(t, plural(detail.members.len(), "member")).key("count"))
            .child(col().w_full().children(members).key("members"));
        if can_manage(team) && !detail.pending.is_empty() {
            let waiting = detail.pending.iter().enumerate();
            let waiting = waiting.map(|(i, p)| lined(t, i, pending(t, team, p, o.checked.contains(&p.id), busy)));
            out = out
                .child(sub_label(t, "Invited".into()).key("invited"))
                .child(col().w_full().children(waiting).key("pending"));
        }
        if can_manage(team) {
            out = out.child(invite_form(s, d, team).key("invite"));
        }
    }
    if let Some(edit) = &o.renaming {
        let cancel = |s: &mut State, _: &mut Tx| {
            if let Some(o) = section(s).and_then(|d| d.open.as_mut()) {
                o.renaming = None;
            }
        };
        let on = !busy && !edit.text.trim().is_empty();
        let buttons = [press(t, Btn::Primary, "Save", on, rename), press(t, Btn::Ghost, "Cancel", !busy, cancel)];
        out = out.child(name_form(s, edit, "team-rename", buttons, rename).key("renaming"));
    }
    out.child(team_actions(t, team, o, busy).key("actions"))
}

fn team_actions(t: &Theme, team: &TeamSummary, o: &Open, busy: bool) -> El {
    let ink = Btn::Ghost.ink(t);
    let mut turn = lucide(&icons::REFRESH_CW, 14.0, 1.5).ink(ink);
    if o.loading {
        turn = turn.looping(LoopSpec::rotation(1.0));
    }
    let id = team.id.clone();
    let refresh = btn(t, Btn::Ghost).label("Refresh").child(turn).child(text("Refresh").font(BTN_FONT).ink(ink));
    let mut buttons = vec![
        enabled(refresh, !o.loading).on_press(move |s: &mut State, _: &mut Tx| load_detail(s, id.clone(), |_| {})).key("refresh"),
    ];
    if can_manage(team) && o.renaming.is_none() {
        let name = team.name.clone();
        let start = move |s: &mut State, _: &mut Tx| {
            if let Some(o) = section(s).and_then(|d| d.open.as_mut()) {
                o.renaming = Some(TextEdit::new(name.clone()));
            }
        };
        buttons.push(press(t, Btn::Ghost, "Rename", !busy, start).key("rename"));
    }
    let own = Rc::new(team.clone());
    let gone = own.clone();
    buttons.push(press(t, Btn::Ghost, "Leave team", !busy, move |s, _| leave(s, &own)).key("leave"));
    if team.role == "owner" {
        buttons.push(press(t, Btn::Danger, "Delete team", !busy, move |s, _| delete(s, &gone)).key("delete"));
    }
    actions(buttons).pt(8.0).border_sides([1.0, 0.0, 0.0, 0.0], t.border).border_layout()
}

fn sub_label(t: &Theme, label: String) -> El {
    text(label).font(XS.w(500.0)).color(t.text_3)
}
/// A line above every item but the first
fn lined(t: &Theme, i: usize, item: El) -> El {
    if i > 0 { item.border_sides([1.0, 0.0, 0.0, 0.0], t.border).border_layout() } else { item }
}
fn item() -> El {
    row().w_full().min_h(32.0).items_center().gap(12.0)
}

fn member(t: &Theme, team: &TeamSummary, m: &MemberView, busy: bool) -> El {
    let me = if m.is_me { " (you)" } else { "" };
    let quiet = Span::new(m.email.len(), m.email.len() + me.len()).color(t.text_3);
    let who = rich(format!("{}{me}", m.email), vec![quiet]).font(SM).color(t.text_1).grow(1.0).min_w(0.0).wrap_anywhere();
    let role = if team.role == "owner" {
        role_select(t, team, m, busy)
    } else {
        text(role_label(&m.role).to_string()).font(XS).color(t.text_3)
    };
    let remove = can_remove(team, m).then(|| {
        let (id, own) = (team.id.clone(), m.clone());
        small(t, "Remove", format!("Remove {}", m.email), !busy, move |s, _| remove_member(s, &id, &own))
    });
    item().key(m.user_id.clone()).child(who).child(role).children(remove)
}

/// `.role-select`: a plain `<select>` as Chrome draws one, whose list is a menu
/// here
fn role_select(t: &Theme, team: &TeamSummary, m: &MemberView, busy: bool) -> El {
    let key = format!("role-{}", m.user_id);
    let (id, own, at) = (team.id.clone(), m.clone(), key.clone());
    // As wide as the longest role
    let widest = ROLES.iter().map(|r| rune::text::measure(r.1, &[], XS, None).0).fold(0.0, f32::max);
    let b = row()
        .key(key)
        .size(widest.ceil() + 34.0, 25.0)
        .items_center()
        .pl(10.0)
        .radius(R_SM)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .role("combobox")
        .label(format!("Role of {}", m.email))
        .focusable(true)
        .focus_ring(1.0, -1.0, t.accent)
        .child(text(role_label(&m.role).to_string()).font(XS).color(t.text_1))
        .child(lucide(&icons::CHEVRON_DOWN, 16.0, 1.5).color(t.text_1).pin(None, Some(3.5), Some(-0.5), None))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let now = own.role.clone();
            let items = ROLES.iter().map(|&(role, label, _)| {
                let (id, own) = (id.clone(), own.clone());
                let pick = move |s: &mut State, _: &mut Tx| {
                    if own.role != role {
                        set_role(s, &id, &own, role);
                    }
                };
                Item::plain(label, pick).checked(now == role)
            });
            s.open_menu(At::Under(at.clone(), true), items.collect(), tx);
        });
    if busy { b.disabled(true).inert().opacity(0.7) } else { b }
}

/// Someone invited to this team
fn pending(t: &Theme, team: &TeamSummary, p: &PendingView, checked: bool, busy: bool) -> El {
    let state = if p.accepted { "accepted".into() } else { format!("until {}", until(&p.expires_at)) };
    let (id, invite) = (team.id.clone(), p.id.clone());
    let line = item()
        .child(text(p.email.clone()).font(SM).color(t.text_1).grow(1.0).min_w(0.0).wrap_anywhere())
        .child(text(format!("{} · {state}", role_label(&p.role))).font(XS).color(t.text_3))
        .child(small(t, "Withdraw", format!("Withdraw the invite of {}", p.email), !busy, move |s, _| {
            withdraw(s, &id, invite.clone());
        }));
    let out = col().key(p.id.clone()).w_full().min_h(32.0).gap(8.0).child(line);
    let Some(shown) = p.safety_code.as_deref().filter(|_| p.accepted) else { return out };
    let (invite, team_id, own) = (p.id.clone(), team.id.clone(), p.clone());
    let same = check(t, checked, format!("{} read me the same code", p.email)).w_full().gap(8.0).on_press(
        move |s: &mut State, _: &mut Tx| {
            let Some(o) = section(s).and_then(|d| d.open.as_mut()) else { return };
            if !o.checked.remove(&invite) {
                o.checked.insert(invite.clone());
            }
        },
    );
    let ask = format!(
        "Ask {} to read you their safety code, from Settings → Teams. Admit them only if it matches this one:",
        p.email
    );
    out.child(
        col()
            .w_full()
            .items_start()
            .gap(8.0)
            .padding(10.0)
            .mb(8.0)
            .radius(R_MD)
            .fill(t.bg_surface_2)
            .child(desc(t, ask))
            .child(code(t, shown))
            .child(same)
            .child(actions([press(t, Btn::Primary, "Admit", !busy && checked, move |s, _| admit(s, &team_id, &own))])),
    )
}

fn invite_form(s: &State, d: &Section, team: &TeamSummary) -> El {
    let t = s.theme();
    let email = Input::new(t, "team-invite", &d.invite_email, |s| match &mut s.dialogs.settings {
        Some(d) => &mut d.teams.invite_email,
        None => &mut s.ui.spare_edit,
    });
    let email =
        email.label("Invite by email").placeholder(t, "teammate@example.com").with(|f| f.on_submit(invite)).view(s);
    // Only an owner makes admins; owners are made by changing a member's role
    let offered = ROLES.iter().filter(|r| r.0 != "owner" && (r.0 != "admin" || team.role == "owner"));
    let roles = offered.map(|&(role, label, about)| {
        let act = crate::state::act(move |s, _| {
            if let Some(d) = section(s) {
                d.invite_role = role;
            }
        });
        auth_option(t, Choice { icon: None, label: label.into(), on: d.invite_role == role, act }).help(about)
    });
    let about = ROLES.iter().find(|r| r.0 == d.invite_role).map_or("", |r| r.2);
    let busy = d.work.busy;
    let send = if busy { "Inviting…" } else { "Invite" };
    form([
        field_for(t, "Invite by email", "team-invite", email).child(hint(
            t,
            "No email is sent. They sign in to LiteTerm with this address and accept under Settings → Teams, then you \
             admit them here.",
        )),
        auth_toggle_of(t, roles).role("radiogroup").label("Role"),
        hint(t, about),
        actions([press(t, Btn::Primary, send, !busy && valid_email(&d.invite_email.text), invite)]),
    ])
}
