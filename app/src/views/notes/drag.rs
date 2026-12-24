//! Drag a note to another place, or onto the Archive.

use super::{GLIDE, archive, glide, in_gallery, key_of, matches, sectioned, sorted};
use crate::state::{State, ToastKind};
use crate::theme::{ElTheme, R_LG, R_MD};
use crate::ui::EASE_OUT;
use rune::el::{Drag, Phase};
use rune::{Anim, AnimExt, Curve, Easing, El, Tx};
use std::time::Duration;

/// All rows or cards; it moves with the scrolling
pub const ROWS: &str = "note-rows";
pub const ZONE: &str = "archive-zone";

/// A note the pointer is down on
pub struct Hold {
    id: i64,
    /// In the window
    pressed: [f32; 2],
    lifted: Option<Lifted>,
}

/// It moves with the pointer
#[derive(Default)]
struct Lifted {
    /// Where [`ROWS`] was in the window when the drag began
    origin: [f32; 2],
    /// Every note as it was then, in the order shown. Measuring once keeps those
    /// that make room from changing where the held one is over.
    cells: Vec<Cell>,
    by: [f32; 2],
    /// The note it is nearest to, and whether it goes behind that one
    over: Option<(i64, bool)>,
    archive: bool,
}

struct Cell {
    id: i64,
    /// In [`ROWS`]
    rect: [f32; 4],
}
impl Cell {
    fn center(&self) -> [f32; 2] {
        [self.rect[0] + self.rect[2] / 2.0, self.rect[1] + self.rect[3] / 2.0]
    }
}

/// A note dropped on the Archive fades into it before it goes
pub struct Flight {
    id: i64,
    from: [f32; 2],
}
const LANDED: u64 = 0x6e6f_7465;

impl Hold {
    pub fn is_lifted(&self) -> bool {
        self.lifted.is_some()
    }

    pub fn is_over_archive(&self) -> bool {
        self.lifted.as_ref().is_some_and(|l| l.archive)
    }

    /// The order the notes would have if this one were let go now, if that is another
    fn order(&self, s: &State) -> Option<Vec<i64>> {
        let lifted = self.lifted.as_ref().filter(|l| !l.archive)?;
        let (over, behind) = lifted.over.filter(|(over, _)| *over != self.id)?;
        // Pinned and other notes don't mix
        if s.data.note(self.id)?.pinned != s.data.note(over)?.pinned {
            return None;
        }
        let was: Vec<i64> = lifted.cells.iter().map(|c| c.id).collect();
        let now = placed(&was, self.id, over, behind)?;
        (now != was).then_some(now)
    }

    /// How far a note steps aside for the held one
    fn aside(&self, s: &State, id: i64) -> Option<(f32, f32)> {
        let place = self.order(s)?.iter().position(|n| *n == id)?;
        let cells = &self.lifted.as_ref()?.cells;
        let (from, to) = (cells.iter().find(|c| c.id == id)?, cells.get(place)?);
        Some((to.rect[0] - from.rect[0], to.rect[1] - from.rect[1]))
    }
}

/// `ids` with `id` just before or behind `other`
fn placed(ids: &[i64], id: i64, other: i64, behind: bool) -> Option<Vec<i64>> {
    let mut ids: Vec<i64> = ids.iter().copied().filter(|n| *n != id).collect();
    let at = ids.iter().position(|n| *n == other)?;
    ids.insert(at + usize::from(behind), id);
    Some(ids)
}

pub fn on_drag(s: &mut State, id: i64, d: &Drag, tx: &mut Tx) {
    let at = d.window_point();
    match d.phase {
        Phase::Down => s.notes.hold = Some(Hold { id, pressed: at, lifted: None }),
        Phase::Move => {
            let Some(hold) = &mut s.notes.hold else { return tx.live_only() };
            if hold.lifted.is_none() {
                // A few points of travel tell a drag from a click
                if (at[0] - hold.pressed[0]).hypot(at[1] - hold.pressed[1]) < 5.0 {
                    return tx.live_only();
                }
                if !sectioned(s) {
                    s.notes.hold = None;
                    tx.animated();
                    let why = if s.notes.archive {
                        "Open All Notes to drag notes"
                    } else {
                        "Clear the search or tag filter to drag notes"
                    };
                    return s.toast_with(ToastKind::Info, why, None, 4000);
                }
                lift(s, tx);
            }
            tx.animated();
            // The list may scroll under a hand that is still
            tx.drag_repeat_after(Duration::from_millis(16));
            tx.read_layout(ZONE, move |s: &mut State, zone, _| {
                if let Some(lifted) = lifted(s) {
                    lifted.archive = zone.is_some_and(|[x, y, w, h]| {
                        (x..=x + w).contains(&at[0]) && (y..=y + h).contains(&at[1])
                    });
                }
            });
            tx.read_layout(ROWS, move |s: &mut State, rows, _| {
                if let Some([x, y, ..]) = rows {
                    moved(s, [at[0] - x, at[1] - y]);
                }
            });
        }
        Phase::Up => dropped(s, d.cancelled(), tx),
    }
}

fn lifted(s: &mut State) -> Option<&mut Lifted> {
    s.notes.hold.as_mut()?.lifted.as_mut()
}

