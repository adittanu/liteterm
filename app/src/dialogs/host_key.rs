//! `HostKeyDialog`: a server's key is new, or not the one on file.

use crate::icons;
use crate::sessions::{Status, Tab};
use crate::state::State;
use crate::theme::{BASE, R_MD, SM, StyleExt};
use crate::ui::form::check;
use crate::ui::modal::Modal;
use crate::ui::{Btn, button, lucide};
use rune::{Align, Cx, El, Span, Tx, col, rich, row, text};

#[derive(Default)]
pub struct HostKey {
    /// Trust the key this once. Each question starts from remembering it.
    once: bool,
}

/// The session whose server waits for an answer
fn pending(s: &State) -> Option<&Tab> {
    s.sessions.tabs.iter().find(|t| t.status == Status::HostKey)
}

fn answer(accept: bool) -> impl Fn(&mut State, &mut Tx) {
    move |s, tx| {
        let Some(id) = pending(s).map(|t| t.id) else { return };
        tx.animated();
        let remember = !std::mem::take(&mut s.dialogs.host_key).once;
        s.answer_host_key(id, accept, remember);
        if !accept && let Some(tab) = s.sessions.tab_mut(id) {
            tab.status = Status::Closed;
            tab.error = Some("Host key rejected".into());
        }
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let tab = pending(s)?;
    let t = s.theme();
    let key = tab.host_key.as_ref();
    let address = key.map(|k| k.address.as_str()).filter(|a| !a.is_empty()).unwrap_or(&tab.address);
    let address = s.privacy.host_text(address);
    let blur = s.privacy.blur();

    let (before, after) =
        ("First connection to ", ". Verify the server's key fingerprint before trusting it.");
    let lead = if blur {
        // Word by word: only a whole text can be blurred
        let words = |part: &'static str| {
            part.split_inclusive(' ').map(|w| text(w.replace(' ', "\u{a0}")).font(BASE).color(t.text_2))
        };
        let address = text(address).font(BASE.w(500.0).mono()).color(t.text_1).blur(5.0);
        row().flex_wrap().justify_center().children(words(before)).child(address).children(words(after))
    } else {
        let at = before.len()..before.len() + address.len();
        let strong = Span::new(at.start, at.end).mono().weight(500.0).color(t.text_1);
        rich(format!("{before}{address}{after}"), vec![strong]).font(BASE).color(t.text_2).wrap().align(Align::Center)
    };
    let fingerprint = s.privacy.fingerprint(key.map_or("", |k| &k.fingerprint));
    let fingerprint = text(fingerprint).font(SM.mono()).color(t.text_1).wrap_anywhere();
    let fingerprint = if blur { fingerprint.blur(5.0) } else { fingerprint.selectable(true) };
    let fingerprint = row()
        .max_w_full()
        .px(14.0)
        .py(10.0)
        .radius(R_MD)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
        .child(fingerprint.shrink());
    let remember = check(t, !s.dialogs.host_key.once, "Remember this host").on_press(|s: &mut State, _: &mut Tx| {
        s.dialogs.host_key.once = !s.dialogs.host_key.once;
    });
    let body = col()
        .w_full()
        .items_center()
        .gap(12.0)
        // The icon stands on a line of text, with that line's room below it
        .child(lucide(&icons::SHIELD_ALERT, 26.0, 1.5).color(t.warning).mb(4.85))
        // 40ch
        .child(lead.max_w(40.0 * 8.2))
        .child(fingerprint)
        .child(remember)
        .child(
            row()
                .gap(8.0)
                .mt(8.0)
                .child(button(t, Btn::Ghost, None, "Reject").on_press(answer(false)))
                .child(button(t, Btn::Primary, None, "Trust & connect").on_press(answer(true))),
        );
    // Only its two buttons answer: Escape, the X and a click beside it don't
    Some(Modal::new("host-key", "Verify Host Key", 460.0).keep_open_outside().view(s, cx, |_, _| {}, body))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Key;

    fn asked() -> Ui {
        let (_, open) = crate::scenes::ALL.iter().find(|(name, _)| *name == "hostkey").expect("the scene");
        Ui::new(open)
    }

    #[test]
    fn only_its_buttons_answer() {
        let mut ui = asked();
        assert!(ui.sees("192.0.2.10:22") && ui.sees("SHA256:Zk3uQx7PbN0tVw9RrYc1LmA5sDf8GhJ2kXeTiOpUa4"));
        ui.key(Key::Escape);
        ui.click("Close dialog");
        assert_eq!(ui.s().sessions.tabs[0].status, Status::HostKey);
        ui.click("Remember this host");
        ui.click("Reject");
        let tab = &ui.s().sessions.tabs[0];
        assert_eq!((tab.status, tab.error.as_deref()), (Status::Closed, Some("Host key rejected")));
        // The next question remembers again
        assert!(!ui.s().dialogs.host_key.once);
    }

    #[test]
    fn trust_goes_on_connecting() {
        let mut ui = asked();
        ui.click("Trust & connect");
        assert_eq!(ui.s().sessions.tabs[0].status, Status::Connecting);
        assert!(!ui.sees("Verify Host Key"));
    }
}
