//! Past sessions.

use super::fetched::{self, Fetched};
use crate::icons;
use crate::logic::when::{clock, day_label, parse_sql_date, same_day};
use crate::logic::{matches_query, plural, plural_as};
use crate::sessions::{Connect, Status};
use crate::state::{State, View};
use crate::theme::{SM, StyleExt, Theme, XS, fade};
use crate::ui::avatar::planet;
use crate::ui::form::search_field;
use crate::ui::page::{self, ROW_TITLE};
use crate::ui::{Btn, InkExt, Tone, btn, button, lucide, pv_whole};
use liteterm_core::commands::hosts;
use liteterm_core::store::models::{Host, SessionLog};
use rune::{BackdropBlur, Cx, El, TextEdit, Tx, col, el, row, text};
use std::time::Duration;

const LIMIT: usize = 200;

#[derive(Default)]
pub struct Logs {
    pub sessions: Fetched<SessionLog>,
    query: TextEdit,
    /// Counts the session changes, so that only the last of a row reads again
    changes: u64,
}

pub fn entered(s: &mut State) {
    s.logs = Logs { changes: s.logs.changes, ..Logs::default() };
    refresh(s);
}

fn refresh(s: &mut State) {
    fetched::read(s, |s| &mut s.logs.sessions, |c| hosts::list_session_logs(&c.db, Some(LIMIT as i64)));
}

/// A session writes its row when it connects and closes it when it ends
pub fn sessions_changed(s: &mut State) {
    if s.ui.view != View::Logs {
        return;
    }
    s.logs.changes += 1;
    let change = s.logs.changes;
    s.be.after(Duration::from_millis(500), move |s, _| {
        if s.ui.view == View::Logs && s.logs.changes == change {
            refresh(s);
        }
    });
}

fn clear(s: &mut State) {
    let entries = plural_as(s.logs.sessions.rows.len(), "entry", "entries");
    s.confirm(
        "Clear all session history?",
        format!("{entries} will be deleted from this machine. Saved hosts are not affected."),
        "Clear history",
        true,
        |s, _| {
            s.db(|c| hosts::clear_session_logs(&c.db), |s, result, tx| {
                tx.animated();
                match result {
                    Ok(()) => {
                        refresh(s);
                        s.info("Session history cleared");
                    }
                    Err(e) => s.error(e),
                }
            });
        },
    );
}

// ---- days, newest first as the core returns them ----

struct Entry<'a> {
    log: &'a SessionLog,
    start: Option<i64>,
    /// None: still open, or it didn't close cleanly
    secs: Option<i64>,
}

struct Day<'a> {
    label: String,
    start: Option<i64>,
    entries: Vec<Entry<'a>>,
}

fn days<'a>(logs: &'a [SessionLog], query: &str, now: i64) -> Vec<Day<'a>> {
    let mut out: Vec<Day> = vec![];
    for log in logs.iter().filter(|l| matches_query(query, &[&l.label, &l.address, &l.username])) {
        let start = parse_sql_date(&log.started_at, false);
        let end = log.ended_at.as_deref().and_then(|e| parse_sql_date(e, false));
        let secs = start.zip(end).map(|(a, b)| ((b - a) as f64 / 1000.0).round().max(0.0) as i64);
        let entry = Entry { log, start, secs };
        let same = |d: &Day| match (d.start, start) {
            (Some(a), Some(b)) => same_day(a, b),
            (a, b) => a == b,
        };
        match out.last_mut().filter(|d| same(d)) {
            Some(day) => day.entries.push(entry),
            None => {
                let label = start.map_or("Unknown date".into(), |at| day_label(at, now));
                out.push(Day { label, start, entries: vec![entry] });
            }
        }
    }
    out
}

fn duration(secs: i64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

fn is_live(s: &State, log: &SessionLog) -> bool {
    log.ended_at.is_none()
        && log.host_id.is_some()
        && s.sessions.tabs.iter().any(|t| t.host_id == log.host_id && t.status == Status::Connected)
}

// ---- drawing ----

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = s.theme();
    let logs = &s.logs.sessions.rows;
    let query = &s.logs.query.text;
    let mut actions = vec![];
    if !logs.is_empty() {
        let ink = (t.text_2, t.danger);
        actions.push(
            btn(t, Btn::Ghost)
                .hover_fill(t.danger_bg)
                .label("Clear history")
                .on_press(|s: &mut State, _: &mut Tx| clear(s))
                .child(lucide(&icons::TRASH_2, 14.0, 1.5).ink(ink))
                .child(text("Clear history").font(crate::ui::BTN_FONT).ink(ink)),
        );
    }
    let sub = "Your SSH session history. Stored only on this machine.";
    let mut page = page::page().child(page::header(t, "Logs", logs.len(), Some(sub), actions));
    if !logs.is_empty() {
        let search = search_field(
            s,
            "logs-search",
            &s.logs.query,
            "Search host, address or user",
            "Search session history",
            |s| &mut s.logs.query,
        );
        page = page.child(page::toolbar(vec![search.w(320.0).shrink()]));
    }
    let days = days(logs, query, s.now());
    let solid = cx.system_reduced_transparency();
    let content = if let Some(e) = s.logs.sessions.stand_in(t, "Couldn’t read session history", refresh) {
        e
    } else if logs.is_empty() {
        let hosts = button(t, Btn::Secondary, None, "Go to Hosts")
            .on_press(|s: &mut State, _: &mut Tx| s.open_view(View::Hosts));
        page::empty_hero(
            t,
            &icons::CLOCK,
            "No sessions yet",
            "Every SSH connection you open shows up here with when it started and how long it lasted.",
            vec![hosts],
        )
    } else if days.is_empty() {
        page::no_results(t, format!("No sessions match “{}”", query.trim()))
    } else {
        let mut list = col().children(days.iter().enumerate().map(|(i, d)| {
            let section = col().w_full().child(day_header(t, d, solid)).child(page::inset_list(
                t,
                58.0,
                d.entries.iter().map(|e| entry_row(s, t, e)),
            ));
            if i > 0 { section.mt(16.0) } else { section }
        }));
        if logs.len() >= LIMIT {
            list = list.child(page::list_foot(t, format!("Showing the latest {LIMIT} sessions")));
        }
        list
    };
    page.child(page::page_scroll(t, "logs-scroll", content))
}

