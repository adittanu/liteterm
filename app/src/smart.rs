//! Quick connect: reads a search box as a target, resolves it, and matches
//! it with saved hosts: by exact address, by resolved IP (so typing a domain
//! finds a host saved by its IP), or by label for a bare name from an ssh
//! command (`ssh prod`).

use crate::dialogs::host::Prefill;
use crate::logic::hosts::find_saved_host;
use crate::logic::target::{SmartTarget, is_ipv4, parse_target};
use crate::state::{State, View};
use liteterm_core::commands::net::resolve_host;
use liteterm_core::store::models::Host;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    Address,
    Label,
    Ip,
}

pub struct Match<'a> {
    pub host: &'a Host,
    pub reason: Reason,
    pub ip: Option<String>,
}

#[derive(Default)]
pub struct Smart {
    typed: String,
    /// It may be looked up
    resolve: bool,
    /// Which lookup is awaited
    seq: u32,
    pub ips: Vec<String>,
    pub resolving: bool,
    pub resolve_failed: bool,
    /// For a typed IP: which addresses the saved domains stand for
    domain_ips: HashMap<String, Vec<String>>,
}

/// Where a [`Smart`] sits in the state
pub type Slot = fn(&mut State) -> &mut Smart;

/// Counted for the whole app: a page that opens anew starts with a new [`Smart`]
static SEQ: AtomicU32 = AtomicU32::new(1);
const DEBOUNCE: Duration = Duration::from_millis(250);
const CACHE_TTL: Duration = Duration::from_secs(60);
static CACHE: Mutex<Vec<(String, Instant, Vec<String>)>> = Mutex::new(Vec::new());

async fn resolve_cached(domain: String) -> Result<Vec<String>, String> {
    {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|(_, at, _)| at.elapsed() < CACHE_TTL);
        if let Some((_, _, ips)) = cache.iter().find(|(d, ..)| *d == domain) {
            return Ok(ips.clone());
        }
    }
    let ips = resolve_host(domain.clone()).await?;
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).push((domain, Instant::now(), ips.clone()));
    Ok(ips)
}

/// The first of these belong to the Hosts page
const HOSTS_SLOTS: usize = 2;
const SLOTS: [Slot; 3] =
    [|s| &mut s.hosts.smart, |s| &mut s.hosts_classic.smart, |s| &mut s.dialogs.palette_targets.typed];

impl State {
    /// The saved hosts changed: what is typed may be one of them now
    pub fn smart_again(&mut self) {
        // The Hosts page looks for itself when it is entered
        let hidden = if self.ui.view == View::Hosts { 0 } else { HOSTS_SLOTS };
        for &slot in &SLOTS[hidden..] {
            let smart = slot(self);
            if smart.resolve && !smart.typed.is_empty() {
                let typed = smart.typed.clone();
                self.smart_typed(slot, &typed, true);
            }
        }
    }

    /// The box behind `slot` now holds `typed`. `resolve` off: text the user
    /// didn't type (the clipboard), which must not reach a DNS server.
    pub fn smart_typed(&mut self, slot: Slot, typed: &str, resolve: bool) {
        let parsed = parse_target(typed);
        let domains: BTreeSet<String> =
            self.data.hosts.iter().map(|h| h.address.to_lowercase()).filter(|a| !is_ipv4(a)).collect();
        let smart = slot(self);
        smart.typed = typed.to_string();
        smart.resolve = resolve;
        smart.seq = SEQ.fetch_add(1, Ordering::Relaxed);
        smart.ips.clear();
        smart.domain_ips.clear();
        smart.resolve_failed = false;
        smart.resolving = false;
        let Some(target) = parsed.filter(|t| resolve && !t.alias) else { return };
        let seq = smart.seq;
        if target.is_ip {
            smart.ips.push(target.host.clone());
            // Which saved domains point at this IP?
            if domains.is_empty() {
                return;
            }
            smart.resolving = true;
            return self.be.call(
                move |_| async move {
                    tokio::time::sleep(DEBOUNCE).await;
                    let jobs: Vec<_> = domains
                        .into_iter()
                        .map(|d| tokio::spawn(async move { (d.clone(), resolve_cached(d).await.unwrap_or_default()) }))
                        .collect();
                    let mut out = HashMap::new();
                    for job in jobs {
                        out.extend(job.await.ok());
                    }
                    out
                },
                move |s, found, _| {
                    let smart = slot(s);
                    if smart.seq == seq {
                        smart.domain_ips = found;
                        smart.resolving = false;
                    }
                },
            );
        }
        smart.resolving = true;
        self.be.call(
            move |_| async move {
                tokio::time::sleep(DEBOUNCE).await;
                resolve_cached(target.host).await
            },
            move |s, result, _| {
                let smart = slot(s);
                if smart.seq != seq {
                    return;
                }
                smart.resolving = false;
                match result {
                    Ok(ips) => smart.ips = ips,
                    Err(_) => smart.resolve_failed = true,
                }
            },
        );
    }
}

impl Smart {
    pub fn parsed(&self) -> Option<SmartTarget> {
        parse_target(&self.typed)
    }

    /// The saved hosts behind the target, the surest first
    pub fn matches<'a>(&self, hosts: &'a [Host]) -> Vec<Match<'a>> {
        let Some(t) = self.parsed() else { return vec![] };
        let bare_name = !t.is_ip && !t.host.contains('.');
        let mut out: Vec<Match> = hosts
            .iter()
            .filter(|h| t.port.is_none_or(|p| i64::from(p) == h.port))
            .filter_map(|host| {
                let addr = host.address.to_lowercase();
                let found = |reason, ip| Some(Match { host, reason, ip });
                if addr == t.host {
                    found(Reason::Address, None)
                } else if !t.is_ip && is_ipv4(&addr) && self.ips.contains(&addr) {
                    found(Reason::Ip, Some(addr))
                } else if t.is_ip && self.domain_ips.get(&addr).is_some_and(|ips| ips.contains(&t.host)) {
                    found(Reason::Ip, Some(t.host.clone()))
                } else if bare_name && host.label.trim().to_lowercase() == t.host {
                    found(Reason::Label, None)
                } else {
                    None
                }
            })
            .collect();
        out.sort_by(|a, b| {
            a.reason
                .cmp(&b.reason)
                .then(b.host.last_used_at.cmp(&a.host.last_used_at))
                .then_with(|| crate::logic::by_name(&a.host.label, &b.host.label))
        });
        out
    }

    /// `ssh prod` only counts as a target when "prod" is a saved host
    pub fn target(&self, hosts: &[Host]) -> Option<SmartTarget> {
        self.parsed().filter(|t| !t.alias || !self.matches(hosts).is_empty())
    }

    /// The saved host an ssh command's `-J` names
    pub fn jump<'a>(&self, hosts: &'a [Host]) -> Option<(String, Option<&'a Host>)> {
        let spec = self.target(hosts)?.jump?;
        let host = find_saved_host(hosts, &spec);
        Some((spec, host))
    }

    /// Fields for "Add & connect"
    pub fn prefill(&self, hosts: &[Host]) -> Option<Prefill> {
        let t = self.target(hosts)?;
        Some(Prefill {
            ips: if t.is_ip { vec![] } else { self.ips.clone() },
            port: t.port.map_or(22, i64::from),
            jump_host_id: self.jump(hosts).and_then(|(_, h)| h).map(|h| h.id),
            address: t.host,
            username: t.username,
            key_path: t.key_path,
        })
    }
}
