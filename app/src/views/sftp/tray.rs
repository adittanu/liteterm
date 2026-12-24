//! The transfers on their way, floating over the panes. A finished one goes
//! away by itself after a few seconds, but not under the pointer; a failed one
//! stays until it is dismissed.

use super::fs::fmt_bytes;
use crate::icons::{self, Lucide};
use crate::logic::plural;
use crate::sessions::Transfer;
use crate::state::{State, View};
use crate::theme::{ElTheme, R_LG, R_MD, R_SM, S3, SM, StyleExt, XS};
use crate::ui::{EASE_OUT, HOVER, InkExt, btn_icon, lucide, pv, pv_lines, scroll, spinner, springs};
use rune::{Anim, BackdropBlur, Color, Curve, Cx, Easing, El, LiveRegion, LoopSpec, Transition, Tx, col, el, row, text};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Tray {
    /// Which visit of the page this is: the timers of an earlier one don't count
    pub visit: u64,
    collapsed: bool,
    hovered: bool,
    speeds: HashMap<u32, Speed>,
}

/// How fast a transfer has been lately
struct Speed {
    at: Instant,
    bytes: u64,
    per_second: f64,
}

const STAYS: Duration = Duration::from_secs(5);
const CANCELLED: &str = "Cancelled";

impl Transfer {
    fn over(&self) -> bool {
        self.done || self.error.is_some()
    }
    fn failed(&self) -> bool {
        self.error.as_ref().is_some_and(|e| e != CANCELLED)
    }
    fn landed(&self) -> bool {
        self.done && self.error.is_none()
    }
    fn part(&self) -> f64 {
        if self.size == 0 { 0.0 } else { (self.transferred as f64 / self.size as f64).min(1.0) }
    }
}

impl Tray {
    /// Something moved, or a transfer came or went
    pub fn measure(&mut self, transfers: &[Transfer], now: Instant) {
        self.speeds.retain(|id, _| transfers.iter().any(|t| t.id == *id));
        // It went away under the pointer, which nothing says
        self.hovered &= !transfers.is_empty();
        for t in transfers {
            let s = self.speeds.entry(t.id).or_insert(Speed { at: now, bytes: t.transferred, per_second: 0.0 });
            let passed = now.duration_since(s.at).as_secs_f64();
            if passed < 0.25 {
                continue;
            }
            let latest = t.transferred.saturating_sub(s.bytes) as f64 / passed;
            let per_second = if s.per_second > 0.0 { s.per_second * 0.7 + latest * 0.3 } else { latest };
            *s = Speed { at: now, bytes: t.transferred, per_second };
        }
    }

    /// "7.0 MB of 50 MB · 14 of 120 files · 7.0 MB/s · 6s left"
    fn detail(&self, t: &Transfer) -> String {
        if let Some(e) = &t.error {
            return e.clone();
        }
        let bytes = |n: u64| fmt_bytes(n as i64);
        let files = |n: u32| plural(n as usize, "file");
        if t.done {
            let skipped = t.skipped.filter(|n| *n > 0).map(|n| format!(" · {n} skipped")).unwrap_or_default();
            return match t.files_total {
                Some(n) if t.size > 0 => format!("{} · {} · Done{skipped}", files(n), bytes(t.size)),
                Some(n) => format!("{} · Done{skipped}", files(n)),
                None if t.size > 1 => format!("{} · Done", bytes(t.size)),
                None => "Done".into(),
            };
        }
        if t.size == 0 {
            return t.files_total.map_or("Starting…".into(), |n| format!("{} · Starting…", files(n)));
        }
        let mut out = format!("{} of {}", bytes(t.transferred), bytes(t.size));
        if let Some(n) = t.files_total {
            out += &format!(" · {} of {}", t.files_done.unwrap_or(0), files(n));
        }
        let speed = self.speeds.get(&t.id).map_or(0.0, |s| s.per_second);
        if speed > 0.0 {
            let left = t.size.saturating_sub(t.transferred) as f64 / speed;
            out += &format!(" · {}/s", bytes(speed.round() as u64));
            out += &if left < 60.0 {
                format!(" · {}s left", left.round().max(1.0))
            } else {
                format!(" · {} min left", (left / 60.0).round())
            };
        }
        out
    }
}

