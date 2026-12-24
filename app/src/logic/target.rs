//! Parse a "quick connect" string into an SSH target: `user@host:port`,
//! `host`, bare IP, `sub.domain.tld`, optionally prefixed with `ssh://`, or
//! given as a web URL. A whole pasted `ssh` command line
//! (`ssh -p 2222 -i ~/.ssh/key -J bastion deploy@host`) works too. Anything
//! that doesn't look like a connectable target (plain search words like
//! "prod") gives `None`, so the regular search stays untouched.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmartTarget {
    pub username: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    pub is_ip: bool,
    pub from: From,
    /// `-i` / IdentityFile from an ssh command, as written (may start with ~)
    pub key_path: Option<String>,
    /// `-J` / ProxyJump from an ssh command: the hop nearest the target
    pub jump: Option<String>,
    /// `ssh prod`: a single word with nothing else to go on. It may name a
    /// saved host, but on its own it's as likely a search ("ssh config"), so
    /// callers only offer it when it matches one.
    pub alias: bool,
}

/// How a target was written
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Plain,
    Url,
    Command,
}

/// A `[user@]host[:port]` hop, as written in `-J`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HopSpec {
    pub username: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

struct Address {
    hop: HopSpec,
    is_ip: bool,
    scheme: bool,
}

pub fn is_ipv4(s: &str) -> bool {
    let mut n = 0;
    s.split('.').all(|p| {
        n += 1;
        (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|v| v <= 255)
    }) && n == 4
}

fn is_hostname(s: &str) -> bool {
    s.len() <= 253
        && s.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
}

fn parse_port(s: &str) -> Option<u16> {
    let ok = (1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| s.parse().ok()).flatten().filter(|p| *p > 0)
}

fn strip_scheme(s: &str) -> Option<(&str, &str)> {
    ["ssh://", "http://", "https://"].into_iter().find_map(|p| {
        let head = s.get(..p.len())?;
        head.eq_ignore_ascii_case(p).then(|| (p, &s[p.len()..]))
    })
}

/// `[scheme://][user@]host[:port][/path]` without spaces. `bare_word` allows
/// a single word like `prod` as the host (an ssh command or a jump spec names
/// it on purpose; a search box query doesn't).
fn parse_address(raw: &str, bare_word: bool) -> Option<Address> {
    if raw.is_empty() || raw.contains(char::is_whitespace) {
        return None;
    }
    // A pasted web URL is treated as "connect to that server": drop the scheme
    // and any path. Its port is the web port, not SSH, so it's ignored.
    let (scheme, rest) = strip_scheme(raw).map_or((None, raw), |(p, r)| (Some(p), r));
    let is_web = scheme.is_some_and(|p| p != "ssh://");
    let mut s = rest.split(['/', '?', '#']).next()?;
    // IPv6 literals hold several colons: out of scope
    if s.is_empty() || s.matches(':').count() > 1 {
        return None;
    }
    let mut port = None;
    if let Some((head, tail)) = s.rsplit_once(':')
        && (1..=5).contains(&tail.len())
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        let p = parse_port(tail)?;
        port = (!is_web).then_some(p);
        s = head;
    }
    let mut username = None;
    if let Some((user, host)) = s.rsplit_once('@') {
        if user.is_empty() {
            return None;
        }
        username = Some(user.to_string());
        s = host;
    }
    let host = s.to_lowercase();
    if host.is_empty() {
        return None;
    }
    let is_ip = is_ipv4(&host);
    // A hostname must be dot-qualified, or carry an explicit user@
    if !is_ip && (!bare_word && !host.contains('.') && username.is_none() || !is_hostname(&host)) {
        return None;
    }
    Some(Address { hop: HopSpec { username, host, port }, is_ip, scheme: scheme.is_some() })
}

pub fn parse_target(raw: &str) -> Option<SmartTarget> {
    let s = raw.trim();
    if s.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("ssh")) && s[3..].starts_with(char::is_whitespace) {
        return parse_ssh_command(s);
    }
    let Address { hop, is_ip, scheme } = parse_address(s, false)?;
    let from = if scheme { From::Url } else { From::Plain };
    let HopSpec { username, host, port } = hop;
    Some(SmartTarget { username, host, port, is_ip, from, key_path: None, jump: None, alias: false })
}

/// One `-J` hop (`user@host:port`, `ssh://…`, or a bare name)
pub fn parse_hop(raw: &str) -> Option<HopSpec> {
    parse_address(raw.trim(), true).map(|a| a.hop)
}

