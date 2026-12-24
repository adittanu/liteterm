//! What a key press sends to the session: the classic sequences, or the kitty
//! keyboard protocol when a program turned it on. Both as xterm.js has them.

use crate::logic::platform::{IS_MAC, IS_WINDOWS};
use alacritty_terminal::term::TermMode;
use rune::{Key, KeyEvent, PhysicalKeyCode as Code};

pub struct Press<'a> {
    pub e: &'a KeyEvent,
    /// Which key it is, whatever the layout types with it
    pub code: Option<Code>,
    /// AltGr held: the key types its third character
    pub alt_gr: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Press = 1,
    Repeat = 2,
    Release = 3,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Send(String),
    /// Scroll by a page: -1 up, 1 down
    Page(i64),
    SelectAll,
    None,
}

/// The kitty flags a program asked for; 0 while it is off
pub fn kitty_flags(mode: TermMode) -> u8 {
    [
        TermMode::DISAMBIGUATE_ESC_CODES,
        TermMode::REPORT_EVENT_TYPES,
        TermMode::REPORT_ALTERNATE_KEYS,
        TermMode::REPORT_ALL_KEYS_AS_ESC,
        TermMode::REPORT_ASSOCIATED_TEXT,
    ]
    .iter()
    .enumerate()
    .map(|(bit, flag)| u8::from(mode.contains(*flag)) << bit)
    .sum()
}

