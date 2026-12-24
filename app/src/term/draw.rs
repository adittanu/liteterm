//! What the screen looks like: its cells as rows Rune draws. A row is made
//! again only when something on it changed.

use super::emu::{Emu, Palette, chars, pack, unpack};
use super::find::Find;
use super::glyphs::{self, Glyph, Layer};
use super::links::Link;
use super::select::Selection;
use crate::theme::Theme;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor};
use rune::{Color, Family, GridRow, Span, TextStyle};
use std::collections::HashMap;
use std::rc::Rc;

/// A Nerd Font first, for the icons prompts and programs draw
const FONTS: &str = "\"MesloLGM Nerd Font Mono\", \"Cascadia Code\", \"Cascadia Code NF\", \"Cascadia Mono NF\", \
    \"JetBrainsMono Nerd Font\", \"FiraCode Nerd Font\", \"Hack Nerd Font\", ui-monospace, Consolas, Menlo, \
    \"DejaVu Sans Mono\", \"Liberation Mono\", monospace";

/// A row with more of them shows the shades ░▒▓ as flat colour
const MAX_DOTS: usize = 200;

/// The size of things at a font size and display scale
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub style: TextStyle,
    /// In device pixels
    cell: glyphs::Cell,
}

impl Metrics {
    /// The cell takes whole device pixels: narrower than the font's own
    /// advance if need be, and as tall as its ascent and descent
    pub fn new(size: f32, scale: f32) -> Metrics {
        let font = TextStyle { family: Family::Named(FONTS), ..TextStyle::new(size, 400.0) }
            .features("'liga' 0, 'clig' 0, 'dlig' 0, 'calt' 0");
        let advance = rune::text::advance("W", font);
        let (ascent, descent) = rune::text::primary_extents(font).unwrap_or((0.8, 0.2));
        let height = (ascent * size).round() + (descent * size).round();
        let cell = glyphs::Cell {
            w: (advance * scale).floor().max(1.0),
            h: (height * scale).ceil().max(1.0),
            scale,
            font_size: size,
        };
        Metrics { style: font.lh(cell.h / scale).tracking(cell.w / scale - advance), cell }
    }
    /// The cell's width and height in points
    pub fn w(&self) -> f32 {
        self.cell.w / self.cell.scale
    }
    pub fn h(&self) -> f32 {
        self.cell.h / self.cell.scale
    }
    pub fn scale(&self) -> f32 {
        self.cell.scale
    }
}

/// `over` at this strength on `under`, in whole sRGB steps
fn blend(under: u32, over: u32, part: f32) -> u32 {
    let ch = |shift: u32| {
        let (u, o) = ((under >> shift & 0xff) as f32, (over >> shift & 0xff) as f32);
        ((u + (o - u) * part).round() as u32) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// The colours the terminal's own marks have, 0xRRGGBB
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Marks {
    selection: u32,
    found: u32,
    current: u32,
}

impl Marks {
    fn new(t: &Theme, bg: u32) -> Marks {
        let theirs = t.terminal;
        let yellow = theirs.ansi[3] >> 8;
        Marks {
            selection: blend(bg, theirs.selection_background >> 8, (theirs.selection_background & 0xff) as f32 / 255.0),
            found: blend(theirs.bg >> 8, yellow, 0.3),
            current: blend(theirs.bg >> 8, yellow, 0.65),
        }
    }
}

/// The rest of a suggested command, after the cursor
#[derive(Clone, Copy)]
pub struct Ghost<'a> {
    pub row: i64,
    pub col: usize,
    pub text: &'a str,
}

/// Everything a row's look depends on
pub struct Look<'a> {
    pub emu: &'a Emu,
    pub theme: &'a Theme,
    pub palette: Palette,
    pub metrics: Metrics,
    pub real_bold: bool,
    pub selection: &'a Selection,
    pub find: &'a Find,
    /// The link under the pointer
    pub link: Option<&'a Link>,
    pub ghost: Option<Ghost<'a>>,
}

#[derive(Default)]
pub struct Cache {
    /// What all rows below were made with
    all: u64,
    rows: HashMap<i64, (u64, Rc<GridRow>)>,
    /// See [`Cache::fits`]
    fits: HashMap<char, bool>,
    glyphs: HashMap<char, Rc<Glyph>>,
}

/// Quick and good enough to tell a changed row; runs over every cell on screen
#[derive(Clone, Copy, Default)]
struct Mix(u64);
impl Mix {
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 ^= self.0 >> 29;
    }
}

