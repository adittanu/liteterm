//! Pictures in notes: files the app keeps, which a note names by their address,
//! and those of web pages.

use super::body::Which;
use super::doc::Image as Link;
use super::doc::Kind;
use super::tree::visit;
use crate::state::State;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use liteterm_core::Core;
use liteterm_core::commands::notes::{fetch_note_image, save_note_image};
use rune::{ClipboardContent, Image, ImageCache, ImageLimits, SurfaceFit};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;

/// By address
#[derive(Default)]
pub struct Pictures(HashMap<String, Picture>);

enum Picture {
    Loading,
    Here(Image),
    /// Gone, out of reach, or not a picture
    Lost,
}

/// Decoded, in bytes
const MANY: usize = 256 * 1024 * 1024;

impl Pictures {
    pub fn get(&self, address: &str) -> Option<&Image> {
        match self.0.get(address)? {
            Picture::Here(image) => Some(image),
            _ => None,
        }
    }

    pub fn is_lost(&self, address: &str) -> bool {
        matches!(self.0.get(address), Some(Picture::Lost))
    }

    /// Before another note opens: a lost picture is looked for again, and the
    /// others stay unless they take too much memory
    pub fn tidy(&mut self) {
        let size = |p: &Picture| if let Picture::Here(image) = p { image.decoded_bytes() } else { 0 };
        let many = self.0.values().map(size).sum::<usize>() > MANY;
        self.0.retain(|_, p| match p {
            Picture::Loading => true,
            Picture::Here(_) => !many,
            Picture::Lost => false,
        });
    }
}

/// A picture to add to a note
#[derive(Clone)]
pub enum Source {
    Png(Arc<[u8]>),
    File(PathBuf, &'static str),
}

pub fn among(files: &[PathBuf]) -> Vec<Source> {
    let kind = |path: &Path| match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        _ => None,
    };
    files.iter().filter_map(|f| Some(Source::File(f.clone(), kind(f)?))).collect()
}

pub fn on_clipboard(content: &ClipboardContent) -> Vec<Source> {
    let files = among(content.files());
    if files.is_empty() { content.image().map(|i| Source::Png(i.png().into())).into_iter().collect() } else { files }
}

/// Keeps a copy of the pictures and shows them at the caret
pub fn add(s: &mut State, which: Which, pictures: Vec<Source>) {
    let Some(serial) = s.body(which).map(|b| b.serial) else { return };
    let save = move |c: &Core| {
        let save = |picture: Source| {
            let (bytes, ext) = match picture {
                Source::Png(bytes) => (bytes.to_vec(), "png"),
                Source::File(path, ext) => {
                    (std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?, ext)
                }
            };
            save_note_image(&c.app, STANDARD.encode(bytes), ext.into())
        };
        Ok(pictures.into_iter().map(save).collect::<Vec<_>>())
    };
    s.db(save, move |s, saved: Result<Vec<Result<String, String>>, String>, tx| {
        for path in saved.unwrap_or_default() {
            match path {
                // Another note may be open by now: the picture has nowhere to go
                Ok(_) if s.body(which).is_none_or(|b| b.serial != serial) => {}
                Ok(path) => {
                    let link = Link { src: address(&path), ..Link::default() };
                    s.act(which, tx, |draft| {
                        draft.run(|tr| {
                            tr.insert_picture(link);
                            true
                        })
                    });
                    tx.focus(which.key(), false);
                }
                Err(e) => {
                    tx.animated();
                    s.error(format!("Could not add image: {e}"));
                }
            }
        }
    });
}

/// Loads the pictures of a note that are not here yet
pub fn wanted(s: &mut State, which: Which) {
    let Some(root) = s.body(which).map(|b| b.draft.root.clone()) else { return };
    let mut new = Vec::new();
    visit(&root, 0, root.inner(), &mut |block, _| {
        if let Kind::Image(image) = &block.kind
            && !s.notes.pictures.0.contains_key(&image.src)
        {
            s.notes.pictures.0.insert(image.src.clone(), Picture::Loading);
            new.push(image.src.clone());
        }
        true
    });
    for src in new {
        let from = src.clone();
        s.call(move |c| load(c, from), move |s, image, _| {
            s.notes.pictures.0.insert(src, image.map_or(Picture::Lost, Picture::Here));
        });
    }
}

async fn load(c: Core, src: String) -> Result<Image, String> {
    static FROM_THE_WEB: Semaphore = Semaphore::const_new(4);
    let blocking = if let Some(path) = file_of(&src) {
        spawn_blocking(move || decode(read(&c, &path)?))
    } else if src.starts_with("data:") {
        spawn_blocking(move || decode(data_of(&src).ok_or("not a picture")?))
    } else {
        let _turn = FROM_THE_WEB.acquire().await;
        let bytes = fetch_note_image(&src).await?;
        spawn_blocking(move || decode(bytes))
    };
    blocking.await.map_err(|e| e.to_string())?
}

