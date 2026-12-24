//! The controls every view shares, one function each. The names in backticks
//! are the classes of the web interface they were drawn after.

pub mod avatar;
pub mod form;
pub mod menu;
pub mod modal;
pub mod page;
pub mod select;
pub mod text;

use crate::icons::{Logo, Lucide};
use crate::theme::{ElTheme, Layer, R_MD, R_SM, StyleExt, Theme, XS};
use rune::{Color, Cursor, Curve, Easing, El, Icon, LoopSpec, ScrollSpec, Spring, SpringPair, TextStyle, col, el, icon, row};
use rune_kit_core::{ScrollBar, ScrollBarStyle};
use std::cell::RefCell;
use std::collections::HashMap;

pub use text::{Part, break_all, pv, pv_lines, pv_rich, pv_select, pv_whole, pv_whole_then};

// ---- motion ----

/// `--dur-hover ease`
pub const HOVER: Curve = Curve::tween(0.15, Easing::EASE);
/// `--dur-press ease-out`
pub const PRESS: Curve = Curve::tween(0.1, Easing::cubic(0.0, 0.0, 0.58, 1.0));
/// `--ease-out`
pub const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);

/// Enter and exit times for something that appears
pub fn springs(enter: f32, exit: f32) -> SpringPair {
    SpringPair::new(Spring::new(enter, 0.0), Spring::new(exit, 0.0))
}

// ---- colour that follows the hovered control ----

/// A text or icon colour, and what it turns to while its control is hovered
#[derive(Clone, Copy)]
pub struct Ink {
    pub rest: Color,
    pub hover: Option<Color>,
}
impl From<Color> for Ink {
    fn from(rest: Color) -> Ink {
        Ink { rest, hover: None }
    }
}
impl From<(Color, Color)> for Ink {
    fn from((rest, hover): (Color, Color)) -> Ink {
        Ink { rest, hover: Some(hover) }
    }
}
pub trait InkExt {
    fn ink(self, ink: impl Into<Ink>) -> El;
}
impl InkExt for El {
    fn ink(self, ink: impl Into<Ink>) -> El {
        let Ink { rest, hover } = ink.into();
        let el = self.color(rest);
        match hover {
            Some(h) => el.group_color(h),
            None => el,
        }
    }
}

// ---- icons ----

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Each icon and stroke width becomes one static drawing, kept for good:
/// there are a few hundred at most
fn drawing(name: String, body: impl FnOnce() -> String) -> &'static Icon {
    thread_local!(static MADE: RefCell<HashMap<String, &'static Icon>> = RefCell::default());
    MADE.with_borrow_mut(|made| {
        if let Some(i) = made.get(&name) {
            return *i;
        }
        let i: &'static Icon =
            Box::leak(Box::new(Icon { name: leak(name.clone()), view: 24.0, body: leak(body()) }));
        made.insert(name, i);
        i
    })
}

/// A Lucide icon, `size` points square with lines `stroke` (of 24) wide
pub fn lucide(i: &'static Lucide, size: f32, stroke: f32) -> El {
    let drawn = drawing(format!("{}@{stroke}", i.0), || {
        format!(
            r#"<g fill="none" stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{}</g>"#,
            i.1
        )
    });
    icon(drawn, size)
}

