//! Pasting: text as the terminal wants it, and pictures. A screenshot can't
//! travel as keystrokes, so it is saved where this tab's programs can read it
//! (the server's /tmp for SSH) and its path is pasted instead, which is how
//! opencode and friends take an image.

use super::emu::Emu;
use crate::logic::platform::IS_WINDOWS;
use crate::sessions::Kind;
use crate::state::{State, ToastKind};
use alacritty_terminal::term::TermMode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use liteterm_core::commands::paste::paste_image;
use rune::{ClipboardContent, Tx};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

const MAX_IMAGE: usize = 25 * 1024 * 1024;

/// Lines end the way the Enter key does. A program that asked to know pastes
/// from typing (vim, zsh, agent CLIs) gets it marked as one, and nothing
/// inside can end the mark early.
fn prepared(emu: &Emu, text: &str) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if emu.has(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "\u{241b}"))
    } else {
        text
    }
}

/// A path as one word for the shell
fn quoted(path: &str, kind: Kind) -> Cow<'_, str> {
    if !path.contains(|c: char| c.is_whitespace() || "'\"()&;$`".contains(c)) {
        return path.into();
    }
    if IS_WINDOWS && matches!(kind, Kind::Local | Kind::Herdr) {
        return format!("\"{path}\"").into();
    }
    format!("'{}'", path.replace('\'', r"'\''")).into()
}

fn extension(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        _ => None,
    }
}

/// A picture on the clipboard: its bytes, or the file it is
enum Picture {
    Png(Vec<u8>),
    File(PathBuf, &'static str),
}

fn picture(content: &ClipboardContent) -> Option<Picture> {
    let file = content.files().iter().find_map(|f| Some(Picture::File(f.clone(), extension(f)?)));
    file.or_else(|| content.image().map(|i| Picture::Png(i.png().to_vec())))
}

impl State {
    /// Paste what the clipboard holds. Text wins: copying from a page can
    /// carry an image alongside it.
    pub(super) fn paste_clipboard(&mut self, id: u32, tx: &mut Tx) {
        tx.read_clipboard(move |s: &mut State, content, tx| {
            if !content.text().is_empty() {
                s.paste_text(id, content.text(), tx);
            } else if let Some(picture) = picture(content) {
                s.paste_picture(id, picture, tx);
            }
        });
    }

    pub(super) fn paste_text(&mut self, id: u32, text: &str, tx: &mut Tx) {
        let Some(p) = self.terms.panes.get(&id) else { return };
        let text = prepared(&p.emu, text);
        self.type_into(id, text);
        self.focus_terminal(id, tx);
    }

    fn paste_picture(&mut self, id: u32, picture: Picture, tx: &mut Tx) {
        let label = self.sessions.tab(id).map(|t| t.label.clone()).unwrap_or_default();
        let Some(p) = self.terms.panes.get_mut(&id).filter(|p| !p.pasting_image) else { return };
        let kind = p.kind;
        tx.animated();
        // No file transfer over Telnet or a serial line: there is nowhere to put it
        let nowhere = match kind {
            Kind::Telnet => Some("Telnet"),
            Kind::Serial => Some("serial"),
            _ => None,
        };
        if let Some(what) = nowhere {
            return self.info(format!("Images can't be pasted into a {what} session"));
        }
        p.pasting_image = true;
        let toast = (kind == Kind::Ssh).then(|| {
            self.toast_with(ToastKind::Info, format!("Uploading the image to {label}…"), None, 0);
            self.ui.toasts.last().map(|t| t.id)
        });
        self.call(
            move |c| async move {
                let (bytes, ext) = match picture {
                    Picture::Png(bytes) => (bytes, "png"),
                    Picture::File(path, ext) => {
                        (tokio::fs::read(&path).await.map_err(|e| format!("{}: {e}", path.display()))?, ext)
                    }
                };
                if bytes.len() > MAX_IMAGE {
                    return Ok(None);
                }
                paste_image(&c.state, id, STANDARD.encode(bytes), ext.into()).await.map(Some)
            },
            move |s, result: Result<Option<String>, String>, tx| {
                tx.animated();
                if let Some(id) = toast.flatten() {
                    s.dismiss_toast(id);
                }
                if let Some(p) = s.terms.panes.get_mut(&id) {
                    p.pasting_image = false;
                }
                match result {
                    Ok(Some(path)) => s.paste_text(id, &quoted(&path, kind), tx),
                    Ok(None) => s.error("That image is larger than 25 MB"),
                    Err(e) => s.error(format!("Could not paste the image: {e}")),
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    #[test]
    fn pasted_lines_end_like_the_enter_key() {
        assert_eq!(prepared(&emu(20, 5, ""), "one\r\ntwo\nthree\r"), "one\rtwo\rthree\r");
    }

    #[test]
    fn a_marked_paste_cannot_end_its_own_mark() {
        let e = emu(20, 5, "\x1b[?2004h");
        assert_eq!(prepared(&e, "ls\x1b[201~\nrm"), "\x1b[200~ls\u{241b}[201~\rrm\x1b[201~");
    }

    #[test]
    fn a_path_stays_one_word() {
        assert_eq!(quoted("/tmp/shot.png", Kind::Ssh), "/tmp/shot.png");
        assert_eq!(quoted("/tmp/my shot's.png", Kind::Ssh), r"'/tmp/my shot'\''s.png'");
    }

    #[test]
    fn a_copied_picture_is_found_as_bytes_or_as_a_file() {
        let files = ClipboardContent::default().with_files(["/a/notes.txt".into(), "/a/Photo.JPEG".into()]);
        assert!(matches!(picture(&files), Some(Picture::File(path, "jpg")) if path.ends_with("Photo.JPEG")));
        assert!(picture(&ClipboardContent::default()).is_none());
    }
}
