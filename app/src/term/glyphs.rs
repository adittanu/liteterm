//! Box drawing, blocks, powerline shapes and Braille, drawn instead of taken
//! from the font so that neighbouring cells join up. The shapes are
//! xterm.js's; `app/samples/gen-glyphs.mjs` says how the table is written.

use rune::Color;
use rune::shape::{LineCap, Path, Shape};
use std::collections::HashMap;
use std::sync::OnceLock;

fn table() -> &'static HashMap<char, &'static str> {
    static TABLE: OnceLock<HashMap<char, &str>> = OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("../../assets/glyphs.txt")
            .lines()
            .filter_map(|line| {
                let (code, parts) = line.split_once(' ')?;
                Some((char::from_u32(u32::from_str_radix(code, 16).ok()?)?, parts))
            })
            .collect()
    })
}

fn is_braille(c: char) -> bool {
    ('\u{2800}'..='\u{28ff}').contains(&c)
}

pub fn is_drawn(c: char) -> bool {
    c >= '\u{2500}' && (is_braille(c) || table().contains_key(&c))
}

/// Characters that fill their cell the way a background does. The selection
/// tints them as one.
pub fn is_like_background(c: char) -> bool {
    matches!(c, '\u{e0a4}'..='\u{e0d6}' | '\u{2500}'..='\u{259f}')
}

/// A cell, in device pixels
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cell {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub font_size: f32,
}

type Points = Vec<[f32; 2]>;

#[derive(Clone, Debug, PartialEq)]
enum Form {
    Rect([f32; 4]),
    Fill(Vec<Points>),
    Stroke(Points, f32),
    /// All of the cell, two rows of two pixels over and over
    Dots([[bool; 2]; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    Text,
    /// What is behind the character
    Back,
    /// This much of the text colour: part of a cell in dots, seen from afar
    Mix(f32),
}

/// A character's shapes, in device pixels from its cell's corner
pub struct Glyph(Vec<(Form, Ink)>);

impl Glyph {
    pub fn new(c: char, cell: &Cell) -> Glyph {
        let mut out = vec![];
        if is_braille(c) {
            braille(c, cell, &mut out);
        } else if let Some(parts) = table().get(&c) {
            for part in parts.split('|') {
                add_part(part, cell, &mut out);
            }
        }
        Glyph(out)
    }
}

fn braille(c: char, cell: &Cell, out: &mut Vec<(Form, Ink)>) {
    let bits = c as u32 - 0x2800;
    let (ex, ey) = (cell.w / 8.0, cell.h * 0.8 / 8.0);
    let r = ex.min(ey);
    // Dots 1 to 8, in the order of the bits
    let dots = [(1, 0), (1, 2), (1, 4), (5, 0), (5, 2), (5, 4), (1, 6), (5, 6)];
    for (_, (x, y)) in dots.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0) {
        let center = [(*x as f32 + 1.0) * ex, cell.h * 0.1 + (*y as f32 + 1.0) * ey];
        let ring = (0..12).map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            [center[0] + r * a.cos(), center[1] + r * a.sin()]
        });
        out.push((Form::Fill(vec![ring.collect()]), Ink::Text));
    }
}