/// How far all that are under way and know their size have come
fn overall(transfers: &[Transfer]) -> Option<f64> {
    let sized = || transfers.iter().filter(|t| !t.over() && t.size > 0);
    let size: u64 = sized().map(|t| t.size).sum();
    (size > 0).then(|| sized().map(|t| t.transferred).sum::<u64>() as f64 / size as f64)
}

fn title(transfers: &[Transfer]) -> String {
    let (n, failed) = (transfers.iter().filter(|t| !t.over()).count(), transfers.iter().filter(|t| t.failed()).count());
    if n > 0 {
        let folders = transfers.iter().any(|t| !t.over() && t.files_total.is_some());
        let part = overall(transfers).map(|p| format!(" · {}%", (p * 100.0).round())).unwrap_or_default();
        return format!("Transferring {}{part}", plural(n, if folders { "item" } else { "file" }));
    }
    if failed > 0 { format!("{} failed", plural(failed, "transfer")) } else { "All transfers complete".into() }
}

// ---- finished ones go away ----

pub fn dismiss(s: &mut State, id: u32) {
    s.sftp.destinations.remove(&id);
    s.remove_transfer(id);
}

/// A transfer landed, or had when the page was opened
pub fn dismiss_later(s: &State, id: u32) {
    let visit = s.sftp.tray.visit;
    s.be.after(STAYS, move |s, tx| time_is_up(s, id, visit, tx));
}
fn time_is_up(s: &mut State, id: u32, visit: u64, tx: &mut Tx) {
    let tray = &s.sftp.tray;
    if tray.visit != visit || s.ui.view != View::Sftp {
        // The page has been left. It starts anew when it is opened again.
        return;
    }
    if tray.hovered {
        return dismiss_later(s, id);
    }
    tx.animated();
    dismiss(s, id);
}
pub fn entered(s: &State) {
    for t in s.sessions.transfers.iter().filter(|t| t.landed()) {
        dismiss_later(s, t.id);
    }
}

fn clear(s: &mut State, tx: &mut Tx) {
    tx.animated();
    let over: Vec<u32> = s.sessions.transfers.iter().filter(|t| t.over()).map(|t| t.id).collect();
    for id in over {
        dismiss(s, id);
    }
}

// ---- on screen ----

const WIDTH: f32 = 340.0;
/// A transfer's bar: what the paddings, the icon and the X leave
const BAR: f32 = WIDTH - 96.0;