fn lift(s: &mut State, tx: &mut Tx) {
    let ids: Vec<i64> = matches(s).iter().map(|n| n.id).collect();
    if let Some(hold) = &mut s.notes.hold {
        hold.lifted = Some(Lifted::default());
    }
    tx.read_layout(ROWS, |s: &mut State, rows, _| {
        if let (Some(lifted), Some([x, y, ..])) = (lifted(s), rows) {
            lifted.origin = [x, y];
        }
    });
    for id in ids {
        tx.read_layout(key_of(id), move |s: &mut State, rect, _| {
            if let (Some(lifted), Some([x, y, w, h])) = (lifted(s), rect) {
                let [left, top] = lifted.origin;
                lifted.cells.push(Cell { id, rect: [x - left, y - top, w, h] });
            }
        });
    }
}

/// The pointer is here in [`ROWS`], which may have scrolled since the press
fn moved(s: &mut State, at: [f32; 2]) {
    let cards = in_gallery(s);
    let Some(Hold { id, pressed, lifted: Some(lifted) }) = &mut s.notes.hold else { return };
    lifted.by = [at[0] - (pressed[0] - lifted.origin[0]), at[1] - (pressed[1] - lifted.origin[1])];
    let Some(own) = lifted.cells.iter().find(|c| c.id == *id).map(Cell::center) else { return };
    let [x, y] = [own[0] + lifted.by[0], own[1] + lifted.by[1]];
    let far = |c: &Cell| (c.center()[0] - x).hypot(c.center()[1] - y);
    let nearest = lifted.cells.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    lifted.over = nearest.map(|c| {
        let [cx, cy] = c.center();
        (c.id, if cards { x > cx } else { y > cy })
    });
}

fn dropped(s: &mut State, cancelled: bool, tx: &mut Tx) {
    let Some(hold) = s.notes.hold.take() else { return };
    let order = hold.order(s);
    let Some(lifted) = hold.lifted else { return };
    glide(tx);
    if cancelled {
        return;
    }
    if lifted.archive {
        let id = hold.id;
        s.notes.flight = Some(Flight { id, from: lifted.by });
        tx.on_anim_complete(LANDED, move |s: &mut State, _, tx| {
            s.notes.flight = None;
            archive(s, id, true, tx);
        });
    } else if let Some(order) = order {
        keep(s, order);
    }
}

/// Saves the order of the listed notes, which is the one shown from now on.
/// Those in the Archive stay as they were, behind them.
fn keep(s: &mut State, mut order: Vec<i64>) {
    order.extend(sorted(s).iter().filter(|n| n.archived).map(|n| n.id));
    s.prefs.set("notes.sort", "manual");
    s.reorder_notes(order, |s, result, tx| {
        if let Err(e) = result {
            tx.animated();
            s.error(format!("Could not reorder notes: {e}"));
        }
    });
}

/// Alt with an arrow key: the way without a pointer
pub fn move_by(s: &mut State, id: i64, by: isize, tx: &mut Tx) {
    if !sectioned(s) {
        return;
    }
    let notes = matches(s);
    let Some(at) = notes.iter().position(|n| n.id == id) else { return };
    let Some(other) = at.checked_add_signed(by).and_then(|at| notes.get(at)) else { return };
    if other.pinned != notes[at].pinned {
        return;
    }
    let ids: Vec<i64> = notes.iter().map(|n| n.id).collect();
    if let Some(order) = placed(&ids, id, other.id, by > 0) {
        glide(tx);
        keep(s, order);
        tx.focus(key_of(id), true);
    }
}

/// How a note is drawn while one is dragged
pub struct Pose {
    pub el: El,
    pub above: bool,
    pub aside: (f32, f32),
    pub motion: Anim,
}

pub fn pose(s: &State, id: i64, el: El) -> Pose {
    let hold = s.notes.hold.as_ref().filter(|hold| hold.is_lifted());
    let by = hold.filter(|hold| hold.id == id).and_then(|hold| hold.lifted.as_ref()).map(|l| l.by);
    let el = if let Some(flight) = s.notes.flight.as_ref().filter(|f| f.id == id) {
        let fall = Curve::tween(0.2, EASE_OUT);
        el.offset(flight.from[0], flight.from[1] + 24.0)
            .offset_motion(fall.completion(LANDED))
            .scale(0.9)
            .scale_motion(fall)
            .opacity(0.0)
            .opacity_motion(fall)
    } else if let Some([x, y]) = by {
        let radius = if in_gallery(s) { R_LG } else { R_MD };
        el.offset(x, y)
            .offset_motion(Anim::INSTANT)
            .radius(radius)
            .scale(1.02)
            .scale_motion(Curve::tween(0.16, EASE_OUT))
            .elevation(s.theme().shadow_3)
            .shadow_outside()
    } else {
        el.offset_motion(GLIDE).scale_motion(GLIDE)
    };
    let step = Curve::tween(0.2, Easing::cubic(0.77, 0.0, 0.175, 1.0));
    Pose {
        el,
        above: by.is_some(),
        aside: hold.and_then(|hold| hold.aside(s, id)).unwrap_or_default(),
        motion: if hold.is_some() { step.into() } else { GLIDE.into() },
    }
}
