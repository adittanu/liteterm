//! Per-user locations that are spelled differently on Windows and Unix.

use std::path::PathBuf;

/// The user's home directory: `USERPROFILE` on Windows (with `HOME` as a
/// fallback, which Git Bash and friends set), `HOME` everywhere else.
pub fn home_dir() -> Option<PathBuf> {
    let vars: &[&str] = if cfg!(windows) { &["USERPROFILE", "HOME"] } else { &["HOME"] };
    vars.iter()
        .find_map(|name| std::env::var_os(name).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

const APP_ID: &str = "com.liteterm.app";

/// Where hosts.db lives: `%APPDATA%\com.liteterm.app` on Windows,
/// `~/Library/Application Support/com.liteterm.app` on macOS,
/// `~/.local/share/com.liteterm.app` on Linux.
pub fn data_dir() -> Option<PathBuf> {
    Some(user_dir("APPDATA", "Library/Application Support", "XDG_DATA_HOME", ".local/share")?.join(APP_ID))
}

/// Files that can be fetched again, such as downloaded updates
pub fn cache_dir() -> Option<PathBuf> {
    Some(user_dir("LOCALAPPDATA", "Library/Caches", "XDG_CACHE_HOME", ".cache")?.join(APP_ID))
}

fn user_dir(windows: &str, mac: &str, xdg: &str, linux: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os(windows).map(PathBuf::from);
    }
    if cfg!(target_os = "macos") {
        return Some(home_dir()?.join(mac));
    }
    // XDG: an unset, empty or relative value is ignored
    std::env::var_os(xdg)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(home_dir()?.join(linux)))
}

/// `~/.ssh/id_ed25519` → that file under the user's home, as a pasted
/// `ssh -i` command or a synced host from another computer writes it.
/// Anything not starting with `~/` (or `~\`) comes back unchanged.
pub fn expand_home(path: &str) -> String {
    let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) else {
        return path.to_string();
    };
    match home_dir() {
        Some(home) => home.join(rest).to_string_lossy().into_owned(),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_home_only_touches_a_leading_tilde() {
        let home = home_dir().expect("tests run with a home directory");
        assert_eq!(expand_home("~/.ssh/id"), home.join(".ssh/id").to_string_lossy());
        assert_eq!(expand_home("/etc/key"), "/etc/key");
        assert_eq!(expand_home("C:\\keys\\id"), "C:\\keys\\id");
        assert_eq!(expand_home("~user/key"), "~user/key");
    }
}