//! What the file panes know about files apart from showing them: paths, sizes,
//! dates, icons and order.

use crate::icons::{self, Lucide};
use crate::logic::platform::IS_WINDOWS;
use crate::logic::{by_name_numeric, when};
use crate::theme::Theme;
use liteterm_core::store::models::FileEntry;
use rune::{Color, LocalTime, oklch};
use std::cmp::Ordering;

/// How a path is written. A server's are always POSIX; this computer's follow
/// its system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paths {
    Posix,
    /// `\` and drive letters
    Windows,
}

impl Paths {
    pub const LOCAL: Paths = if IS_WINDOWS { Paths::Windows } else { Paths::Posix };

    pub fn sep(self) -> char {
        if self == Paths::Windows { '\\' } else { '/' }
    }

    pub fn join(self, dir: &str, name: &str) -> String {
        let forward_only = dir.contains('/') && !dir.contains('\\');
        let sep = if forward_only { '/' } else { self.sep() };
        if dir.ends_with(sep) { format!("{dir}{name}") } else { format!("{dir}{sep}{name}") }
    }

    /// The folder above, unless this is a root
    pub fn parent(self, path: &str) -> Option<String> {
        if self == Paths::Posix {
            let path = path.trim_end_matches('/');
            let i = path.rfind('/');
            return (!path.is_empty()).then(|| i.filter(|i| *i > 0).map_or("/", |i| &path[..i]).to_string());
        }
        let path = path.replace('/', "\\");
        let path = path.trim_end_matches('\\');
        // "C:" is a drive
        if path.is_empty() || path.len() == 2 && path.ends_with(':') {
            return None;
        }
        let i = path.rfind('\\')?;
        Some(if i <= 2 { format!("{}\\", path.get(..2)?) } else { path[..i].to_string() })
    }

    /// The last part of a path; the path itself when it has none
    pub fn base_name(self, path: &str) -> &str {
        // A backslash is an ordinary character of a name off Windows
        let sep = |c: char| c == '/' || self == Paths::Windows && c == '\\';
        path.split(sep).rfind(|p| !p.is_empty()).unwrap_or(path)
    }

    /// The same place, whatever separators are at the end (and in any case on
    /// Windows)
    pub fn same(self, a: &str, b: &str) -> bool {
        let plain = |s: &str| {
            let s = if self == Paths::Windows { s.replace('/', "\\").to_lowercase() } else { s.to_string() };
            let cut = s.trim_end_matches(self.sep());
            if cut.is_empty() { s } else { cut.to_string() }
        };
        plain(a) == plain(b)
    }

    /// Each folder on the way to `path`, from the root: its name and its path
    pub fn crumbs(self, path: &str) -> Vec<(String, String)> {
        let mut out = vec![];
        let mut so_far = String::new();
        match self {
            Paths::Posix => {
                out.push(("/".to_string(), "/".to_string()));
                for part in path.split('/').filter(|p| !p.is_empty()) {
                    so_far = format!("{so_far}/{part}");
                    out.push((part.to_string(), so_far.clone()));
                }
            }
            Paths::Windows => {
                for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
                    // A drive's own folder needs its backslash
                    let folder = if out.is_empty() { format!("{part}\\") } else { format!("{so_far}\\{part}") };
                    so_far = folder.trim_end_matches('\\').to_string();
                    out.push((part.to_string(), folder));
                }
            }
        }
        out
    }

    /// A server's file name made safe to create on this computer
    pub fn safe_name(self, name: &str) -> String {
        if self == Paths::Posix {
            // The name comes from the server: "../x" must not climb out of the
            // folder it is saved in
            let safe = name.replace(['/', '\0'], "_");
            return if matches!(&*safe, "" | "." | "..") { "_".into() } else { safe };
        }
        // What Windows refuses, and ":", which NTFS reads as a stream's name:
        // "app-12:30.log" would end up hidden in an empty file called "app-12"
        let refused = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
        let safe = name.replace(refused, "_");
        // It drops dots and spaces at the end, which would change the name
        let safe = safe.trim_end_matches(['.', ' ']);
        let device = safe.split('.').next().unwrap_or_default().to_lowercase();
        let numbered = |d: &str| matches!(d.as_bytes(), [b'1'..=b'9']);
        let reserved = matches!(&*device, "con" | "prn" | "aux" | "nul")
            || device.strip_prefix("com").or(device.strip_prefix("lpt")).is_some_and(numbered);
        if reserved || safe.is_empty() { format!("_{safe}") } else { safe.to_string() }
    }
}

/// A path as one word of a shell's `cd`
pub fn shell_quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', r"'\''"))
}

// ---- how a file is shown ----

