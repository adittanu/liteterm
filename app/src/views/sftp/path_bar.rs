//! The path over a pane: the folders on the way as buttons, or a field to
//! type a path in, which suggests what to go on with.

use super::fs;
use super::pane::{self, Go, Side};
use crate::icons;
use crate::logic::platform::MOD_KEY;
use crate::state::State;
use crate::theme::{ElTheme, R_MD, R_SM, SM, StyleExt};
use crate::ui::form::select_text;
use crate::ui::{HOVER, InkExt, lucide, pv, spinner, springs};
use liteterm_core::store::models::FileEntry;
use rune::{Color, Cursor, El, Key, KeyEvent, Span, TextEdit, TextStyle, Transition, Tx, col, rich, row, text, text_input};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Default)]
pub struct PathBar {
    editing: bool,
    draft: TextEdit,
    suggestions: Vec<Suggestion>,
    open: bool,
    active: Option<usize>,
    /// How many characters of each suggestion are typed already
    typed: usize,
    listing: bool,
    /// The change of the draft, or the listing, that counts
    token: u64,
    /// Folders read while typing
    seen: HashMap<String, Vec<FileEntry>>,
}

struct Suggestion {
    name: String,
    path: String,
    drive: bool,
}

fn field(side: Side) -> String {
    format!("path-{side}")
}

fn bar(s: &mut State, side: Side) -> &mut PathBar {
    &mut s.sftp.panes[side].path_bar
}

pub fn begin(s: &mut State, side: Side, tx: &mut Tx) {
    let p = &mut s.sftp.panes[side];
    // Nothing to write a path over while the pane has none to list
    if p.path_bar.editing || p.connecting || p.connect_error.is_some() || !p.local() && p.host.is_none() {
        return;
    }
    p.path_bar.editing = true;
    p.path_bar.draft = TextEdit::new(p.path.clone());
    select_text(&mut p.path_bar.draft);
    tx.animated();
    tx.focus(field(side), false);
}

fn end(s: &mut State, side: Side, tx: &mut Tx) {
    tx.animated();
    let token = s.sftp.next_token();
    let bar = bar(s, side);
    if bar.draft.focused {
        // Nothing has the keyboard then, not the button beside the field
        tx.blur();
    }
    // What was read stays for the next time
    *bar = PathBar { token, seen: std::mem::take(&mut bar.seen), ..PathBar::default() };
}

fn go(s: &mut State, side: Side, path: String, tx: &mut Tx) {
    end(s, side, tx);
    pane::navigate(s, side, path, Go::default());
}

// ---- suggestions ----

/// The folder a draft names so far and the start of a name in it; None while
/// it is still at the drives
fn split(draft: &str, sep: char) -> Option<(String, String)> {
    let draft = if sep == '\\' { draft.replace('/', "\\") } else { draft.to_string() };
    let drive = |d: &str| {
        let mut c = d.chars();
        c.next().is_some_and(|c| c.is_ascii_alphabetic()) && matches!(c.as_str(), "" | ":" | ":\\")
    };
    if draft.is_empty() || sep == '\\' && drive(&draft) {
        return None;
    }
    Some(match draft.rfind(sep) {
        None => (sep.to_string(), draft),
        Some(i) => (draft[..=i].to_string(), draft[i + 1..].to_string()),
    })
}

/// Suggest again a moment after the last key
fn typed(s: &mut State, side: Side) {
    let token = s.sftp.next_token();
    bar(s, side).token = token;
    s.be.after(Duration::from_millis(120), move |s, tx| {
        if bar(s, side).token == token {
            suggest(s, side, tx);
        }
    });
}