fn add_part(part: &str, cell: &Cell, out: &mut Vec<(Form, Ink)>) {
    let (clip, part) = match part.strip_prefix('C').and_then(|p| p.split_once(';')) {
        Some((clip, rest)) => (Some(clip), rest),
        None => (None, part),
    };
    let Some((kind, data)) = part.split_once(' ') else { return };
    let (kind, how) = kind.split_at(1);
    let size = [cell.w, cell.h];
    let plain = |n: &str, axis: usize| n.parse::<f32>().unwrap_or(0.0) * size[axis];
    match kind {
        "B" => out.extend(data.split(' ').map(|b| {
            let mut n = b.split(',').enumerate().map(|(i, n)| plain(n, i % 2) / 8.0);
            (Form::Rect(std::array::from_fn(|_| n.next().unwrap_or(0.0))), Ink::Text)
        })),
        "P" => {
            let mut on = data.chars().filter(|c| *c != '/').map(|c| c == '1');
            let dots: [[bool; 2]; 2] = std::array::from_fn(|_| std::array::from_fn(|_| on.next().unwrap_or(false)));
            out.push(match clip {
                Some(path) => (Form::Fill(contours(path, plain)), Ink::Mix(part_on(&dots))),
                None => (Form::Dots(dots), Ink::Text),
            });
        }
        "F" => {
            // Lines run through the middle of pixels
            let snapped = |n: &str, axis: usize| {
                let shift = if axis == 0 { 0.15 } else { 0.15 * cell.w / cell.h };
                let at = match n.split_once('~') {
                    Some((a, b)) => a.parse().unwrap_or(0.0) + b.parse().unwrap_or(0.0) * shift,
                    None => n.parse::<f32>().unwrap_or(0.0),
                };
                if at == 0.0 { 0.0 } else { ((at * size[axis] + 0.5).round() - 0.5).clamp(0.0, size[axis]) }
            };
            add_path(contours(data, snapped), how.parse().ok().map(|w: f32| w * cell.scale), size, out);
        }
        "L" => add_path(contours(data, plain), how.parse().ok().map(|w: f32| w * cell.scale), size, out),
        "N" => {
            out.push((Form::Rect([0.0, 0.0, cell.w, cell.h]), Ink::Text));
            let from = out.len();
            add_path(contours(data, plain), (how == "s").then_some(cell.scale), size, out);
            for (_, ink) in &mut out[from..] {
                *ink = Ink::Back;
            }
        }
        "V" => {
            // Room at the sides for half the line's width
            let mut pads = how.split(',').skip(1).map(|p| p.parse().unwrap_or(0.0) * cell.font_size / 24.0 * cell.scale);
            let (left, right) = (pads.next().unwrap_or(0.0), pads.next().unwrap_or(0.0));
            let padded = |n: &str, axis: usize| match axis {
                0 => left + n.parse::<f32>().unwrap_or(0.0) * (cell.w - left - right),
                _ => plain(n, axis),
            };
            let width = how.starts_with('s').then_some(cell.font_size / 12.0 * cell.scale);
            add_path(contours(data, padded), width, size, out);
        }
        _ => {}
    }
}

fn part_on(dots: &[[bool; 2]; 2]) -> f32 {
    dots.iter().flatten().filter(|on| **on).count() as f32 / 4.0
}

/// How much work a character's dots are, a checkerboard's most of all
pub fn dots_in(c: char) -> usize {
    match c {
        '░' | '▓' => 1,
        '▒' => 5,
        _ => 0,
    }
}

/// The path's runs, curves as short lines. A closed one ends where it starts.
fn contours(d: &str, coord: impl Fn(&str, usize) -> f32) -> Vec<Points> {
    const STEPS: usize = 12;
    let mut out: Vec<Points> = vec![];
    for step in d.split(' ') {
        let (op, args) = step.split_at(step.len().min(1));
        let mut n = args.split(',').enumerate().map(|(i, n)| coord(n, i % 2));
        let mut point = || [n.next().unwrap_or(0.0), n.next().unwrap_or(0.0)];
        if op == "M" {
            out.push(vec![point()]);
            continue;
        }
        let Some(run) = out.last_mut() else { continue };
        let Some(&from) = run.last() else { continue };
        let mix = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        match op {
            "L" => run.push(point()),
            "Q" => {
                let (c, to) = (point(), point());
                run.extend((1..=STEPS).map(|i| {
                    let t = i as f32 / STEPS as f32;
                    mix(mix(from, c, t), mix(c, to, t), t)
                }));
            }
            "C" => {
                let (a, b, to) = (point(), point(), point());
                run.extend((1..=STEPS).map(|i| {
                    let t = i as f32 / STEPS as f32;
                    let (p, q, r) = (mix(from, a, t), mix(a, b, t), mix(b, to, t));
                    mix(mix(p, q, t), mix(q, r, t), t)
                }));
            }
            _ => run.push(run[0]),
        }
    }
    out
}

