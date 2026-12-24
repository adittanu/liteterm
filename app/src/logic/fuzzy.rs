//! Small fuzzy matcher for pickers: contiguous matches beat scattered ones,
//! matches at the start of a word beat matches mid-word.

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub score: f64,
    /// Matched character positions, so the list can show why a row matched
    pub hits: Vec<usize>,
}

fn boundary(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | '_' | '-' | '/' | '@' | ':')
}

/// One lowercase character for each character, so positions stay those of `s`
fn lower(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

pub fn fuzzy(query: &str, text: &str) -> Option<Hit> {
    let q = lower(query.trim());
    if q.is_empty() {
        return Some(Hit { score: 0.0, hits: vec![] });
    }
    let t = lower(text);
    let at_word = |i: usize| i == 0 || boundary(t[i - 1]);

    // Contiguous substring: best case
    if let Some(i) = t.windows(q.len()).position(|w| w == q) {
        let start = if i == 0 {
            300.0
        } else if at_word(i) {
            150.0
        } else {
            0.0
        };
        let whole = if q.len() == t.len() { 200.0 } else { 0.0 };
        return Some(Hit { score: 1000.0 - i as f64 * 2.0 + start + whole, hits: (i..i + q.len()).collect() });
    }

    // Subsequence: every query character in order
    let (mut hits, mut score, mut from) = (Vec::new(), 0.0, 0);
    for ch in q {
        if ch == ' ' {
            continue;
        }
        let found = from + t.get(from..)?.iter().position(|c| *c == ch)?;
        score += if hits.last().is_some_and(|p| found == p + 1) {
            12.0
        } else if at_word(found) {
            8.0
        } else {
            1.0
        };
        hits.push(found);
        from = found + 1;
    }
    let span = hits.last()? - hits.first()?;
    Some(Hit { score: score - span as f64, hits })
}

/// Text split into matched and plain runs
pub fn highlight(text: &str, hits: &[usize]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let hit = hits.contains(&i);
        match out.last_mut() {
            Some((run, h)) if *h == hit => run.push(c),
            _ => out.push((c.to_string(), hit)),
        }
    }
    out
}

/// Typo distance: insertions, deletions, substitutions and swapped
/// neighbours ("prdo" → "prod") each cost 1 (optimal string alignment). Gives
/// up and returns `max + 1` once the distance can only exceed `max`.
pub fn edit_distance(a: &str, b: &str, max: usize) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let mut prev2: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            cur.push(d);
        }
        if cur.iter().min().is_some_and(|m| *m > max) {
            return max + 1;
        }
        prev2 = std::mem::replace(&mut prev, cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_start_beats_the_middle() {
        let start = fuzzy("db", "prod-db").unwrap();
        let mid = fuzzy("db", "sandbox").unwrap();
        assert!(start.score > mid.score);
        assert_eq!(start.hits, [5, 6]);
    }

    #[test]
    fn scattered_letters_match_in_order_only() {
        assert!(fuzzy("wb1", "web-01").is_some());
        assert!(fuzzy("1bw", "web-01").is_none());
        assert_eq!(fuzzy("  ", "x").unwrap().score, 0.0);
    }

    #[test]
    fn runs_keep_the_whole_text() {
        let runs = highlight("web-01", &[0, 1, 4]);
        assert_eq!(runs.iter().map(|r| r.0.as_str()).collect::<String>(), "web-01");
        assert_eq!(runs[0], ("we".into(), true));
    }

    #[test]
    fn swapped_neighbours_are_one_typo() {
        assert_eq!(edit_distance("prdo", "prod", 2), 1);
        assert_eq!(edit_distance("prod", "staging", 2), 3);
        assert_eq!(edit_distance("abc", "abd", 3), 1);
    }
}
