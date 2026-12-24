//! What a note looks like: `prose.css`.

use super::body::{self, Body, Which};
use super::code;
use super::doc::*;
use super::edit::{Area, Sel};
use super::pictures::Pictures;
use crate::logic::notes::tag_color;
use crate::state::State;
use crate::theme::{MD, R_MD, StyleExt, Theme, fade, heading, mix};
use crate::ui::{HAND, HOVER, PRESS, springs};
use regex::Regex;
use rune::el::Drag;
use rune::{
    Align, Color, Cursor, Cx, El, Icon, KeyEvent, Pixels, PointerButton, PointerPress, Span, SpanBox,
    SvgRasterOptions, TextDecoration, TextHighlight, TextStyle, Transition, Tx, col, el, icon, rich, row,
    svg_rgba_with_options, text,
};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

/// The line beside a quote: the accent at 45 % in the border's colour. The dark theme
/// names its white border with the hue of red, and the browser turns the accent
/// towards that.
fn quote_line(t: &Theme) -> Color {
    if t.id != "dark" {
        return mix(t.accent, t.border, 0.45);
    }
    let ([l, x, y, a], [grey, _, _, faint]) = (t.accent.to_oklab(), t.border.to_oklab());
    let alpha = 0.45 * a + 0.55 * faint;
    let share = 0.45 * a / alpha;
    let (chroma, hue) = (x.hypot(y) * share, y.atan2(x) * 0.45);
    Color::from_oklab([l * share + grey * (1.0 - share), chroma * hue.cos(), chroma * hue.sin(), alpha])
}

/// How high the lines of a block's text are
pub fn line_height(kind: &Kind) -> f32 {
    style(kind).line_px()
}

fn style(kind: &Kind) -> TextStyle {
    match kind {
        Kind::Heading(1) => heading(19.6, 700.0),
        Kind::Heading(2) => heading(16.52, 650.0),
        Kind::Heading(3) => heading(14.7, 600.0),
        // Its lines are as high as those of the text around it
        Kind::Code(_) => TextStyle::new(11.9, 400.0).lh(MD.size * 1.65).mono(),
        _ => MD.leading(1.65),
    }
}

/// CSS `font-weight: bolder`
fn bolder(weight: f32) -> f32 {
    if weight < 550.0 { 700.0 } else { 900.0 }
}

/// The tags in a stretch of text
pub fn tags(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)(#[A-Za-z0-9][A-Za-z0-9_-]*)").unwrap());
    TAG.captures_iter(text).filter_map(|c| c.get(1)).map(|m| m.range())
}

/// What a block takes from those around it
#[derive(Clone, Copy)]
struct Around {
    color: Color,
    weight: f32,
    /// In a checked item: struck through
    done: bool,
    in_bullets: bool,
    in_numbers: bool,
}

struct Pen<'a> {
    s: &'a State,
    t: &'static Theme,
    body: &'a Body,
    read_only: bool,
    which: Which,
    pictures: &'a Pictures,
    /// What is selected of the text
    selected: Vec<(usize, usize)>,
    /// The selected cells of a table
    cells: Vec<usize>,
}