impl Press<'_> {
    /// Alt (or Ctrl+Alt on Windows) that types a character of the layout
    fn third_level(&self) -> bool {
        let m = self.e.mods;
        matches!(self.e.key, Key::Text(_))
            && !m.logo
            && (self.alt_gr || (IS_MAC && m.alt && !m.ctrl) || (IS_WINDOWS && m.alt && m.ctrl))
    }

    /// The one character this key stands for
    fn char(&self) -> Option<char> {
        match &self.e.key {
            Key::Command(c) => Some(if self.e.mods.shift { c.to_ascii_uppercase() } else { *c }),
            Key::Text(t) => {
                let mut chars = t.chars();
                chars.next().filter(|_| chars.next().is_none())
            }
            _ => None,
        }
    }

    /// [`Self::char`], but what the key types on a US keyboard where the layout
    /// has another alphabet: Ctrl+C is Ctrl+C on a Russian keyboard too
    fn latin(&self) -> Option<char> {
        let c = self.char()?;
        let key = us_key(self.code).filter(|_| !c.is_ascii());
        Some(key.map_or(c, |(plain, shifted)| if self.e.mods.shift { shifted } else { plain }))
    }

    /// What follows ESC for Alt with this key: a digit is its key's, also on
    /// layouts that type digits with Shift
    fn alt_char(&self) -> Option<char> {
        let (digit, sign) = digit(self.code).and_then(|_| us_key(self.code)).unzip();
        (if self.e.mods.shift { sign } else { digit }).or_else(|| self.latin())
    }

    pub fn encode(&self, mode: TermMode, kind: Kind) -> Action {
        if self.third_level() {
            return match &self.e.key {
                Key::Text(t) if kind != Kind::Release => Action::Send(t.clone()),
                _ => Action::None,
            };
        }
        let sent = match kitty_flags(mode) {
            0 if kind == Kind::Release => None,
            0 => return self.classic(mode.contains(TermMode::APP_CURSOR)),
            flags => self.kitty(flags, kind),
        };
        sent.map_or(Action::None, Action::Send)
    }

    // ---- the classic sequences ----

    fn classic(&self, app_cursor: bool) -> Action {
        let m = self.e.mods;
        let bits = u8::from(m.shift) | u8::from(m.alt) << 1 | u8::from(m.ctrl) << 2 | u8::from(m.logo) << 3;
        let letter = |c: char| match bits {
            0 if app_cursor => format!("\x1bO{c}"),
            0 => format!("\x1b[{c}"),
            _ => format!("\x1b[1;{}{c}", bits + 1),
        };
        let tilde = |n: u8| if bits == 0 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{}~", bits + 1) };
        let esc = |s: &str| if m.alt { format!("\x1b{s}") } else { s.to_string() };
        Action::Send(match &self.e.key {
            Key::Backspace => esc(if m.ctrl { "\x08" } else { "\x7f" }),
            Key::Tab if m.shift => "\x1b[Z".into(),
            Key::Tab => "\t".into(),
            Key::Enter => esc("\r"),
            Key::Escape => esc("\x1b"),
            Key::Left | Key::Right | Key::Up | Key::Down if m.logo => return Action::None,
            Key::Up => letter('A'),
            Key::Down => letter('B'),
            Key::Right => letter('C'),
            Key::Left => letter('D'),
            Key::Home => letter('H'),
            Key::End => letter('F'),
            Key::Insert if !m.shift && !m.ctrl => "\x1b[2~".into(),
            Key::Delete => tilde(3),
            Key::PageUp if m.shift => return Action::Page(-1),
            Key::PageDown if m.shift => return Action::Page(1),
            Key::PageUp if m.ctrl => tilde(5),
            Key::PageUp => "\x1b[5~".into(),
            Key::PageDown if m.ctrl => tilde(6),
            Key::PageDown => "\x1b[6~".into(),
            Key::Function(n @ 1..=4) => {
                let c = char::from(b'P' + n - 1);
                if bits == 0 { format!("\x1bO{c}") } else { letter(c) }
            }
            Key::Function(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
            Key::Text(_) | Key::Command(_) => return self.classic_text(),
            _ => return Action::None,
        })
    }

    fn classic_text(&self) -> Action {
        let m = self.e.mods;
        let sent = if m.ctrl && !m.shift && !m.alt && !m.logo {
            self.latin().and_then(|c| self.control(c)).map(String::from)
        } else if !IS_MAC && m.alt && !m.logo && numpad(self.code).is_some() {
            // On Windows these spell out a character: Alt+0233 is é
            None
        } else if !IS_MAC && m.alt && !m.logo {
            self.alt_char().map(|c| match c {
                ' ' if m.ctrl => "\x1b\0".into(),
                c if m.ctrl && c.is_ascii_alphabetic() => format!("\x1b{}", char::from(c as u8 & 0x1f)),
                c => format!("\x1b{c}"),
            })
        } else if m.ctrl && m.shift {
            match self.code {
                Some(Code::Minus) => Some("\x1f".into()),
                Some(Code::Digit2) => Some("\0".into()),
                Some(Code::Digit6) => Some("\x1e".into()),
                _ => None,
            }
        } else if IS_MAC && m.logo && !m.alt && !m.ctrl && !m.shift && self.char() == Some('a') {
            return Action::SelectAll;
        } else {
            match &self.e.key {
                Key::Text(t) if !m.ctrl && !m.alt && !m.logo => Some(t.clone()),
                _ => None,
            }
        };
        sent.map_or(Action::None, Action::Send)
    }

    fn control(&self, c: char) -> Option<char> {
        // On layouts whose digits need Shift the key still counts as its digit;
        // those of the number pad are none of them
        let digit = digit(self.code).or(Some(c).filter(|c| c.is_ascii_digit() && numpad(self.code).is_none()));
        Some(match (c, digit) {
            ('a'..='z' | 'A'..='Z', _) => char::from(c as u8 & 0x1f),
            // Already the control character, as macOS hands it out
            ('\x01'..='\x1f', _) => c,
            (' ', _) => '\0',
            (_, Some(d @ '3'..='7')) => char::from(d as u8 - b'3' + 27),
            (_, Some('8')) => '\x7f',
            ('/', _) => '\x1f',
            ('[', _) => '\x1b',
            ('\\', _) => '\x1c',
            (']', _) => '\x1d',
            _ => return None,
        })
    }

    // ---- the kitty protocol ----

    fn kitty(&self, flags: u8, kind: Kind) -> Option<String> {
        let (unambiguous, events, alternates, all, text) =
            (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, flags & 8 != 0, flags & 16 != 0);
        let m = self.e.mods;
        let held = u8::from(m.shift) | u8::from(m.alt) << 1 | u8::from(m.ctrl) << 2 | u8::from(m.logo) << 3;
        let mods = if held > 0 { held + 1 } else { 0 };
        if kind == Kind::Release && !events {
            return None;
        }
        if matches!(self.e.key, Key::CapsLock | Key::NumLock | Key::ScrollLock) && !all {
            return None;
        }

        let event = if events && kind != Kind::Press { format!(":{}", kind as u8) } else { String::new() };
        let changed = mods > 0 || !event.is_empty();
        let with = format!("{}{event}", mods.max(1));
        let letter = |plain: &str, c: char| {
            Some(if changed { format!("\x1b[1;{with}{c}") } else { format!("\x1b{plain}{c}") })
        };
        let tilde = |n: u8| Some(if changed { format!("\x1b[{n};{with}~") } else { format!("\x1b[{n}~") });
        match &self.e.key {
            Key::Up => return letter("[", 'A'),
            Key::Down => return letter("[", 'B'),
            Key::Right => return letter("[", 'C'),
            Key::Left => return letter("[", 'D'),
            Key::Home => return letter("[", 'H'),
            Key::End => return letter("[", 'F'),
            Key::Function(n @ 1..=4) => return letter("O", char::from(b'P' + n - 1)),
            Key::Insert => return tilde(2),
            Key::Delete => return tilde(3),
            Key::PageUp => return tilde(5),
            Key::PageDown => return tilde(6),
            Key::Function(n @ 5..=12) => return tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
            _ => {}
        }

        let named = numpad(self.code).or_else(|| functional(&self.e.key));
        let c = self.char();
        let code = named.or_else(|| {
            let by_key = m.shift.then(|| digit(self.code).or_else(|| key_letter(self.code))).flatten();
            by_key.or(c).map(|c| u32::from(c.to_ascii_lowercase()))
        })?;
        // Enter, Tab and Backspace stay as they were unless modified
        let special = matches!(code, 13 | 9 | 127);
        if special && kind == Kind::Release && !all {
            return None;
        }
        let single = c.is_some();
        let as_code = all
            || (events && kind == Kind::Release)
            || ((unambiguous || events)
                && ((named.is_some() && !special) || (mods > 0 && !single) || held > 1));
        if !as_code {
            return match code {
                13 => Some("\r".into()),
                9 => Some("\t".into()),
                127 => Some("\x7f".into()),
                _ if held & !1 == 0 => match &self.e.key {
                    Key::Text(t) => Some(t.clone()),
                    _ => None,
                },
                _ => None,
            };
        }

        let typed = c.filter(|_| named.is_none());
        let mut out = format!("\x1b[{code}");
        if let Some(c) = typed.filter(|_| alternates && m.shift) {
            out += &format!(":{}", u32::from(c));
        }
        let typed = typed.filter(|_| text && kind != Kind::Release && !m.ctrl);
        // A held key that types says so with its text
        let event = if kind == Kind::Repeat && typed.is_some() { "" } else { event.as_str() };
        if mods > 0 || !event.is_empty() || typed.is_some() {
            out.push(';');
            if mods > 0 {
                out += &mods.to_string();
            } else if !event.is_empty() {
                out.push('1');
            }
            out += event;
        }
        if let Some(c) = typed {
            out += &format!(";{}", u32::from(c));
        }
        out.push('u');
        Some(out)
    }
}