fn suggest(s: &mut State, side: Side, tx: &mut Tx) {
    const MAX_SEEN: usize = 32;
    let token = s.sftp.next_token();
    let p = &mut s.sftp.panes[side];
    let (local, ready, sep) = (p.local(), p.ready(), p.paths().sep());
    let bar = &mut p.path_bar;
    bar.token = token;
    bar.active = None;
    bar.listing = false;
    let was_open = bar.open;

    let Some((dir, start)) = split(&bar.draft.text, sep) else {
        let start = bar.draft.text.trim().to_lowercase();
        let drives = s.sftp.roots.drives.iter().filter(|d| local && d.to_lowercase().starts_with(&start));
        bar.suggestions = drives.map(|d| Suggestion { name: d.clone(), path: d.clone(), drive: true }).collect();
        bar.typed = start.chars().count();
        bar.open = !bar.suggestions.is_empty();
        return if bar.open != was_open { tx.animated() };
    };
    bar.typed = start.chars().count();
    let start = start.to_lowercase();
    if !ready {
        bar.suggestions.clear();
        bar.open = false;
    } else if let Some(entries) = bar.seen.get(&dir.to_lowercase()) {
        let mut folders: Vec<&FileEntry> =
            entries.iter().filter(|e| fs::opens(e) && e.name.to_lowercase().starts_with(&start)).collect();
        folders.sort_by(|a, b| crate::logic::by_name(&a.name, &b.name));
        let suggestion = |e: &&FileEntry| {
            let path = if dir.ends_with(sep) { format!("{dir}{}", e.name) } else { format!("{dir}{sep}{}", e.name) };
            Suggestion { name: e.name.clone(), path, drive: false }
        };
        bar.suggestions = folders.iter().take(12).map(suggestion).collect();
        bar.open = !bar.suggestions.is_empty();
    } else {
        bar.listing = true;
        bar.open = true;
        pane::list(s, side, dir.clone(), move |s, result, tx| {
            let bar = self::bar(s, side);
            if bar.token != token {
                return;
            }
            match result {
                Ok(entries) => {
                    if bar.seen.len() > MAX_SEEN {
                        bar.seen.clear();
                    }
                    bar.seen.insert(dir.to_lowercase(), entries);
                    suggest(s, side, tx);
                }
                Err(_) => {
                    tx.animated();
                    bar.suggestions.clear();
                    bar.listing = false;
                }
            }
        });
    }
    if self::bar(s, side).open != was_open {
        tx.animated();
    }
}

/// Put the active suggestion, or the first, in the field and go on from there
fn complete(s: &mut State, side: Side, tx: &mut Tx) {
    let sep = s.sftp.panes[side].paths().sep();
    let bar = bar(s, side);
    let Some(chosen) = bar.suggestions.get(bar.active.unwrap_or(0)) else { return };
    let mut path = chosen.path.clone();
    if !path.ends_with(sep) {
        path.push(sep);
    }
    bar.draft.replace_text(&path);
    bar.draft.set_caret(path.len());
    suggest(s, side, tx);
}

fn on_key(s: &mut State, side: Side, e: &KeyEvent, tx: &mut Tx) -> bool {
    let bar = bar(s, side);
    let n = bar.suggestions.len();
    match e.key {
        Key::Down | Key::Up if n > 0 => {
            bar.active = Some(match bar.active {
                Some(i) if e.key == Key::Down => (i + 1) % n,
                Some(i) => (i + n - 1) % n,
                None if e.key == Key::Down => 0,
                None => n - 1,
            });
        }
        Key::Down | Key::Up => {}
        Key::Tab => complete(s, side, tx),
        Key::Enter => {
            let chosen = bar.active.and_then(|i| bar.suggestions.get(i)).map(|c| c.path.clone());
            let target = chosen.unwrap_or_else(|| bar.draft.text.trim().to_string());
            if !target.is_empty() {
                go(s, side, target, tx);
            }
        }
        Key::Escape => end(s, side, tx),
        _ => return false,
    }
    true
}

// ---- on screen ----

const MONO: TextStyle = SM.mono();

pub fn view(s: &State, side: Side) -> El {
    let bar = &s.sftp.panes[side].path_bar;
    let fade = Transition::opacity().springs(springs(0.1, 0.1));
    let content = if bar.editing { input(s, side).key("input") } else { crumbs(s, side).key("crumbs") };
    let mut b = row().grow(1.0).min_w(0.0).items_center().child(content.animated_changes().transition(fade));
    if bar.editing && bar.open && (bar.listing || !bar.suggestions.is_empty()) {
        b = b.child(suggestions(s, side));
    }
    b
}

fn hint(s: &State, side: Side) -> &'static str {
    if s.sftp.panes[side].local() { "Type a path…" } else { "Type a remote path…" }
}

