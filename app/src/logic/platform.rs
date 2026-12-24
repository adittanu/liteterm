//! The OS's own words for what the interface names.

pub const IS_WINDOWS: bool = cfg!(windows);
pub const IS_MAC: bool = cfg!(target_os = "macos");

const fn pick(windows: &'static str, mac: &'static str, linux: &'static str) -> &'static str {
    if IS_WINDOWS {
        windows
    } else if IS_MAC {
        mac
    } else {
        linux
    }
}

pub const THIS_COMPUTER: &str = pick("This PC", "This Mac", "This computer");
pub const THIS_COMPUTER_LOWER: &str = pick("this pc", "this mac", "this computer");
/// Where "Remember password" keeps secrets
pub const SECRET_STORE: &str = pick("Windows Credential Manager", "macOS Keychain", "system keyring");
/// The agent that serves SSH keys, as a noun phrase ("… , 1Password or KeePassXC")
pub const SSH_AGENT_NAME: &str =
    pick("the Windows “OpenSSH Authentication Agent” service", "ssh-agent", "ssh-agent");
/// The shell a new local terminal opens
pub const LOCAL_SHELL_NAME: &str = pick("PowerShell", "Shell", "Shell");
/// The primary modifier as a tooltip prefix: "Bold (Ctrl+B)" / "Bold (⌘B)"
pub const MOD_KEY: &str = pick("Ctrl+", "⌘", "Ctrl+");
pub const MOD_SHIFT_KEY: &str = pick("Ctrl+Shift+", "⌘⇧", "Ctrl+Shift+");
/// Copy / paste in a terminal pane, as the tooltip and context menu show them
pub const TERMINAL_COPY: &str = pick("Ctrl+C", "⌘C", "Ctrl+Shift+C");
pub const TERMINAL_PASTE: &str = pick("Ctrl+V", "⌘V", "Ctrl+Shift+V");
