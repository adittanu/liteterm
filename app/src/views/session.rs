//! An open terminal tab: one pane, or two with a line between them to drag.

use crate::icons;
use crate::sessions::{Dir, Split, Status, Tab};
use crate::state::State;
use crate::term;
use crate::theme::{ElTheme, MD, R_LG, SM, StyleExt, fade, mix};
use crate::ui::{BTN_FONT, Btn, InkExt, btn, button, lucide, pv, spinner, springs};
use rune::{Align, Color, Cursor, Cx, Drag, El, Phase, Transition, Tx, col, el, row, text};
use std::time::Duration;

/// Neither pane may get too small to be a terminal
const RATIO: std::ops::RangeInclusive<f32> = 0.15..=0.85;
/// How far beside the line it can be grabbed
const GRAB: f32 = 4.0;

const STAGE: &str = "session-stage";

/// The terminals keep themselves: nothing to load
pub fn entered(_: &mut State, _: u32) {}

impl State {
    /// The banner counts the seconds to the next try, at this time
    pub fn count_down(&mut self, id: u32, at: i64) {
        // Another try was planned since: it has its own count
        if self.sessions.tab(id).and_then(|t| t.retry).is_none_or(|r| r.at != at) {
            return;
        }
        let left = at - self.now();
        if left > 0 {
            let to_next = (left - 1) % 1000 + 1;
            self.be.after(Duration::from_millis(to_next as u64), move |s, _| s.count_down(id, at));
        }
    }

    fn reset_host_key(&mut self, id: u32) {
        let Some(host) = self.sessions.tab(id).and_then(|t| t.host_id) else { return };
        self.db(
            move |c| liteterm_core::commands::hosts::forget_host_key(&c.db, host),
            move |s, result, _| {
                // A failed reconnect says so itself
                if result.is_ok() {
                    s.reconnect_pane(id);
                }
            },
        );
    }
}

pub fn view(s: &State, cx: &mut Cx<State>, id: u32) -> El {
    let stage = el().key(STAGE).w_full().h_full();
    let Some(tab) = s.sessions.tab(id) else { return stage };
    let second = tab.split.and_then(|split| Some((split, s.sessions.tab(split.child)?)));
    let Some((split, second)) = second else { return stage.child(page(s, tab)) };

    let focused = s.sessions.focused_pane(id);
    let frame = |tab: &Tab| {
        let page = el().w_full().h_full().child(page(s, tab));
        if tab.id != focused {
            return page;
        }
        let edge = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert();
        page.child(edge.border(1.0, fade(s.theme().accent, 0.55)))
    };
    // Each pane stops half a point short, where the line runs
    let (r, half) = (split.ratio, 0.5);
    let (first, second) = (frame(tab), frame(second));
    let zero = Some(0.0);
    let (first, second) = match split.dir {
        Dir::Right => (
            el().pin_frac(zero, zero, Some(1.0 - r), zero).pr(half).child(first),
            el().pin_frac(Some(r), zero, zero, zero).pl(half).child(second),
        ),
        Dir::Down => (
            el().pin_frac(zero, zero, zero, Some(1.0 - r)).pb(half).child(first),
            el().pin_frac(zero, Some(r), zero, zero).pt(half).child(second),
        ),
    };
    let area = cx.layout(STAGE).unwrap_or_default();
    stage.child(first.key("pane-first")).child(second.key("pane-second")).child(divider(s, id, split, area))
}

fn divider(s: &State, id: u32, split: Split, area: [f32; 4]) -> El {
    let t = s.theme();
    let dragging = s.sessions.resizing;
    let line = |b: El| b.fill(if dragging { t.accent } else { t.border }).group_fill(t.accent);
    let zero = Some(0.0);
    let wide = GRAB * 2.0 + 1.0;
    let (grab, cursor) = match split.dir {
        Dir::Right => (
            el().pin_frac(Some(split.ratio), zero, None, zero)
                .w(wide)
                .offset(-wide / 2.0, 0.0)
                .child(line(el().pin(Some(GRAB), zero, None, zero).w(1.0))),
            Cursor::ResizeColumn,
        ),
        Dir::Down => (
            el().pin_frac(zero, Some(split.ratio), zero, None)
                .h(wide)
                .offset(0.0, -wide / 2.0)
                .child(line(el().pin(zero, Some(GRAB), zero, None).h(1.0))),
            Cursor::ResizeRow,
        ),
    };
    grab.key("split-divider").hover_group().cursor(cursor).role("separator").label("Resize panes").on_drag(
        move |s: &mut State, d: &mut Drag, _: &mut Tx| {
            s.sessions.resizing = d.phase != Phase::Up;
            let Some(split) = s.sessions.tab_mut(id).and_then(|t| t.split.as_mut()) else { return };
            let [x, y, w, h] = area;
            match d.phase {
                Phase::Down if d.clicks == 2 => split.ratio = 0.5,
                Phase::Move => {
                    let at = match split.dir {
                        Dir::Right => (d.window[0] - x) / w,
                        Dir::Down => (d.window[1] - y) / h,
                    };
                    split.ratio = at.clamp(*RATIO.start(), *RATIO.end());
                }
                _ => {}
            }
        },
    )
}

