//! A note being edited: what the keys do to it, undo, and what typed Markdown
//! turns into.

use super::clip;
use super::doc::*;
use super::edit::*;
use super::tree::*;
use fancy_regex::Regex;
use rune::edit::{KeyPlatform, next_char, next_word_in_on, prev_backspace, prev_word_in};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub struct Draft {
    pub root: Rc<Block>,
    pub refs: Vec<Reference>,
    pub sel: Sel,
    pub looks: Option<Looks>,
    undo: Vec<(Rc<Block>, Sel)>,
    redo: Vec<(Rc<Block>, Sel)>,
    /// When the last change was, and where. The next one is undone together with it
    /// if it comes soon enough and touches it.
    last: Option<(Instant, Vec<(usize, usize)>)>,
    /// The note as it was typed, before a rule changed it
    typed: Option<(Rc<Block>, usize)>,
}

const DEPTH: usize = 100;
const TOGETHER: Duration = Duration::from_millis(500);

/// How much one Backspace or Delete takes
#[derive(Clone, Copy, PartialEq)]
pub enum Much {
    Character,
    Word,
    /// To the end of the paragraph
    Line,
}

impl Draft {
    pub fn new(doc: Doc) -> Self {
        let root = Block::of(Kind::Note, doc.blocks);
        let sel = Sel::near(&root, 0, true);
        Draft { root, refs: doc.refs, sel, looks: None, undo: Vec::new(), redo: Vec::new(), last: None, typed: None }
    }

    pub fn doc(&self) -> Doc {
        Doc { blocks: self.root.kids.clone(), refs: self.refs.clone() }
    }

    pub fn is_empty(&self) -> bool {
        matches!(&self.root.kids[..], [only] if only.is_blank())
    }

    pub fn tr(&self) -> Tr {
        Tr::new(self.root.clone(), self.sel, self.looks.clone())
    }

    pub fn place(&self, pos: usize) -> Place {
        Place::new(&self.root, pos)
    }

    /// Runs a command; nothing changes if it says it does not apply
    pub fn run(&mut self, command: impl FnOnce(&mut Tr) -> bool) -> bool {
        let mut tr = self.tr();
        let done = command(&mut tr);
        if done {
            self.apply(tr);
        }
        done
    }

    /// The first of some commands that applies
    pub fn first(&mut self, commands: &[&dyn Fn(&mut Tr) -> bool]) -> bool {
        commands.iter().any(|command| self.run(command))
    }

    pub fn apply(&mut self, mut tr: Tr) {
        // Deleting all of a note leaves a paragraph, not an empty heading or list
        if tr.changed && self.covers_all() && !has_content(&tr.root) {
            tr.clear_blocks();
        }
        tr.mend();
        if tr.changed {
            let now = Instant::now();
            let near = |spots: &[(usize, usize)]| {
                let first = tr.moves.iter().find(|m| !m.is_empty());
                first.is_none_or(|m| m.iter().any(|&(at, old, _)| spots.iter().any(|&(from, to)| at <= to && at + old >= from)))
            };
            let together = self.last.as_ref().is_some_and(|(at, spots)| now - *at < TOGETHER && near(spots));
            if !together {
                self.undo.push((self.root.clone(), self.sel));
                if self.undo.len() > DEPTH {
                    self.undo.remove(0);
                }
            }
            self.redo.clear();
            self.last = Some((now, spots(tr.moves.last())));
        }
        self.sel = tr.sel();
        self.looks = tr.looks;
        self.root = tr.root;
        self.typed = None;
    }

    fn covers_all(&self) -> bool {
        let first = Sel::near(&self.root, 0, true).from(&self.root);
        let last = Sel::near(&self.root, self.root.inner(), false).to(&self.root);
        !self.sel.is_empty() && self.sel.from(&self.root) == first && self.sel.to(&self.root) == last
    }

