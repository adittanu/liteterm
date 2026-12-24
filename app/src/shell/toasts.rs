//! Short messages, bottom right.

use crate::icons;
use crate::state::{State, ToastKind};
use crate::theme::{ElTheme, R_LG, SM, StyleExt, XS};
use crate::ui::{HOVER, InkExt, PRESS, btn_icon, lucide, pv_lines, springs};
use rune::{Color, Cx, El, Transition, Tx, col, row, text};

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = s.theme();
    let toasts = s.ui.toasts.iter().map(|toast| {
        let id = toast.id;
        let (icon, color) = match toast.kind {
            ToastKind::Success => (&icons::CHECK_CIRCLE_2, t.success),
            ToastKind::Error => (&icons::ALERT_CIRCLE, t.danger),
            ToastKind::Info => (&icons::INFO, t.accent),
        };
        let b = row()
            .key(format!("toast-{id}"))
            .items_center()
            .justify_between()
            .gap(9.0)
            .pl(12.0)
            .pr(10.0)
            .py(9.0)
            .min_w(260.0)
            .max_w(380.0)
            .radius(R_LG)
            .fill(t.bg_surface)
            .elevation(t.shadow_pop)
            .role("status")
            .transition(
                Transition::asymmetric(Transition::offset(0.0, 10.0), Transition::offset(0.0, 6.0))
                    .combined(Transition::opacity())
                    .springs(springs(0.24, 0.14)),
            )
            // The message is as wide as its words, up to the toast's own limit
            .child(
                row()
                    .shrink()
                    .items_center()
                    .gap(9.0)
                    .child(lucide(icon, 15.0, 1.5).color(color))
                    .child(pv_lines(s, &toast.message, SM.leading(1.35), t.text_1).shrink()),
            );
        let mut buttons = row().items_center().gap(9.0);
        if let Some((label, act)) = &toast.action {
            let act = act.clone();
            buttons = buttons.child(
                row()
                    .items_center()
                    .px(8.0)
                    .py(3.0)
                    .radius(8.0)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(t.bg_hover)
                    .hover_group_pointer()
                    .hover_motion(HOVER, HOVER)
                    .press_scale(0.96)
                    .press_motion(PRESS, PRESS)
                    .role("button")
                    .label(label.clone())
                    .focusable(true)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        act(s, tx);
                        s.dismiss_toast(id);
                    })
                    .child(text(label.clone()).font(XS.w(500.0)).ink((t.accent, t.text_1))),
            );
        }
        let close = btn_icon(t, &icons::X, 12.0, 1.5, "Dismiss")
            .size(22.0, 22.0)
            .on_press(move |s: &mut State, _: &mut Tx| s.dismiss_toast(id));
        b.child(buttons.child(close))
    });
    col()
        .key("toasts")
        .pin(None, None, Some(16.0), Some(16.0))
        .items_end()
        .gap(8.0)
        .animated_changes()
        .modal_exempt(true)
        .children(toasts)
}