fn crumbs(s: &State, side: Side) -> El {
    let t = s.theme();
    let p = &s.sftp.panes[side];
    let edit = move |s: &mut State, tx: &mut Tx| begin(s, side, tx);
    let mut b = row()
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .px(2.0)
        .gap(2.0)
        .items_center()
        .radius(R_MD)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Text)
        .on_background_press(edit);

    let crumbs = p.paths().crumbs(&p.path);
    let last = crumbs.len().saturating_sub(1);
    let crumb = || row().px(5.0).py(3.0).radius(R_SM).max_w(160.0);
    if crumbs.is_empty() {
        b = b.child(crumb().key("hint").child(text(hint(s, side)).font(MONO).color(t.text_4)));
    }
    for (i, (name, path)) in crumbs.into_iter().enumerate() {
        let c = crumb().key(i.to_string()).shrink().help(s.pv(&path));
        if i == last {
            b = b.child(c.child(pv(s, &name, MONO.w(500.0), t.text_1)));
            continue;
        }
        let c = c
            .fill(Color::TRANSPARENT)
            .hover_fill(t.bg_surface_3)
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .cursor(Cursor::Pointer)
            .label(s.pv(&name))
            .on_press(move |s: &mut State, tx: &mut Tx| go(s, side, path.clone(), tx))
            .focusable(true)
            .child(pv(s, &name, MONO, (t.text_3, t.text_1)));
        b = b.child(c).child(text("›").key(format!("{i}›")).font(crate::theme::BASE).color(t.text_4));
    }
    let pencil = row()
        .size(22.0, 22.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_surface_3)
        .group_opacity(0.0, 1.0)
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Pointer)
        .label(format!("Edit {}", hint(s, side).to_lowercase()))
        .help(format!("Edit path ({MOD_KEY}L)"))
        .on_press(edit)
        .focusable(false)
        .child(row().hover_group_pointer().child(lucide(&icons::PENCIL, 12.0, 1.5).ink((t.text_4, t.text_1))));
    b.child(row().grow(1.0)).child(pencil)
}

fn input(s: &State, side: Side) -> El {
    let t = s.theme();
    let bar = &s.sftp.panes[side].path_bar;
    let mut field = text_input(&bar.draft, MONO)
        .key(field(side))
        .single_line()
        .grow(1.0)
        // What Chrome gives an <input>
        .px(2.0)
        .py(1.0)
        .color(t.text_1)
        .caret(t.accent, t.accent_bg_hover)
        .label("Path")
        .on_edit(move |s: &mut State| &mut self::bar(s, side).draft)
        .on_input_change(move |s: &mut State, _: &mut Tx| typed(s, side))
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| on_key(s, side, e, tx))
        .on_focus_change(move |s: &mut State, on: bool, tx: &mut Tx| {
            if !on && !s.in_field_menu() && self::bar(s, side).editing {
                end(s, side, tx);
            }
        });
    if s.privacy.enabled && !bar.draft.focused {
        field = field.blur(3.5);
    }
    let mut b = row()
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.accent)
        .border_layout()
        .outline(3.0, 0.0, t.accent_bg)
        .cursor(Cursor::Text)
        .child(field);
    if bar.listing {
        b = b.child(spinner(t, true));
    }
    b
}