/// Split like a POSIX shell would for what people paste: spaces, '…' and "…"
fn shell_words(s: &str) -> Option<Vec<String>> {
    let (mut out, mut cur, mut in_word, mut quote) = (Vec::new(), String::new(), false, None);
    for ch in s.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                in_word = true;
            }
            None if ch.is_whitespace() => {
                if std::mem::take(&mut in_word) {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => {
                cur.push(ch);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return None; // unbalanced: still being typed
    }
    if in_word {
        out.push(cur);
    }
    Some(out)
}

/// OpenSSH's option letters that take a value; the rest are plain flags
const WITH_VALUE: &str = "BbcDEeFIiJLlmOoPpQRSWw";

#[derive(Default)]
struct Options {
    user: Option<String>,
    port: Option<u16>,
    key_path: Option<String>,
    jump: Option<String>,
    bad_port: bool,
}
impl Options {
    fn set_port(&mut self, v: &str) {
        match parse_port(v) {
            Some(p) => _ = self.port.get_or_insert(p),
            None => self.bad_port = true,
        }
    }
    fn set(&mut self, letter: char, value: &str) {
        match letter {
            'p' => self.set_port(value),
            'l' => _ = self.user.get_or_insert_with(|| value.into()),
            'i' => _ = self.key_path.get_or_insert_with(|| value.into()),
            'J' => _ = self.jump.get_or_insert_with(|| value.into()),
            'o' => {
                let value = value.trim();
                let end = value.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(value.len());
                let (key, rest) = value.split_at(end);
                let rest = rest.trim_start();
                let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
                if key.is_empty() || rest.is_empty() {
                    return;
                }
                match key.to_ascii_lowercase().as_str() {
                    "port" => self.set_port(rest),
                    "user" => self.set('l', rest),
                    "identityfile" => self.set('i', rest),
                    "proxyjump" if !rest.eq_ignore_ascii_case("none") => self.set('J', rest),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn parse_ssh_command(s: &str) -> Option<SmartTarget> {
    let words = shell_words(s)?;
    let (mut opts, mut dest, mut saw_option, mut options_done) = (Options::default(), None, false, false);
    // Like OpenSSH, options may come before or right after the destination;
    // the first plain word after the destination starts the remote command
    let mut words = words.into_iter().skip(1);
    while let Some(w) = words.next() {
        if !options_done && w == "--" {
            options_done = true;
            continue;
        }
        if !options_done && w.len() > 1 && w.starts_with('-') {
            saw_option = true;
            for (k, letter) in w.char_indices().skip(1) {
                if !WITH_VALUE.contains(letter) {
                    continue;
                }
                let rest = &w[k + letter.len_utf8()..];
                // `-p` still waiting for its value: not a target yet
                let value = if rest.is_empty() { words.next()? } else { rest.to_string() };
                opts.set(letter, &value);
                break;
            }
            continue;
        }
        if dest.is_some() {
            break;
        }
        dest = Some(w);
    }
    let a = parse_address(&dest?, true)?;
    if opts.bad_port {
        return None;
    }
    let alias = !a.is_ip && !a.hop.host.contains('.') && a.hop.username.is_none() && !a.scheme && !saw_option;
    // A chain (-J a,b) reaches the target through its last hop
    let jump = opts.jump.and_then(|j| j.split(',').next_back().map(|h| h.trim().to_string())).filter(|h| !h.is_empty());
    Some(SmartTarget {
        // An explicit -l / -p wins over user@ / :port, as in OpenSSH
        username: opts.user.or(a.hop.username),
        port: opts.port.or(a.hop.port),
        host: a.hop.host,
        is_ip: a.is_ip,
        from: From::Command,
        key_path: opts.key_path.filter(|k| !k.is_empty()),
        jump,
        alias,
    })
}

pub fn target_display(t: &SmartTarget) -> String {
    let user = t.username.as_ref().map(|u| format!("{u}@")).unwrap_or_default();
    let port = t.port.map(|p| format!(":{p}")).unwrap_or_default();
    format!("{user}{}{port}", t.host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(s: &str) -> Option<String> {
        parse_target(s).map(|t| target_display(&t))
    }

    #[test]
    fn addresses() {
        assert_eq!(shown("root@10.0.0.1:2222").as_deref(), Some("root@10.0.0.1:2222"));
        assert_eq!(shown("Example.COM").as_deref(), Some("example.com"));
        assert_eq!(shown("deploy@box").as_deref(), Some("deploy@box"));
        assert_eq!(shown("https://app.example.com:8443/x?y#z").as_deref(), Some("app.example.com"));
        assert_eq!(shown("ssh://git@example.com:2200/").as_deref(), Some("git@example.com:2200"));
        for no in ["prod", "two words", "", "@host", "a@", "x:0", "10.0.0.1:99999", "fe80::1", "-bad.example"] {
            assert_eq!(shown(no), None, "{no}");
        }
    }

    #[test]
    fn whole_commands() {
        let t = parse_target("ssh -p 2222 -i '~/.ssh/my key' -J a,b@hop deploy@host.example uptime").unwrap();
        assert_eq!((t.port, t.host.as_str(), t.username.as_deref()), (Some(2222), "host.example", Some("deploy")));
        assert_eq!((t.key_path.as_deref(), t.jump.as_deref()), (Some("~/.ssh/my key"), Some("b@hop")));
        assert!(!t.alias);
        let t = parse_target("ssh box -vp2200 -l root -o ProxyJump=none -o 'Port 22'").unwrap();
        assert_eq!((t.port, t.username.as_deref(), t.jump), (Some(2200), Some("root"), None));
        assert!(parse_target("ssh prod").unwrap().alias);
        assert!(parse_target("ssh -p").is_none());
        assert!(parse_target("ssh -p x host").is_none());
        assert!(parse_target("ssh 'open").is_none());
        assert_eq!(parse_hop("bastion").unwrap().host, "bastion");
    }
}
