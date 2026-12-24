//! Keyboard shortcuts: action ids, default bindings, and matching. Overrides
//! persist in the settings, written as "Ctrl+Shift+Tab".

use super::platform::IS_MAC;
use crate::state::View;
use liteterm_core::store::models::AppSettings;
use rune::{Key, KeyEvent, PhysicalKeyCode as Code};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    /// Written with Ctrl, as on Windows and Linux
    keys: &'static str,
}

/// Same bounds as the font-size slider in Settings
pub const FONT_SIZE_MIN: i64 = 10;
pub const FONT_SIZE_MAX: i64 = 20;

const fn s(id: &'static str, label: &'static str, group: &'static str, keys: &'static str) -> Shortcut {
    Shortcut { id, label, group, keys }
}

pub const GROUPS: [&str; 4] = ["General", "Terminal", "Navigation", "Tabs"];

pub const SHORTCUTS: &[Shortcut] = &[
    s("palette", "Quick connect", "General", "Ctrl+K"),
    s("newLocal", "New local terminal", "General", "Ctrl+T"),
    s("quickNote", "Quick note", "General", "Alt+Q"),
    s("openSettings", "Open settings", "General", "Ctrl+,"),
    s("fontSizeUp", "Increase terminal font", "General", "Ctrl+Plus"),
    s("fontSizeDown", "Decrease terminal font", "General", "Ctrl+-"),
    s("privacyMode", "Toggle privacy mode", "General", "Ctrl+Shift+B"),
    s("terminalFind", "Find in terminal", "Terminal", "Ctrl+Shift+F"),
    s("splitRight", "Split pane right", "Terminal", "Ctrl+Shift+D"),
    s("splitDown", "Split pane down", "Terminal", "Ctrl+Shift+E"),
    s("focusOtherPane", "Switch to the other pane", "Terminal", "Ctrl+Shift+J"),
    s("viewHosts", "Go to Hosts", "Navigation", "Ctrl+Shift+H"),
    s("viewKeychain", "Go to Keychain", "Navigation", "Ctrl+Shift+K"),
    s("viewForwards", "Go to Port Forwarding", "Navigation", "Ctrl+Shift+U"),
    s("viewSnippets", "Go to Snippets", "Navigation", "Ctrl+Shift+P"),
    s("viewNotes", "Go to Notes", "Navigation", "Ctrl+Shift+N"),
    s("viewKnown", "Go to Known Hosts", "Navigation", "Ctrl+Shift+O"),
    s("viewLogs", "Go to Logs", "Navigation", "Ctrl+Shift+L"),
    s("viewSftp", "Go to SFTP", "Navigation", "Ctrl+Shift+S"),
    s("nextTab", "Next tab", "Tabs", "Ctrl+Tab"),
    s("prevTab", "Previous tab", "Tabs", "Ctrl+Shift+Tab"),
    s("tab1", "Go to tab 1", "Tabs", "Alt+1"),
    s("tab2", "Go to tab 2", "Tabs", "Alt+2"),
    s("tab3", "Go to tab 3", "Tabs", "Alt+3"),
    s("tab4", "Go to tab 4", "Tabs", "Alt+4"),
    s("tab5", "Go to tab 5", "Tabs", "Alt+5"),
    s("tab6", "Go to tab 6", "Tabs", "Alt+6"),
    s("tab7", "Go to tab 7", "Tabs", "Alt+7"),
    s("tab8", "Go to tab 8", "Tabs", "Alt+8"),
    s("tab9", "Go to tab 9", "Tabs", "Alt+9"),
    s("closeTab", "Close active session", "Tabs", "Ctrl+W"),
];

/// The action that opens a view from the rail
pub fn view_shortcut(view: View) -> &'static str {
    match view {
        View::Hosts => "viewHosts",
        View::Keychain => "viewKeychain",
        View::Forwards => "viewForwards",
        View::Snippets => "viewSnippets",
        View::Notes => "viewNotes",
        View::Known => "viewKnown",
        View::Logs => "viewLogs",
        View::Sftp => "viewSftp",
        View::Session(_) => "",
    }
}