    pub fn select(&mut self, sel: Sel) {
        let mut tr = self.tr();
        if tr.sel() != sel {
            tr.select(sel);
            self.apply(tr);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else { return false };
        self.redo.push((self.root.clone(), self.sel));
        self.go_back(before);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else { return false };
        self.undo.push((self.root.clone(), self.sel));
        self.go_back(after);
        true
    }

    fn go_back(&mut self, (root, sel): (Rc<Block>, Sel)) {
        (self.root, self.sel) = (root, sel);
        (self.looks, self.last, self.typed) = (None, None, None);
    }

    // --- The clipboard ---

    /// The selection as text and as a part to put elsewhere
    pub fn copied(&self) -> Option<(String, Slice)> {
        if self.sel.is_empty() {
            return None;
        }
        let ranges = self.sel.ranges(&self.root);
        let (from, to) = (ranges.iter().map(|r| r.0).min()?, ranges.iter().map(|r| r.1).max()?);
        let slice = match self.tr().area().filter(|_| matches!(self.sel, Sel::Cells { .. })) {
            Some(area) => {
                let cells = |row| area.columns.clone().filter_map(|c| area.cell(row, c)).map(|(_, cell)| cell).collect();
                let rows = area.rows.clone().map(|row| Block::of(Kind::Row, cells(row))).collect();
                Slice::of(vec![Node::Block(Block::of(Kind::Table, rows))])
            }
            None => Slice::with_parents(&self.root, from, to),
        };
        Some((clip::to_text(&self.root, from, to), slice))
    }

    /// What another program copied. `plain`: only its text, as the keys for that ask.
    pub fn paste_from(&mut self, html: Option<&str>, text: &str, plain: bool) {
        let at = self.place(self.sel.from(&self.root));
        let in_code = at.parent().kind.is_code();
        let slice = match html {
            Some(html) if !plain && !in_code => clip::from_html(html),
            _ => clip::from_text(text, &Looks { link: None, ..at.looks() }, in_code),
        };
        self.paste(&slice, true);
    }

    /// `typed`: Markdown signs in it turn into looks, as when typing
    pub fn paste(&mut self, slice: &Slice, typed: bool) {
        let mut tr = self.tr();
        let since = tr.moves.len();
        match &slice.content[..] {
            [Node::Block(block)] if block.kind == Kind::Table && tr.paste_cells(block) => {}
            [Node::Block(block)] if slice.start == 0 && slice.end == 0 => tr.paste_block(block.clone()),
            _ => tr.paste(slice),
        }
        if typed && let Some(&(from, _, new)) = tr.moves.get(since).and_then(|m| m.first()) {
            pasted_signs(&mut tr, from, from + new);
        }
        self.apply(tr);
    }

    // --- Keys ---

    pub fn type_text(&mut self, text: &str) {
        let (from, to) = (self.sel.from(&self.root), self.sel.to(&self.root));
        if !self.run_rules(from, to, text) {
            let mut tr = self.tr();
            tr.insert_text(text);
            self.apply(tr);
        }
    }

    pub fn enter(&mut self) {
        if let Some(pos) = self.sel.caret()
            && self.run_rules(pos, pos, "\n")
        {
            return;
        }
        self.first(&[
            &|tr| tr.split_item(&Kind::Task(false)),
            &leave_code_after_blank_lines,
            &|tr| tr.split_item(&Kind::Item),
            &Tr::new_line_in_code,
            &Tr::paragraph_near,
            &Tr::lift_empty,
            &Tr::split_block,
        ]);
    }

    pub fn backspace(&mut self, much: Much) {
        if self.first(&[&Tr::delete_cells, &clear_code]) || self.undo_rule() {
            return;
        }
        let done = self.first(&[&Tr::clear_first, &Tr::delete_selection, &Tr::join_backward, &Tr::select_backward]);
        if !done {
            self.delete_text(false, much);
        }
    }

    pub fn delete(&mut self, much: Much) {
        let done = self.first(&[
            &Tr::delete_cells,
            &Tr::delete_selection,
            &Tr::delete_current,
            &Tr::join_forward,
            &Tr::select_forward,
        ]);
        if !done {
            self.delete_text(true, much);
        }
    }

    fn delete_text(&mut self, forward: bool, much: Much) {
        let Some(pos) = self.sel.caret() else { return };
        let at = self.place(pos);
        let (text, i) = (&at.parent().text, at.offset());
        let to = match (forward, much) {
            (false, Much::Character) => prev_backspace(text, i),
            (true, Much::Character) => next_char(text, i),
            (false, Much::Word) => prev_word_in(text, i, &[]),
            (true, Much::Word) => next_word(text, i),
            (false, Much::Line) => text[..i].rfind('\n').map_or(0, |n| n + 1),
            (true, Much::Line) => text[i..].find('\n').map_or(text.len(), |n| i + n),
        };
        // Right before a line break "to the end of the line" takes the break
        let to = if to == i { if forward { next_char(text, i) } else { prev_backspace(text, i) } } else { to };
        let start = at.start(at.depth());
        let (from, to) = (start + i.min(to), start + i.max(to));
        self.run(|tr| {
            // Looks stay as they were in front of what goes
            tr.delete(from, to)
        });
    }

    /// False: the focus may go on to the next control
    pub fn tab(&mut self, back: bool) -> bool {
        let at = self.place(self.sel.from(&self.root));
        if at.find(|k| *k == Kind::Table).is_some() {
            return self.run(|tr| tr.tab_in_table(!back));
        }
        if at.parent().kind.is_code() {
            if back { self.outdent_code(&at) } else { self.indent_code(&at) }
        } else if let Some(d) = at.find(Kind::is_item) {
            let item = at.node(d).kind.clone();
            self.run(|tr| if back { tr.lift_item(&item) } else { tr.sink_item(&item) });
        }
        true
    }

    /// Two spaces at the caret, or before each line of the selection
    fn indent_code(&mut self, at: &Place) {
        let mut tr = self.tr();
        if self.sel.is_empty() {
            tr.insert_text("  ");
        } else {
            let (first, start) = (at.offset(), at.start(at.depth()));
            let text = &at.parent().text;
            let last = (self.sel.to(&self.root) - start).min(text.len());
            let mut lines = Vec::new();
            let mut line = 0;
            for part in text.split('\n') {
                if line + part.len() >= first && line <= last {
                    lines.push(line);
                }
                line += part.len() + 1;
            }
            for line in lines.into_iter().rev() {
                tr.insert_text_at("  ", start + line);
            }
        }
        self.apply(tr);
    }

    fn outdent_code(&mut self, at: &Place) {
        let before = &at.parent().text[..at.offset()];
        let spaces = before.len() - before.trim_end_matches(' ').len();
        if self.sel.is_empty() && spaces > 0 {
            self.run(|tr| tr.delete(at.pos - spaces.min(2), at.pos));
        }
    }

    /// Right at the end of a paragraph that ends in code: a space after it that is none
    pub fn leave_inline_code(&mut self) -> bool {
        let Some(pos) = self.sel.caret() else { return false };
        let at = self.place(pos);
        if at.offset() < at.parent().inner() || !self.looks.clone().unwrap_or_else(|| at.looks()).code {
            return false;
        }
        self.run(|tr| {
            tr.looks = Some(Looks { code: false, ..at.looks() });
            tr.insert_text(" ");
            true
        })
    }

    // --- Typed Markdown ---

    /// Backspace right after a rule brings back what was typed
    fn undo_rule(&mut self) -> bool {
        let Some((root, pos)) = self.typed.take() else { return false };
        self.run(|tr| {
            tr.root = root;
            tr.select(Sel::at(pos));
            tr.moves.push(Vec::new());
            tr.select(Sel::at(pos));
            tr.changed = true;
            true
        })
    }

    fn run_rules(&mut self, from: usize, to: usize, text: &str) -> bool {
        let at = self.place(from);
        if !at.in_text() || at.parent().kind.is_code() {
            return false;
        }
        let line = &at.parent().text;
        let near_code = line.runs().any(|(r, looks)| looks.code && r.start <= at.offset() && at.offset() <= r.end);
        if near_code {
            return false;
        }
        // A line break is no white space to the rules, and nothing starts after one
        let before = format!("{}{text}", line[..at.offset()].replace('\n', "\u{1}"));
        for (rule, find) in RULES.iter() {
            let Ok(Some(found)) = find.captures(&*before) else { continue };
            let whole = found.get(0).map_or("", |m| m.as_str());
            let mut tr = self.tr();
            let start = (from + text.len()).saturating_sub(whole.len());
            if rule.run(&mut tr, start, to, whole, &found) {
                let mut typed = self.tr();
                typed.insert_text(text);
                let typed = (typed.root, from + text.len());
                self.apply(tr);
                self.typed = Some(typed);
                return true;
            }
        }
        false
    }
}

/// The end of the word after `i`; on Windows the start of the one after that
pub fn next_word(text: &str, i: usize) -> usize {
    let platform = if cfg!(windows) { KeyPlatform::Windows } else { KeyPlatform::Mac };
    next_word_in_on(text, i, &[], platform)
}

fn spots(moves: Option<&Moves>) -> Vec<(usize, usize)> {
    let mut diff = 0;
    let mut out = Vec::new();
    for &(at, old, new) in moves.into_iter().flatten() {
        let from = (at as isize + diff) as usize;
        out.push((from, from + new));
        diff += new as isize - old as isize;
    }
    out
}

fn has_content(block: &Block) -> bool {
    block.kind.is_leaf() || !block.text.is_empty() || block.kids.iter().any(|b| has_content(b))
}

/// Backspace in an empty code block, or at the start of one the note begins with
fn clear_code(tr: &mut Tr) -> bool {
    let Some(pos) = tr.sel().caret() else { return false };
    let at = Place::new(&tr.root, pos);
    at.parent().kind.is_code() && (pos == 1 || at.parent().text.is_empty()) && tr.clear_blocks()
}

/// The third Enter at the end of a code block leaves it
fn leave_code_after_blank_lines(tr: &mut Tr) -> bool {
    let Some(pos) = tr.sel().caret() else { return false };
    let at = Place::new(&tr.root, pos);
    let text = &at.parent().text;
    if !at.parent().kind.is_code() || at.offset() < text.len() || !text.ends_with("\n\n") {
        return false;
    }
    tr.delete(pos - 2, pos);
    tr.leave_code()
}

/// `**bold**` and the like in pasted text
fn pasted_signs(tr: &mut Tr, from: usize, to: usize) {
    let since = tr.moves.len();
    for (look, find) in PASTED.iter() {
        let root = tr.root.clone();
        let (from, to) = (tr.map(since, from, false), tr.map(since, to, true));
        let mut found = Vec::new();
        visit(&root, from, to, &mut |block, pos| {
            if block.kind.is_text() && !block.kind.is_code() {
                let start = pos + 1;
                let first = from.clamp(start, start + block.text.len()) - start;
                let last = to.clamp(start, start + block.text.len()) - start;
                let text = block.text[first..last].replace('\n', "\u{1}");
                for captures in find.captures_iter(&*text).flatten() {
                    let (Some(signs), Some(inner)) = (captures.get(1), captures.get(2)) else { continue };
                    let code = block.text.cut(first + signs.start()..first + signs.end()).runs().any(|(_, looks)| looks.code);
                    if !code {
                        let at = |i: usize| start + first + i;
                        found.push([at(signs.start()), at(inner.start()), at(inner.end()), at(signs.end())]);
                    }
                }
            }
            true
        });
        for [start, inner, inner_end, end] in found.into_iter().rev() {
            tr.delete(inner_end, end);
            tr.delete(start, inner);
            tr.set_look(start, start + inner_end - inner, *look, true);
        }
    }
}

static PASTED: LazyLock<Vec<(Look, Regex)>> = LazyLock::new(|| {
    let rules = [
        (Look::Strike, r"(?:^|\s)(~~(?!\s+~~)((?:[^~]+))~~(?!\s+~~))"),
        (Look::Italic, r"(?:^|\s)(\*(?!\s+\*)((?:[^*]+))\*(?!\s+\*))"),
        (Look::Italic, r"(?:^|\s)(_(?!\s+_)((?:[^_]+))_(?!\s+_))"),
        (Look::Code, r"(?<!`)(`([^`]+)`)(?!`)"),
        (Look::Bold, r"(?:^|\s)(\*\*(?!\s+\*\*)((?:[^*]+))\*\*(?!\s+\*\*))"),
        (Look::Bold, r"(?:^|\s)(__(?!\s+__)((?:[^_]+))__(?!\s+__))"),
    ];
    rules.into_iter().filter_map(|(look, find)| Some((look, Regex::new(find).ok()?))).collect()
});

enum Rule {
    Picture,
    Task,
    Code,
    Heading(u8),
    Bullets,
    Numbers,
    Quote,
    Rule,
    Look(Look),
}

/// In the order they are tried
static RULES: LazyLock<Vec<(Rule, Regex)>> = LazyLock::new(|| {
    let rules = [
        (Rule::Picture, r#"(?:^|\s)(!\[(.+|:?)]\((\S+)(?:(?:\s+)["'](\S+)["'])?\))$"#),
        (Rule::Task, r"^\s*(\[([( |x])?\])\s$"),
        (Rule::Code, r"^```([a-z]+)?[\s\n]$"),
        (Rule::Code, r"^~~~([a-z]+)?[\s\n]$"),
        (Rule::Look(Look::Strike), r"(?:^|\s)(~~(?!\s+~~)((?:[^~]+))~~(?!\s+~~))$"),
        (Rule::Numbers, r"^(\d+)\.\s$"),
        (Rule::Look(Look::Italic), r"(?:^|\s)(\*(?!\s+\*)((?:[^*]+))\*(?!\s+\*))$"),
        (Rule::Look(Look::Italic), r"(?:^|\s)(_(?!\s+_)((?:[^_]+))_(?!\s+_))$"),
        (Rule::Rule, r"^(?:---|—-|___\s|\*\*\*\s)$"),
        (Rule::Heading(1), r"^(#{1,1})\s$"),
        (Rule::Heading(2), r"^(#{1,2})\s$"),
        (Rule::Heading(3), r"^(#{1,3})\s$"),
        // Nothing but the text before the signs is kept as it is: TipTap took the
        // character right before the first one with them
        (Rule::Look(Look::Code), r"(?<!`)(`([^`]+)`)$"),
        (Rule::Bullets, r"^\s*([-+*])\s$"),
        (Rule::Look(Look::Bold), r"(?:^|\s)(\*\*(?!\s+\*\*)((?:[^*]+))\*\*(?!\s+\*\*))$"),
        (Rule::Look(Look::Bold), r"(?:^|\s)(__(?!\s+__)((?:[^_]+))__(?!\s+__))$"),
        (Rule::Quote, r"^\s*>\s$"),
    ];
    rules.into_iter().filter_map(|(rule, find)| Some((rule, Regex::new(find).ok()?))).collect()
});

impl Rule {
    /// `from..to` is what is matched, without the character that is being typed
    fn run(&self, tr: &mut Tr, from: usize, to: usize, whole: &str, found: &fancy_regex::Captures<str>) -> bool {
        let group = |i: usize| found.get(i).map(|m| m.as_str());
        match self {
            Rule::Heading(level) => self.set_block(tr, from, to, &Kind::Heading(*level)),
            Rule::Code => self.set_block(tr, from, to, &Kind::Code(group(1).unwrap_or_default().into())),
            Rule::Quote => wrap(tr, from, to, &Kind::Quote, |_| true),
            Rule::Bullets => wrap(tr, from, to, &Kind::Bullets { tight: true }, |_| true),
            Rule::Numbers => {
                let Some(start) = group(1).and_then(|n| n.parse().ok()) else { return false };
                let goes_on = |before: &Block| {
                    matches!(before.kind, Kind::Numbers { start: first, .. } if u64::from(first) + before.kids.len() as u64 == u64::from(start))
                };
                wrap(tr, from, to, &Kind::Numbers { start, tight: true }, goes_on)
            }
            Rule::Task => wrap(tr, from, to, &Kind::Task(group(2) == Some("x")), |_| false),
            Rule::Rule => {
                let since = tr.moves.len();
                if !tr.replace(from - 1, from - 1, &Slice::of(vec![Node::Block(blank(&Kind::Rule))])) {
                    return false;
                }
                tr.delete_mapped(since, from, to);
                true
            }
            Rule::Picture => {
                let Some(link) = group(1) else { return false };
                let image = Image {
                    src: group(3).unwrap_or_default().into(),
                    alt: group(2).unwrap_or_default().into(),
                    title: group(4).unwrap_or_default().into(),
                    link: None,
                };
                let start = from + whole.len() - link.len();
                let picture = Block::of(Kind::Image(Rc::new(image)), Vec::new());
                tr.replace(start, to, &Slice::of(vec![Node::Block(picture)]))
            }
            Rule::Look(look) => {
                let (Some(signs), Some(inner)) = (group(1), group(2)) else { return false };
                let start = from + whole.len() - signs.len();
                let sign = signs.find(inner).unwrap_or(0);
                // The last of the closing signs is not in the note yet
                tr.delete(start + sign + inner.len(), to);
                tr.delete(start, start + sign);
                tr.set_look(start, start + inner.len(), *look, true);
                let mut next = Place::new(&tr.root, start + inner.len()).looks();
                next.set(*look, false);
                tr.looks = Some(next);
                true
            }
        }
    }

    fn set_block(&self, tr: &mut Tr, from: usize, to: usize, kind: &Kind) -> bool {
        let at = Place::new(&tr.root, from);
        let up = at.depth() - 1;
        if !at.node(up).can_hold(at.index(up), at.index_after(up), kind) {
            return false;
        }
        tr.delete(from, to);
        tr.set_blocks(from, from, kind);
        true
    }
}

fn wrap(tr: &mut Tr, from: usize, to: usize, kind: &Kind, joins: impl Fn(&Block) -> bool) -> bool {
    tr.delete(from, to);
    if !tr.wrap_at(from, kind) {
        return false;
    }
    let border = Place::new(&tr.root, from - 1);
    if border.node_before().is_some_and(|b| b.kind.same(kind) && joins(b)) {
        tr.join_at(from - 1);
    }
    true
}