fn add_path(runs: Vec<Points>, stroke: Option<f32>, size: [f32; 2], out: &mut Vec<(Form, Ink)>) {
    let Some(width) = stroke else {
        let runs: Vec<Points> = runs.into_iter().map(|run| clip_shape(run, size)).filter(|r| r.len() > 2).collect();
        // Most block shapes are plain boxes
        match runs.as_slice() {
            [run] if let Some(rect) = as_rect(run) => out.push((Form::Rect(rect), Ink::Text)),
            [] => {}
            _ => out.push((Form::Fill(runs), Ink::Text)),
        }
        return;
    };
    for run in runs.into_iter().flat_map(|run| clip_line(&run, size)) {
        let closed = run.len() > 2 && run.first() == run.last();
        let last = run.len().saturating_sub(2);
        if run.windows(2).all(|w| w[0][0] == w[1][0] || w[0][1] == w[1][1]) {
            // Straight lines as boxes, square at the corners
            for (i, w) in run.windows(2).enumerate() {
                let corner = |on: bool| if on || closed { width / 2.0 } else { 0.0 };
                let axis = usize::from(w[0][0] == w[1][0]);
                let (mut a, mut b) = (w[0][axis], w[1][axis]);
                let (before, after) = (corner(i > 0), corner(i < last));
                if a <= b { (a, b) = (a - before, b + after) } else { (a, b) = (b - after, a + before) }
                let across = w[0][1 - axis] - width / 2.0;
                let rect = if axis == 0 { [a, across, b - a, width] } else { [across, a, width, b - a] };
                out.push((Form::Rect(rect), Ink::Text));
            }
        } else {
            out.push((Form::Stroke(run, width), Ink::Text));
        }
    }
}

fn as_rect(run: &[[f32; 2]]) -> Option<[f32; 4]> {
    let corners = if run.len() == 5 && run[0] == run[4] { &run[..4] } else { run };
    let [a, b, c, d] = *corners else { return None };
    let straight = |p: [f32; 2], q: [f32; 2]| p[0] == q[0] || p[1] == q[1];
    if !(straight(a, b) && straight(b, c) && straight(c, d) && straight(d, a)) || a[0] == c[0] || a[1] == c[1] {
        return None;
    }
    let (x, y) = (a[0].min(c[0]), a[1].min(c[1]));
    Some([x, y, (a[0] - c[0]).abs(), (a[1] - c[1]).abs()])
}

/// The part of a filled shape inside the cell
fn clip_shape(mut run: Points, size: [f32; 2]) -> Points {
    for (axis, limit, sign) in [(0, 0.0, 1.0), (1, 0.0, 1.0), (0, size[0], -1.0), (1, size[1], -1.0)] {
        let inside = |p: [f32; 2]| (p[axis] - limit) * sign >= 0.0;
        if run.iter().all(|p| inside(*p)) {
            continue;
        }
        let mut kept = vec![];
        for (i, &b) in run.iter().enumerate() {
            let a = run[(i + run.len() - 1) % run.len()];
            if inside(a) != inside(b) {
                let t = (limit - a[axis]) / (b[axis] - a[axis]);
                kept.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
            if inside(b) {
                kept.push(b);
            }
        }
        run = kept;
    }
    run
}

/// The parts of a line inside the cell
fn clip_line(run: &[[f32; 2]], size: [f32; 2]) -> Vec<Points> {
    let mut out: Vec<Points> = vec![];
    for w in run.windows(2) {
        let ([a, b], mut from, mut to) = ([w[0], w[1]], 0.0f32, 1.0f32);
        for axis in 0..2 {
            let d = b[axis] - a[axis];
            for (limit, sign) in [(0.0, 1.0), (size[axis], -1.0)] {
                let (at, step) = ((a[axis] - limit) * sign, d * sign);
                if step == 0.0 {
                    if at < 0.0 {
                        to = -1.0;
                    }
                } else if step > 0.0 {
                    from = from.max(-at / step);
                } else {
                    to = to.min(-at / step);
                }
            }
        }
        if from >= to {
            continue;
        }
        let point = |t: f32| if t == 0.0 { a } else if t == 1.0 { b } else { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t] };
        match out.last_mut() {
            Some(last) if last.last() == Some(&point(from)) => last.push(point(to)),
            _ => out.push(vec![point(from), point(to)]),
        }
    }
    out
}

