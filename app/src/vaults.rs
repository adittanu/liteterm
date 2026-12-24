//! "Move to <team>" for hosts and groups: the menu entries, the question
//! that says what goes along and who can read it, and the toast after.

use crate::icons;
use crate::logic::plural;
use crate::state::State;
use crate::ui::menu::Item;
use liteterm_core::store::models::{Host, HostGroup};
use rune::Tx;
use std::collections::HashSet;

type MoveTo = std::rc::Rc<dyn Fn(&mut State, Option<String>, &mut Tx)>;

fn quote<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ")
}

impl State {
    /// One entry per vault the item can move to; none when it can't move
    pub fn move_items(&self, from: Option<&str>, to: impl Fn(&mut State, Option<String>, &mut Tx) + 'static) -> Vec<Item> {
        if !self.can_edit(from) {
            return vec![];
        }
        let to: MoveTo = std::rc::Rc::new(to);
        let mut items: Vec<Item> = self
            .cloud
            .writable()
            .filter(|t| Some(t.id.as_str()) != from)
            .map(|t| {
                let (to, id) = (to.clone(), t.id.clone());
                Item::new(format!("Move to {}", t.name), &icons::USERS, move |s, tx| to(s, Some(id.clone()), tx))
            })
            .collect();
        if from.is_some() {
            items.push(Item::new("Move to Personal", &icons::USER, move |s, tx| to(s, None, tx)));
        }
        items
    }

    pub fn host_move_items(&self, host: &Host) -> Vec<Item> {
        let id = host.id;
        self.move_items(host.team_id.as_deref(), move |s, to, _| s.ask_move_hosts(vec![id], None, to))
    }
    pub fn group_move_items(&self, group: &HostGroup) -> Vec<Item> {
        let id = group.id;
        self.move_items(group.team_id.as_deref(), move |s, to, _| s.ask_move_hosts(vec![], Some(id), to))
    }

    /// Ask, move, and say how it went. `group`: the group and all in it.
    pub fn ask_move_hosts(&mut self, ids: Vec<i64>, group: Option<i64>, to: Option<String>) {
        let grouped = group.and_then(|g| self.data.group(g));
        let moving: Vec<&Host> = self
            .data
            .hosts
            .iter()
            .filter(|h| if group.is_some() { h.group_id == group } else { ids.contains(&h.id) })
            .collect();
        let all: HashSet<i64> = moving.iter().map(|h| h.id).collect();
        let from = match grouped {
            Some(g) => g.team_id.clone(),
            None => moving.first().and_then(|h| h.team_id.clone()),
        };
        let to_name = to.as_ref().map_or("your personal vault", |id| self.team_name(Some(id))).to_string();
        let dest = if to.is_some() { to_name.clone() } else { "Personal".into() };
        let what = match (grouped, &moving[..]) {
            (Some(g), _) => format!("group “{}”", g.name),
            (None, [one]) => format!("“{}”", one.label),
            (None, many) => format!("{} hosts", many.len()),
        };
        let one = moving.len() == 1 && group.is_none();
        let them = if one { "it" } else { "them" };

        let mut lines = vec![];
        if to.is_some() {
            lines.push(format!("Everyone in {to_name} can connect to {them} and read the passwords saved for {them}."));
        }
        if let Some(from) = &from {
            let leave = if one { "It leaves" } else { "They leave" };
            lines.push(format!("{leave} {} for every member.", self.team_name(Some(from))));
        }
        let mut seen = HashSet::new();
        let creds: Vec<&str> = moving
            .iter()
            .filter_map(|h| h.credential_id.filter(|&c| seen.insert(c)))
            .filter_map(|c| self.data.credential(c))
            .map(|c| c.name.as_str())
            .collect();
        if !creds.is_empty() {
            let (noun, verb) = if creds.len() == 1 { ("Credential", "goes") } else { ("Credentials", "go") };
            lines.push(format!("{noun} {} {verb} along.", quote(creds)));
        }
        let forwards = self.data.forwards.iter().filter(|f| all.contains(&f.host_id)).count();
        if forwards > 0 {
            let n = if forwards == 1 { "Its port forward goes".into() } else { format!("{forwards} port forwards go") };
            lines.push(format!("{n} along, and stop if running."));
        }
        let stranded: Vec<&str> = moving
            .iter()
            .filter(|h| h.jump_host_id.is_some_and(|j| !all.contains(&j)))
            .map(|h| h.label.as_str())
            .collect();
        if !stranded.is_empty() {
            let stay = if stranded.len() == 1 { "its jump host stays" } else { "their jump hosts stay" };
            lines.push(format!("{} will connect directly: {stay} behind.", quote(stranded)));
        }
        lines.push(format!("Notes linked to {them} stay where they are, unlinked."));

        let ids = if group.is_some() { vec![] } else { moving.iter().map(|h| h.id).collect::<Vec<_>>() };
        self.confirm(format!("Move {what} to {dest}?"), lines.join(" "), "Move", false, move |s, _| {
            let (what, dest) = (what.clone(), dest.clone());
            s.move_hosts(ids.clone(), group, to.clone(), move |s, result, tx| {
                tx.animated();
                match result {
                    Ok(moved) => {
                        let copied = &moved.credentials_copied;
                        let extra = if copied.is_empty() {
                            String::new()
                        } else {
                            let it = if copied.len() == 1 { "it" } else { "them" };
                            format!(
                                " {} stayed too, for the hosts that use {it} here.",
                                quote(copied.iter().map(String::as_str))
                            )
                        };
                        s.ok(format!("Moved {what} to {dest}.{extra}"));
                    }
                    Err(e) => s.error(format!("Could not move: {e}")),
                }
            });
        });
    }

    /// Ask, then delete a host
    pub fn ask_remove_host(&mut self, id: i64) {
        let Some(host) = self.data.host(id) else { return };
        if !self.can_edit(host.team_id.as_deref()) {
            return;
        }
        let label = host.label.clone();
        self.confirm(
            format!("Delete “{label}”?"),
            "The saved connection is removed. Open sessions stay open.",
            "Delete",
            true,
            move |s, _| {
                let label = label.clone();
                s.remove_host(id, move |s, result, tx| {
                    tx.animated();
                    match result {
                        Ok(()) => s.info(format!("Deleted “{label}”")),
                        Err(e) => s.error(e),
                    }
                });
            },
        );
    }

    /// Ask, then delete a group; its hosts stay
    pub fn ask_remove_group(&mut self, id: i64) {
        let Some(name) = self.data.group(id).map(|g| g.name.clone()) else { return };
        let n = self.data.hosts.iter().filter(|h| h.group_id == Some(id)).count();
        let message = if n > 0 {
            format!("Its {} are kept and become ungrouped.", plural(n, "host"))
        } else {
            "The group is empty.".into()
        };
        self.confirm(format!("Delete group “{name}”?"), message, "Delete group", true, move |s, _| {
            let name = name.clone();
            s.remove_group(id, move |s, result, tx| {
                tx.animated();
                match result {
                    Ok(()) => s.info(format!("Deleted group “{name}”")),
                    Err(e) => s.error(e),
                }
            });
        });
    }
}