fn digit(code: Option<Code>) -> Option<char> {
    use Code::*;
    let all = [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9];
    let i = all.iter().position(|d| Some(*d) == code)?;
    char::from_digit(i as u32, 10)
}

fn key_letter(code: Option<Code>) -> Option<char> {
    use Code::*;
    let all = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR,
        KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    let i = all.iter().position(|d| Some(*d) == code)?;
    Some(char::from(b'a' + i as u8))
}

/// What a key of the main block types on a US keyboard, without and with Shift
fn us_key(code: Option<Code>) -> Option<(char, char)> {
    use Code::*;
    if let Some(c) = key_letter(code) {
        return Some((c, c.to_ascii_uppercase()));
    }
    if let Some(c) = digit(code) {
        return Some((c, b")!@#$%^&*("[c as usize - '0' as usize].into()));
    }
    Some(match code? {
        Semicolon => (';', ':'),
        Equal => ('=', '+'),
        Comma => (',', '<'),
        Minus => ('-', '_'),
        Period => ('.', '>'),
        Slash => ('/', '?'),
        Backquote => ('`', '~'),
        BracketLeft => ('[', '{'),
        Backslash => ('\\', '|'),
        BracketRight => (']', '}'),
        Quote => ('\'', '"'),
        _ => return None,
    })
}

