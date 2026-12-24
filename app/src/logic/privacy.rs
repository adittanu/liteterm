//! Privacy mode: hide host names, addresses, logins and group names on screen
//! so a screenshot can be shared. Display only; stored data never changes.
//!
//!   Dummy: every known value is swapped for a stable stand-in (server-01,
//!          Group A, 10.0.0.5…), so a screenshot still reads naturally
//!   Blur:  the real text stays in place but is blurred

use liteterm_core::store::models::{Credential, Host, HostGroup};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrivacyStyle {
    #[default]
    Dummy,
    Blur,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub text: String,
    pub secret: bool,
}

/// Logins that say nothing about whose server it is; hiding them would only
/// make screenshots look less real
const GENERIC_USERS: [&str; 18] = [
    "root", "admin", "administrator", "user", "ubuntu", "debian", "centos", "fedora", "ec2-user", "opc",
    "azureuser", "pi", "alpine", "arch", "rocky", "almalinux", "core", "git",
];

/// Addresses that identify nobody
fn is_public(s: &str) -> bool {
    s.eq_ignore_ascii_case("localhost")
        || s == "0.0.0.0"
        || s == "::"
        || s == "::1"
        || s.starts_with("127.") && looks_ipv4(s)
}

/// Four dotted groups of one to three digits, whatever their value
fn looks_ipv4(s: &str) -> bool {
    s.split('.').count() == 4
        && s.split('.').all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}
fn is_ipv4(s: &str) -> bool {
    looks_ipv4(s) && s.split('.').all(|p| p.parse::<u16>().is_ok_and(|n| n <= 255))
}

/// FNV-1a: a stable stand-in for values without a table entry
fn hash(s: &str) -> u32 {
    s.encode_utf16().fold(0x811c_9dc5, |h, c| (h ^ u32::from(c)).wrapping_mul(0x0100_0193))
}