/// On macOS the app's own commands move to Cmd (stored as "Meta"), where
/// people expect them and where Ctrl+letter stays free for the shell.
/// Ctrl+Tab is the Mac convention too, and Quick note keeps its Option key
/// (Cmd+Q would quit).
fn platform_keys(def: &Shortcut, mac: bool) -> String {
    if !mac || matches!(def.id, "nextTab" | "prevTab" | "quickNote") {
        return def.keys.into();
    }
    match def.keys.split_once('+') {
        Some(("Ctrl" | "Alt", rest)) => format!("Meta+{rest}"),
        _ => def.keys.into(),
    }
}

/// The built-in binding for this OS (what "Reset" returns to)
pub fn default_for(id: &str) -> String {
    SHORTCUTS.iter().find(|d| d.id == id).map(|d| platform_keys(d, IS_MAC)).unwrap_or_default()
}

pub fn combo_for(id: &str, settings: &AppSettings) -> String {
    settings.keybindings.get(id).filter(|k| !k.is_empty()).cloned().unwrap_or_else(|| default_for(id))
}

pub fn is_default(id: &str, settings: &AppSettings) -> bool {
    settings.keybindings.get(id).is_none_or(String::is_empty)
}

/// One part of a combo as a keycap shows it: on a Mac, ⌃ ⌥ ⇧ ⌘
pub fn key_label(part: &str) -> &str {
    match part {
        "Plus" => "+",
        "Ctrl" if IS_MAC => "⌃",
        "Alt" if IS_MAC => "⌥",
        "Shift" if IS_MAC => "⇧",
        "Meta" if IS_MAC => "⌘",
        _ => part,
    }
}

pub fn combo_parts(combo: &str) -> Vec<&str> {
    combo.split('+').filter(|p| !p.is_empty()).collect()
}

/// A whole combo as tooltip text: "Ctrl+K" as stored, "⌘K" on a Mac
pub fn combo_text(combo: &str) -> String {
    if !IS_MAC {
        return combo.into();
    }
    combo_parts(combo).into_iter().map(key_label).collect()
}

/// Tooltip text for an action's current binding
pub fn keys(id: &str, settings: &AppSettings) -> String {
    combo_text(&combo_for(id, settings))
}

/// Letters and digits by where the key is, so a binding works on any layout
fn by_position(code: Code) -> Option<String> {
    let name = format!("{code:?}");
    let short = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit"))?;
    (short.len() == 1).then(|| short.to_string())
}

fn token(e: &KeyEvent, code: Option<Code>) -> Option<String> {
    if let Some(t) = code.and_then(by_position) {
        return Some(t);
    }
    let printed = |c: char| match c {
        ' ' => "Space".to_string(),
        // Zoom keys: Ctrl+= and Ctrl++ (Shift+=) are one shortcut
        '+' | '=' => "Plus".to_string(),
        c => c.to_uppercase().collect(),
    };
    Some(match &e.key {
        Key::Command(c) => printed(*c),
        Key::Text(t) => {
            let mut chars = t.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            printed(c)
        }
        Key::Function(n) => format!("F{n}"),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        Key::Enter | Key::Backspace | Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown
        | Key::Insert | Key::Escape | Key::Tab => format!("{:?}", e.key),
        _ => return None,
    })
}

/// The plain character `c`, with no command key held
pub fn is_char(e: &KeyEvent, c: char) -> bool {
    !e.mods.ctrl && !e.mods.logo && matches!(&e.key, Key::Text(t) if t.chars().eq([c]))
}

/// Ctrl+F, or Cmd+F on a Mac: "find on this page"
pub fn is_find(e: &KeyEvent) -> bool {
    is_command(e, 'f')
}

