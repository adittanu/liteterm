//! Asks before something that can't be undone.

use crate::state::State;
use crate::theme::BASE;
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, button, pv_lines};
use rune::{Cx, El, Tx, col};

fn close(s: &mut State, _: &mut Tx) {
    s.ui.confirm = None;
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let c = s.ui.confirm.as_ref()?;
    let t = s.theme();
    let kind = if c.danger { Btn::Danger } else { Btn::Primary };
    let confirm = c.on_confirm.clone();
    let body = col().gap(16.0).child(pv_lines(s, &c.message, BASE, t.text_2)).child(actions([
        button(t, Btn::Ghost, None, "Cancel").on_press(close),
        button(t, kind, None, &*c.confirm_label).on_press(move |s: &mut State, tx: &mut Tx| {
            s.ui.confirm = None;
            confirm(s, tx);
        }),
    ]));
    Some(Modal::new("confirm", &*c.title, 400.0).view(s, cx, close, body))
}