/// 0 → A … 25 → Z, 26 → AA …
fn letters(n: usize) -> String {
    let (mut s, mut n) = (String::new(), n + 1);
    while n > 0 {
        s.insert(0, char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    s
}

fn fake_ip(n: usize) -> String {
    format!("10.0.{}.{}", n / 254, n % 254 + 1)
}

#[derive(Default)]
pub struct Privacy {
    pub enabled: bool,
    pub style: PrivacyStyle,
    /// real value → stand-in
    table: HashMap<String, String>,
    /// The table's keys, longest first, so "db-prod" wins over "db"
    keys: Vec<String>,
}

impl Privacy {
    pub fn dummy(&self) -> bool {
        self.enabled && self.style == PrivacyStyle::Dummy
    }
    pub fn blur(&self) -> bool {
        self.enabled && self.style == PrivacyStyle::Blur
    }

    /// Learn every name the app knows about. Ordered by id, so a host keeps
    /// its stand-in while the list re-sorts.
    pub fn learn(&mut self, hosts: &[Host], groups: &[HostGroup], credentials: &[Credential]) {
        let mut table: HashMap<String, String> = HashMap::new();
        let mut put = |real: &str, fake: String| {
            let k = real.trim();
            if !k.is_empty() && !is_public(k) {
                table.entry(k.to_string()).or_insert(fake);
            }
        };
        let mut by_id: Vec<&Host> = hosts.iter().collect();
        by_id.sort_by_key(|h| h.id);
        let width = by_id.len().to_string().len().max(2);
        for (i, h) in by_id.into_iter().enumerate() {
            let name = format!("server-{:0width$}", i + 1);
            let address = if looks_ipv4(&h.address) { fake_ip(i) } else { format!("{name}.example.com") };
            // A host named after its own address shows the stand-in address
            put(&h.label, if h.label == h.address { address.clone() } else { name });
            put(&h.address, address);
        }
        let mut by_sort: Vec<&HostGroup> = groups.iter().collect();
        by_sort.sort_by_key(|g| (g.sort, g.id));
        for (i, g) in by_sort.into_iter().enumerate() {
            put(&g.name, format!("Group {}", letters(i)));
        }
        let mut by_id: Vec<&Credential> = credentials.iter().collect();
        by_id.sort_by_key(|c| c.id);
        for (i, c) in by_id.into_iter().enumerate() {
            put(&c.name, format!("credential-{}", i + 1));
        }
        let users: BTreeSet<&str> = hosts
            .iter()
            .map(|h| h.username.as_str())
            .chain(credentials.iter().map(|c| c.username.as_str()))
            .filter(|u| !u.is_empty() && !GENERIC_USERS.contains(u))
            .collect();
        for (i, u) in users.into_iter().enumerate() {
            put(u, if i == 0 { "deploy".into() } else { format!("deploy{}", i + 1) });
        }
        self.keys = table.keys().cloned().collect();
        self.keys.sort_by_key(|k| std::cmp::Reverse(k.chars().count()));
        self.table = table;
    }

    fn stand_in(&self, real: &str) -> String {
        match self.table.get(real) {
            Some(known) => known.clone(),
            None if is_public(real) => real.into(),
            // An IPv4 address nobody saved (resolved IPs, error messages…)
            None => format!("192.0.2.{}", hash(real) % 254 + 1),
        }
    }

    /// Every hidden value in `s`, as byte ranges. Only whole tokens match, so
    /// "dot" doesn't eat into "bersamadot"; a sentence's full stop ends one.
    fn matches(&self, s: &str) -> Vec<(usize, usize)> {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut out = Vec::new();
        let (mut i, mut prev) = (0, None::<char>);
        while i < s.len() {
            let rest = &s[i..];
            let first = rest.chars().next().unwrap_or(' ');
            if prev.is_none_or(|p| !word(p) && p != '.' && p != '-') {
                let ends = |len: usize| {
                    let mut after = rest[len..].chars();
                    match after.next() {
                        None => true,
                        Some('.') => after.next().is_none_or(|c| !word(c)),
                        Some(c) => !word(c) && c != '-',
                    }
                };
                let known = self.keys.iter().find(|k| rest.starts_with(k.as_str()) && ends(k.len())).map(String::len);
                let found = known.or_else(|| {
                    let len = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
                    let ip = rest[..len].trim_end_matches('.');
                    (is_ipv4(ip) && !is_public(ip) && ends(ip.len())).then_some(ip.len())
                });
                if let Some(len) = found {
                    out.push((i, i + len));
                    prev = rest[..len].chars().next_back();
                    i += len;
                    continue;
                }
            }
            prev = Some(first);
            i += first.len_utf8();
        }
        out
    }

    /// The text split into plain and secret parts, with secrets already
    /// swapped in dummy style
    pub fn segments(&self, s: &str) -> Vec<Segment> {
        if !self.enabled || s.is_empty() {
            return vec![Segment { text: s.into(), secret: false }];
        }
        let (mut out, mut last) = (Vec::new(), 0);
        for (a, b) in self.matches(s) {
            if a > last {
                out.push(Segment { text: s[last..a].into(), secret: false });
            }
            let real = &s[a..b];
            out.push(Segment { text: if self.dummy() { self.stand_in(real) } else { real.into() }, secret: true });
            last = b;
        }
        if last < s.len() {
            out.push(Segment { text: s[last..].into(), secret: false });
        }
        out
    }

    /// Text with every known value swapped whenever privacy mode is on, in
    /// either style: for tooltips, labels and titles, which can't blur
    pub fn t(&self, s: &str) -> String {
        if !self.enabled {
            return s.into();
        }
        let (mut out, mut last) = (String::new(), 0);
        for (a, b) in self.matches(s) {
            out.push_str(&s[last..a]);
            out.push_str(&self.stand_in(&s[a..b]));
            last = b;
        }
        out.push_str(&s[last..]);
        out
    }

    /// Whether the text holds something privacy mode hides
    pub fn has(&self, s: &str) -> bool {
        self.enabled && !self.matches(s).is_empty()
    }

    /// A string that is a host identifier as a whole (known_hosts entries,
    /// forward targets, log rows of deleted hosts): when nothing in it is
    /// known it still gets a stable stand-in instead of showing through
    pub fn host_text(&self, s: &str) -> String {
        if !self.dummy() || s.is_empty() {
            return s.into();
        }
        let swapped = self.t(s);
        if swapped != s || is_public(s) {
            return swapped;
        }
        // Keep a "[...]:port" shape readable
        if let Some((host, port)) = s.strip_prefix('[').and_then(|r| r.split_once("]:")) {
            return format!("[{}]:{port}", self.host_text(host));
        }
        format!("host-{}.example.com", &format!("{:08x}", hash(s))[..4])
    }

    /// A host key fingerprint: a stable fake in dummy style
    pub fn fingerprint(&self, s: &str) -> String {
        if !self.dummy() || s.is_empty() {
            return s.into();
        }
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut h = hash(s);
        let out: String = (0..43)
            .map(|_| {
                h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
                char::from(ALPHABET[(h % 64) as usize])
            })
            .collect();
        if s.starts_with("MD5:") { format!("MD5:{}", &out[..32]) } else { format!("SHA256:{out}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(style: PrivacyStyle) -> Privacy {
        let table: HashMap<String, String> = [("web-01", "server-01"), ("192.0.2.10", "10.0.0.1"), ("web", "x")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .into();
        let mut keys: Vec<String> = table.keys().cloned().collect();
        keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
        Privacy { enabled: true, style, table, keys }
    }

    #[test]
    fn whole_tokens_are_swapped() {
        let p = mode(PrivacyStyle::Dummy);
        assert_eq!(p.t("Deleted “web-01”. Bye web-01."), "Deleted “server-01”. Bye server-01.");
        assert_eq!(p.t("root@192.0.2.10:22"), "root@10.0.0.1:22");
        assert_eq!(p.t("myweb-01 web-01x"), "myweb-01 web-01x");
        assert_eq!(p.t("127.0.0.1 999.1.1.1 v1.2.3.4567"), "127.0.0.1 999.1.1.1 v1.2.3.4567");
        assert!(p.t("via 203.0.113.9").starts_with("via 192.0.2."));
    }

    #[test]
    fn blur_keeps_the_real_text_in_marked_parts() {
        let parts = mode(PrivacyStyle::Blur).segments("ssh web-01 now");
        assert_eq!(parts.iter().map(|p| p.secret).collect::<Vec<_>>(), [false, true, false]);
        assert_eq!(parts[1].text, "web-01");
    }

    #[test]
    fn unknown_hosts_never_show_through() {
        let p = mode(PrivacyStyle::Dummy);
        assert!(p.host_text("secret.corp").starts_with("host-"));
        assert!(p.host_text("[secret.corp]:2222").ends_with("]:2222"));
        assert_eq!(p.host_text("localhost"), "localhost");
        assert_eq!(p.fingerprint("SHA256:abc").len(), 50);
        assert_eq!(Privacy::default().host_text("secret.corp"), "secret.corp");
    }
}