fn numpad(code: Option<Code>) -> Option<u32> {
    use Code::*;
    let all = [
        Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9, NumpadDecimal,
        NumpadDivide, NumpadMultiply, NumpadSubtract, NumpadAdd, NumpadEnter, NumpadEqual,
    ];
    all.iter().position(|d| Some(*d) == code).map(|i| 57399 + i as u32)
}

fn functional(key: &Key) -> Option<u32> {
    Some(match key {
        Key::Escape => 27,
        Key::Enter => 13,
        Key::Tab => 9,
        Key::Backspace => 127,
        Key::CapsLock => 57358,
        Key::ScrollLock => 57359,
        Key::NumLock => 57360,
        Key::PrintScreen => 57361,
        Key::Pause => 57362,
        Key::ContextMenu => 57363,
        Key::Function(n @ 13..) => 57376 + u32::from(*n) - 13,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn mods(s: &str) -> Mods {
        Mods {
            shift: s.contains('S'),
            alt: s.contains('A'),
            ctrl: s.contains('C'),
            cmd: s.contains('C'),
            logo: s.contains('M'),
        }
    }
    fn sent(key: Key, held: &str, code: Option<Code>, mode: TermMode) -> String {
        let e = KeyEvent { key, mods: mods(held) };
        match (Press { e: &e, code, alt_gr: false }).encode(mode, Kind::Press) {
            Action::Send(s) => s,
            other => format!("{other:?}"),
        }
    }
    fn classic(key: Key, held: &str) -> String {
        sent(key, held, None, TermMode::NONE)
    }
    fn text(s: &str) -> Key {
        Key::Text(s.into())
    }

    #[test]
    fn keys_send_what_shells_expect() {
        assert_eq!(classic(text("é"), ""), "é");
        assert_eq!(classic(Key::Enter, ""), "\r");
        assert_eq!(classic(Key::Enter, "A"), "\x1b\r");
        assert_eq!(classic(Key::Backspace, ""), "\x7f");
        assert_eq!(classic(Key::Backspace, "C"), "\x08");
        assert_eq!(classic(Key::Tab, "S"), "\x1b[Z");
        assert_eq!(classic(Key::Up, ""), "\x1b[A");
        assert_eq!(classic(Key::Left, "C"), "\x1b[1;5D");
        assert_eq!(sent(Key::Up, "", None, TermMode::APP_CURSOR), "\x1bOA");
        assert_eq!(sent(Key::Up, "S", None, TermMode::APP_CURSOR), "\x1b[1;2A");
        assert_eq!(classic(Key::Delete, ""), "\x1b[3~");
        assert_eq!(classic(Key::PageUp, "S"), "Page(-1)");
        assert_eq!(classic(Key::PageDown, ""), "\x1b[6~");
        assert_eq!(classic(Key::Function(1), ""), "\x1bOP");
        assert_eq!(classic(Key::Function(3), "S"), "\x1b[1;2R");
        assert_eq!(classic(Key::Function(5), ""), "\x1b[15~");
        assert_eq!(classic(Key::Function(12), "C"), "\x1b[24;5~");
    }

    #[test]
    fn ctrl_makes_control_characters() {
        for (c, out) in [('c', "\x03"), ('[', "\x1b"), ('\\', "\x1c"), (']', "\x1d"), ('/', "\x1f"), ('8', "\x7f"), ('6', "\x1e")] {
            assert_eq!(classic(Key::Command(c), "C"), out, "Ctrl+{c}");
        }
        assert_eq!(classic(text(" "), "C"), "\0");
        // French digits sit behind Shift
        assert_eq!(sent(Key::Command('"'), "C", Some(Code::Digit3), TermMode::NONE), "\x1b");
        assert_eq!(sent(Key::Command('_'), "CS", Some(Code::Minus), TermMode::NONE), "\x1f");
        assert_eq!(classic(Key::Command('t'), "CS"), "None");
        // The number pad makes none
        assert_eq!(sent(Key::Command('4'), "C", Some(Code::Numpad4), TermMode::NONE), "None");
        // A Russian keyboard
        assert_eq!(sent(text("с"), "C", Some(Code::KeyC), TermMode::NONE), "\x03");
        assert_eq!(sent(Key::Command('с'), "C", Some(Code::KeyC), TermMode::NONE), "\x03");
        assert_eq!(sent(text("х"), "C", Some(Code::BracketLeft), TermMode::NONE), "\x1b");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn alt_puts_escape_before_the_key() {
        assert_eq!(classic(text("b"), "A"), "\x1bb");
        assert_eq!(classic(text("B"), "AS"), "\x1bB");
        assert_eq!(classic(text("."), "A"), "\x1b.");
        assert_eq!(classic(Key::Command('x'), "CA"), "\x1b\x18");
        assert_eq!(sent(text("и"), "A", Some(Code::KeyB), TermMode::NONE), "\x1bb");
        assert_eq!(sent(text("И"), "AS", Some(Code::KeyB), TermMode::NONE), "\x1bB");
        assert_eq!(sent(text("ю"), "A", Some(Code::Period), TermMode::NONE), "\x1b.");
        assert_eq!(sent(text("Б"), "AS", Some(Code::Comma), TermMode::NONE), "\x1b<");
        // French digits; the number pad's are for Windows' own Alt codes
        assert_eq!(sent(text("&"), "A", Some(Code::Digit1), TermMode::NONE), "\x1b1");
        assert_eq!(sent(text("1"), "AS", Some(Code::Digit1), TermMode::NONE), "\x1b!");
        assert_eq!(sent(text("1"), "A", Some(Code::Numpad1), TermMode::NONE), "None");
        assert_eq!(classic(text("é"), "A"), "\x1bé");
    }

    #[test]
    fn alt_gr_types_its_character() {
        let e = KeyEvent { key: text("@"), mods: Mods::ALT };
        let press = Press { e: &e, code: Some(Code::KeyQ), alt_gr: true };
        assert_eq!(press.encode(TermMode::NONE, Kind::Press), Action::Send("@".into()));
        assert_eq!(press.encode(TermMode::DISAMBIGUATE_ESC_CODES, Kind::Press), Action::Send("@".into()));
    }

    #[test]
    fn the_kitty_protocol_tells_keys_apart() {
        let on = TermMode::DISAMBIGUATE_ESC_CODES;
        let kitty = |key: Key, held: &str| sent(key, held, None, on);
        assert_eq!(kitty(text("a"), ""), "a");
        assert_eq!(kitty(text("A"), "S"), "A");
        assert_eq!(kitty(Key::Escape, ""), "\x1b[27u");
        assert_eq!(kitty(Key::Enter, ""), "\r");
        assert_eq!(kitty(Key::Enter, "S"), "\x1b[13;2u");
        assert_eq!(kitty(Key::Tab, "S"), "\x1b[9;2u");
        assert_eq!(kitty(Key::Backspace, "C"), "\x1b[127;5u");
        assert_eq!(kitty(Key::Command('c'), "C"), "\x1b[99;5u");
        assert_eq!(kitty(text("a"), "A"), if IS_MAC { "a" } else { "\x1b[97;3u" });
        assert_eq!(kitty(Key::Up, ""), "\x1b[A");
        assert_eq!(kitty(Key::Up, "C"), "\x1b[1;5A");
        assert_eq!(kitty(Key::Function(1), ""), "\x1bOP");
        assert_eq!(sent(text("5"), "", Some(Code::Numpad5), on), "\x1b[57404u");
    }

    #[test]
    fn kitty_reports_releases_alternates_and_text() {
        let e = KeyEvent { key: text("A"), mods: Mods::SHIFT };
        let press = Press { e: &e, code: Some(Code::KeyA), alt_gr: false };
        let all = TermMode::KITTY_KEYBOARD_PROTOCOL;
        let say = |kind, mode| press.encode(mode, kind);
        assert_eq!(say(Kind::Press, all), Action::Send("\x1b[97:65;2;65u".into()));
        assert_eq!(say(Kind::Repeat, all), Action::Send("\x1b[97:65;2;65u".into()));
        assert_eq!(say(Kind::Release, all), Action::Send("\x1b[97:65;2:3u".into()));
        assert_eq!(say(Kind::Release, TermMode::DISAMBIGUATE_ESC_CODES), Action::None);
        assert_eq!(say(Kind::Release, TermMode::NONE), Action::None);
        let up = KeyEvent { key: Key::Up, mods: Mods::NONE };
        let up = Press { e: &up, code: None, alt_gr: false };
        assert_eq!(up.encode(all, Kind::Release), Action::Send("\x1b[1;1:3A".into()));
    }
}