/// The body of a note, at least `min` high
pub fn view(s: &State, cx: &mut Cx<State>, which: Which, min: f32) -> El {
    let t = s.theme();
    let mut root = col()
        .key(which.key())
        .w_full()
        .min_h(min)
        .role("textbox")
        .label("Note body")
        .cursor(Cursor::Text)
        .focusable(true)
        .no_focus_ring()
        .pointer_buttons([PointerButton::Middle])
        .on_focus_change(move |s: &mut State, on: bool, _: &mut Tx| body::focus_changed(s, which, on))
        .on_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| body::on_key(s, which, e, tx))
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| body::drag(s, which, d, tx))
        .on_secondary_press(move |_: &mut State, at: PointerPress, tx: &mut Tx| body::right_press(which, at, tx))
        .on_drop_files(move |s: &mut State, files: &[PathBuf], tx: &mut Tx| body::drop_files(s, which, files, tx));
    let Some(body) = s.body(which) else { return root };

    let doc = &body.draft.root;
    let head = body.draft.place(body.draft.sel.head(doc));
    let seen = if head.in_text() && matches!(body.draft.sel, Sel::Text { .. }) {
        let path: Vec<usize> = (0..head.depth()).map(|d| head.index(d)).collect();
        cx.window_layout(which.caret()).zip(cx.window_layout(&which.text(&path)))
    } else {
        None
    };
    body.seen.set(seen.map(|(caret, text)| body::Seen { caret, text }));

    let (mut selected, mut cells) = (vec![], vec![]);
    match body.draft.sel {
        Sel::Cells { anchor, head } => {
            cells = Area::of(doc, anchor, head).map(|a| a.cells().iter().map(|c| c.0).collect()).unwrap_or_default();
        }
        Sel::Text { .. } | Sel::All if body.focused || s.ui.menu.is_some() => selected = body.draft.sel.ranges(doc),
        _ => {}
    }
    let read_only = s.is_read_only(which);
    let pen = Pen { s, t, body, read_only, which, pictures: &s.notes.pictures, selected, cells };
    let plain = Around { color: t.text_1, weight: 400.0, done: false, in_bullets: false, in_numbers: false };
    root = root.children(pen.stack(&doc.kids, 0, &mut vec![], plain, Some(true)));

    if body.draft.is_empty() && !read_only && body.preedit.is_empty() {
        let hint = text(body.placeholder).font(style(&Kind::Paragraph)).color(t.text_4).nowrap();
        root = root.child(hint.absolute(0.0, 0.0).inert().unselectable());
    }
    if body.focused
        && !read_only
        && let Some(body::Seen { caret: [x, y, _, h], .. }) = body.seen.get()
        && let Some([left, top, ..]) = cx.window_layout(which.key())
    {
        root = root.child(el().key("ime").absolute(x - left, y - top).size(1.0, h).ime_cursor().inert());
    }
    root
}

/// How far the first block stays away from what is above the note
pub fn space_above(root: &Block) -> f32 {
    root.kids.first().map_or(0.0, |b| margins(b, Some(false), false).0)
}

/// CSS margins above and below a block, joined with those of the first and the
/// last block inside where nothing is between them. `top` is for the blocks of the
/// note itself: whether it is not the first.
fn margins(b: &Block, top: Option<bool>, in_list: bool) -> (f32, f32) {
    let em = MD.size;
    let (above, below) = match b.kind {
        Kind::Heading(1) => (1.1 * 19.6, 0.0),
        Kind::Heading(2) => (16.52, 0.0),
        Kind::Heading(3) => (0.9 * 14.7, 0.0),
        Kind::Rule => (1.2 * em, 1.2 * em),
        Kind::Table => (0.8 * em, 0.8 * em),
        Kind::Image(_) => (0.6 * em, 0.6 * em),
        Kind::Item | Kind::Task(_) => (0.2 * em, 0.0),
        _ if in_list && b.kind.is_list() => (0.2 * em, 0.0),
        _ if top == Some(true) => (0.55 * em, 0.0),
        _ => (0.0, 0.0),
    };
    if !matches!(b.kind, Kind::Quote | Kind::Item) && !b.kind.is_list() {
        return (above, below);
    }
    let in_list = in_list || b.kind.is_list();
    let first = b.kids.first().map_or(0.0, |k| margins(k, None, in_list).0);
    let last = b.kids.last().map_or(0.0, |k| margins(k, None, in_list).1);
    (above.max(first), below.max(last))
}

