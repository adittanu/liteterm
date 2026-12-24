//! `CodeBlockView`: Copy and Run on a code block of a note.

use super::body::Which;
use super::doc::*;
use super::tree::block_at;
use crate::icons;
use crate::logic::snippets::strip_prompts;
use crate::sessions::{Connect, Tab};
use crate::state::{State, ToastKind, act};
use crate::theme::{R_SM, StyleExt, XS};
use crate::ui::{HOVER, InkExt, PRESS, lucide, spinner};
use liteterm_core::store::models::Host;
use rune::{El, Tx, row, text};
use std::time::{Duration, Instant};

/// Untagged blocks count as shell: that is what notes here mostly hold
const SHELL: [&str; 13] =
    ["", "sh", "bash", "zsh", "fish", "shell", "console", "terminal", "powershell", "pwsh", "ps1", "cmd", "bat"];
const COPIED_FOR: Duration = Duration::from_millis(1400);

/// The host whose terminal the code of this note is for
fn linked(s: &State, which: Which) -> Option<&Host> {
    match which {
        Which::Page => s.data.host(s.data.note(s.notes.open.as_ref()?.id)?.host_id?),
        Which::Quick => None,
    }
}

/// Where the code would run, and the host to connect first
fn target(s: &State, which: Which) -> (Option<&Tab>, Option<&Host>) {
    let host = linked(s, which);
    let tab = s.sessions.run_target(host.map(|h| h.id));
    (tab, host.filter(|h| tab.and_then(|t| t.host_id) != Some(h.id)))
}

fn code_at(s: &State, which: Which, pos: usize) -> Option<String> {
    let block = block_at(&s.body(which)?.draft.root, pos)?;
    matches!(block.kind, Kind::Code(_)).then(|| strip_prompts(&block.text))
}

fn copy(s: &mut State, which: Which, pos: usize, tx: &mut Tx) {
    let Some(code) = code_at(s, which, pos) else { return };
    tx.copy_then(code, move |s: &mut State, result, tx| {
        if result.is_err() {
            tx.animated();
            return s.error("Could not copy to the clipboard");
        }
        let now = Instant::now();
        if let Some(body) = s.body_mut(which) {
            body.copied = Some((pos, now));
        }
        s.be.after(COPIED_FOR, move |s, _| {
            if let Some(body) = s.body_mut(which).filter(|b| b.copied == Some((pos, now))) {
                body.copied = None;
            }
        });
    });
}

fn run(s: &mut State, which: Which, pos: usize, tx: &mut Tx) {
    let Some(code) = code_at(s, which, pos).filter(|c| !c.trim().is_empty()) else { return };
    // Lines end in CR, exactly what pressing Enter sends: a remote tty maps it
    // to LF, and a local PowerShell or cmd only accept a CR as Enter
    let command = code.replace("\r\n", "\r").replace('\n', "\r") + "\r";
    let (tab, connect) = target(s, which);
    let Some(host) = connect.map(|h| h.id) else {
        let tab = tab.map(|t| t.id);
        tx.animated();
        return match tab {
            Some(tab) => send(s, tab, command),
            None => s.info("Connect to a host first, or link this note to one"),
        };
    };
    if let Some(body) = s.body_mut(which) {
        if body.running.is_some() {
            return;
        }
        body.running = Some(pos);
    }
    let serial = s.body(which).map(|b| b.serial);
    let failures = s.sessions.connect_failures.get(&host).copied().unwrap_or(0);
    s.connect(host, None, Connect { silent: true, ..Connect::default() });
    s.when_connected(host, failures, move |s, tab| {
        if let Some(body) = s.body_mut(which).filter(|b| Some(b.serial) == serial) {
            body.running = None;
        }
        // Why it failed was said already
        if let Some(tab) = tab {
            send(s, tab, command);
        }
    });
}

fn send(s: &mut State, tab: u32, command: String) {
    let Some(label) = s.sessions.tab(tab).map(|t| t.label.clone()) else { return };
    s.write_session(tab, command);
    let show = act(move |s, tx| {
        s.show_session(tab);
        s.focus_terminal(tab, tx);
    });
    s.toast_with(ToastKind::Success, format!("Ran in {label}"), Some(("Show", show)), 4000);
}

/// `.code-actions`: shown while the block is hovered, or one of them has the keyboard
pub fn actions(s: &State, which: Which, pos: usize, language: &str, code: &str) -> El {
    let t = s.theme();
    let body = s.body(which);
    let button = |label: String, help: String| {
        row()
            .h(22.0)
            .min_w(22.0)
            .px(6.0)
            .gap(4.0)
            .items_center()
            .justify_center()
            .radius(R_SM)
            .fill(t.bg_surface)
            .hover_fill(t.bg_hover)
            .border(1.0, t.border)
            .border_layout()
            .hover_group_pointer()
            .hover_motion(HOVER, HOVER)
            .press_scale(0.96)
            .press_motion(PRESS, PRESS)
            .role("button")
            .label(label)
            .help(help)
            .focusable(true)
            // The caret stays where it is
            .keeps_text_selection()
    };
    let copied = body.and_then(|b| b.copied).is_some_and(|(at, _)| at == pos);
    let (icon, stroke) = if copied { (&icons::CHECK, 2.0) } else { (&icons::COPY, 1.75) };
    let (label, help) = if copied { ("Copied", "Copied") } else { ("Copy code", "Copy") };
    let mut out = row()
        .pin(None, Some(6.0), Some(6.0), None)
        .gap(4.0)
        .group_opacity(0.0, 1.0)
        .unselectable()
        .child(
            button(label.into(), help.into())
                .key("copy")
                .on_press(move |s: &mut State, tx: &mut Tx| copy(s, which, pos, tx))
                .child(lucide(icon, 12.0, stroke).ink((t.text_2, t.text_1))),
        );
    if SHELL.contains(&language.to_lowercase().as_str()) {
        let (tab, connect) = target(s, which);
        let empty = code.trim().is_empty();
        let busy = body.is_some_and(|b| b.running == Some(pos));
        let title = match (tab, connect) {
            _ if empty => "Nothing to run".into(),
            (_, Some(host)) => format!("Connect to {} and run", host.label),
            (Some(tab), _) => format!("Run in {}", tab.label),
            _ => "Connect to a host first — or link this note to one".into(),
        };
        let icon = if busy { spinner(t, true) } else { lucide(&icons::PLAY, 11.0, 2.0).color(t.accent) };
        let run_button = button(title.clone(), title)
            .key("run")
            .child(icon)
            .child(text("Run").font(XS.w(600.0).leading(1.65)).color(t.accent))
            .on_press(move |s: &mut State, tx: &mut Tx| run(s, which, pos, tx));
        let off = empty || busy || (tab.is_none() && connect.is_none());
        out = out.child(crate::ui::enabled(run_button, !off));
    }
    out
}