/// "312 B", "1.5 KB", "700 MB"
pub fn fmt_bytes(n: i64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let (mut v, mut unit) = (n as f64 / 1024.0, "KB");
    for next in ["MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        (v, unit) = (v / 1024.0, next);
    }
    if v < 10.0 { format!("{:.1} {unit}", (v * 10.0).round() / 10.0) } else { format!("{} {unit}", v.round()) }
}

/// "Today 09:41 AM", "Yesterday 05:10 PM", "Dec 3", "Dec 3, 2025". `mtime`
/// is in seconds, `now` in milliseconds.
pub fn fmt_modified(mtime: i64, now: i64) -> String {
    let at = mtime.saturating_mul(1000);
    if mtime == 0 {
        "—".into()
    } else if when::same_day(at, now) {
        format!("Today {}", when::clock(at))
    } else if when::same_day(at, now - 86_400_000) {
        format!("Yesterday {}", when::clock(at))
    } else if LocalTime::at(at).year == LocalTime::at(now).year {
        when::short_date(at)
    } else {
        when::long_date(at)
    }
}

/// 0o755 → "rwxr-xr-x"
pub fn fmt_perms(mode: i64) -> String {
    "rwxrwxrwx".char_indices().map(|(i, c)| if mode & (1 << (8 - i)) != 0 { c } else { '-' }).collect()
}

/// 0o755 → "0755"
pub fn octal_perms(mode: i64) -> String {
    format!("{:04o}", mode & 0o7777)
}

/// The icon of a file and its colour, by its kind and name
pub fn visual(t: &Theme, e: &FileEntry) -> (&'static Lucide, Color) {
    match e.kind.as_str() {
        "dir" => return (&icons::FOLDER, t.accent),
        "symlink" => return (&icons::LINK_2, t.warning),
        _ => {}
    }
    let code = (&icons::FILE_CODE_2, oklch(0.72, 0.12, 200.0));
    let name = e.name.to_lowercase();
    if name.starts_with("id_") || matches!(&*name, "authorized_keys" | "known_hosts") {
        return (&icons::FILE_KEY, t.warning);
    }
    if matches!(&*name, "dockerfile" | "makefile") {
        return code;
    }
    match name.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" | "heic" => {
            (&icons::FILE_IMAGE, oklch(0.7, 0.14, 330.0))
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" => (&icons::FILE_VIDEO, oklch(0.7, 0.13, 300.0)),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (&icons::FILE_AUDIO, oklch(0.7, 0.13, 300.0)),
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "deb" | "rpm" => {
            (&icons::FILE_ARCHIVE, oklch(0.72, 0.13, 60.0))
        }
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => (&icons::FILE_TERMINAL, code.1),
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "cfg" | "env" => {
            (&icons::FILE_JSON, oklch(0.74, 0.12, 110.0))
        }
        "pem" | "key" | "crt" | "cer" | "pub" | "ppk" | "p12" | "pfx" => (&icons::FILE_KEY, t.warning),
        "csv" | "tsv" | "xls" | "xlsx" => (&icons::FILE_SPREADSHEET, t.text_3),
        "txt" | "md" | "log" | "rst" | "pdf" | "doc" | "docx" => (&icons::FILE_TEXT, t.text_3),
        "js" | "ts" | "jsx" | "tsx" | "vue" | "py" | "rb" | "go" | "rs" | "java" | "c" | "h" | "cpp" | "cs"
        | "php" | "html" | "css" | "scss" | "sql" | "lua" | "kt" | "swift" => code,
        _ => (&icons::FILE, t.text_3),
    }
}

pub fn is_dir(e: &FileEntry) -> bool {
    e.kind == "dir"
}
/// A folder, or a link, which on a server usually leads to one
pub fn opens(e: &FileEntry) -> bool {
    is_dir(e) || e.kind == "symlink"
}
pub fn is_hidden(e: &FileEntry) -> bool {
    e.name.starts_with('.')
}

// ---- order ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
}

/// Folders lead whatever the column, as in Finder and Explorer
pub fn compare(a: &FileEntry, b: &FileEntry, key: SortKey, descending: bool) -> Ordering {
    let by_column = match key {
        SortKey::Name => Ordering::Equal,
        SortKey::Modified => a.mtime.cmp(&b.mtime),
        SortKey::Size => a.size.cmp(&b.size),
    };
    let order = by_column.then_with(|| by_name_numeric(&a.name, &b.name));
    is_dir(b).cmp(&is_dir(a)).then(if descending { order.reverse() } else { order })
}

#[cfg(test)]
mod tests {
    use super::Paths::{Posix, Windows};
    use super::*;

