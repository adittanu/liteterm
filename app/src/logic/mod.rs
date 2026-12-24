//! What the interface knows apart from how it is drawn: parsing, matching,
//! naming.

pub mod forwards;
pub mod fuzzy;
pub mod host_form;
pub mod hosts;
pub mod notes;
pub mod osc52;
pub mod platform;
pub mod privacy;
pub mod shortcuts;
pub mod snippets;
pub mod target;
pub mod when;

use std::cmp::Ordering;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Case-insensitive "every word appears somewhere" match
pub fn matches_query(query: &str, fields: &[&str]) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = fields.iter().filter(|f| !f.is_empty()).copied().collect::<Vec<_>>().join(" ").to_lowercase();
    q.split_whitespace().all(|w| hay.contains(w))
}

/// "1 host", "3 hosts"
pub fn plural(n: usize, one: &str) -> String {
    plural_as(n, one, &format!("{one}s"))
}
pub fn plural_as(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Signs in the order of `localeCompare`, then digits, then letters
fn class(c: char) -> usize {
    const SIGNS: &str = " _-–—,;:!¡?¿.…·'‘’\"“”«»()[]{}§@*/\\&#%•`^°©→+±×<=>|~$£€";
    match c {
        _ if c.is_alphabetic() => usize::MAX,
        '0'..='9' => usize::MAX - 1,
        _ => SIGNS.find(c).unwrap_or(SIGNS.len()),
    }
}
/// Lower case, without accents
fn folded(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}
/// What decides between names that differ in accents or case only
fn finer(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

/// [`by_name`] with numbers in counting order ("host9" before "host10")
pub fn by_name_numeric(a: &str, b: &str) -> Ordering {
    /// The number at the front, and how many digits it has
    fn number(s: &str) -> (&str, usize) {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (s[..n].trim_start_matches('0'), n)
    }
    let (plain_a, plain_b) = (folded(a), folded(b));
    let (mut x, mut y) = (&*plain_a, &*plain_b);
    while let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) {
        let order = if c.is_ascii_digit() && d.is_ascii_digit() {
            let ((m, m_len), (n, n_len)) = (number(x), number(y));
            (x, y) = (&x[m_len..], &y[n_len..]);
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
            class(c).cmp(&class(d)).then_with(|| c.cmp(&d))
        };
        if order.is_ne() {
            return order;
        }
    }
    x.len().cmp(&y.len()).then_with(|| finer(a, b))
}

/// Alphabetical order as people read it (`localeCompare`): signs, digits,
/// letters; case and accents come second
pub fn by_name(a: &str, b: &str) -> Ordering {
    let rank = |c: char| (class(c), c);
    folded(a).chars().map(rank).cmp(folded(b).chars().map(rank)).then_with(|| finer(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_and_case_come_second() {
        let mut names = ["zebra", "web", "Élan", "elan", "Elan", "_db", "1st", "Zoo", "ebb"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(names, ["_db", "1st", "ebb", "elan", "Elan", "Élan", "web", "zebra", "Zoo"]);
    }

    #[test]
    fn signs_as_in_the_browser() {
        let mut names = ["ab", "a~", "a.b", "a-b", "a1", "a b", "a_b", "a (1)", "a"];
        names.sort_by(|a, b| by_name_numeric(a, b));
        assert_eq!(names, ["a", "a (1)", "a b", "a_b", "a-b", "a.b", "a~", "a1", "ab"]);
    }

    #[test]
    fn numbers_in_counting_order() {
        let mut names = ["web10", "Web9", "192.0.2.11:22", "[db]:2222", "web", "192.0.2.9:22", "web09b"];
        names.sort_by(|a, b| by_name_numeric(a, b));
        assert_eq!(names, ["[db]:2222", "192.0.2.9:22", "192.0.2.11:22", "web", "Web9", "web09b", "web10"]);
    }
}