fn color_key(c: Ansi) -> u64 {
    match c {
        Ansi::Spec(c) => 1 << 24 | u64::from(pack(c)),
        Ansi::Indexed(i) => 2 << 24 | u64::from(i),
        Ansi::Named(n) => 3 << 24 | n as u64,
    }
}

fn rgb(c: u32) -> Color {
    Color::srgb(c)
}

impl Look<'_> {
    /// One of the 256 colours, or text (256), background (257), cursor (258)
    pub fn entry(&self, i: usize) -> u32 {
        self.emu.changed_color(i).unwrap_or_else(|| self.palette.get(i))
    }
    fn color(&self, c: Ansi) -> u32 {
        match c {
            Ansi::Spec(c) => pack(c),
            Ansi::Indexed(i) => self.entry(usize::from(i)),
            Ansi::Named(n) => self.entry(match n {
                NamedColor::Background => 257,
                NamedColor::Cursor => 258,
                n if (n as usize) < 16 => n as usize,
                _ => 256,
            }),
        }
    }

    fn shared_key(&self) -> u64 {
        let mut h = Mix::default();
        for i in 0..=258 {
            h.add(u64::from(self.entry(i)));
        }
        let marks = Marks::new(self.theme, self.entry(257));
        for v in [marks.selection, marks.found, marks.current, u32::from(self.real_bold)] {
            h.add(u64::from(v));
        }
        let c = self.metrics.cell;
        for v in [c.w, c.h, c.scale, c.font_size] {
            h.add(u64::from(v.to_bits()));
        }
        h.0
    }

    fn row_key(&self, row: i64, cells: &[Cell], selected: Option<(usize, usize)>) -> u64 {
        let mut h = Mix(cells.len() as u64);
        for cell in cells {
            h.add(cell.c as u64 | u64::from(cell.flags.bits()) << 32);
            h.add(color_key(cell.fg) | color_key(cell.bg) << 32);
            if cell.extra.is_some() {
                cell.zerowidth().into_iter().flatten().for_each(|c| h.add(*c as u64));
                h.add(cell.underline_color().map_or(0, color_key) | u64::from(cell.hyperlink().is_some()) << 40);
            }
        }
        let cols = cells.len();
        let mut span = |kind: u64, a: usize, b: usize| h.add(kind << 48 | (a as u64) << 24 | b as u64);
        if let Some((a, b)) = selected {
            span(1, a, b);
        }
        for (a, b, on) in self.find.on_row(row, cols) {
            span(if on { 2 } else { 3 }, a, b);
        }
        if let Some(r) = self.link.and_then(|l| l.on_row(row, cols)) {
            span(4, r.start, r.end);
        }
        if let Some(g) = self.ghost.filter(|g| g.row == row) {
            span(5, g.col, g.text.len());
            g.text.bytes().for_each(|b| h.add(u64::from(b)));
        }
        h.0
    }
}

impl Cache {
    /// The rows on screen, from the top
    pub fn rows(&mut self, look: &Look) -> Vec<Rc<GridRow>> {
        let all = look.shared_key();
        if self.all != all {
            *self = Cache { all, ..Cache::default() };
        }
        let marks = Marks::new(look.theme, look.entry(257));
        let selection = look.selection.range(look.emu);
        let top = look.emu.top();
        let mut kept = HashMap::with_capacity(look.emu.rows());
        let mut out = Vec::with_capacity(look.emu.rows());
        for row in top..top + look.emu.rows() as i64 {
            let Some(line) = look.emu.row(row) else { continue };
            let cells = &line[..];
            let selected = look.selection.on_row(selection, row, cells.len());
            let key = look.row_key(row, cells, selected);
            let drawn = match self.rows.remove(&row) {
                Some((was, drawn)) if was == key => drawn,
                _ => Rc::new(self.row(look, &marks, row, cells, selected)),
            };
            out.push(Rc::clone(&drawn));
            kept.insert(row, (key, drawn));
        }
        self.rows = kept;
        out
    }

    /// One cell, its character in this colour: what a block cursor covers
    pub fn covered(&mut self, look: &Look, cell: &Cell, ink: u32) -> Rc<GridRow> {
        let mut cell = cell.clone();
        cell.fg = Ansi::Spec(unpack(ink));
        cell.bg = Ansi::Named(NamedColor::Background);
        cell.flags &= Flags::BOLD | Flags::ITALIC | Flags::WIDE_CHAR | Flags::HIDDEN;
        let marks = Marks::new(look.theme, look.entry(257));
        Rc::new(self.row(look, &marks, i64::MIN, std::slice::from_ref(&cell), None))
    }