/// Stays at the top while its day scrolls under it
fn day_header(t: &Theme, d: &Day, solid: bool) -> El {
    let total: i64 = d.entries.iter().filter_map(|e| e.secs).sum();
    let mut meta = plural(d.entries.len(), "session");
    if total > 0 {
        meta.push_str(&format!(" · {}", duration(total)));
    }
    let head = if solid {
        row().fill(t.bg)
    } else {
        row().fill(fade(t.bg, 0.82)).backdrop_blur(BackdropBlur::new(12.0).saturate(1.6))
    };
    head.mx(-24.0)
        .items_baseline()
        .gap(8.0)
        .pt(8.0)
        .pb(6.0)
        .pl(28.0)
        .pr(24.0)
        .sticky_top(0.0)
        .child(text(d.label.clone()).font(SM.w(600.0).lh(13.8).tracking(-0.24)).color(t.text_2))
        .child(text(meta).font(XS.lh(12.65).tracking(-0.24)).color(t.text_4))
}

fn entry_row(s: &State, t: &Theme, e: &Entry) -> El {
    let log = e.log;
    let host: Option<&Host> = log.host_id.and_then(|id| s.data.host(id));
    let live = is_live(s, log);
    let label = s.privacy.host_text(&log.label);
    let row_key = format!("log-{}", log.id);

    let lead = match host {
        Some(h) => planet(s, h, 32.0),
        None => page::row_tile(t, Tone::Neutral, &icons::SERVER, 15.0, 1.5).help("Host no longer saved"),
    };
    let mono = XS.mono();
    let (username, address) = (s.pv(&log.username), s.privacy.host_text(&log.address));
    let login = if s.privacy.blur() {
        row()
            .min_w(0.0)
            .child(pv_whole(s, &username, mono, t.text_3))
            .child(text("@").font(mono).color(t.text_3))
            .child(pv_whole(s, &address, mono, t.text_3))
    } else {
        pv_whole(s, &format!("{username}@{address}"), mono, t.text_3)
    };

    let mut when = col().min_w(72.0).items_end().gap(2.0).child(
        text(e.start.map_or("—".into(), clock)).font(SM.tnum()).color(t.text_2),
    );
    when = when.child(if live {
        let (bg, fg) = Tone::Success.colors(t);
        row()
            .items_center()
            .gap(5.0)
            .px(7.0)
            .radius(999.0)
            .fill(bg)
            .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
            .child(text("Connected").font(XS.w(500.0).leading(1.5)).color(fg))
    } else {
        match e.secs {
            Some(secs) => text(duration(secs)).font(XS.tnum()).color(t.text_4),
            None => text("—").font(XS.tnum()).color(t.text_4).help("This session didn’t close cleanly"),
        }
    });

    let mut b = page::knows_focus(page::list_row(t), row_key.clone())
        .child(lead)
        .child(page::row_main(row().min_w(0.0).child(pv_whole(s, &label, ROW_TITLE, t.text_1)), login));
    if let Some(id) = host.filter(|_| !live).map(|h| h.id) {
        let ink = Btn::Ghost.ink(t);
        let connect = btn(t, Btn::Ghost)
            .px(9.0)
            .py(4.0)
            .gap(5.0)
            .label(format!("Connect to {label}"))
            .on_press(move |s: &mut State, _: &mut Tx| s.connect(id, None, Connect::default()))
            .child(lucide(&icons::PLUG, 13.0, 1.5).ink(ink))
            .child(text("Connect").font(SM.w(500.0)).ink(ink));
        b = b.child(page::stay_with_focus(s, page::row_actions([connect]), &row_key));
    }
    b.child(when)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::testing::Ui;

    fn page() -> Ui {
        Ui::new(|s| {
            s.open_view(View::Logs);
            s.logs.sessions.arrived(Ok(fixtures::command("list_session_logs")));
        })
    }

    #[test]
    fn durations() {
        assert_eq!([45, 90, 3600, 7325].map(duration), ["45s", "1m 30s", "1h 0m", "2h 2m"]);
    }

    #[test]
    fn sessions_are_grouped_by_day_and_filtered() {
        let mut ui = page();
        assert!(ui.sees("Yesterday") && ui.sees("2 sessions · 1h 0m"));
        ui.click("Search session history");
        ui.type_text("db.example");
        assert!(ui.sees("db-primary") && !ui.sees("Yesterday"));
        ui.type_text("x");
        assert!(ui.sees("No sessions match “db.examplex”"));
    }

    #[test]
    fn only_saved_hosts_can_be_connected_to_again() {
        let ui = page();
        assert!(ui.sees("Connect to web-02") && !ui.sees("Connect to old-server"));
    }

    #[test]
    fn clearing_asks_first() {
        let mut ui = page();
        ui.click("Clear history");
        assert!(ui.sees("5 entries will be deleted from this machine."));
        ui.click("Cancel");
        assert!(ui.sees("web-02"));
    }
}