pub fn view(s: &State, cx: &Cx<State>) -> Option<El> {
    let t = s.theme();
    let all = &s.sessions.transfers;
    if all.is_empty() {
        return None;
    }
    let tray = &s.sftp.tray;
    let mut content = col().w_full().instant_changes().child(head(s).key("head"));
    if !tray.collapsed {
        let rows = all.iter().enumerate().map(|(i, x)| line(s, x, i > 0));
        let list = col()
            .w_full()
            .max_h(240.0)
            .px(6.0)
            .pb(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
            .border_layout()
            .role("list")
            .children(rows);
        content = content.child(scroll(t, "transfers", list));
    } else if let Some(part) = overall(all) {
        let bar = bar(s, 2.0, fill(t.accent, part));
        content = content.child(row().key("overall").w_full().px(12.0).pb(8.0).child(bar));
    }

    let away = Transition::offset(0.0, 6.0).combined(Transition::opacity());
    let enter = Transition::offset(0.0, 10.0).combined(Transition::scale(0.98)).combined(Transition::opacity());
    let card = col()
        .key("tray")
        .pin(None, None, Some(S3), Some(52.0))
        .w(WIDTH)
        .radius(R_LG)
        .border(1.0, t.border)
        .border_layout()
        .elevation(t.shadow_3)
        .role("complementary")
        .label("Transfers")
        .animated_changes()
        .frame_motion(Anim::INSTANT)
        .transition(Transition::asymmetric(enter, away).springs(springs(0.24, 0.16)))
        .on_hover_change(|s: &mut State, on, _: &mut Tx| s.sftp.tray.hovered = on)
        // Inside: a clip would cut off the shadow too
        .child(content.clip_rounded(R_LG - 1.0));
    // `.material`, and what it is when less transparency is asked for
    Some(if cx.system_reduced_transparency() {
        card.fill(t.bg_surface)
    } else {
        card.fill(t.bg_sidebar).backdrop_blur(BackdropBlur::new(20.0).saturate(1.8))
    })
}

fn head(s: &State) -> El {
    let t = s.theme();
    let all = &s.sessions.transfers;
    let collapsed = s.sftp.tray.collapsed;
    let state = if all.iter().any(|t| !t.over()) {
        spinner(t, true).key("busy")
    } else if all.iter().any(Transfer::failed) {
        lucide(&icons::CIRCLE_ALERT, 14.0, 1.75).color(t.danger).key("failed")
    } else {
        lucide(&icons::CHECK, 14.0, 2.0).color(t.success).key("complete")
    };
    let chevron = lucide(&icons::CHEVRON_DOWN, 14.0, 1.75)
        .color(t.text_3)
        .rotate(if collapsed { std::f32::consts::PI } else { 0.0 })
        .rotate_motion(Curve::tween(0.2, EASE_OUT))
        .animated_changes();
    let title = title(all);
    let toggle = row()
        .grow(1.0)
        .min_w(0.0)
        .h(32.0)
        .items_center()
        .gap(8.0)
        .px(8.0)
        .radius(R_MD)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_motion(HOVER, HOVER)
        .label(title.clone())
        .expanded(!collapsed)
        .on_press(|s: &mut State, tx: &mut Tx| {
            tx.animated();
            s.sftp.tray.collapsed = !s.sftp.tray.collapsed;
        })
        .focusable(true)
        .child(state)
        .child(
            text(title)
                .font(SM.w(600.0).tnum())
                .color(t.text_1)
                .live_region(LiveRegion::Polite)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(chevron);
    let mut b = row().w_full().items_center().gap(4.0).pl(4.0).py(4.0).pr(6.0).child(toggle);
    if !collapsed && all.iter().any(Transfer::over) {
        b = b.child(
            row()
                .key("clear")
                .px(9.0)
                .py(4.0)
                .radius(R_SM)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.bg_hover)
                .hover_group_pointer()
                .hover_motion(HOVER, HOVER)
                .label("Clear")
                .on_press(clear)
                .focusable(true)
                .child(text("Clear").font(XS.w(500.0)).ink((t.text_3, t.text_1))),
        );
    }
    b
}

/// `.bar`
fn bar(s: &State, height: f32, fill: El) -> El {
    el().w_full().h(height).clip_rounded(height / 2.0).fill(s.theme().bg_surface_3).child(fill.h_full().radius(height / 2.0))
}
/// `.bar-fill`: squeezed rather than narrower, as the ends show
fn fill(color: Color, part: f64) -> El {
    el().w_full()
        .fill(color)
        .origin(0.0, 0.5)
        .scale_xy(part as f32, 1.0)
        .scale_motion(Curve::tween(0.2, Easing::LINEAR))
        .animated_changes()
}

fn icon(x: &Transfer) -> &'static Lucide {
    if x.name.contains(" → ") {
        &icons::ARROW_LEFT_RIGHT
    } else if x.upload {
        &icons::ARROW_UP_FROM_LINE
    } else {
        &icons::ARROW_DOWN_TO_LINE
    }
}