    /// The font has this character, as wide as the others. One it lacks comes
    /// from a font that may still be loading, so its width isn't known yet.
    fn fits(&mut self, c: char, m: &Metrics) -> bool {
        c.is_ascii()
            || *self.fits.entry(c).or_insert_with(|| {
                let mut fonts = FONTS.split(',').map(|f| f.trim().trim_matches('"'));
                let plain = m.style.tracking(0.0);
                let width = |s: &str| rune::text::advance(s, plain);
                fonts.find_map(|f| rune::text::family_maps(f, c)) == Some(true)
                    && (width(c.encode_utf8(&mut [0; 4])) - width("W")).abs() < 0.01
            })
    }

    fn row(
        &mut self,
        look: &Look,
        marks: &Marks,
        row: i64,
        cells: &[Cell],
        selected: Option<(usize, usize)>,
    ) -> GridRow {
        let m = &look.metrics;
        let (default_fg, default_bg) = (look.entry(256), look.entry(257));
        let found: Vec<(usize, usize, bool)> = look.find.on_row(row, cells.len()).collect();
        let hovered = look.link.and_then(|l| l.on_row(row, cells.len()));

        let mut text = String::with_capacity(cells.len());
        let mut spans: Vec<Span> = vec![];
        let mut last: Option<(u32, bool, bool)> = None;
        let mut fills: Vec<(u16, u16, u32)> = vec![];
        let mut pinned = vec![];
        let mut layer = Layer::new(m.cell.scale);
        layer.dots = cells.iter().map(|c| glyphs::dots_in(c.c)).sum::<usize>() <= MAX_DOTS;
        layer.odd = row.rem_euclid(2) == 1 && m.cell.h % 2.0 != 0.0;
        let mut ghost = look.ghost.filter(|g| g.row == row).map(|g| (g.col, g.text.chars()));
        // Up to where the text goes: blanks after it needn't be shaped
        let mut inked = 0;

        for (col, cell) in cells.iter().enumerate() {
            let flags = cell.flags;
            let is_selected = selected.is_some_and(|(a, b)| (a..b).contains(&col));
            let mark = found.iter().filter(|(a, b, _)| (*a..*b).contains(&col)).map(|m| m.2).max();

            let mut fg = look.color(cell.fg);
            let mut bg = (cell.bg != Ansi::Named(NamedColor::Background)).then(|| look.color(cell.bg));
            if flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg.unwrap_or(default_bg), Some(fg));
            }
            let shown_bg = match (mark, is_selected, bg) {
                (Some(true), ..) => Some(marks.current),
                (_, true, None) => Some(marks.selection),
                (_, true, Some(bg)) => Some(blend(bg, marks.selection, 128.0 / 255.0)),
                (Some(false), ..) => Some(marks.found),
                _ => bg,
            };
            if let Some(bg) = shown_bg {
                match fills.last_mut() {
                    Some((_, end, c)) if usize::from(*end) == col && *c == bg => *end += 1,
                    _ => fills.push((col as u16, col as u16 + 1, bg)),
                }
            }
            let behind = shown_bg.unwrap_or(default_bg);
            let c = match &mut ghost {
                Some((from, rest)) if col >= *from => {
                    let c = rest.next();
                    if c.is_some() {
                        fg = look.entry(8);
                    }
                    c.unwrap_or(cell.c)
                }
                _ => cell.c,
            };
            if is_selected && glyphs::is_like_background(c) {
                fg = blend(fg, marks.selection, 128.0 / 255.0);
            } else if flags.contains(Flags::DIM) && !is_selected {
                fg = blend(behind, fg, 0.5);
            }