impl Pen<'_> {
    /// Blocks one below the other. The space above the first and below the last is
    /// the parent's, unless there is a frame around them (`framed`).
    fn stack(&self, kids: &[Rc<Block>], start: usize, path: &mut Vec<usize>, around: Around, top: Option<bool>) -> Vec<El> {
        self.blocks(kids, start, path, around, top, false)
    }

    fn framed(&self, kids: &[Rc<Block>], start: usize, path: &mut Vec<usize>, around: Around) -> Vec<El> {
        self.blocks(kids, start, path, around, None, true)
    }

    fn blocks(
        &self,
        kids: &[Rc<Block>],
        start: usize,
        path: &mut Vec<usize>,
        around: Around,
        top: Option<bool>,
        framed: bool,
    ) -> Vec<El> {
        let in_list = around.in_bullets || around.in_numbers;
        let mut pos = start;
        let mut last = 0.0;
        let mut out = Vec::with_capacity(kids.len());
        for (i, kid) in kids.iter().enumerate() {
            let (above, below) = margins(kid, top.map(|_| i > 0), in_list);
            let space = if i == 0 && !framed { 0.0 } else { f32::max(last, above) };
            path.push(i);
            let mut block = self.block(kid, pos, path, around).mt(space);
            path.pop();
            let end = pos + kid.size();
            if self.body.draft.sel == Sel::Gap(pos) {
                block = block.child(self.gap(Some(-2.0), None));
            } else if i + 1 == kids.len() && self.body.draft.sel == Sel::Gap(end) {
                block = block.child(self.gap(None, Some(-2.0)));
            }
            if framed && i + 1 == kids.len() {
                block = block.mb(below);
            }
            out.push(block);
            (pos, last) = (end, below);
        }
        out
    }

    /// The caret where there is no text: a short line across
    fn gap(&self, top: Option<f32>, bottom: Option<f32>) -> El {
        let on = self.body.focused && self.body.lit && self.s.ui.window_focused;
        let line = el().size(20.0, 1.0).fill(if on { self.t.text_1 } else { Color::TRANSPARENT });
        line.key(self.which.caret()).pin(Some(0.0), top, None, bottom).inert()
    }

    fn block(&self, b: &Rc<Block>, pos: usize, path: &mut Vec<usize>, around: Around) -> El {
        let t = self.t;
        let key = self.which.text(path);
        let picked = self.body.draft.sel == Sel::Block(pos);
        let which = self.which;
        let pick = move |s: &mut State, tx: &mut Tx| body::pick_block(s, which, pos, tx);
        let el = match &b.kind {
            Kind::Paragraph | Kind::Heading(_) => col().child(self.text(b, pos + 1, key.clone(), around)),
            Kind::Code(info) => {
                let language = info.split_whitespace().next().unwrap_or_default();
                let code = Around { color: t.text_1, ..around };
                let text = self.text(b, pos + 1, key.clone(), code);
                let frame = col().w_full().px(12.0).py(10.0).radius(R_MD).fill(t.bg_input);
                col()
                    .hover_group_pointer()
                    .child(frame.border(1.0, t.border).border_layout().child(text))
                    .child(code::actions(self.s, which, pos, language, &b.text).group_focus_within(format!("{key}-block")))
            }
            Kind::Quote => {
                let kids = self.stack(&b.kids, pos + 1, path, Around { color: t.text_2, ..around }, None);
                col().pl(15.0).border_sides([0.0, 0.0, 0.0, 3.0], quote_line(t)).children(kids)
            }
            Kind::Bullets { .. } | Kind::Numbers { .. } | Kind::Tasks => self.list(b, pos, path, around),
            Kind::Table => self.table(b, pos, path, around),
            Kind::Rule => col()
                .h(1.0)
                .fill(if picked { t.accent } else { t.border })
                .role("separator")
                .on_press(pick),
            Kind::Image(image) => col().child(self.picture(image, picked, around.color).on_press(pick)),
            // These are drawn by what they are in
            Kind::Note | Kind::Item | Kind::Task(_) | Kind::Row | Kind::Cell { .. } => col(),
        };
        el.key(format!("{key}-block")).w_full()
    }

    /// As in the browser, one that isn't here takes no room, and one that can't be
    /// shown leaves its words
    fn picture(&self, image: &Image, picked: bool, color: Color) -> El {
        let mut picture = match self.pictures.get(&image.src) {
            Some(shown) => {
                let [w, h] = shown.intrinsic_size().unwrap_or([1.0, 1.0]);
                el().w_full().max_w(w).aspect_ratio(w / h).pixels(shown.pixels())
            }
            None if self.pictures.is_lost(&image.src) && !image.alt.is_empty() => {
                let words = text(image.alt.clone()).font(MD.leading(1.65)).color(color);
                let mark = BROKEN.as_ref().map(|mark| el().size(16.0, 16.0).pixels(mark));
                row().w_full().items_start().clip_rounded(R_MD).unselectable().children(mark).child(words.shrink().wrap())
            }
            None => el().w_full(),
        };
        picture = picture.radius(R_MD).role("image").label(image.alt.clone()).cursor(Cursor::Default);
        if picked {
            picture = picture.outline(2.0, 2.0, self.t.accent);
        }
        row().w_full().child(picture)
    }

    // --- Lists ---

    fn list(&self, b: &Block, pos: usize, path: &mut Vec<usize>, around: Around) -> El {
        let t = self.t;
        let mut inside = around;
        match b.kind {
            Kind::Numbers { .. } => inside.in_numbers = true,
            _ => inside.in_bullets = true,
        }
        let mut at = pos + 1;
        let mut out = col().pl(if b.kind == Kind::Tasks { 2.0 } else { INDENT });
        let mut last = 0.0;
        for (i, item) in b.kids.iter().enumerate() {
            let (above, below) = margins(item, None, true);
            path.push(i);
            let line = match item.kind {
                Kind::Task(done) => {
                    let within = if done { Around { color: t.text_3, done, ..inside } } else { inside };
                    let kids = self.framed(&item.kids, at + 1, path, within);
                    row()
                        .gap(8.0)
                        .items_start()
                        .child(self.check(item, at, done).mt(3.5))
                        .child(col().grow(1.0).min_w(0.0).children(kids))
                }
                _ => col().children(self.stack(&item.kids, at + 1, path, inside, None)).child(match b.kind {
                    Kind::Numbers { start, .. } => self.number(start as usize + i, around.in_numbers),
                    _ => self.dot(around.in_bullets),
                }),
            };
            out = out.child(line.key(format!("item-{i}")).w_full().mt(if i > 0 { f32::max(last, above) } else { 0.0 }));
            path.pop();
            at += item.size();
            last = below;
        }
        out
    }

    fn dot(&self, hollow: bool) -> El {
        let dot = if hollow {
            el().size(5.5, 5.5).radius(2.75).border(0.5, self.t.text_3).absolute(-13.25, 9.25)
        } else {
            el().size(5.0, 5.0).radius(2.5).fill(self.t.text_3).absolute(-13.0, 9.6)
        };
        dot.inert()
    }

    fn number(&self, n: usize, letters: bool) -> El {
        let mut mark = String::new();
        if letters && n > 0 {
            let mut n = n;
            while n > 0 {
                mark.insert(0, (b'a' + ((n - 1) % 26) as u8) as char);
                n = (n - 1) / 26;
            }
        } else {
            mark = n.to_string();
        }
        let mark = text(format!("{mark}.\u{a0}")).font(style(&Kind::Paragraph)).color(self.t.text_3);
        mark.align(Align::End).nowrap().w(80.0).absolute(-80.0, 0.0).inert().unselectable()
    }

    fn check(&self, item: &Block, pos: usize, done: bool) -> El {
        static MARK: Icon = Icon {
            name: "note-check",
            view: 100.0,
            body: r#"<path fill="currentColor" d="M22 48L15 55L41 79L85 30L78 23L41 66Z"/>"#,
        };
        let t = self.t;
        let which = self.which;
        let words = item.kids.first().map(|k| k.text.to_string()).filter(|w| !w.is_empty());
        let mut round = row()
            .size(16.0, 16.0)
            .items_center()
            .justify_center()
            .radius(8.0)
            .fill(if done { t.accent } else { Color::TRANSPARENT })
            .border(1.5, if done { t.accent } else { t.border_strong })
            .role("checkbox")
            .label(format!("Task item checkbox for {}", words.unwrap_or_else(|| "empty task item".into())))
            .checked(done)
            .cursor(HAND)
            .hover_border(t.accent)
            .hover_motion(HOVER, HOVER)
            .press_scale(0.9)
            .press_motion(PRESS, PRESS)
            .animated_changes()
            .on_press(move |s: &mut State, tx: &mut Tx| body::tick(s, which, pos, tx));
        if done {
            let grow = Transition::scale(0.6).allow_small_scale().combined(Transition::opacity()).springs(springs(0.2, 0.12));
            round = round.child(icon(&MARK, 13.0).color(t.accent_text).key("mark").transition(grow));
        }
        round
    }

    // --- Tables ---

    /// The lines are shared: half of each is in the cells beside it
    fn table(&self, b: &Block, pos: usize, path: &mut Vec<usize>, around: Around) -> El {
        let t = self.t;
        let across = || el().h(1.0).fill(t.border).inert();
        let mut out = col().padding(0.5);
        let mut row_at = pos + 1;
        for (r, line) in b.kids.iter().enumerate() {
            path.push(r);
            let mut cells = row().key(format!("row-{r}")).w_full().items_stretch();
            let mut at = row_at + 1;
            for (c, cell) in line.kids.iter().enumerate() {
                let header = matches!(cell.kind, Kind::Cell { header: true, .. });
                let within = Around { weight: if header { 600.0 } else { around.weight }, ..around };
                path.push(c);
                // Up to the lines between the cells
                let fill = |color| el().pin(Some(0.5), Some(0.5), Some(0.5), Some(0.5)).fill(color).inert();
                let mut one = col()
                    .key(format!("cell-{c}"))
                    .grow(1.0)
                    .min_w(0.0)
                    .px(10.5)
                    .py(5.5)
                    .children(header.then(|| fill(t.bg_surface_2)))
                    .children(self.framed(&cell.kids, at + 1, path, within))
                    .child(side(t).pin(Some(-0.5), Some(0.5), None, Some(0.5)));
                path.pop();
                if c + 1 == line.kids.len() {
                    one = one.child(side(t).pin(None, Some(0.5), Some(-0.5), Some(0.5)));
                }
                if self.cells.contains(&at) {
                    one = one.child(fill(t.accent_bg));
                }
                cells = cells.child(one);
                at += cell.size();
            }
            path.pop();
            cells = cells.child(across().pin(Some(-0.5), Some(-0.5), Some(-0.5), None));
            if r + 1 == b.kids.len() {
                cells = cells.child(across().pin(Some(-0.5), None, Some(-0.5), Some(-0.5)));
            }
            out = out.child(cells);
            row_at += line.size();
        }
        out
    }

    // --- Text ---

    fn text(&self, b: &Block, start: usize, key: String, around: Around) -> El {
        let t = self.t;
        let mut style = style(&b.kind);
        if matches!(b.kind, Kind::Paragraph | Kind::Heading(4..)) {
            style.weight = around.weight;
        }
        let code = matches!(b.kind, Kind::Code(_));
        let len = b.text.len();
        let mut content = b.text.to_string();
        let head = self.body.draft.sel.head(&self.body.draft.root);
        let typing = matches!(self.body.draft.sel, Sel::Text { .. } | Sel::All);
        let caret = (typing && (start..=start + len).contains(&head)).then(|| head - start);

        // What an input method composes stands at the caret until it is done
        let composed = caret.map(|at| (at, &*self.body.preedit)).filter(|(_, text)| !text.is_empty());
        if let Some((at, text)) = composed {
            content.insert_str(at, text);
        }
        let shift = |i: usize| match composed {
            Some((at, text)) if i >= at && i > 0 => i + text.len(),
            _ => i,
        };

        let (mut spans, mut boxes, mut lines) = (vec![], vec![], vec![]);
        for (range, looks) in b.text.runs() {
            let (from, to) = (shift(range.start), shift(range.end));
            let mut span = Span::new(from, to);
            if looks.bold {
                span = span.weight(bolder(style.weight));
            }
            if looks.italic {
                span = span.italic();
            }
            if looks.code && !code {
                span = span.mono().size(style.size * 0.875).color(mix(t.accent, t.text_1, 0.55));
                let frame = SpanBox::new().bg(fade(t.accent, 0.09)).pad_x(5.0, 5.0).pad_y(1.0, 1.0).radius(4.0);
                boxes.push((from..to, frame));
            }
            if looks.bold || looks.italic || (looks.code && !code) {
                spans.push(span);
            }
            if looks.strike {
                lines.push(TextDecoration::strikethrough(from..to));
            }
            if looks.code || code {
                continue;
            }
            let mut line = range.start;
            for part in b.text[range].split('\n') {
                for tag in tags(part) {
                    let color = tag_color(&part[tag.start + 1..tag.end]);
                    let tag = shift(line + tag.start)..shift(line + tag.end);
                    spans.push(Span::new(tag.start, tag.end).weight(500.0_f32.max(style.weight)).color(color));
                    let frame = SpanBox::new().bg(fade(color, 0.1)).pad_x(3.0, 3.0).pad_y(0.0, 0.0).radius(4.0);
                    boxes.push((tag, frame));
                }
                line += part.len() + 1;
            }
        }
        if around.done {
            lines.push(TextDecoration::strikethrough(0..content.len()).color(t.text_4));
        }
        if let Some((at, text)) = composed {
            lines.push(TextDecoration::underline(at..at + text.len()));
        }

        let mut marks = vec![];
        // Half of what the lines are higher than the letters
        let spare = ((style.line_px() - style.size * 1.362) / 2.0).max(0.0);
        for &(from, to) in &self.selected {
            if from > start + len || to < start {
                continue;
            }
            let (a, z) = (from.max(start) - start, to.min(start + len) - start);
            let mut z = z;
            if to > start + len {
                // The end of the line is selected too
                content.push(' ');
                z = len + 1;
            }
            if a < z {
                marks.push(TextHighlight::new(a..z, t.accent_bg_hover).pad(0.0).radius(0.0).vpad(spare));
            }
        }
        if let Some(at) = caret {
            let on = self.body.focused && self.body.lit && self.s.ui.window_focused && !self.read_only;
            let on = on && self.body.draft.sel.is_empty();
            let at = at + composed.map_or(0, |(_, text)| text.len());
            let color = if on { t.text_1 } else { Color::TRANSPARENT };
            let mark = TextHighlight::caret(at, color).caret_width(1.0).key(self.which.caret());
            marks.push(if self.body.upstream { mark.upstream() } else { mark });
        }

        let mut out = rich(content, spans)
            .key(key)
            .font(style)
            .color(around.color)
            .wrap_anywhere()
            .w_full()
            .min_h(style.line_px())
            .span_boxes(boxes)
            .text_highlights(marks);
        for line in lines {
            out = out.text_decoration(line);
        }
        out
    }
}