/// Ctrl and the letter `c`, or Cmd on a Mac, without Shift
pub fn is_command(e: &KeyEvent, c: char) -> bool {
    let held = if IS_MAC { e.mods.logo } else { e.mods.ctrl };
    held && !e.mods.shift && matches!(&e.key, Key::Command(k) if k.eq_ignore_ascii_case(&c))
}

/// The event as "Ctrl+Shift+Tab", or `None` when it can never be a shortcut:
/// a lone modifier, or a key with no modifiers that isn't an F-key
pub fn combo_of(e: &KeyEvent, code: Option<Code>) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    if e.mods.ctrl {
        parts.push("Ctrl");
    }
    if e.mods.alt {
        parts.push("Alt");
    }
    if e.mods.logo {
        parts.push("Meta");
    }
    let token = token(e, code)?;
    // "+" implies Shift on most layouts: Ctrl+= and Ctrl++ are one combo
    if e.mods.shift && token != "Plus" {
        parts.push("Shift");
    }
    if parts.is_empty() && !matches!(e.key, Key::Function(_)) {
        return None;
    }
    parts.push(&token);
    Some(parts.join("+"))
}

/// What pressing a key while a new combo is recorded comes to: `None` for a
/// modifier on its own, which may still become one
pub fn recorded(e: &KeyEvent, code: Option<Code>) -> Option<Result<String, &'static str>> {
    token(e, code)?;
    let held = e.mods.ctrl || e.mods.alt || e.mods.logo || matches!(e.key, Key::Function(_));
    Some(combo_of(e, code).filter(|_| held).ok_or(if IS_MAC {
        "Needs ⌘, ⌃ or ⌥ (or an F-key) so typing stays free"
    } else {
        "Needs Ctrl or Alt (or an F-key) so typing stays free"
    }))
}

/// The action bound to this key, if any
pub fn action_for(e: &KeyEvent, code: Option<Code>, settings: &AppSettings) -> Option<&'static str> {
    let combo = combo_of(e, code)?;
    SHORTCUTS.iter().find(|d| combo_for(d.id, settings) == combo).map(|d| d.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn press(key: Key, mods: Mods, code: Option<Code>) -> Option<String> {
        combo_of(&KeyEvent { key, mods }, code)
    }
    const CTRL: Mods = Mods { shift: false, cmd: true, alt: false, ctrl: true, logo: false };

    #[test]
    fn combos_match_what_the_vue_ui_stored() {
        assert_eq!(press(Key::Command('k'), CTRL, Some(Code::KeyK)).as_deref(), Some("Ctrl+K"));
        let shift = Mods { shift: true, ..CTRL };
        assert_eq!(press(Key::Command('h'), shift, Some(Code::KeyH)).as_deref(), Some("Ctrl+Shift+H"));
        assert_eq!(press(Key::Tab, shift, Some(Code::Tab)).as_deref(), Some("Ctrl+Shift+Tab"));
        assert_eq!(press(Key::Command('+'), shift, Some(Code::Equal)).as_deref(), Some("Ctrl+Plus"));
        assert_eq!(press(Key::Command(','), CTRL, Some(Code::Comma)).as_deref(), Some("Ctrl+,"));
        let alt = Mods { alt: true, ..Mods::default() };
        assert_eq!(press(Key::Text("1".into()), alt, Some(Code::Digit1)).as_deref(), Some("Alt+1"));
        assert_eq!(press(Key::Text("a".into()), Mods::default(), Some(Code::KeyA)), None);
        assert_eq!(press(Key::Function(5), Mods::default(), Some(Code::F5)).as_deref(), Some("F5"));
    }

    #[test]
    fn a_mac_uses_cmd_except_where_it_would_clash() {
        let mac = |id: &str| platform_keys(SHORTCUTS.iter().find(|d| d.id == id).unwrap(), true);
        assert_eq!(mac("palette"), "Meta+K");
        assert_eq!(mac("tab3"), "Meta+3");
        assert_eq!(mac("nextTab"), "Ctrl+Tab");
        assert_eq!(mac("quickNote"), "Alt+Q");
    }
}
