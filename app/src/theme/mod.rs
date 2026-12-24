//! Design tokens: colours, type, spacing, corners and shadows.

pub mod data;

pub use data::{Colors, Layer, META, TerminalColors, ThemeMeta};

use data::{RawTheme, THEMES};
use rune::color::srgb_decode;
use rune::{Color, El, Shadow, TextStyle};
use std::sync::OnceLock;

pub struct Theme {
    pub id: &'static str,
    pub dark: bool,
    pub c: Colors,
    pub shadow_1: &'static [Layer],
    pub shadow_2: &'static [Layer],
    pub shadow_3: &'static [Layer],
    pub shadow_pop: &'static [Layer],
    pub terminal: TerminalColors,
}

impl std::ops::Deref for Theme {
    type Target = Colors;
    fn deref(&self) -> &Colors {
        &self.c
    }
}

/// sRGB channels as CSS computes them. Some oklch values fall just outside
/// sRGB; a browser clips them, so this does too.
pub fn from_srgb([r, g, b, a]: [f32; 4]) -> Color {
    let ch = |v: f32| srgb_decode(v.clamp(0.0, 1.0));
    Color { r: ch(r), g: ch(g), b: ch(b), a }
}

fn build(raw: &'static RawTheme) -> Theme {
    Theme {
        id: raw.id,
        dark: raw.dark,
        c: raw.colors(),
        shadow_1: raw.shadow_1,
        shadow_2: raw.shadow_2,
        shadow_3: raw.shadow_3,
        shadow_pop: raw.shadow_pop,
        terminal: raw.terminal,
    }
}

fn all() -> &'static [Theme] {
    static ALL: OnceLock<Vec<Theme>> = OnceLock::new();
    ALL.get_or_init(|| THEMES.iter().map(build).collect())
}

/// The theme with this id; an id from a newer version falls back to dark
pub fn by_id(id: &str) -> &'static Theme {
    all().iter().find(|t| t.id == id).unwrap_or(&all()[0])
}

/// CSS `color-mix(in oklch, a p%, b)`
pub fn mix(a: Color, b: Color, p: f32) -> Color {
    let (pa, pb) = (p * a.a, (1.0 - p) * b.a);
    let alpha = pa + pb;
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let polar = |c: Color| {
        let [l, x, y, _] = c.to_oklab();
        (l, x.hypot(y), y.atan2(x))
    };
    let ((l1, c1, h1), (l2, c2, h2)) = (polar(a), polar(b));
    // A grey has no hue of its own, and a fully transparent colour none at all
    let (h1, h2) = match (c1 < 4e-3 || a.a == 0.0, c2 < 4e-3 || b.a == 0.0) {
        (true, true) => (0.0, 0.0),
        (true, false) => (h2, h2),
        (false, true) => (h1, h1),
        _ => (h1, h2),
    };
    let mut dh = h2 - h1;
    if dh > std::f32::consts::PI {
        dh -= std::f32::consts::TAU;
    } else if dh < -std::f32::consts::PI {
        dh += std::f32::consts::TAU;
    }
    let (wa, wb) = (pa / alpha, pb / alpha);
    let (l, c, h) = (l1 * wa + l2 * wb, c1 * wa + c2 * wb, h1 + dh * (1.0 - p));
    Color::from_oklab([l, c * h.cos(), c * h.sin(), alpha])
}

/// CSS `color-mix(in oklch, c p%, transparent)`
pub fn fade(c: Color, p: f32) -> Color {
    c.alpha(c.a * p)
}

// ---- type ----

/// A size and weight at the body line height (1.45)
pub const fn type_(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(size * 1.45)
}
/// A heading: tight leading and tracking
pub const fn heading(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(size * 1.15).tracking(size * -0.02)
}

/// 11 px: labels, badges
pub const XS: TextStyle = type_(11.0, 400.0);
/// 12 px: secondary UI
pub const SM: TextStyle = type_(12.0, 400.0);
/// 13 px: primary UI
pub const BASE: TextStyle = type_(13.0, 400.0);
/// 14 px: inputs, emphasis
pub const MD: TextStyle = type_(14.0, 400.0);

pub trait StyleExt {
    fn w(self, weight: f32) -> TextStyle;
    /// The line height as a multiple of the size, as CSS gives it
    fn leading(self, k: f32) -> TextStyle;
    fn tnum(self) -> TextStyle;
}
impl StyleExt for TextStyle {
    fn w(self, weight: f32) -> TextStyle {
        TextStyle { weight, ..self }
    }
    fn leading(self, k: f32) -> TextStyle {
        self.lh(self.size * k)
    }
    fn tnum(self) -> TextStyle {
        self.features("'tnum' 1")
    }
}

// ---- layout ----

pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 24.0;
pub const S6: f32 = 32.0;
pub const S7: f32 = 48.0;

pub const R_SM: f32 = 6.0;
pub const R_MD: f32 = 8.0;
pub const R_LG: f32 = 12.0;

pub const RAIL: f32 = 208.0;
pub const RAIL_COLLAPSED: f32 = 48.0;
pub const TOPBAR: f32 = 40.0;

pub trait ElTheme {
    /// Every layer of a CSS `box-shadow` token
    fn elevation(self, layers: &[Layer]) -> El;
}
impl ElTheme for El {
    fn elevation(self, layers: &[Layer]) -> El {
        layers.iter().fold(self, |el, l| {
            el.box_shadow(Shadow {
                x: l.x,
                y: l.y,
                blur: l.blur,
                spread: l.spread,
                color: from_srgb(l.color),
                inset: l.inset,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_a_colour_with_itself_keeps_it() {
        let a = Color::srgb(0x3b95f0);
        let m = mix(a, a, 0.35);
        for (x, y) in [(a.r, m.r), (a.g, m.g), (a.b, m.b), (a.a, m.a)] {
            assert!((x - y).abs() < 1e-3, "{a:?} {m:?}");
        }
    }

    #[test]
    fn every_theme_the_settings_offer_exists() {
        for m in META.iter().filter(|m| m.id != "system") {
            assert_eq!(by_id(m.id).id, m.id);
        }
    }
}