/// The torn picture Chrome draws for one it can't show
static BROKEN: LazyLock<Option<Pixels>> = LazyLock::new(|| {
    const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">
<clipPath id="torn"><path d="M0 0H16V7.7L6.6 16H0ZM16 11.7V16H11.1Z"/></clipPath><g clip-path="url(#torn)">
<path fill="#c6d8f8" d="M0 0H10.5L16 5.5V16H0Z"/><path fill="#fff" d="M2 6A1.5 1.5 0 0 1 3.5 4.4A2 2 0 0 1 7 4.4A1 1 0 0 1 8 6Z"/>
<path fill="#5baa3c" d="M1 15C2 12 4.5 9.6 7.8 9.6S13.5 12 15 15Z"/><path fill="#fff" d="M10.5 .5V5.5H15.5Z"/>
<path fill="none" stroke="#9f9f9f" d="M.5 .5H10.5L15.5 5.5V15.5H.5ZM10.5 .5V5.5H15.5"/></g></svg>"##;
    let (w, h, px) = svg_rgba_with_options(SVG, &SvgRasterOptions::new(48)).ok()?;
    Some(Pixels::from_rgba(w, h, px))
});

/// `padding-left: 1.4em`
const INDENT: f32 = 19.6;

fn side(t: &Theme) -> El {
    el().w(1.0).fill(t.border).inert()
}