/// What is drawn over a row's text: glyphs, underlines and strikes. Works in
/// device pixels; boxes that touch end to end become one.
pub struct Layer {
    /// Dots of a pattern show, rather than the colour they have from afar
    pub dots: bool,
    /// The row's, for the pattern to go on from the row above
    pub odd: bool,
    scale: f32,
    rects: Vec<([f32; 4], Color)>,
    paths: Vec<(Form, f32, Color)>,
}

impl Layer {
    pub fn new(scale: f32) -> Layer {
        Layer { dots: true, odd: false, scale, rects: vec![], paths: vec![] }
    }

    pub fn rect(&mut self, [x, y, w, h]: [f32; 4], color: Color) {
        let joins = |r: &&mut ([f32; 4], Color)| {
            r.1 == color && r.0[1] == y && r.0[3] == h && (r.0[0] + r.0[2] - x).abs() < 0.01
        };
        match self.rects.iter_mut().rev().take(4).find(joins) {
            Some((r, _)) => r[2] += w,
            None => self.rects.push(([x, y, w, h], color)),
        }
    }

    pub fn fill(&mut self, points: Points, color: Color) {
        self.paths.push((Form::Fill(vec![points]), 0.0, color));
    }

    /// `mix` gives the colour that is this much text and the rest background
    pub fn glyph(&mut self, glyph: &Glyph, cell: &Cell, x: f32, text: Color, back: Color, mix: impl Fn(f32) -> Color) {
        for (form, ink) in &glyph.0 {
            let color = match ink {
                Ink::Text => text,
                Ink::Back => back,
                Ink::Mix(part) => mix(*part),
            };
            match form {
                Form::Rect([left, y, w, h]) => self.rect([x + left, *y, *w, *h], color),
                Form::Dots(on) if self.dots => self.pattern(on, [x, cell.w, cell.h], text, back),
                Form::Dots(on) => self.rect([x, 0.0, cell.w, cell.h], mix(part_on(on))),
                form => self.paths.push((form.clone(), x, color)),
            }
        }
    }

    /// Lines down and across make the dots, as there can be thousands
    fn pattern(&mut self, on: &[[bool; 2]; 2], [x, w, h]: [f32; 3], text: Color, back: Color) {
        let odd = |n: f32| usize::from(n % 2.0 != 0.0);
        let steps = |n: f32| (0..n as usize).map(|i| i as f32);
        // Down first: the row that isn't all the same. Then across.
        let same = |r: usize| on[r][0] == on[r][1];
        let (down, across) = if same(0) { (1, 0) } else { (0, 1) };
        for i in steps(w).filter(|i| on[down][odd(x + i)]) {
            self.rects.push(([x + i, 0.0, 1.0, h], text));
        }
        let shift = usize::from(self.odd);
        for y in steps(h).filter(|y| (odd(*y) + shift) % 2 == across) {
            let line = if same(across) && on[across][0] { text } else { back };
            self.rects.push(([x, y, w, 1.0], line));
            if !same(across) {
                for i in steps(w).filter(|i| on[across][odd(x + i)]) {
                    self.rects.push(([x + i, y, 1.0, 1.0], text));
                }
            }
        }
    }

