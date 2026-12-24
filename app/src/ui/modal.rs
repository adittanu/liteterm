//! `BaseModal`: a centred dialog with a title and a close button.

use super::{btn_icon, pv, scroll};
use crate::icons;
use crate::state::State;
use crate::theme::{ElTheme, R_LG, heading};
use rune::{Color, Cx, DragAutoScroll, El, Spring, SpringPair, Transition, Tx, col, el, row};

pub struct Modal {
    pub key: &'static str,
    pub title: String,
    pub width: f32,
    /// A click beside it closes it
    pub close_outside: bool,
    /// The content brings its own padding and scrolling
    pub flush: bool,
    /// The content scrolls while a pointer that is held down leaves it
    pub drag_scroll: bool,
}
impl Modal {
    pub fn new(key: &'static str, title: impl Into<String>, width: f32) -> Modal {
        Modal { key, title: title.into(), width, close_outside: true, flush: false, drag_scroll: false }
    }
    pub fn keep_open_outside(mut self) -> Modal {
        self.close_outside = false;
        self
    }
    pub fn flush(mut self) -> Modal {
        self.flush = true;
        self
    }
    pub fn drag_scroll(mut self, on: bool) -> Modal {
        self.drag_scroll = on;
        self
    }

    /// `close` runs for Escape, the X and a click beside the dialog
    pub fn view(
        self,
        s: &State,
        cx: &mut Cx<State>,
        close: impl Fn(&mut State, &mut Tx) + Clone + 'static,
        body: El,
    ) -> El {
        let t = s.theme();
        let (w, h) = cx.window_size();
        let shut = close.clone();
        let header = row()
            .items_center()
            .justify_between()
            .gap(12.0)
            .w_full()
            .px(24.0)
            .pt(16.0)
            .pb(12.0)
            .child(pv(s, &self.title, heading(17.0, 600.0), t.text_1))
            .child(btn_icon(t, &icons::X, 15.0, 1.5, "Close dialog").on_press(move |s: &mut State, tx: &mut Tx| shut(s, tx)));
        let body = if self.flush {
            col().w_full().shrink().min_h(0.0).clip_soft(0.0).child(body.w_full())
        } else {
            let mut content = col().w_full().shrink().px(24.0).pb(24.0).child(body.w_full());
            if self.drag_scroll {
                content = content.scroll_drag_auto_scroll(DragAutoScroll::default().on_pointer_drag(true));
            }
            scroll(t, &format!("{}-body", self.key), content)
        };
        let dialog = col()
            .key(self.key)
            .w(self.width.min(w - 48.0))
            .max_h(h - 64.0)
            .radius(R_LG)
            .fill(t.bg_surface)
            .elevation(t.shadow_3)
            .role("dialog")
            .label(s.pv(&self.title))
            .instant_changes()
            .modal_tx(self.close_outside, move |s: &mut State, tx: &mut Tx| {
                tx.animated();
                close(s, tx);
            })
            // Where the keyboard is while nothing in the dialog has it: at first
            // without an `autofocus` field, after a click beside the fields, or
            // when the field that had it goes. Rune picks the first stop, which
            // would be the X, for Enter to close the dialog.
            .child(
                el().pin(Some(0.0), Some(0.0), None, None)
                    .size(1.0, 1.0)
                    .focusable(true)
                    .focus_ring(0.0, 0.0, Color::TRANSPARENT),
            )
            .child(header)
            .child(body);
        row()
            .key(format!("{}-place", self.key))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .items_center()
            .justify_center()
            // The dialog comes with motion; what changes in it, and its size, does not
            .animated_changes()
            .transition(
                Transition::scale(0.95)
                    .combined(Transition::offset(0.0, 4.0))
                    .combined(Transition::opacity())
                    .springs(SpringPair::new(Spring::new(0.28, 0.0), Spring::NONE)),
            )
            .child(dialog)
    }
}

/// `.confirm-actions`: buttons at the right end
pub fn actions(buttons: impl IntoIterator<Item = El>) -> El {
    row().w_full().justify_end().gap(8.0).children(buttons)
}