    fn entry(name: &str, kind: &str, size: i64) -> FileEntry {
        FileEntry { name: name.into(), kind: kind.into(), size, mtime: 0, permissions: None }
    }

    #[test]
    fn paths_join_and_come_apart_in_both_spellings() {
        assert_eq!(Posix.join("/", "etc"), "/etc");
        assert_eq!(Posix.join("/srv/app", "x"), "/srv/app/x");
        assert_eq!(Windows.join("C:\\", "Users"), "C:\\Users");
        assert_eq!(Windows.join("C:/Users", "me"), "C:/Users/me");

        assert_eq!(Posix.parent("/srv/app/").as_deref(), Some("/srv"));
        assert_eq!(Posix.parent("/srv").as_deref(), Some("/"));
        assert_eq!(Posix.parent("/"), None);
        assert_eq!(Posix.parent(""), None);
        assert_eq!(Windows.parent("C:\\Users\\me").as_deref(), Some("C:\\Users"));
        assert_eq!(Windows.parent("C:/Users").as_deref(), Some("C:\\"));
        assert_eq!(Windows.parent("C:\\"), None);

        assert_eq!(Posix.base_name("/srv/app/"), "app");
        assert_eq!(Posix.base_name("/"), "/");
        assert_eq!(Posix.base_name("a\\b"), "a\\b");
        assert_eq!(Windows.base_name("C:\\Users\\me"), "me");
    }

    #[test]
    fn the_same_place_in_other_words() {
        assert!(Posix.same("/srv/", "/srv") && !Posix.same("/srv", "/SRV") && Posix.same("/", "/"));
        assert!(Windows.same("C:/Users", "c:\\users\\") && !Windows.same("C:\\", "D:\\"));
    }

    #[test]
    fn crumbs_lead_from_the_root() {
        let paths = |p: Paths, path: &str| p.crumbs(path).into_iter().map(|c| c.1).collect::<Vec<_>>();
        assert_eq!(paths(Posix, "/home/me"), ["/", "/home", "/home/me"]);
        assert_eq!(paths(Posix, "/"), ["/"]);
        assert_eq!(paths(Windows, "C:\\Users\\me"), ["C:\\", "C:\\Users", "C:\\Users\\me"]);
        assert!(paths(Windows, "").is_empty());
    }

    #[test]
    fn a_servers_file_name_is_safe_here() {
        assert_eq!(Posix.safe_name("app-12:30.log"), "app-12:30.log");
        assert_eq!(Posix.safe_name("../x"), ".._x");
        assert_eq!(Posix.safe_name(".."), "_");
        assert_eq!(Windows.safe_name("app-12:30.log"), "app-12_30.log");
        assert_eq!(Windows.safe_name("COM1.txt"), "_COM1.txt");
        assert_eq!(Windows.safe_name("comma"), "comma");
        assert_eq!(Windows.safe_name("notes. ."), "notes");
        assert_eq!(Windows.safe_name("..."), "_");
    }

    #[test]
    fn sizes_and_permissions_read_short() {
        let sizes = [312, 1532, 18_250_112, 734_003_200, 10_239, 1280];
        assert_eq!(sizes.map(fmt_bytes), ["312 B", "1.5 KB", "17 MB", "700 MB", "10.0 KB", "1.3 KB"]);
        assert_eq!(fmt_perms(0o755), "rwxr-xr-x");
        assert_eq!(octal_perms(0o100_644), "0644");
        assert_eq!(shell_quote("/it's"), r"'/it'\''s'");
    }

    #[test]
    fn dates_are_near_or_far() {
        const DAY: i64 = 86_400_000;
        let now = 1_798_027_200_000; // 2026-12-23T12:00Z
        assert!(fmt_modified(now / 1000, now).starts_with("Today "));
        assert!(fmt_modified((now - DAY) / 1000, now).starts_with("Yesterday "));
        assert_eq!(fmt_modified((now - 10 * DAY) / 1000, now), "Dec 13");
        assert_eq!(fmt_modified((now - 400 * DAY) / 1000, now), "Nov 18, 2025");
        assert_eq!(fmt_modified(0, now), "—");
    }

    #[test]
    fn folders_lead_in_either_direction() {
        let mut list = [entry("b10", "file", 1), entry("z", "dir", 0), entry("b9", "file", 5), entry("a", "dir", 0)];
        let names = |list: &[FileEntry]| list.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        list.sort_by(|a, b| compare(a, b, SortKey::Name, false));
        assert_eq!(names(&list), ["a", "z", "b9", "b10"]);
        list.sort_by(|a, b| compare(a, b, SortKey::Size, true));
        assert_eq!(names(&list), ["z", "a", "b9", "b10"]);
    }
}