fn suggestions(s: &State, side: Side) -> El {
    let t = s.theme();
    let bar = &s.sftp.panes[side].path_bar;
    let rows = bar.suggestions.iter().enumerate().map(|(i, c)| {
        let active = bar.active == Some(i);
        let icon = if c.drive { &icons::HARD_DRIVE } else { &icons::FOLDER };
        let name = if s.privacy.enabled && s.privacy.has(&c.name) {
            pv(s, &c.name, MONO, t.text_1)
        } else {
            let typed = c.name.char_indices().nth(bar.typed).map_or(c.name.len(), |(at, _)| at);
            rich(c.name.clone(), vec![Span::new(0, typed).color(t.text_4)]).font(MONO).color(t.text_1).shrink().truncate()
        };
        let path = c.path.clone();
        row()
            .key(c.path.clone())
            .w_full()
            .items_center()
            .gap(9.0)
            .px(8.0)
            .py(6.0)
            .radius(R_SM)
            .fill(if active { t.bg_hover } else { Color::TRANSPARENT })
            .role("option")
            .checked(active)
            .label(c.name.clone())
            .on_hover(move |s: &mut State| self::bar(s, side).active = Some(i))
            .on_press(move |s: &mut State, tx: &mut Tx| go(s, side, path.clone(), tx))
            .focusable(false)
            .child(lucide(icon, 14.0, 1.5).color(if c.drive { t.text_3 } else { t.accent }))
            .child(name)
    });
    let mut pop = col()
        .key("suggestions")
        .min_w_frac(1.0)
        .max_w(480.0)
        .gap(1.0)
        .padding(5.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .elevation(t.shadow_pop)
        .role("listbox")
        .label("Path suggestions")
        .preserve_focus_on_press(true)
        .origin(0.0, 0.0)
        .animated_changes()
        .transition(Transition::scale(0.96).combined(Transition::opacity()).springs(springs(0.18, 0.12)))
        .children(rows);
    // Under the field, whose border it leaves out
    let under = row().key("under").pin(Some(1.0), Some(33.0), Some(1.0), None);
    if bar.suggestions.is_empty() {
        return under.child(pop.child(row().px(10.0).py(8.0).child(text("Listing…").font(MONO).color(t.text_4))));
    }
    let small = TextStyle::new(10.0, 400.0).lh(14.5);
    let key = |k: &str| row().px(4.0).radius(3.0).fill(t.bg_surface_3).child(text(k.to_string()).font(small.mono()).color(t.text_4));
    let word = |w: &str| text(w.to_string()).font(small).color(t.text_4);
    pop = pop.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .px(8.0)
            .pt(5.0)
            .pb(2.0)
            .children([key("Tab"), word("complete"), key("Enter"), word("open")]),
    );
    under.child(pop)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{act, open, wanted};
    use super::*;
    use crate::testing::Ui;
    use rune::Mods;

    /// Ctrl+L, and a path typed over the old one
    fn type_path(ui: &mut Ui, path: &str) {
        let e = KeyEvent { key: Key::Command('l'), mods: Mods { ctrl: true, cmd: true, ..Mods::default() } };
        act(ui, |s, tx| assert!(crate::views::on_key(s, &e, tx)));
        assert_eq!(draft(ui), "/home/sari");
        ui.type_text(path);
        // The pause after the last key, with the folder read before
        act(ui, |s, tx| {
            let home = s.sftp.panes[0].entries().to_vec();
            bar(s, 0).seen.insert("/home/sari/".into(), home);
            suggest(s, 0, tx);
        });
    }
    fn draft(ui: &Ui) -> &str {
        &ui.s().sftp.panes[0].path_bar.draft.text
    }
    fn editing(ui: &Ui) -> bool {
        ui.s().sftp.panes[0].path_bar.editing
    }

    #[test]
    fn a_typed_path_is_suggested_completed_and_opened() {
        let mut ui = open();
        type_path(&mut ui, "/home/sari/do");
        assert!(ui.sees("Path suggestions"));
        ui.key(Key::Tab);
        assert_eq!(draft(&ui), "/home/sari/Documents/");
        ui.key(Key::Enter);
        assert_eq!(wanted(&ui, 0), Some("/home/sari/Documents/"));
        assert!(!editing(&ui) && !ui.sees("Path suggestions"));
        assert!(ui.0.elements().iter().all(|e| !e.focused));

        // Down goes to the first one, and round after the last
        type_path(&mut ui, "/home/sari/do");
        for _ in 0..4 {
            ui.key(Key::Down);
        }
        ui.key(Key::Enter);
        assert_eq!(wanted(&ui, 0), Some("/home/sari/Downloads"));
        type_path(&mut ui, "/home/sari/do");
        let all = ui.0.elements();
        let first = all.iter().find(|e| e.role == "option").expect("a suggestion");
        ui.click_at(first.rect[0] + 40.0, first.rect[1] + 10.0);
        assert_eq!(wanted(&ui, 0), Some("/home/sari/Documents"));
    }

    #[test]
    fn a_path_is_typed_or_left_alone() {
        let mut ui = open();
        type_path(&mut ui, "/etc");
        assert!(ui.sees("Listing…"));
        ui.key(Key::Escape);
        assert!(!editing(&ui) && wanted(&ui, 0).is_none());
        // Beside the folders, and on the open one
        for x in [420.0, 282.0] {
            ui.click_at(x, 100.0);
            assert!(editing(&ui), "{x}");
            ui.click("photo.png");
            assert!(!editing(&ui) && ui.s().sftp.panes[0].focused);
        }
        ui.click_at(235.0, 100.0);
        assert_eq!(wanted(&ui, 0), Some("/home"));
    }

    #[test]
    fn a_draft_is_a_folder_and_the_start_of_a_name() {
        let split = |draft: &str, sep| super::split(draft, sep).map(|(dir, start)| format!("{dir}|{start}"));
        assert_eq!(split("/home/sa", '/').as_deref(), Some("/home/|sa"));
        assert_eq!(split("/", '/').as_deref(), Some("/|"));
        assert_eq!(split("etc", '/').as_deref(), Some("/|etc"));
        assert_eq!(split("", '/'), None);
        assert_eq!(split("C:/Us", '\\').as_deref(), Some("C:\\|Us"));
        for drives in ["", "c", "C:", "D:\\"] {
            assert_eq!(split(drives, '\\'), None);
        }
    }
}