    pub fn finish(self) -> Option<Shape> {
        if self.rects.is_empty() && self.paths.is_empty() {
            return None;
        }
        let s = self.scale;
        let mut shape = Shape::with_capacity(self.rects.len() + self.paths.len());
        for ([x, y, w, h], color) in self.rects {
            let whole = [x, y, w, h].iter().all(|v| (v - v.round()).abs() < 0.01);
            let [l, t, r, b] = [x / s, y / s, (x + w) / s, (y + h) / s];
            shape = if whole {
                shape.rect([l, t, r - l, b - t], color)
            } else {
                // A line between pixels is as soft as it was in the browser
                shape.fill([[l, t], [r, t], [r, b], [l, b]], color)
            };
        }
        for (form, x, color) in self.paths {
            let place = |points: Points| points.into_iter().map(|[px, py]| [(px + x) / s, py / s]).collect::<Points>();
            shape = match form {
                Form::Fill(runs) => {
                    let path = runs.into_iter().fold(Path::new(), |path, run| path.polygon(place(run)));
                    shape.fill_path(&path, color)
                }
                Form::Stroke(points, width) => {
                    let mut points = place(points).into_iter();
                    let start = points.next().unwrap_or_default();
                    let path = points.fold(Path::new().move_to(start), Path::line_to);
                    shape.stroke_path(&path, width / s, LineCap::Butt, color)
                }
                Form::Rect(_) | Form::Dots(_) => shape,
            };
        }
        Some(shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Cell = Cell { w: 15.0, h: 36.0, scale: 2.0, font_size: 13.0 };

    #[test]
    fn every_character_of_the_table_draws_inside_its_cell() {
        assert!(table().len() > 500);
        for &c in table().keys() {
            let glyph = Glyph::new(c, &CELL);
            assert!(!glyph.0.is_empty(), "{c:?} draws nothing");
            for (form, _) in &glyph.0 {
                let points = match form {
                    Form::Rect([x, y, w, h]) => vec![[*x, *y], [x + w, y + h]],
                    Form::Fill(runs) => runs.concat(),
                    Form::Stroke(points, _) => points.clone(),
                    Form::Dots(_) => vec![],
                };
                for [x, y] in points {
                    assert!((-3.0..=18.0).contains(&x) && (-3.0..=39.0).contains(&y), "{c:?} reaches {x},{y}");
                }
            }
        }
    }

    #[test]
    fn a_line_of_dashes_is_one_box() {
        let mut layer = Layer::new(2.0);
        let glyph = Glyph::new('─', &CELL);
        for col in 0..10 {
            layer.glyph(&glyph, &CELL, col as f32 * CELL.w, Color::WHITE, Color::BLACK, |_| Color::WHITE);
        }
        assert_eq!(layer.rects.len(), 1);
        assert_eq!(layer.rects[0].0, [0.0, 17.5, 150.0, 2.0]);
    }

    #[test]
    fn corners_are_square() {
        let rects = |c| Glyph::new(c, &CELL).0;
        // Down from the middle, and right from it, both through the corner
        assert_eq!(
            rects('┌').iter().map(|(f, _)| f.clone()).collect::<Vec<_>>(),
            [Form::Rect([6.5, 17.5, 2.0, 18.5]), Form::Rect([6.5, 17.5, 8.5, 2.0])]
        );
        assert_eq!(rects('▀'), [(Form::Rect([0.0, 0.0, 15.0, 18.0]), Ink::Text)]);
        assert_eq!(rects('⠿').len(), 6);
    }
    #[test]
    fn shades_are_dots_that_go_on_from_cell_to_cell() {
        // What shows at each pixel after everything is drawn
        let drawn = |c: char, x: f32| {
            let cell = Cell { w: 3.0, h: 4.0, ..CELL };
            let mut layer = Layer::new(2.0);
            layer.glyph(&Glyph::new(c, &cell), &cell, x, Color::WHITE, Color::BLACK, |_| Color::BLACK);
            let on = |px: f32, py: f32| {
                let hit = |r: &&([f32; 4], Color)| {
                    let [x, y, w, h] = r.0;
                    (x..x + w).contains(&px) && (y..y + h).contains(&py)
                };
                layer.rects.iter().rev().find(hit).is_some_and(|r| r.1 == Color::WHITE)
            };
            let row = |y: f32| (0..3).map(|i| if on(x + i as f32, y) { '#' } else { '.' }).collect::<String>();
            [row(0.0), row(1.0), row(2.0), row(3.0)]
        };
        assert_eq!(drawn('░', 0.0), ["#.#", "...", "#.#", "..."]);
        assert_eq!(drawn('░', 3.0), [".#.", "...", ".#.", "..."]);
        assert_eq!(drawn('▒', 0.0), ["#.#", ".#.", "#.#", ".#."]);
        assert_eq!(drawn('▓', 3.0), ["###", ".#.", "###", ".#."]);
    }
}
