//! The command line being typed at a shell prompt, read off the screen, and
//! what to suggest after it. No shell integration is assumed: a prompt is a
//! line whose text before the cursor ends in a prompt sign.

use super::emu::{Emu, text_of};
use super::select::Pos;

/// A prompt sign and the space every shell prints after it, so a progress
/// line ending in "45%" isn't taken for one; cmd's "C:\>" is the one prompt
/// without it.
fn is_prompt(before: &str) -> bool {
    let sign = before.strip_suffix(' ').is_some_and(|b| b.ends_with(['$', '#', '%', '>', '❯', '➜', 'λ', '»']));
    let cmd = before.len() >= 4
        && before.as_bytes()[0].is_ascii_alphabetic()
        && before[1..].strip_prefix(":\\").and_then(|p| p.strip_suffix('>')).is_some_and(|p| !p.contains('>'));
    // oh-my-zsh's default theme ends on the folder name
    let arrow = before.trim_start().strip_prefix('➜').is_some_and(|r| r.starts_with(char::is_whitespace));
    sign || cmd || arrow
}

/// The cursor sits right after a prompt
pub fn at_prompt(emu: &Emu) -> bool {
    let (row, col) = emu.cursor();
    emu.row(row).is_some_and(|cells| is_prompt(&text_of(&cells[..][..col])))
}

pub struct Typed {
    /// From the end of the prompt to the cursor
    pub text: String,
    /// Nothing sits right after the cursor. False when the cursor is
    /// mid-line, or the shell draws its own suggestion there (fish,
    /// zsh-autosuggestions, PowerShell's prediction).
    pub free: bool,
    /// Blank cells after the cursor a suggestion may use
    pub room: usize,
}

/// Where the line starts: noted when the shell shows its prompt, cleared by
/// Enter
#[derive(Default)]
pub struct PromptLine {
    start: Option<Pos>,
}

impl PromptLine {
    pub fn active(&self) -> bool {
        self.start.is_some()
    }
    pub fn clear(&mut self) {
        self.start = None;
    }

    /// Call after the screen changed: notes a fresh prompt, drops a stale one
    pub fn track(&mut self, emu: &Emu) {
        if emu.alt() {
            return self.clear();
        }
        let (row, _) = emu.cursor();
        if let Some((from, _)) = self.start {
            // Ctrl+C, a cleared screen, a new prompt: the old start no longer applies
            if from < emu.first() || row < from || !(from + 1..=row).all(|r| emu.wrapped(r)) {
                self.clear();
            }
        }
        if self.start.is_none() && at_prompt(emu) {
            self.start = Some(emu.cursor());
        }
    }

    pub fn current(&self, emu: &Emu) -> Option<Typed> {
        let (first, col) = self.start?;
        let (row, x) = emu.cursor();
        if emu.alt() || first < emu.first() || row < first || (row == first && x < col) {
            return None;
        }
        let mut text = String::new();
        for r in first..=row {
            let cells = &emu.row(r)?[..];
            text += &text_of(&cells[if r == first { col } else { 0 }..if r == row { x } else { cells.len() }]);
        }
        let tail = text_of(&emu.row(row)?[..][x..]);
        let gap = tail.len() - tail.trim_start_matches(' ').len();
        let empty = gap == tail.len();
        let goes_on = emu.wrapped(row + 1) && !text_of(&emu.row(row + 1)?[..]).trim_end().is_empty();
        // A right-hand prompt (zsh RPROMPT) leaves a wide gap: suggest into
        // it, one space short of it
        Some(Typed { text, free: !goes_on && (empty || gap >= 2), room: if empty { gap } else { gap.saturating_sub(1) } })
    }

    /// Rows are about to be rewrapped: how far the start is from the cursor
    pub fn distance(&self, emu: &Emu) -> Option<usize> {
        self.start.map(|s| emu.cells_between(s, emu.cursor()))
    }
    pub fn restore(&mut self, emu: &Emu, distance: Option<usize>) {
        let cols = emu.cols() as i64;
        self.start = distance.map(|d| {
            let (row, col) = emu.cursor();
            let at = row * cols + col as i64 - d as i64;
            (at.div_euclid(cols), at.rem_euclid(cols) as usize)
        });
    }
}