fn line(s: &State, x: &Transfer, under: bool) -> El {
    let t = s.theme();
    let id = x.id;
    let (ground, ink) = if x.landed() {
        (t.success_bg, t.success)
    } else if x.failed() {
        (t.danger_bg, t.danger)
    } else {
        (t.accent_bg, t.accent)
    };
    let tile = row()
        .size(26.0, 26.0)
        .mt(1.0)
        .items_center()
        .justify_center()
        .radius(7.0)
        .fill(ground)
        .child(lucide(icon(x), 14.0, 1.75).color(ink));

    let name = pv(s, &x.name, SM.w(500.0), t.text_1).help(s.pv(&x.name)).grow(1.0);
    let mut top = row().w_full().items_baseline().gap(8.0).child(name);
    if !x.over() && x.size > 0 {
        let percent = format!("{}%", (x.part() * 100.0).round());
        top = top.child(text(percent).key("percent").font(XS.tnum()).color(t.text_2));
    }
    let mut main = col().grow(1.0).min_w(0.0).gap(4.0).child(top);
    let detail = s.sftp.tray.detail(x);
    let help = s.pv(&detail);
    if x.error.is_none() {
        let (color, part) = if x.done { (t.success, 1.0) } else { (t.accent, x.part()) };
        let fill = if x.done || x.size > 0 {
            fill(color, part).key("part")
        } else {
            let (w, slides) = (BAR * 0.32, Easing::cubic(0.77, 0.0, 0.175, 1.0));
            el().key("some").w(w).fill(color).looping(LoopSpec::slide(1.1, [-w, 0.0], [w * 3.2, 0.0]).easing(slides))
        };
        let label = s.pv(&format!("{} progress", x.name));
        let now = (part * 100.0).round();
        main = main.child(bar(s, 4.0, fill).key("bar").role("progressbar").label(label).range_value(now, 0.0, 100.0));
    }
    let font = XS.tnum();
    main = main.child(if x.failed() {
        pv_lines(s, &detail, font, t.danger).wrap_anywhere().selectable(true).key("failed").help(help)
    } else {
        let place = s.sftp.destinations.get(&id).filter(|_| x.error.is_none());
        let whole = place.map_or(detail.clone(), |place| format!("{detail} · {place}"));
        pv(s, &whole, font, t.text_3).key("detail").help(help)
    });

    let (word, over) = if x.over() { ("Dismiss", true) } else { ("Cancel", false) };
    let stop = btn_icon(t, &icons::X, 13.0, 1.75, s.pv(&format!("{word} {}", x.name)));
    let stop = stop.size(24.0, 24.0).help(word).on_press(move |s: &mut State, tx: &mut Tx| {
        if over {
            tx.animated();
            dismiss(s, id);
        } else {
            s.cancel_transfer(id);
        }
    });
    let b = row().key(format!("transfer-{id}")).w_full().items_start().gap(10.0).pt(9.0).pr(4.0).pb(8.0).pl(8.0);
    let b = if under { b.border_sides([1.0, 0.0, 0.0, 0.0], t.border).border_layout() } else { b };
    b.child(tile).child(main).child(stop)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{act, open};
    use super::*;
    use crate::testing::Ui;
    use liteterm_core::ssh::pool::TransferEvent;

    fn start(ui: &mut Ui, id: u32, name: &str, size: u64) {
        act(ui, |s, tx| {
            s.sftp.destinations.insert(id, "to web-01:deploy".into());
            s.track_transfer(Transfer { id, session: 7, upload: true, name: name.into(), size, ..Transfer::default() }, tx);
        });
    }
    fn event(transfer_id: u32, transferred: u64, size: u64) -> TransferEvent {
        TransferEvent {
            transfer_id,
            transferred,
            size,
            done: false,
            error: None,
            files_done: None,
            files_total: None,
            skipped: None,
        }
    }
    fn say(ui: &mut Ui, e: TransferEvent) {
        act(ui, |s, tx| s.transfer_progress(e, tx));
    }
    fn names(ui: &Ui) -> Vec<&str> {
        ui.s().sessions.transfers.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn a_transfer_is_followed_until_it_is_dismissed() {
        let mut ui = open();
        assert!(!ui.sees("Transfers"));
        start(&mut ui, 1, "a.iso", 2048);
        start(&mut ui, 2, "Projects", 0);
        assert!(ui.sees("Transferring 2 files · 0%") && ui.sees("0 B of 2.0 KB · to web-01:deploy"));
        say(&mut ui, event(1, 1024, 2048));
        say(&mut ui, TransferEvent { files_done: Some(0), files_total: Some(3), ..event(2, 0, 0) });
        assert!(ui.sees("Transferring 2 items · 50%") && ui.sees("3 files · Starting…") && ui.sees("Cancel Projects"));

        // Without its list it still says how far it is
        ui.click("Transferring 2 items · 50%");
        assert!(ui.sees("Transferring 2 items · 50%") && !ui.sees("Projects progress") && !ui.sees("Clear"));
        ui.click("Transferring 2 items · 50%");

        say(&mut ui, TransferEvent { error: Some("Disk full".into()), ..event(1, 1024, 2048) });
        assert!(ui.sees("Transferring 1 item") && ui.sees("Disk full") && !ui.sees("Disk full · to"));
        say(&mut ui, TransferEvent { error: Some("Cancelled".into()), ..event(2, 0, 0) });
        assert!(ui.sees("1 transfer failed"));
        ui.click("Dismiss a.iso");
        assert_eq!(names(&ui), ["Projects"]);
        assert!(ui.sees("All transfers complete"));
        ui.click("Clear");
        assert!(names(&ui).is_empty() && !ui.sees("Transfers"));
    }

    #[test]
    fn a_finished_one_goes_away_but_not_under_the_pointer() {
        let mut ui = open();
        for (id, name) in [(1, "a.txt"), (2, "b.txt")] {
            start(&mut ui, id, name, 1);
            say(&mut ui, TransferEvent { done: true, ..event(id, 1, 1) });
        }
        let visit = ui.s().sftp.tray.visit;
        let (x, y) = (1000.0, 650.0);
        ui.0.pointer_move(x, y);
        ui.settle();
        act(&mut ui, |s, tx| time_is_up(s, 1, visit, tx));
        assert_eq!(names(&ui), ["a.txt", "b.txt"]);
        ui.0.pointer_move(300.0, 650.0);
        ui.settle();
        act(&mut ui, |s, tx| time_is_up(s, 1, visit, tx));
        assert_eq!(names(&ui), ["b.txt"]);

        // The page was left and opened again meanwhile
        act(&mut ui, |s, tx| {
            s.open_view(View::Hosts);
            s.open_view(View::Sftp);
            time_is_up(s, 2, visit, tx);
        });
        assert_eq!(names(&ui), ["b.txt"]);

        // Dismissed under the pointer: the next one doesn't wait for it
        ui.click("Dismiss b.txt");
        assert!(names(&ui).is_empty() && !ui.s().sftp.tray.hovered);
    }

    #[test]
    fn the_speed_is_smoothed_and_tells_what_is_left() {
        let mut tray = Tray::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let of = |transferred| Transfer { id: 1, size: 100 << 20, transferred, ..Transfer::default() };
        tray.measure(&[of(0)], at(0));
        assert_eq!(tray.detail(&of(0)), "0 B of 100 MB");
        // Too soon to tell
        tray.measure(&[of(1 << 20)], at(100));
        assert_eq!(tray.detail(&of(1 << 20)), "1.0 MB of 100 MB");
        tray.measure(&[of(10 << 20)], at(1000));
        assert_eq!(tray.detail(&of(10 << 20)), "10 MB of 100 MB · 10 MB/s · 9s left");
        // A pause: 0.7 × 10 MB/s
        tray.measure(&[of(10 << 20)], at(2000));
        assert_eq!(tray.detail(&of(10 << 20)), "10 MB of 100 MB · 7.0 MB/s · 13s left");
        let slow = Transfer { size: 100 << 30, files_done: Some(1), files_total: Some(1), ..of(10 << 20) };
        assert_eq!(tray.detail(&slow), "10 MB of 100 GB · 1 of 1 file · 7.0 MB/s · 244 min left");
        tray.measure(&[], at(3000));
        assert!(tray.speeds.is_empty());
    }

    #[test]
    fn a_finished_one_says_what_was_copied() {
        let tray = Tray::default();
        let done = |size, files_total, skipped| Transfer { done: true, size, files_total, skipped, ..Transfer::default() };
        assert_eq!(tray.detail(&done(0, None, None)), "Done");
        assert_eq!(tray.detail(&done(1, None, None)), "Done");
        assert_eq!(tray.detail(&done(2355, None, None)), "2.3 KB · Done");
        assert_eq!(tray.detail(&done(0, Some(0), None)), "0 files · Done");
        assert_eq!(tray.detail(&done(2048, Some(12), Some(2))), "12 files · 2.0 KB · Done · 2 skipped");
    }
}