fn read(c: &Core, path: &Path) -> Result<Vec<u8>, String> {
    // Only what the app put there: a note from a team must not show other files
    let ours = path.starts_with(c.app.data_dir().join("note-images"));
    if !ours || path.components().any(|part| part == Component::ParentDir) {
        return Err("not a picture of a note".into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn decode(bytes: Vec<u8>) -> Result<Image, String> {
    // A note is 720 points wide, so a photo needs no more pixels than this. Long
    // animations are decoded while they play.
    let limits = ImageLimits::new().with_max_source_side(32_768).with_stream_animations_over(16 * 1024 * 1024);
    let cache = ImageCache::new(Arc::new(|| {}));
    let image = cache.load_resized_with_limits(bytes, [720.0, 4096.0], 2.0, SurfaceFit::Fit, limits);
    image.wait().map_err(|e| e.0.to_string())?;
    Ok(image)
}

/// What a `data:` address holds
fn data_of(address: &str) -> Option<Vec<u8>> {
    let (kind, data) = address.strip_prefix("data:")?.split_once(',')?;
    let mut bytes = unescape(data);
    if kind.ends_with(";base64") {
        bytes.retain(|b| *b != b'=' && !b.is_ascii_whitespace());
        return STANDARD_NO_PAD.decode(bytes).ok();
    }
    Some(bytes)
}

// The addresses the notes of the Tauri releases have

const UNIX: &str = "asset://localhost/";
const WINDOWS: &str = "http://asset.localhost/";

fn address(path: &str) -> String {
    let mut out = String::from(if cfg!(windows) { WINDOWS } else { UNIX });
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'".contains(&b) {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn file_of(address: &str) -> Option<PathBuf> {
    let path = address.strip_prefix(UNIX).or_else(|| address.strip_prefix(WINDOWS))?;
    String::from_utf8(unescape(path)).ok().map(PathBuf::from)
}

/// `decodeURIComponent`
fn unescape(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = |d: &u8| (*d as char).to_digit(16);
        if let (b'%', [a, b, after @ ..]) = (first, tail)
            && let (Some(a), Some(b)) = (hex(a), hex(b))
        {
            bytes.push((a * 16 + b) as u8);
            rest = after;
        } else {
            bytes.push(*first);
            rest = tail;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::View;
    use crate::testing::Ui;

    #[test]
    fn a_picture_wider_than_its_place_keeps_its_shape() {
        let art = ImageCache::new(Arc::new(|| {})).load(include_bytes!("../../assets/rail-art.png").to_vec());
        let [w, h] = art.wait().unwrap().map(|n| n as f32);
        let ui = Ui::new(|s| {
            s.data.notes[0].body = format!("{}![art](asset://localhost/x)", "> ".repeat(9));
            s.open_view(View::Notes);
            s.notes.pictures.0.insert("asset://localhost/x".into(), Picture::Here(art));
        });
        let [.., shown, high] = ui.0.elements().into_iter().find(|e| e.label.as_deref() == Some("art")).unwrap().rect;
        assert!(shown < w && (shown / high - w / h).abs() < 0.01, "{shown} x {high}");
    }

    #[test]
    fn every_kind_of_picture_can_be_read() {
        for (kind, frames, data) in [
            ("jpeg", 1, "/9j/4AAQSkZJRgABAgAAAQABAAD/2wBDAAgEBAQEBAUFBQUFBQYGBgYGBgYGBgYGBgYHBwcICAgHBwcGBgcHCAgICAkJCQgICAgJ\
             CQoKCgwMCwsODg4RERT/xABMAAEBAAAAAAAAAAAAAAAAAAAABgEBAQAAAAAAAAAAAAAAAAAABgcQAQAAAAAAAAAAAAAAAAAAAAAR\
             AQAAAAAAAAAAAAAAAAAAAAD/wAARCAAGAAgDASIAAhEAAxEA/9oADAMBAAIRAxEAPwCLAE1/f//Z"),
            ("webp", 1, "UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoIAAYAAgA0JaACdLoB+AADsAD+8Oj3/yC5YXXI1/8gP+QH/ID/+PIAAAA="),
            ("gif", 2, "R0lGODlhCAAGAIAAAMgAAAAAyCH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAACAAGAAACHAQIECBAgAABAgQIECBAgAAB\
             AgQIECBAgAABAiwAIfkEAAoAAAAsAAAAAAgABgAAAhxMmDBhwoQJEyZMmDBhwoQJEyZMmDBhwoQJEyYsADs="),
        ] {
            let bytes = data_of(&format!("data:image/{kind};base64,{data}")).unwrap();
            let image = decode(bytes).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_eq!((image.intrinsic_size(), image.frame_count()), (Some([8.0, 6.0]), frames), "{kind}");
        }
        assert!(decode(data_of("data:image/png;base64,AAAA").unwrap()).is_err());
        assert_eq!(data_of("data:text/plain,a%20b").unwrap(), b"a b");
    }

    #[test]
    fn a_lost_picture_leaves_its_words() {
        let shows = |now: Picture| {
            Ui::new(|s| {
                s.data.notes[0].body = "![Rack photo](https://example.com/x.png)".into();
                s.open_view(View::Notes);
                s.notes.pictures.0.insert("https://example.com/x.png".into(), now);
            })
            .0
            .elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Rack photo"))
        };
        assert!(shows(Picture::Lost) && !shows(Picture::Loading));
    }

    #[test]
    fn an_address_leads_back_to_its_file() {
        let path = "/home/a b/note-images/1 (2)-é.png";
        let there = address(path);
        assert!(!there.contains(['(', ')', ' ']));
        assert_eq!(file_of(&there), Some(path.into()));
        assert_eq!(file_of("asset://localhost/%2Fa%2Fnote-images%2F1.png"), Some("/a/note-images/1.png".into()));
        assert_eq!(file_of("https://example.com/a.png"), None);
    }
}