            let at = text.len();
            let style = (fg, look.real_bold && flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC));
            let blank = c <= ' '
                || flags.intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            let wide = flags.contains(Flags::WIDE_CHAR);
            if blank {
                text.push(' ');
            } else if glyphs::is_drawn(c) {
                text.push(' ');
                let glyph = self.glyphs.entry(c).or_insert_with(|| Rc::new(Glyph::new(c, &m.cell)));
                let shade = |part| rgb(blend(behind, fg, part));
                layer.glyph(glyph, &m.cell, col as f32 * m.cell.w, rgb(fg), rgb(behind), shade);
            } else if wide || cell.zerowidth().is_some() || !self.fits(c, m) {
                text.push(' ');
                let mut own = m.style.tracking(0.0);
                if style.1 {
                    own.weight = 700.0;
                }
                if style.2 {
                    own = own.italic();
                }
                let shown: String = if c == cell.c { chars(cell).collect() } else { c.to_string() };
                pinned.push((col as u16, if wide { 2 } else { 1 }, shown, own, rgb(fg)));
            } else {
                text.push(c);
                inked = text.len();
                if last != Some(style) || spans.last().is_none_or(|s| s.end != at as u32) {
                    let mut span = Span::new(at, at).color(rgb(fg));
                    if style.1 {
                        span = span.weight(700.0);
                    }
                    if style.2 {
                        span = span.italic();
                    }
                    spans.push(span);
                    last = Some(style);
                }
                if let Some(span) = spans.last_mut() {
                    span.end = text.len() as u32;
                }
            }
            if !flags.contains(Flags::HIDDEN) {
                lines(look, cell, col, fg, &mut layer);
            }
        }
        if let Some(r) = hovered {
            // One point at the foot of the cells, clear of the row below
            let (cell, px) = (&m.cell, m.cell.scale.round());
            let rect = [r.start as f32 * cell.w, cell.h - px - 1.0, r.len() as f32 * cell.w, px];
            layer.rect(rect, rgb(default_fg));
        }

        text.truncate(inked);
        let mut out = GridRow::new(text, spans, m.style)
            .color(rgb(default_fg))
            .byte_order(true)
            .wraps(cells.last().is_some_and(|c| c.flags.contains(Flags::WRAPLINE)));
        for (from, to, color) in fills {
            out = out.fill(from, to, rgb(color));
        }
        for (col, width, text, style, color) in pinned {
            out = out.cell(col, width, text, style, color);
        }
        match layer.finish() {
            Some(shape) => out.shape(shape),
            None => out,
        }
    }
}

/// Underline and strike
fn lines(look: &Look, cell: &Cell, col: usize, fg: u32, layer: &mut Layer) {
    let linked = cell.hyperlink().is_some();
    if !linked && !cell.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
        return;
    }
    let at = &look.metrics.cell;
    let (x, px) = (col as f32 * at.w, at.font_size * at.scale);
    let width = (px / 15.0).floor().max(1.0);
    // Centred on the cell's last pixel row
    let foot = at.h - if width % 2.0 == 1.0 { 0.5 } else { 0.0 } - width / 2.0;
    let ink = rgb(cell.underline_color().map_or(fg, |c| look.color(c)));
    if linked || cell.flags.contains(Flags::DASHED_UNDERLINE) {
        let (line, gap) = ((at.w * 0.6).floor(), (at.w * 0.3).floor());
        layer.rect([x, foot, line, width], ink);
        layer.rect([x + line + gap, foot, at.w - line - gap, width], ink);
    } else if cell.flags.contains(Flags::UNDERCURL) {
        // Monaco's squiggle, one wave in a box of 6 by 3
        let (sx, top) = (at.w / 6.0, at.h + 1.0);
        for wave in [
            &[[0.0, 2.0], [1.0, 3.0], [2.4, 3.0], [0.0, 0.6]],
            &[[5.5, 0.0], [2.5, 3.0], [1.1, 3.0], [4.1, 0.0]],
            &[[4.0, 0.0], [6.0, 2.0], [6.0, 0.6], [5.4, 0.0]],
        ] {
            let points = wave.iter().map(|[px, py]: &[f32; 2]| [x + px * sx, top + (3.0 - py) * at.scale]);
            layer.fill(points.collect(), ink);
        }
    } else if cell.flags.contains(Flags::DOTTED_UNDERLINE) {
        // Dots as wide as the line, in step across cells
        let mut dot = (x / width / 2.0).floor() * 2.0 * width;
        while dot < x + at.w {
            let (from, to) = (dot.max(x), (dot + width).min(x + at.w));
            if from < to {
                layer.rect([from, foot, to - from, width], ink);
            }
            dot += 2.0 * width;
        }
    } else if cell.flags.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE) {
        layer.rect([x, foot, at.w, width], ink);
        if cell.flags.contains(Flags::DOUBLE_UNDERLINE) {
            layer.rect([x, foot + 2.0 * width, at.w, width], ink);
        }
    }
    if cell.flags.contains(Flags::STRIKEOUT) {
        let width = (px / 10.0).floor().max(1.0);
        layer.rect([x, (at.h / 2.0).floor() - 0.5 - width / 2.0, at.w, width], rgb(fg));
    }
}