/// A filled logo
pub fn logo(l: &'static Logo, size: f32) -> El {
    icon(drawing(format!("si-{}", l.0), || format!(r#"<path fill="currentColor" d="{}"/>"#, l.1)), size)
}

/// The mark of the herdr multiplexer
pub fn herdr_logo(size: f32) -> El {
    let l = &crate::icons::HERDR;
    let body = || format!(r#"<path fill="currentColor" transform="translate(0 24) scale(.0046875 -.0046875)" d="{}"/>"#, l.1);
    icon(drawing(l.0.into(), body), size)
}

/// `.spinner`: 14 points, 10 when `small`
pub fn spinner(t: &Theme, small: bool) -> El {
    let (size, width) = if small { (10.0, 1.5) } else { (14.0, 2.0) };
    let ring = el().size(size, size).radius(size / 2.0).border(width, t.border_strong);
    let arc = icon(
        drawing(format!("spinner@{size}"), || {
            // A quarter of the ring, centred on the top, as `border-top-color` draws
            let r = 12.0 - width * 12.0 / size;
            let (w, r) = (width * 24.0 / size, r);
            let d = r * std::f32::consts::FRAC_1_SQRT_2;
            format!(
                r#"<path fill="none" stroke="currentColor" stroke-width="{w}" d="M{} {}A{r} {r} 0 0 1 {} {}"/>"#,
                12.0 - d, 12.0 - d, 12.0 + d, 12.0 - d
            )
        }),
        size,
    )
    .color(t.text_2)
    .pin(Some(0.0), Some(0.0), None, None);
    ring.child(arc).looping(LoopSpec::rotation(0.7).essential(true))
}

// ---- buttons ----

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Secondary,
    Ghost,
    Danger,
}
impl Btn {
    pub fn ink(self, t: &Theme) -> Ink {
        match self {
            Btn::Primary => t.accent_text.into(),
            Btn::Secondary => t.text_1.into(),
            Btn::Ghost => (t.text_2, t.text_1).into(),
            Btn::Danger => t.danger.into(),
        }
    }
}

/// A `.btn` to put children in. Give them [`Btn::ink`].
pub fn btn(t: &Theme, kind: Btn) -> El {
    let b = row()
        .items_center()
        .justify_center()
        .gap(6.0)
        .px(14.0)
        .py(7.0)
        .radius(R_MD)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.96)
        .press_motion(PRESS, PRESS)
        .role("button")
        .focusable(true);
    match kind {
        Btn::Primary => {
            b.fill(t.accent).hover_fill(t.accent_hover).press_fill(t.accent_down).elevation(t.shadow_1)
        }
        Btn::Secondary => {
            b.fill(t.bg_surface_2).hover_fill(t.bg_surface_3).border(1.0, t.border).border_layout()
        }
        Btn::Ghost => b.fill(Color::TRANSPARENT).hover_fill(t.bg_hover),
        Btn::Danger => {
            let hover = crate::theme::mix(t.danger_bg, t.danger, 0.55 / 0.69);
            b.fill(t.danger_bg).hover_fill(Color { a: hover.a * 0.69, ..hover })
        }
    }
}

pub const BTN_FONT: TextStyle = crate::theme::type_(13.0, 500.0);

/// A `.btn` with an icon (its size and stroke) and a label
pub fn button(t: &Theme, kind: Btn, lead: Option<(&'static Lucide, f32, f32)>, label: impl Into<String>) -> El {
    let label = label.into();
    let mut b = btn(t, kind).label(label.clone());
    if let Some((i, size, stroke)) = lead {
        b = b.child(lucide(i, size, stroke).ink(kind.ink(t)));
    }
    b.child(rune::text(label).font(BTN_FONT).ink(kind.ink(t)))
}

/// `.btn:disabled` when `off`. The pointer goes through it: no hover, no tooltip.
pub fn enabled(b: El, on: bool) -> El {
    if on { b } else { b.disabled(true).inert().opacity(0.45) }
}

/// `.btn-icon`: 28 points square
pub fn btn_icon(t: &Theme, i: &'static Lucide, size: f32, stroke: f32, label: impl Into<String>) -> El {
    icon_button(t, i, size, stroke, label, (t.text_3, t.text_1).into(), t.bg_hover)
}
/// `.btn-icon.danger`
pub fn btn_icon_danger(t: &Theme, i: &'static Lucide, size: f32, stroke: f32, label: impl Into<String>) -> El {
    icon_button(t, i, size, stroke, label, (t.text_3, t.danger).into(), t.danger_bg)
}
pub fn icon_button(
    t: &Theme,
    i: &'static Lucide,
    size: f32,
    stroke: f32,
    label: impl Into<String>,
    ink: Ink,
    hover: Color,
) -> El {
    let _ = t;
    row()
        .size(28.0, 28.0)
        .items_center()
        .justify_center()
        .radius(R_SM)
        .fill(Color::TRANSPARENT)
        .hover_fill(hover)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.96)
        .press_motion(PRESS, PRESS)
        .role("button")
        .label(label)
        .focusable(true)
        .child(lucide(i, size, stroke).ink(ink))
}

// ---- small parts ----

/// `kbd`: a key, in mono on a raised chip
pub fn kbd(t: &Theme, label: impl Into<String>) -> El {
    row()
        .px(6.0)
        .py(3.0)
        .radius(5.0)
        .fill(t.bg_surface_2)
        .border(1.0, t.border)
        .border_layout()
        .child(rune::text(label.into()).font(TextStyle::new(10.5, 400.0).lh(10.5).mono()).color(t.text_3))
}

/// A shadow under a surface that clips its content: its own would be cut off
/// with it. As in CSS there is none beneath the surface, which may let it
/// through
pub fn shadowed(radius: f32, shadow: &[Layer], surface: El) -> El {
    col().w_full().radius(radius).elevation(shadow).shadow_outside().child(surface)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    /// No background: just quiet text
    Quiet,
}
impl Tone {
    pub fn colors(self, t: &Theme) -> (Color, Color) {
        match self {
            Tone::Neutral => (t.bg_surface_3, t.text_2),
            Tone::Accent => (t.accent_bg, t.accent),
            Tone::Success => (t.success_bg, t.success),
            Tone::Warning => (t.warning_bg, t.warning),
            Tone::Quiet => (Color::TRANSPARENT, t.text_4),
        }
    }
}

/// A word that acts like a link: underlined under the pointer
pub fn link(t: &Theme, label: impl Into<String>, font: TextStyle) -> El {
    let label = label.into();
    row()
        .hover_group_pointer()
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .child(rune::text(label).font(font).color(t.accent))
        .child(el().pin(Some(0.0), None, Some(0.0), Some(1.0)).h(1.0).fill(Color::TRANSPARENT).hover_fill(t.accent))
}

/// `.chip`
pub fn chip(t: &Theme, tone: Tone, label: impl Into<String>) -> El {
    let (bg, fg) = tone.colors(t);
    row()
        .items_center()
        .gap(4.0)
        .px(if tone == Tone::Quiet { 0.0 } else { 7.0 })
        .py(1.0)
        .radius(999.0)
        .fill(bg)
        .child(rune::text(label.into()).font(XS.w(500.0).leading(1.5)).color(fg))
}

/// `.badge`
pub fn badge(t: &Theme, tone: Tone, label: impl Into<String>) -> El {
    let (bg, fg) = tone.colors(t);
    row()
        .items_center()
        .gap(4.0)
        .px(8.0)
        .py(2.0)
        .radius(999.0)
        .fill(bg)
        .child(rune::text(label.into()).font(XS.w(500.0).leading(1.4)).color(fg))
}

/// `.switch`. Give it an `on_press`.
pub fn switch(t: &Theme, on: bool) -> El {
    let track = row()
        .size(34.0, 20.0)
        .radius(10.0)
        .role("switch")
        .focusable(true)
        .fill(if on { t.success } else { t.bg_surface_3 })
        .press_group()
        .animated_changes()
        .motion(Spring::new(0.2, 0.0));
    let track = if on { track } else { track.border(1.0, t.border) };
    // Pressed, it stretches towards where it will go
    let thumb = el()
        .origin(if on { 1.0 } else { 0.0 }, 0.5)
        .group_press_scale_xy(19.0 / 16.0, 1.0)
        .press_motion(PRESS, PRESS)
        .size(16.0, 16.0)
        .radius(8.0)
        .fill(rune::oklch(0.98, 0.0, 0.0))
        .shadow(1.0, 2.0, Color::BLACK.alpha(0.3))
        .absolute(if on { 16.0 } else { 2.0 }, 2.0);
    track.child(thumb)
}

// ---- scrolling ----

/// A vertical scroll area with the UI's quiet scroll bar. `key` names it for
/// `tx.scroll_to` and keeps its position.
pub fn scroll(t: &Theme, key: &str, content: El) -> El {
    scroll_with(t, key, content, ScrollSpec::default())
}
pub fn scroll_with(t: &Theme, key: &str, content: El, spec: ScrollSpec) -> El {
    content.key(key.to_string()).scroll(spec).scroll_bar_styled(scroll_bars(t))
}

/// `::-webkit-scrollbar`: a 4 point thumb in a 10 point track
pub fn scroll_bars(t: &Theme) -> ScrollBarStyle {
    ScrollBarStyle::native(t.border_strong, t.text_4).inside().always_visible().webkit_parts(10.0, 3.0, 0.0)
}

/// A hairline across
pub fn hairline(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.border)
}

/// The pointer that says a thing can be pressed
pub const HAND: Cursor = Cursor::Pointer;
