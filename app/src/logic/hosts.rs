//! What a host is reached over, and which saved hosts fit where. SSH hosts
//! have everything; Telnet and serial hosts are a plain terminal stream.

use super::target::{HopSpec, parse_hop};
use liteterm_core::store::models::Host;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Ssh,
    Telnet,
    Serial,
}
impl Protocol {
    pub const ALL: [Protocol; 3] = [Protocol::Ssh, Protocol::Telnet, Protocol::Serial];
    pub fn id(self) -> &'static str {
        match self {
            Protocol::Ssh => "ssh",
            Protocol::Telnet => "telnet",
            Protocol::Serial => "serial",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Protocol::Ssh => "SSH",
            Protocol::Telnet => "Telnet",
            Protocol::Serial => "Serial",
        }
    }
    pub fn default_port(self) -> i64 {
        if self == Protocol::Telnet { 23 } else { 22 }
    }
}

/// The speeds consoles use; 9600 and 115200 cover most switches and boards
pub const BAUD_RATES: [i64; 11] =
    [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];
pub const DEFAULT_BAUD: i64 = 115200;

pub fn protocol(h: &Host) -> Protocol {
    match h.protocol.as_str() {
        "telnet" => Protocol::Telnet,
        "serial" => Protocol::Serial,
        _ => Protocol::Ssh,
    }
}
pub fn is_ssh(h: &Host) -> bool {
    protocol(h) == Protocol::Ssh
}

/// The line under a host's name, and the tab's address
pub fn host_target(h: &Host) -> String {
    match protocol(h) {
        Protocol::Telnet if h.port == 23 => h.address.clone(),
        Protocol::Telnet => format!("{}:{}", h.address, h.port),
        Protocol::Serial => format!("{} · {} baud", h.address, h.baud_rate.unwrap_or(DEFAULT_BAUD)),
        Protocol::Ssh => format!("{}@{}", h.username, h.address),
    }
}

/// The command that opens this host from any terminal
pub fn shell_command(h: &Host) -> String {
    if protocol(h) == Protocol::Telnet {
        let port = if h.port == 23 { String::new() } else { format!(" {}", h.port) };
        return format!("telnet {}{port}", h.address);
    }
    let port = if h.port == 22 { String::new() } else { format!(" -p {}", h.port) };
    format!("ssh {}@{}{port}", h.username, h.address)
}

/// Hosts that `self_id` may hop through: every SSH host except itself and any
/// whose own jump chain already passes through it (that would make a loop).
/// `None`: a host that isn't saved yet.
pub fn jump_candidates(all: &[Host], self_id: Option<i64>) -> Vec<&Host> {
    let ssh = all.iter().filter(|h| is_ssh(h));
    let Some(me) = self_id else { return ssh.collect() };
    ssh.filter(|h| {
        let mut seen = HashSet::new();
        let mut cur = Some(*h);
        while let Some(c) = cur {
            if c.id == me || c.jump_host_id == Some(me) {
                return false;
            }
            if !seen.insert(c.id) {
                break;
            }
            cur = c.jump_host_id.and_then(|id| all.iter().find(|x| x.id == id));
        }
        true
    })
    .collect()
}

/// The saved host a `-J` spec names: `user@address:port` (user and port only
/// narrow it down when given), else a host whose label is that name
pub fn find_saved_host<'a>(hosts: &'a [Host], spec: &str) -> Option<&'a Host> {
    let hop = parse_hop(spec);
    if let Some(HopSpec { host, port, username }) = &hop {
        let hit = hosts
            .iter()
            .filter(|h| {
                is_ssh(h)
                    && h.address.to_lowercase() == *host
                    && port.is_none_or(|p| h.port == i64::from(p))
                    && username.as_ref().is_none_or(|u| h.username == *u)
            })
            // The one used last; the first of those never used
            .min_by_key(|h| std::cmp::Reverse(h.last_used_at.unwrap_or(0)));
        if hit.is_some() {
            return hit;
        }
    }
    let name = spec.trim().to_lowercase();
    hosts.iter().find(|h| {
        let label = h.label.trim().to_lowercase();
        label == name || hop.as_ref().is_some_and(|hop| hop.host == label)
    })
}

/// Saved hosts one or two typos away from what was typed ("prdo-api" →
/// prod-api), for a search that found nothing or an address that didn't
/// resolve
pub fn suggest_hosts<'a>(hosts: &'a [Host], typed: &str, exclude: &[i64], limit: usize) -> Vec<&'a Host> {
    let q = typed.trim().to_lowercase();
    let len = q.chars().count();
    if len < 3 {
        return vec![];
    }
    let max = if len < 5 { 1 } else if len < 9 { 2 } else { 3 };
    let mut scored: Vec<(&Host, usize)> = hosts
        .iter()
        .filter(|h| !exclude.contains(&h.id))
        .filter_map(|h| {
            let (label, addr) = (h.label.trim().to_lowercase(), h.address.to_lowercase());
            let login = format!("{}@{addr}", h.username.to_lowercase());
            let words = format!("{label} {addr}");
            let words = words
                .split(|c: char| c.is_whitespace() || "._-@:/".contains(c))
                .filter(|w| w.chars().count() >= 3);
            let d = [label.as_str(), &addr, &login]
                .into_iter()
                .chain(words)
                .map(|f| super::fuzzy::edit_distance(&q, f, max))
                .min()?;
            (d <= max).then_some((h, d))
        })
        .collect();
    scored.sort_by_key(|(h, d)| (*d, std::cmp::Reverse(h.last_used_at.unwrap_or(0))));
    scored.into_iter().take(limit).map(|(h, _)| h).collect()
}