/// The rest of the newest command that starts with what is typed. History
/// (newest first) wins over snippets; snippets with {{placeholders}} are left
/// out, since their text isn't meant to be run as written.
pub fn suggestion<'a>(
    typed: &str,
    history: impl IntoIterator<Item = &'a str>,
    snippets: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    if typed.trim().is_empty() {
        return None;
    }
    let rest = |cmd: &'a str| cmd.strip_prefix(typed).filter(|r| !r.is_empty());
    let runs_as_is = |cmd: &str| {
        !cmd.contains('\n')
            && !cmd.split("{{").skip(1).any(|p| {
                p.trim_start().starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            })
    };
    history.into_iter().find_map(rest).or_else(|| snippets.into_iter().filter(|c| runs_as_is(c)).find_map(rest))
}

/// The next word of a suggestion: spaces before it included, and a path one
/// folder at a time (`cd /var/www/html` takes `/var/`, then `www/`)
pub fn next_word(rest: &str) -> &str {
    let blank = rest.len() - rest.trim_start().len();
    let slash = blank + usize::from(rest[blank..].starts_with('/'));
    let word = rest[slash..].find(|c: char| c.is_whitespace() || c == '/').map_or(rest.len(), |i| slash + i);
    let end = word + usize::from(rest[word..].starts_with('/'));
    if rest[..end].trim().is_empty() { rest } else { &rest[..end] }
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    #[test]
    fn prompts_end_in_a_sign_and_a_space() {
        for p in ["$ ", "deploy@web-01:~/app$ ", "root@db # ", "~ ❯ ", "C:\\Users\\x>", "➜  app "] {
            assert!(is_prompt(p), "{p:?}");
        }
        for p in ["", "45%", "$", "a -> b>", "C:\\a>b>", "progress 100% done"] {
            assert!(!is_prompt(p), "{p:?}");
        }
    }

    fn typed(e: &mut Emu, p: &mut PromptLine, more: &str) -> Option<(String, bool, usize)> {
        e.feed(more.as_bytes());
        p.track(e);
        p.current(e).map(|t| (t.text, t.free, t.room))
    }

    #[test]
    fn what_is_typed_is_read_off_the_screen() {
        let (mut e, mut p) = (emu(20, 5, ""), PromptLine::default());
        assert_eq!(typed(&mut e, &mut p, "motd\r\n$ "), Some((String::new(), true, 18)));
        assert_eq!(typed(&mut e, &mut p, "git st"), Some(("git st".into(), true, 12)));
        // Mid-line, or with the shell's own suggestion after the cursor
        assert_eq!(typed(&mut e, &mut p, "\x1b[2D"), Some(("git ".into(), false, 0)));
        assert_eq!(typed(&mut e, &mut p, "\x1b[2C"), Some(("git st".into(), true, 12)));
        // Wrapped over two rows
        let (text, free, _) = typed(&mut e, &mut p, "atus --short --branch").unwrap();
        assert_eq!((text.as_str(), free), ("git status --short --branch", true));
        // Rewrapped, the start is found again
        let d = p.distance(&e);
        e.resize(40, 5);
        p.restore(&e, d);
        assert_eq!(typed(&mut e, &mut p, "").unwrap().0, "git status --short --branch");
        assert!(typed(&mut e, &mut p, "\r\nM src/main.rs\r\n").is_none());
        assert!(typed(&mut e, &mut p, "\x1b[?1049h$ ").is_none());
    }

    #[test]
    fn a_right_hand_prompt_leaves_room() {
        let (mut e, mut p) = (emu(30, 5, ""), PromptLine::default());
        let line = typed(&mut e, &mut p, "\x1b[25Cmain\r$ ls").map(|_| ());
        assert!(line.is_none());
        let line = typed(&mut e, &mut p, "\x1b[2J\x1b[H\x1b[25Cmain\r$ ");
        assert_eq!(line, Some((String::new(), true, 22)));
    }

    #[test]
    fn the_newest_command_that_starts_so_is_suggested() {
        let history = ["git push", "git status --short", "ls"];
        let snippets = ["docker ps -a", "deploy {{ env }}", "a\nb"];
        let s = |t: &str| suggestion(t, history, snippets);
        assert_eq!(s("git "), Some("push"));
        assert_eq!(s("git s"), Some("tatus --short"));
        assert_eq!(s("docker"), Some(" ps -a"));
        assert_eq!((s("deploy"), s("a"), s(" "), s("ls")), (None, None, None, None));
    }

    #[test]
    fn a_suggestion_is_taken_word_by_word() {
        assert_eq!(next_word(" status --short"), " status");
        assert_eq!(next_word(" /var/www/html"), " /var/");
        assert_eq!(next_word("www/html"), "www/");
        assert_eq!(next_word("html"), "html");
        assert_eq!(next_word("  "), "  ");
    }
}