/// One session: its terminal, and what is wrong with the connection
fn page(s: &State, tab: &Tab) -> El {
    let cover = match tab.status {
        Status::Connecting => Some(connecting(s, tab)),
        Status::Error | Status::Closed => Some(ended(s, tab)),
        _ => None,
    };
    let banner = (tab.status == Status::Reconnecting).then(|| lost(s, tab));
    term::pane(s, tab.id, cover, banner)
}

fn overlay(s: &State) -> El {
    col()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .gap(12.0)
        .padding(24.0)
        .fill(Color::srgb(s.theme().terminal.bg >> 8))
}

fn connecting(s: &State, tab: &Tab) -> El {
    let t = s.theme();
    let address = pv(s, &tab.address, MD.w(500.0), t.text_1);
    let line = row()
        .flex_wrap()
        .items_baseline()
        .justify_center()
        .child(text("Connecting to\u{a0}").font(MD).color(t.text_3))
        .child(row().items_baseline().shrink().child(address).child(text("…").font(MD).color(t.text_3)));
    overlay(s).child(spinner(t, false)).child(line)
}

fn ended(s: &State, tab: &Tab) -> El {
    let t = s.theme();
    let (id, connected_to_host) = (tab.id, tab.host_id.is_some());
    let fallback = if tab.status == Status::Error { "Connection failed" } else { "Session closed" };
    let why = tab.error.as_deref().filter(|e| !e.is_empty()).unwrap_or(fallback);
    let font = SM.mono();
    let widest = rune::text::advance("0", font) * 48.0;
    let mut actions = row().gap(8.0);
    if connected_to_host {
        actions = actions.child(
            button(t, Btn::Secondary, None, "Reconnect").on_press(move |s: &mut State, _: &mut Tx| s.reconnect_pane(id)),
        );
        if why.contains("HOST KEY") {
            actions = actions.child(
                button(t, Btn::Secondary, None, "Reset host key & reconnect")
                    .help("Forget the saved host key, then connect again with a fresh verification prompt")
                    .on_press(move |s: &mut State, _: &mut Tx| s.reset_host_key(id)),
            );
        }
    }
    overlay(s)
        .child(crate::ui::pv_lines(s, why, font, t.danger).max_w(widest).align(Align::Center).selectable(true))
        .child(actions)
}

fn lost(s: &State, tab: &Tab) -> El {
    let t = s.theme();
    let id = tab.id;
    let dialing = tab.retry.is_some_and(|r| r.at == 0);
    let left = tab.retry.filter(|r| r.at > 0).map_or(0, |r| (r.at - s.now() + 999) / 1000);
    let next = if left > 0 { format!("Reconnecting in {left}s") } else { "Reconnecting…".into() };
    let small = SM.tnum();
    let mut line = row()
        .items_baseline()
        .shrink()
        .child(text("Connection lost.").font(small.w(600.0)).color(t.text_1))
        .child(text(format!("\u{a0}{next}")).font(small).color(t.text_2).shrink().truncate());
    if let Some(r) = tab.retry {
        let tries = format!("\u{a0}· attempt {} of {}", r.attempt, r.max);
        line = line.child(text(tries).font(small).color(t.text_4).shrink().truncate());
    }
    let action = |kind: Btn, label: &str| {
        btn(t, kind).px(10.0).py(4.0).label(label.to_string()).child(
            text(label.to_string()).font(SM.w(BTN_FONT.weight)).ink(kind.ink(t)),
        )
    };
    let banner = row()
        .key("reconnect-banner")
        .items_center()
        .gap(8.0)
        .pl(12.0)
        .pr(6.0)
        .py(6.0)
        .radius(R_LG)
        .fill(t.bg_surface)
        .border(1.0, mix(t.warning, t.border, 0.35))
        .border_layout()
        .elevation(t.shadow_pop)
        .role("status")
        .child(lucide(&icons::WIFI_OFF, 14.0, 1.75).color(t.warning))
        .child(line)
        .child(if dialing {
            spinner(t, true)
        } else {
            action(Btn::Secondary, "Reconnect now").on_press(move |s: &mut State, _: &mut Tx| s.reconnect_now(id))
        })
        .child(action(Btn::Ghost, "Stop").on_press(move |s: &mut State, tx: &mut Tx| {
            tx.animated();
            s.stop_reconnecting(id);
        }))
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, -6.0))
                .springs(springs(0.2, 0.14)),
        );
    row().w_full().px(16.0).pt(10.0).justify_center().child(banner)
}
