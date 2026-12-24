//! What can be done to a note: the selection and the changes the keys and the
//! toolbar make. The commands are those of TipTap and ProseMirror under it, by
//! their names, so typing in a note goes as it always did.

use super::doc::*;
use super::fit::*;
use super::tree::*;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sel {
    Text { anchor: usize, head: usize },
    /// The whole block that starts here, as a picture
    Block(usize),
    /// Between two blocks where no text can be, as above a table that comes first
    Gap(usize),
    /// Cells of a table, by where the first and the last start
    Cells { anchor: usize, head: usize },
    All,
}

impl Sel {
    pub fn at(pos: usize) -> Self {
        Sel::Text { anchor: pos, head: pos }
    }

    /// Where the caret is, if this is no more than one
    pub fn caret(&self) -> Option<usize> {
        match *self {
            Sel::Text { anchor, head } if anchor == head => Some(head),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.caret().is_some() || matches!(self, Sel::Gap(_))
    }

    /// The parts of the note in it
    pub fn ranges(&self, root: &Rc<Block>) -> Vec<(usize, usize)> {
        match *self {
            Sel::Text { anchor, head } => vec![(anchor.min(head), anchor.max(head))],
            Sel::Block(pos) => vec![(pos, pos + block_at(root, pos).map_or(0, |b| b.size()))],
            Sel::Gap(pos) => vec![(pos, pos)],
            Sel::All => vec![(0, root.inner())],
            Sel::Cells { anchor, head } => {
                let Some(area) = Area::of(root, anchor, head) else { return vec![(head, head)] };
                let mut cells = area.cells();
                // The head comes first, which is where typing goes
                cells.sort_by_key(|(pos, _)| *pos != head);
                cells.into_iter().map(|(pos, cell)| (pos + 1, pos + 1 + cell.inner())).collect()
            }
        }
    }

    pub fn from(&self, root: &Rc<Block>) -> usize {
        self.ranges(root)[0].0
    }

    pub fn to(&self, root: &Rc<Block>) -> usize {
        self.ranges(root)[0].1
    }

    pub fn head(&self, root: &Rc<Block>) -> usize {
        match *self {
            Sel::Text { head, .. } | Sel::Cells { head, .. } => head,
            Sel::Gap(pos) => pos,
            Sel::Block(_) | Sel::All => self.to(root),
        }
    }

    /// The place for a caret closest to `pos`, first looked for after it or before it
    pub fn near(root: &Rc<Block>, pos: usize, forward: bool) -> Sel {
        let at = Place::new(root, pos);
        Sel::find(&at, forward, false).or_else(|| Sel::find(&at, !forward, false)).unwrap_or(Sel::All)
    }

    /// The next place for a caret, or the next picture or rule
    pub fn find(at: &Place, forward: bool, text_only: bool) -> Option<Sel> {
        if at.in_text() {
            return Some(Sel::at(at.pos));
        }
        (0..=at.depth()).rev().find_map(|d| {
            let (pos, index) = match d == at.depth() {
                true => (at.pos, at.index(d)),
                false if forward => (at.after(d + 1), at.index(d) + 1),
                false => (at.before(d + 1), at.index(d)),
            };
            find_inside(at.node(d), pos, index, forward, text_only)
        })
    }

    /// Text from one place to another, or as close as there is text
    pub fn between(root: &Rc<Block>, anchor: usize, head: usize) -> Sel {
        let forward = anchor >= head;
        let text = |pos: usize, forward: bool| {
            let at = Place::new(root, pos);
            let found = Sel::find(&at, forward, true).or_else(|| Sel::find(&at, !forward, true));
            found.map(|sel| sel.head(root))
        };
        let Some(to) = text(head, forward) else { return Sel::near(root, head, forward) };
        let from = if anchor == head { to } else { text(anchor, !forward).unwrap_or(to) };
        let from = if anchor != head && (from < to) != (anchor < head) { to } else { from };
        Sel::Text { anchor: from, head: to }
    }

    fn moved(self, root: &Rc<Block>, moves: &[Moves]) -> Sel {
        let map = |pos, after| moves.iter().fold(pos, |pos, m| moved(m, pos, after).0);
        match self {
            Sel::Text { anchor, head } => {
                let (anchor, head) = (map(anchor, true), map(head, true));
                if !Place::new(root, head).in_text() {
                    return Sel::near(root, head, true);
                }
                Sel::Text { anchor: if Place::new(root, anchor).in_text() { anchor } else { head }, head }
            }
            Sel::Block(pos) => {
                let (mut at, mut gone) = (pos, false);
                for m in moves {
                    let (next, lost) = moved(m, at, true);
                    (at, gone) = (next, gone || lost);
                }
                if gone || block_at(root, at).is_none() { Sel::near(root, at, true) } else { Sel::Block(at) }
            }
            Sel::Gap(pos) => {
                let pos = map(pos, true);
                if is_gap(&Place::new(root, pos)) { Sel::Gap(pos) } else { Sel::near(root, pos, true) }
            }
            Sel::Cells { anchor, head } => {
                let (anchor, head) = (map(anchor, true), map(head, true));
                if Area::of(root, anchor, head).is_some() {
                    Sel::Cells { anchor, head }
                } else {
                    Sel::between(root, anchor, head)
                }
            }
            Sel::All => Sel::All,
        }
    }
}

fn find_inside(node: &Rc<Block>, pos: usize, index: usize, forward: bool, text_only: bool) -> Option<Sel> {
    if node.kind.is_text() {
        return Some(Sel::at(pos));
    }
    let mut pos = pos;
    let kids: Box<dyn Iterator<Item = &Rc<Block>>> =
        if forward { Box::new(node.kids[index..].iter()) } else { Box::new(node.kids[..index].iter().rev()) };
    for kid in kids {
        if kid.kind.is_leaf() {
            if !text_only {
                return Some(Sel::Block(if forward { pos } else { pos - 1 }));
            }
        } else {
            let (inner, index) = if forward { (pos + 1, 0) } else { (pos - 1, kid.kids.len()) };
            if let Some(found) = find_inside(kid, inner, index, forward, text_only) {
                return Some(found);
            }
        }
        pos = if forward { pos + kid.size() } else { pos - kid.size() };
    }
    None
}

// --- Between blocks ---

/// Whether a caret has to be able to stand here because no text is next to it
pub fn is_gap(at: &Place) -> bool {
    let holds_text = matches!(at.parent().kind, Kind::Note | Kind::Quote | Kind::Item | Kind::Task(_) | Kind::Cell { .. });
    holds_text && is_shut(at, false) && is_shut(at, true)
}

fn is_shut(at: &Place, after: bool) -> bool {
    for d in (0..=at.depth()).rev() {
        let (parent, index) = (at.node(d), if after { at.index_after(d) } else { at.index(d) });
        let next = if after { parent.kids.get(index) } else { index.checked_sub(1).map(|i| &parent.kids[i]) };
        let Some(mut next) = next else {
            if parent.kind.is_closed() {
                return true;
            }
            continue;
        };
        loop {
            if next.kind.is_text() {
                return false;
            }
            let inner = if after { next.kids.first() } else { next.kids.last() };
            match inner {
                Some(inner) if !next.kind.is_closed() => next = inner,
                _ => return true,
            }
        }
    }
    true
}

pub fn find_gap(root: &Rc<Block>, from: &Place, forward: bool, must_move: bool) -> Option<usize> {
    if !must_move && is_gap(from) {
        return Some(from.pos);
    }
    let step = |pos: usize| if forward { pos + 1 } else { pos - 1 };
    let mut pos = from.pos;
    let mut d = from.depth();
    let mut next = loop {
        let kids = &from.node(d).kids;
        let next = if forward { kids.get(from.index_after(d)) } else { from.index(d).checked_sub(1).map(|i| &kids[i]) };
        if let Some(next) = next {
            break next;
        }
        if d == 0 {
            return None;
        }
        d -= 1;
        pos = step(pos);
        if is_gap(&Place::new(root, pos)) {
            return Some(pos);
        }
    };
    while let Some(inner) = if forward { next.kids.first() } else { next.kids.last() } {
        next = inner;
        pos = step(pos);
        if is_gap(&Place::new(root, pos)) {
            return Some(pos);
        }
    }
    None
}

// --- Tables ---

/// Some cells of a table that touch, as rows and columns
pub struct Area {
    pub table: Rc<Block>,
    /// Where the first row starts
    pub start: usize,
    pub rows: std::ops::Range<usize>,
    pub columns: std::ops::Range<usize>,
}

impl Area {
    /// All between two cells, if they are in one table
    pub fn of(root: &Rc<Block>, a: usize, b: usize) -> Option<Area> {
        let (a, b) = (Place::new(root, a), Place::new(root, b));
        let is_cell = |p: &Place| p.parent().kind == Kind::Row && p.node_after().is_some();
        if !is_cell(&a) || !is_cell(&b) || a.depth() != b.depth() {
            return None;
        }
        let (d, up) = (a.depth(), a.depth() - 1);
        if a.start(up) != b.start(up) {
            return None;
        }
        let span = |x: usize, y: usize| x.min(y)..x.max(y) + 1;
        Some(Area {
            table: a.node(up).clone(),
            start: a.start(up),
            rows: span(a.index(up), b.index(up)),
            columns: span(a.index(d), b.index(d)),
        })
    }

    pub fn cell(&self, row: usize, column: usize) -> Option<(usize, Rc<Block>)> {
        let cells = &self.table.kids.get(row)?.kids;
        let cell = cells.get(column)?;
        let above: usize = self.table.kids[..row].iter().map(|r| r.size()).sum();
        let left: usize = cells[..column].iter().map(|c| c.size()).sum();
        Some((self.start + above + 1 + left, cell.clone()))
    }

    pub fn cells(&self) -> Vec<(usize, Rc<Block>)> {
        self.rows.clone().flat_map(|r| self.columns.clone().filter_map(move |c| self.cell(r, c))).collect()
    }
}

/// Where the cell around a place starts
pub fn cell_around(at: &Place) -> Option<usize> {
    if at.parent().kind == Kind::Row && at.node_after().is_some() {
        return Some(at.pos);
    }
    at.find(|k| matches!(k, Kind::Cell { .. })).map(|d| at.before(d))
}

/// The cell next to one, across rows (`down`) or in its row
pub fn next_cell(root: &Rc<Block>, cell: usize, down: bool, forward: bool) -> Option<usize> {
    let area = Area::of(root, cell, cell)?;
    let step = |n: usize| if forward { Some(n + 1) } else { n.checked_sub(1) };
    let (row, column) = (area.rows.start, area.columns.start);
    let (row, column) = if down { (step(row)?, column) } else { (row, step(column)?) };
    area.cell(row, column).map(|(pos, _)| pos)
}

// --- Changes ---

/// Changes that belong together, and what they leave selected
#[derive(Clone, Debug)]
pub struct Tr {
    pub root: Rc<Block>,
    sel: Sel,
    /// How many changes the selection has seen
    seen: usize,
    /// The looks picked for what is typed next, where they are not those around it
    pub looks: Option<Looks>,
    pub moves: Vec<Moves>,
    pub changed: bool,
}

impl Tr {
    pub fn new(root: Rc<Block>, sel: Sel, looks: Option<Looks>) -> Self {
        Tr { root, sel, seen: 0, looks, moves: Vec::new(), changed: false }
    }

    pub fn sel(&self) -> Sel {
        if self.seen == self.moves.len() { self.sel } else { self.sel.moved(&self.root, &self.moves[self.seen..]) }
    }

    pub fn select(&mut self, sel: Sel) {
        self.sel = sel;
        self.seen = self.moves.len();
        self.looks = None;
    }

    fn at(&self, pos: usize) -> Place {
        Place::new(&self.root, pos)
    }

    fn from(&self) -> Place {
        self.at(self.sel().from(&self.root))
    }

    fn to(&self) -> Place {
        self.at(self.sel().to(&self.root))
    }

    fn caret(&self) -> Option<Place> {
        self.sel().caret().map(|pos| self.at(pos)).filter(Place::in_text)
    }

    /// Where a position from before the last changes is now
    pub fn map(&self, since: usize, pos: usize, after: bool) -> usize {
        self.moves[since..].iter().fold(pos, |pos, m| moved(m, pos, after).0)
    }

    fn step(&mut self, step: Step) {
        self.root = step.apply(&self.root);
        self.moves.push(step.moves());
        self.looks = None;
        self.changed = true;
    }

    fn step_if(&mut self, step: Option<Step>) -> bool {
        let some = step.is_some();
        if let Some(step) = step {
            self.step(step);
        }
        some
    }

    pub fn replace(&mut self, from: usize, to: usize, slice: &Slice) -> bool {
        self.step_if(fit(&self.root, from, to, slice))
    }

    pub fn delete(&mut self, from: usize, to: usize) -> bool {
        self.replace(from, to, &Slice::default())
    }

    /// Deletes what was at `from..to` before the change numbered `since`
    pub fn delete_mapped(&mut self, since: usize, from: usize, to: usize) {
        self.delete(self.map(since, from, true), self.map(since, to, true));
    }

    fn insert(&mut self, pos: usize, block: Rc<Block>) -> bool {
        self.replace(pos, pos, &Slice::of(vec![Node::Block(block)]))
    }

    /// The caret goes to the end of what the change numbered `since` or a later one put in
    fn select_inserted(&mut self, since: usize, forward: bool) {
        if self.moves.len() <= since {
            return;
        }
        let end = self.moves.last().and_then(|m| {
            let first = m.iter().find(|(_, old, new)| *old > 0 || *new > 0)?;
            Some(first.0 + first.2)
        });
        if let Some(end) = end {
            self.select(Sel::near(&self.root, end, forward));
        }
    }

    /// Puts a part of a note in the place of the selection
    pub fn paste(&mut self, slice: &Slice) {
        if slice.size() == 0 {
            self.delete_selection();
            return;
        }
        let sel = self.sel();
        if let Sel::Cells { .. } = sel {
            self.replace_cells(slice);
            return;
        }
        let since = self.moves.len();
        let (from, to) = sel.ranges(&self.root)[0];
        self.step_if(replace_range(&self.root, from, to, slice));
        let mut nodes = slice.content.clone();
        let mut in_text = false;
        for _ in 0..slice.end {
            let Some(last) = nodes.last().cloned() else { break };
            in_text = last.kind().is_some_and(Kind::is_text);
            nodes = last.content();
        }
        let ends_in_text = nodes.last().map_or(in_text, |n| n.kind().is_none());
        self.select_inserted(since, !ends_in_text);
    }

    fn replace_cells(&mut self, slice: &Slice) {
        let since = self.moves.len();
        let nothing = Slice::default();
        for (i, (from, to)) in self.sel().ranges(&self.root).into_iter().enumerate() {
            let (from, to) = (self.map(since, from, true), self.map(since, to, true));
            self.replace(from, to, if i == 0 { slice } else { &nothing });
        }
    }

    /// Puts one block in the place of the selection
    pub fn paste_block(&mut self, block: Rc<Block>) {
        let since = self.moves.len();
        for (i, (from, to)) in self.sel().ranges(&self.root).into_iter().enumerate() {
            let (from, to) = (self.map(since, from, true), self.map(since, to, true));
            if i > 0 {
                self.step_if(delete_range(&self.root, from, to));
            } else {
                self.step_if(insert_block(&self.root, from, to, block.clone()));
                self.select_inserted(since, true);
            }
        }
    }

    /// Puts a picture at the caret, which goes behind it: typing on must not replace it
    pub fn insert_picture(&mut self, image: Image) {
        let block = Block::of(Kind::Image(Rc::new(image)), Vec::new());
        self.paste_block(block.clone());
        let mut end = None;
        visit(&self.root, 0, self.root.inner(), &mut |b, pos| {
            if Rc::ptr_eq(b, &block) {
                end = Some(pos + 1);
            }
            true
        });
        if let Some(end) = end {
            let gap = is_gap(&Place::new(&self.root, end));
            self.select(if gap { Sel::Gap(end) } else { Sel::near(&self.root, end, true) });
        }
    }

    /// The looks of what is typed over the selection
    fn typed_looks(&self, from: &Place, to: &Place) -> Looks {
        if let Some(looks) = &self.looks {
            return looks.clone();
        }
        if from.pos == to.pos || !from.in_text() || from.offset() == from.parent().inner() {
            return from.looks();
        }
        // Those of the first character it replaces
        let mut looks = from.parent().text.looks_at(from.offset() + 1);
        let next = || to.in_text().then(|| to.parent().text.looks_at(to.offset() + 1).link).flatten();
        if looks.link.is_some() && next() != looks.link {
            looks.link = None;
        }
        looks
    }

    /// Types over the selection
    pub fn insert_text(&mut self, text: &str) {
        let since = self.moves.len();
        let ranges = self.sel().ranges(&self.root);
        let looks = self.typed_looks(&self.at(ranges[0].0), &self.at(ranges[0].1));
        let mut typed = Text::default();
        typed.push(text, &looks);
        for (i, (from, to)) in ranges.into_iter().enumerate() {
            let (from, to) = (self.map(since, from, true), self.map(since, to, true));
            if i > 0 {
                self.step_if(delete_range(&self.root, from, to));
            } else {
                self.step_if(replace_range(&self.root, from, to, &Slice::of(vec![Node::Text(typed.clone())])));
                self.select_inserted(since, false);
            }
        }
    }

    pub fn insert_text_at(&mut self, text: &str, at: usize) {
        let place = self.at(at);
        let mut typed = Text::default();
        typed.push(text, &place.looks());
        self.step(Step::replace(at, at, Slice::of(vec![Node::Text(typed)])));
    }

    fn keep_looks(&mut self, looks: Looks) {
        if self.looks.clone().unwrap_or_else(|| self.from().looks()) != looks {
            self.looks = Some(looks);
        }
    }

    pub fn delete_selection(&mut self) -> bool {
        let sel = self.sel();
        if sel.is_empty() {
            return false;
        }
        let since = self.moves.len();
        match sel {
            Sel::All => {
                self.delete(0, self.root.inner());
                self.select(Sel::near(&self.root, 0, true));
            }
            Sel::Cells { .. } => self.replace_cells(&Slice::default()),
            _ => {
                let (from, to) = (self.from(), self.to());
                let looks = self.typed_looks(&from, &to);
                self.step_if(delete_range(&self.root, from.pos, to.pos));
                self.select_inserted(since, true);
                if from.in_text() && from.offset() < from.parent().inner() {
                    self.keep_looks(looks);
                }
            }
        }
        true
    }

    /// Cells pasted in a table take the place of its cells, from the selected one
    /// on; it grows if they need more room
    pub fn paste_cells(&mut self, pasted: &Block) -> bool {
        let Some(area) = self.area() else { return false };
        let of = |sel: Sel, n: usize, pasted: usize| if matches!(sel, Sel::Cells { .. }) { n } else { pasted };
        let width = pasted.kids.iter().map(|r| r.kids.len()).max().unwrap_or(0);
        let height = pasted.kids.len();
        if width == 0 {
            return false;
        }
        // Selected cells are filled, with the pasted ones over and over
        let (rows, columns) = (of(self.sel(), area.rows.len(), height), of(self.sel(), area.columns.len(), width));
        let mut table = (*area.table).clone();
        for row in 0..rows {
            let at = area.rows.start + row;
            if at == table.kids.len() {
                table.kids.push(Block::of(Kind::Row, Vec::new()));
            }
            let mut cells = table.kids[at].kids.clone();
            for column in 0..columns {
                let at = area.columns.start + column;
                while cells.len() <= at {
                    cells.push(blank(&Kind::Cell { header: false, align: Align::Unset }));
                }
                if let Some(cell) = pasted.kids[row % height].kids.get(column % width) {
                    cells[at] = cell.clone();
                }
            }
            table.kids[at] = Block::of(Kind::Row, cells);
        }
        let end = area.start + area.table.inner();
        let content = table.kids.iter().cloned().map(Node::Block).collect();
        self.step(Step::replace(area.start, end, Slice::of(content)));
        self.mend_tables();
        let Some(table) = block_at(&self.root, area.start - 1) else { return true };
        let area = Area { table, ..area };
        let first = area.cell(area.rows.start, area.columns.start);
        let last = area.cell(area.rows.start + rows - 1, area.columns.start + columns - 1);
        if let (Some((anchor, _)), Some((head, _))) = (first, last) {
            self.select(Sel::Cells { anchor, head });
        }
        true
    }

    // --- Around blocks ---

    /// Gives the block at `pos` another kind
    pub fn set_kind(&mut self, pos: usize, kind: &Kind) {
        let Some(block) = block_at(&self.root, pos) else { return };
        let end = pos + block.size();
        let shell = Slice::of(vec![Node::Block(make(kind, Vec::new()))]);
        if block.kind.is_leaf() {
            self.replace(pos, end, &shell);
        } else {
            self.step(Step::around(pos, end, (pos + 1, end - 1), shell, 1));
        }
    }

    fn lift(&mut self, range: &Range, target: usize) {
        let (from, to, depth) = (&range.from, &range.to, range.depth);
        let gap = (from.before(depth + 1), to.after(depth + 1));
        let (mut start, mut end) = gap;
        let (mut before, mut open_start, mut after, mut open_end) = (Vec::new(), 0, Vec::new(), 0);
        for d in (target + 1..=depth).rev() {
            if open_start > 0 || from.index(d) > 0 {
                before = vec![Node::Block(make(&from.node(d).kind, before))];
                open_start += 1;
            } else {
                start -= 1;
            }
        }
        for d in (target + 1..=depth).rev() {
            if open_end > 0 || to.after(d + 1) < to.end(d) {
                after = vec![Node::Block(make(&to.node(d).kind, after))];
                open_end += 1;
            } else {
                end += 1;
            }
        }
        let insert = size(&before) - open_start;
        before.append(&mut after);
        self.step(Step::around(start, end, gap, Slice { content: before, start: open_start, end: open_end }, insert));
    }

    fn wrap(&mut self, range: &Range, kinds: &[Kind]) {
        let shell = kinds.iter().rev().fold(Vec::new(), |inner, kind| vec![Node::Block(make(kind, inner))]);
        let (start, end) = (range.start(), range.end());
        self.step(Step::around(start, end, (start, end), Slice::of(shell), kinds.len()));
    }

    /// Splits the innermost `depth` blocks; the new ones may be of another kind
    fn split(&mut self, pos: usize, depth: usize, kinds: &[Option<Kind>]) {
        let at = self.at(pos);
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for i in 0..depth {
            let kind = at.node(at.depth() - i).kind.clone();
            let new = kinds.get(depth - 1 - i).cloned().flatten();
            before = vec![Node::Block(make(&kind, before))];
            after = vec![Node::Block(make(&new.unwrap_or(kind), after))];
        }
        before.append(&mut after);
        self.step(Step::replace(pos, pos, Slice { content: before, start: depth, end: depth }));
    }

    fn can_split(&self, pos: usize, depth: usize, kinds: &[Option<Kind>]) -> bool {
        let at = self.at(pos);
        let kind_after = |i: usize| kinds.get(i).cloned().flatten();
        let Some(base) = at.depth().checked_sub(depth) else { return false };
        let inner = kinds.last().cloned().flatten().unwrap_or_else(|| at.parent().kind.clone());
        let (parent, index) = (at.parent(), at.index(at.depth()));
        // Text can be split anywhere, and may go into any block that holds text or
        // could get a paragraph
        let rest_fits = parent.kind.is_text() || {
            parent.can_replace(index, parent.kids.len(), &[]) && is_valid(&inner, &parent.content()[index..])
        };
        if parent.kind.is_closed() || !rest_fits {
            return false;
        }
        for d in (base + 1..at.depth()).rev() {
            let i = d - base - 1;
            let (node, index) = (at.node(d), at.index(d));
            if node.kind.is_closed() {
                return false;
            }
            let mut rest = node.content()[index..].to_vec();
            if let (Some(kind), Some(first)) = (kind_after(i + 1), rest.first_mut()) {
                *first = Node::Block(make(&kind, Vec::new()));
            }
            let after = kind_after(i).unwrap_or_else(|| node.kind.clone());
            if !node.can_replace(index + 1, node.kids.len(), &[]) || !is_valid(&after, &rest) {
                return false;
            }
        }
        let index = at.index_after(base);
        let first = kind_after(0).unwrap_or_else(|| at.node(base + 1).kind.clone());
        at.node(base).can_hold(index, index, &first)
    }

    fn can_join(&self, pos: usize) -> bool {
        let at = self.at(pos);
        let (Some(a), Some(b)) = (at.node_before(), at.node_after()) else { return false };
        let index = at.index(at.depth());
        let goes_in = if a.kind.is_text() { b.kids.is_empty() } else { fits(&a.kind, a.kids.len(), &b.content()) };
        !a.kind.is_leaf() && goes_in && at.parent().can_replace(index, index + 1, &[])
    }

    fn join(&mut self, pos: usize) {
        self.step(Step::replace(pos - 1, pos + 1, Slice::default()));
    }

    // --- Keys ---

    pub fn new_line_in_code(&mut self) -> bool {
        let (from, to) = (self.from(), self.to());
        if !from.parent().kind.is_code() || !from.same_parent(&to) {
            return false;
        }
        self.insert_text("\n");
        true
    }

    /// A paragraph after the code block the caret is in
    pub fn leave_code(&mut self) -> bool {
        let (from, to) = (self.from(), self.to());
        if !from.parent().kind.is_code() || !from.same_parent(&to) {
            return false;
        }
        let up = from.depth() - 1;
        let after = from.index_after(up);
        if !from.node(up).can_hold(after, after, &Kind::Paragraph) {
            return false;
        }
        let pos = from.after(from.depth());
        self.insert(pos, blank(&Kind::Paragraph));
        self.select(Sel::near(&self.root, pos, true));
        true
    }

    /// Enter with a picture selected, or between blocks
    pub fn paragraph_near(&mut self) -> bool {
        let (from, to) = (self.from(), self.to());
        if self.sel() == Sel::All || from.in_text() || to.in_text() {
            return false;
        }
        let index = to.index_after(to.depth());
        if !to.parent().kind.takes(index, Some(&Kind::Paragraph)) {
            return false;
        }
        let pos = if from.offset() == 0 && index < to.parent().kids.len() { from.pos } else { to.pos };
        self.insert(pos, blank(&Kind::Paragraph));
        self.select(Sel::at(pos + 1));
        true
    }

    pub fn lift_empty(&mut self) -> bool {
        let Some(at) = self.caret().filter(|at| at.parent().inner() == 0) else { return false };
        let d = at.depth();
        if d > 1 && at.after(d) != at.end(d - 1) {
            let before = at.before(d);
            if self.can_split(before, 1, &[]) {
                self.split(before, 1, &[]);
                return true;
            }
        }
        self.lift_out(&at, &at)
    }

    fn lift_out(&mut self, from: &Place, to: &Place) -> bool {
        let Some(range) = Range::new(from, to, |_| true) else { return false };
        let Some(target) = lift_target(&range) else { return false };
        self.lift(&range, target);
        true
    }

    pub fn split_block(&mut self) -> bool {
        let sel = self.sel();
        let (from, to) = (self.from(), self.to());
        if let Sel::Block(_) = sel {
            if from.offset() == 0 || !self.can_split(from.pos, 1, &[]) {
                return false;
            }
            self.split(from.pos, 1, &[]);
            return true;
        }
        let d = from.depth();
        if d == 0 {
            return false;
        }
        let at_end = to.offset() == to.parent().inner();
        let plain = from.node(d - 1).kind.takes(from.index_after(d - 1), Some(&Kind::Paragraph));
        let mut kinds = if at_end && plain { vec![Some(Kind::Paragraph)] } else { Vec::new() };
        let mut can = self.can_split(from.pos, 1, &kinds);
        if kinds.is_empty() && !can && plain && self.can_split(from.pos, 1, &[Some(Kind::Paragraph)]) {
            can = true;
            kinds = vec![Some(Kind::Paragraph)];
        }
        let looks = self.looks_to_keep();
        if can {
            let since = self.moves.len();
            if let Sel::Text { .. } = sel {
                self.delete_selection();
            }
            // Where whole blocks went, the caret is in what follows them
            let pos = self.map(since, from.pos, true);
            let pos = if self.at(pos).in_text() { pos } else { self.sel().from(&self.root) };
            self.split(pos, 1, &kinds);
            if plain && !at_end && from.offset() == 0 && from.parent().kind != Kind::Paragraph {
                let first = self.map(since, from.before(d), true);
                let index = self.at(first).index(self.at(first).depth());
                if from.node(d - 1).can_hold(index, index + 1, &Kind::Paragraph) {
                    self.set_kind(first, &Kind::Paragraph);
                }
            }
        }
        if let Some(looks) = looks {
            self.looks = Some(looks);
        }
        can
    }

    /// Looks go on in the next line
    fn looks_to_keep(&self) -> Option<Looks> {
        let to = self.to();
        self.looks.clone().or_else(|| (to.offset() > 0).then(|| self.from().looks())).map(|mut looks| {
            looks.link = None;
            looks
        })
    }

    pub fn split_item(&mut self, item: &Kind) -> bool {
        let (from, to) = (self.from(), self.to());
        let d = from.depth();
        if matches!(self.sel(), Sel::Block(_)) || d < 2 || !from.same_parent(&to) || !from.node(d - 1).kind.same(item) {
            return false;
        }
        let new_item = if *item == Kind::Item { Kind::Item } else { Kind::Task(false) };
        if from.parent().inner() == 0 && from.node(d - 1).kids.len() == from.index_after(d - 1) {
            // An empty last line: out of this list, if it is in another
            if d < 4 || !from.node(d - 3).kind.same(item) || from.index(d - 2) != from.node(d - 2).kids.len() - 1 {
                return false;
            }
            let before = if from.index(d - 1) > 0 { 1 } else if from.index(d - 2) > 0 { 2 } else { 3 };
            let mut wrap = Vec::new();
            for level in (d - 3..=d - before).rev() {
                wrap = vec![Node::Block(make(&from.node(level).kind, wrap))];
            }
            let after = if from.index_after(d - 1) < from.node(d - 2).kids.len() {
                1
            } else if from.index_after(d - 2) < from.node(d - 3).kids.len() {
                2
            } else {
                3
            };
            wrap.push(Node::Block(blank(&new_item)));
            let start = from.before(d - (before - 1));
            self.replace(start, from.after(d - after), &Slice { content: wrap, start: 4 - before, end: 0 });
            let mut found = None;
            visit(&self.root, start, self.root.inner(), &mut |node, pos| {
                if found.is_none() && node.kind.is_text() && node.text.is_empty() {
                    found = Some(pos + 1);
                }
                found.is_none()
            });
            if let Some(pos) = found {
                self.select(Sel::near(&self.root, pos, true));
            }
            return true;
        }
        let looks = self.looks_to_keep();
        let at_end = to.pos == from.end(d);
        self.delete(from.pos, to.pos);
        if !self.can_split(from.pos, 2, &[]) {
            return false;
        }
        let kinds = [Some(new_item), at_end.then_some(Kind::Paragraph)];
        self.split(from.pos, 2, &kinds[..if at_end { 2 } else { 1 }]);
        if let Some(looks) = looks {
            self.keep_looks(looks);
        }
        true
    }

    pub fn join_backward(&mut self) -> bool {
        let Some(at) = self.caret().filter(|at| at.offset() == 0) else { return false };
        let Some(cut) = cut_before(&at) else { return self.lift_out(&at, &at) };
        let cut = self.at(cut);
        let Some(before) = cut.node_before().cloned() else { return false };
        if self.across(&cut, false) {
            return true;
        }
        if at.parent().inner() == 0 {
            for d in (1..=at.depth()).rev() {
                let step = fit(&self.root, at.before(d), at.after(d), &Slice::default());
                if let Some(step) = step.filter(|s| s.slice.size() < s.to - s.from) {
                    self.step(step);
                    let sel = if has_text_at(&before, true, false) {
                        let pos = self.map(self.moves.len() - 1, cut.pos, false);
                        Sel::find(&self.at(pos), false, false)
                    } else {
                        Some(Sel::Block(cut.pos - before.size()))
                    };
                    self.select(sel.unwrap_or(Sel::All));
                    return true;
                }
                if d == 1 || at.node(d - 1).kids.len() > 1 {
                    break;
                }
            }
        }
        if before.kind.is_leaf() && cut.depth() == at.depth() - 1 {
            self.delete(cut.pos - 1, cut.pos);
            return true;
        }
        false
    }

    pub fn join_forward(&mut self) -> bool {
        let Some(at) = self.caret().filter(|at| at.offset() == at.parent().inner()) else { return false };
        let Some(cut) = cut_after(&at) else { return false };
        let cut = self.at(cut);
        let Some(after) = cut.node_after().cloned() else { return false };
        if self.across(&cut, true) {
            return true;
        }
        if at.parent().inner() == 0 {
            let d = at.depth();
            let step = fit(&self.root, at.before(d), at.after(d), &Slice::default());
            if let Some(step) = step.filter(|s| s.slice.size() < s.to - s.from) {
                self.step(step);
                let pos = self.map(self.moves.len() - 1, cut.pos, true);
                let text = has_text_at(&after, false, false);
                let sel = if text { Sel::find(&self.at(pos), true, false) } else { Some(Sel::Block(pos)) };
                self.select(sel.unwrap_or(Sel::All));
                return true;
            }
        }
        if after.kind.is_leaf() && cut.depth() == at.depth() - 1 {
            self.delete(cut.pos, cut.pos + 1);
            return true;
        }
        false
    }

    /// Joins, moves or lifts what is on both sides of a border between blocks
    fn across(&mut self, cut: &Place, forward: bool) -> bool {
        let (Some(before), Some(after)) = (cut.node_before().cloned(), cut.node_after().cloned()) else { return false };
        let closed = before.kind.is_closed() || after.kind.is_closed();
        let (d, pos) = (cut.depth(), cut.pos);
        let index = cut.index(d);
        if !closed && before.kind.mixes(&after.kind) {
            if before.is_empty() && cut.parent().can_replace(index - 1, index, &[]) {
                self.delete(pos - before.size(), pos);
                return true;
            }
            if cut.parent().can_replace(index, index + 1, &[]) && (after.kind.is_text() || self.can_join(pos)) {
                self.join(pos);
                return true;
            }
        }
        let can_go = !closed && cut.parent().can_replace(index, index + 1, &[]);
        if can_go && let Some(kinds) = wrappers(&before.kind, before.kids.len(), Some(&after.kind)).filter(|_| !before.kind.is_text()) {
            let end = pos + after.size();
            let inner = kinds.iter().rev().fold(Vec::new(), |inner, kind| vec![Node::Block(make(kind, inner))]);
            let shell = Slice { content: vec![Node::Block(make(&before.kind, inner))], start: 1, end: 0 };
            self.step(Step::around(pos - 1, end, (pos, end), shell, kinds.len()));
            let next = self.at(end + 2 * kinds.len());
            if next.node_after().is_some_and(|b| b.kind.same(&before.kind)) && self.can_join(next.pos) {
                self.join(next.pos);
            }
            return true;
        }
        let next = if after.kind.is_closed() || (forward && closed) { None } else { Sel::find(cut, true, false) };
        if let Some(next) = next {
            let (from, to) = (self.at(next.from(&self.root)), self.at(next.to(&self.root)));
            if let Some(range) = Range::new(&from, &to, |_| true)
                && let Some(target) = lift_target(&range).filter(|&t| t >= d)
            {
                self.lift(&range, target);
                return true;
            }
        }
        if can_go && has_text_at(&after, false, true) && has_text_at(&before, true, false) {
            let mut wrap = vec![before];
            while let Some(inner) = wrap.last().filter(|b| !b.kind.is_text()).and_then(|b| b.kids.last().cloned()) {
                wrap.push(inner);
            }
            let (mut text, mut depth) = (after.clone(), 1);
            while !text.kind.is_text() {
                text = text.kids[0].clone();
                depth += 1;
            }
            let end = wrap.iter().rev().fold(Vec::new(), |inner, b| vec![Node::Block(make(&b.kind, inner))]);
            let size = after.size();
            let slice = Slice { content: end, start: wrap.len(), end: 0 };
            self.step(Step::around(pos - wrap.len(), pos + size, (pos + depth, pos + size - depth), slice, 0));
            return true;
        }
        false
    }

    pub fn select_backward(&mut self) -> bool {
        self.select_next(false)
    }

    pub fn select_forward(&mut self) -> bool {
        self.select_next(true)
    }

    fn select_next(&mut self, forward: bool) -> bool {
        if !self.sel().is_empty() {
            return false;
        }
        let mut at = self.at(self.sel().head(&self.root));
        if at.in_text() {
            if at.offset() != if forward { at.parent().inner() } else { 0 } {
                return false;
            }
            let Some(cut) = (if forward { cut_after(&at) } else { cut_before(&at) }) else { return false };
            at = self.at(cut);
        }
        let node = if forward { at.node_after() } else { at.node_before() };
        let Some(size) = node.map(|b| b.size()) else { return false };
        self.select(Sel::Block(if forward { at.pos } else { at.pos - size }));
        true
    }

    /// An empty block goes altogether
    pub fn delete_current(&mut self) -> bool {
        let sel = self.sel();
        let at = self.at(match sel {
            Sel::Text { anchor, .. } => anchor,
            _ => sel.from(&self.root),
        });
        if at.parent().inner() > 0 || at.depth() == 0 {
            return false;
        }
        self.delete(at.before(at.depth()), at.after(at.depth()));
        true
    }

    /// Backspace at the start of a note that begins with something else than a paragraph
    pub fn clear_first(&mut self) -> bool {
        let Some(at) = self.caret() else { return false };
        let up = at.node(at.depth() - 1);
        let first = if up.kind.is_closed() && up.kids.len() == 1 {
            at.offset() == 0
        } else {
            Sel::near(&self.root, 0, true).from(&self.root) == at.pos
        };
        if !at.parent().text.is_empty() || !first || at.parent().kind == Kind::Paragraph {
            return false;
        }
        self.clear_blocks()
    }

    /// Makes plain paragraphs of the blocks in the selection
    pub fn clear_blocks(&mut self) -> bool {
        let since = self.moves.len();
        let root = self.root.clone();
        for (from, to) in self.sel().ranges(&root) {
            visit(&root, from, to, &mut |node, pos| {
                let start = self.at(self.map(since, pos, true));
                let end = self.at(self.map(since, pos + node.size(), true));
                if let Some(range) = Range::new(&start, &end, |_| true) {
                    let target = lift_target(&range);
                    if node.kind.is_text() {
                        self.set_kind(range.start(), &Kind::Paragraph);
                    }
                    if let Some(target) = target {
                        self.lift(&range, target);
                    }
                }
                true
            });
        }
        true
    }

    // --- The toolbar ---

    /// The text blocks in the selection that may become of this kind
    fn may_become(&self, kind: &Kind) -> bool {
        let mut any = false;
        for (from, to) in self.sel().ranges(&self.root) {
            visit(&self.root, from, to, &mut |node, pos| {
                if !any && node.kind.is_text() && node.kind != *kind {
                    let at = self.at(pos);
                    let index = at.index(at.depth());
                    any = node.kind.same(kind) || at.parent().can_hold(index, index + 1, kind);
                }
                !any
            });
        }
        any
    }

    pub fn set_blocks(&mut self, from: usize, to: usize, kind: &Kind) {
        let (root, since) = (self.root.clone(), self.moves.len());
        visit(&root, from, to, &mut |node, pos| {
            if node.kind.is_text() && node.kind != *kind {
                let pos = self.map(since, pos, true);
                let at = self.at(pos);
                let index = at.index(at.depth());
                if at.parent().can_hold(index, index + 1, kind) {
                    self.set_kind(pos, kind);
                }
            }
            true
        });
    }

    pub fn toggle_block(&mut self, kind: &Kind) -> bool {
        let is_on = self.is_in(|k| k == kind || (kind.is_code() && k.is_code()));
        if is_on { self.set_paragraph() } else { self.set_block(kind) }
    }

    pub fn set_paragraph(&mut self) -> bool {
        self.set_block(&Kind::Paragraph)
    }

    fn set_block(&mut self, kind: &Kind) -> bool {
        if !self.may_become(kind) {
            self.clear_blocks();
        }
        if !self.may_become(kind) {
            return self.changed;
        }
        let since = self.moves.len();
        for (from, to) in self.sel().ranges(&self.root) {
            let (from, to) = (self.map(since, from, true), self.map(since, to, true));
            self.set_blocks(from, to, kind);
        }
        true
    }

    pub fn toggle_quote(&mut self) -> bool {
        let (from, to) = (self.from(), self.to());
        if self.is_in(|k| *k == Kind::Quote) {
            return self.lift_out(&from, &to);
        }
        let Some(range) = Range::new(&from, &to, |_| true) else { return false };
        let Some(kinds) = find_wrapping(&range, &Kind::Quote, &range) else { return false };
        self.wrap(&range, &kinds);
        true
    }

    /// Whether all of the selection is in such blocks
    pub fn is_in(&self, is: impl Fn(&Kind) -> bool) -> bool {
        let ranges = self.sel().ranges(&self.root);
        let from = ranges.iter().map(|r| r.0).min().unwrap_or(0);
        let to = ranges.iter().map(|r| r.1).max().unwrap_or(0);
        let (mut any, mut covered) = (false, 0);
        visit(&self.root, from, to, &mut |node, pos| {
            if is(&node.kind) {
                any = true;
                covered += (pos + node.size()).min(to) - pos.max(from);
            }
            true
        });
        if from == to { any } else { covered >= to - from }
    }

    /// Puts such a block around the one at `pos`
    pub fn wrap_at(&mut self, pos: usize, kind: &Kind) -> bool {
        let at = self.at(pos);
        let Some(range) = Range::new(&at, &at, |_| true) else { return false };
        let Some(kinds) = find_wrapping(&range, kind, &range) else { return false };
        self.wrap(&range, &kinds);
        true
    }

    pub fn join_at(&mut self, pos: usize) {
        if self.can_join(pos) {
            self.join(pos);
        }
    }

    pub fn wrap_in_list(&mut self, kind: &Kind) -> bool {
        let Some(range) = Range::new(&self.from(), &self.to(), |_| true) else { return false };
        let (mut range, mut outer, mut join) = (range.clone(), range, false);
        let depth = range.depth;
        if depth >= 2 && range.from.node(depth - 1).kind.mixes(kind) && range.first() == 0 {
            if range.from.index(depth - 1) == 0 {
                return false;
            }
            let at = self.at(range.start() - 2);
            outer = Range { from: at.clone(), to: at, depth };
            if range.last() < range.parent().kids.len() {
                range.to = self.at(range.to.end(depth));
            }
            join = true;
        }
        let Some(kinds) = find_wrapping(&outer, kind, &range) else { return false };
        let back = if join { 2 } else { 0 };
        let shell = kinds.iter().rev().fold(Vec::new(), |inner, k| vec![Node::Block(make(k, inner))]);
        let (start, end) = (range.start(), range.end());
        self.step(Step::around(start - back, end, (start, end), Slice::of(shell), kinds.len()));
        let found = kinds.iter().rposition(|k| k.same(kind)).map_or(0, |i| i + 1);
        let split = kinds.len() - found;
        let mut pos = start + kinds.len() - back;
        for i in range.first()..range.last() {
            if i > range.first() && self.can_split(pos, split, &[]) {
                self.split(pos, split, &[]);
                pos += 2 * split;
            }
            pos += range.parent().kids[i].size();
        }
        true
    }

    pub fn toggle_list(&mut self, kind: &Kind) -> bool {
        let Some(range) = Range::new(&self.from(), &self.to(), |_| true) else { return false };
        if let Some(d) = self.from().find(Kind::is_list).filter(|&d| range.depth >= 1 && range.depth <= d + 1) {
            let list = self.from().node(d).clone();
            if list.kind.same(kind) {
                return self.lift_item(if *kind == Kind::Tasks { &Kind::Task(false) } else { &Kind::Item });
            }
            if is_valid(kind, &list.content()) {
                self.set_kind(self.from().before(d), kind);
                self.join_lists(kind);
                return true;
            }
        }
        if !self.clone().wrap_in_list(kind) {
            self.clear_blocks();
        }
        let done = self.wrap_in_list(kind);
        self.join_lists(kind);
        done || self.changed
    }

    /// With the lists of the same kind right before and after
    fn join_lists(&mut self, kind: &Kind) {
        for after in [false, true] {
            let from = self.from();
            let Some(d) = from.find(|k| k.same(kind)) else { return };
            let pos = if after { from.after(d) } else { from.before(d) };
            let place = self.at(pos);
            let next = if after { place.node_after() } else { place.node_before() };
            if next.is_some_and(|b| b.kind.same(kind)) && self.can_join(pos) {
                self.join(pos);
            }
        }
    }

    fn items(&self, item: &Kind) -> Option<Range> {
        Range::new(&self.from(), &self.to(), |b| b.kids.first().is_some_and(|k| k.kind.same(item)))
    }

    pub fn lift_item(&mut self, item: &Kind) -> bool {
        let Some(range) = self.items(item) else { return false };
        let new_item = if *item == Kind::Item { Kind::Item } else { Kind::Task(false) };
        if range.from.node(range.depth - 1).kind.same(item) { self.lift_to_outer(range, &new_item) } else { self.lift_from_list(&range) }
    }

    fn lift_to_outer(&mut self, range: Range, item: &Kind) -> bool {
        let (end, end_of_list) = (range.end(), range.to.end(range.depth));
        let since = self.moves.len();
        let mut range = range;
        if end < end_of_list {
            // The items after it go into it
            let list = make(&range.parent().kind, Vec::new());
            let shell = Slice { content: vec![Node::Block(make(item, vec![Node::Block(list)]))], start: 1, end: 0 };
            self.step(Step::around(end - 1, end_of_list, (end, end_of_list), shell, 1));
            range = Range { from: self.at(range.from.pos), to: self.at(end_of_list), depth: range.depth };
        }
        let Some(target) = lift_target(&range) else { return false };
        self.lift(&range, target);
        let after = self.map(since, end, false) - 1;
        let at = self.at(after);
        let alike = matches!((at.node_before(), at.node_after()), (Some(a), Some(b)) if a.kind.same(&b.kind));
        if alike && self.can_join(after) {
            self.join(after);
        }
        true
    }

    fn lift_from_list(&mut self, range: &Range) -> bool {
        let since = self.moves.len();
        let list = range.parent();
        let mut pos = range.end();
        for i in (range.first() + 1..range.last()).rev() {
            pos -= list.kids[i].size();
            self.delete(pos - 1, pos + 1);
        }
        let start = self.at(range.start());
        let Some(item) = start.node_after().cloned() else { return false };
        if self.map(since, range.end(), true) != range.start() + item.size() {
            return false;
        }
        let (at_start, at_end) = (range.first() == 0, range.last() == list.kids.len());
        let d = start.depth() - 1;
        let before = start.index(d);
        let shell = || Node::Block(make(&list.kind, Vec::new()));
        let mut content = item.content();
        content.extend((!at_end).then(|| Node::Block(list.clone())));
        if !start.node(d).can_replace(before + usize::from(!at_start), before + 1, &content) {
            return false;
        }
        let (from, to) = (start.pos, start.pos + item.size());
        let shells: Nodes = (!at_start).then(shell).into_iter().chain((!at_end).then(shell)).collect();
        let slice = Slice { content: shells, start: usize::from(!at_start), end: usize::from(!at_end) };
        let (first, last) = (from - usize::from(at_start), to + usize::from(at_end));
        self.step(Step::around(first, last, (from + 1, to - 1), slice, usize::from(!at_start)));
        true
    }

    pub fn sink_item(&mut self, item: &Kind) -> bool {
        let Some(range) = self.items(item) else { return false };
        let Some(before) = range.first().checked_sub(1).map(|i| range.parent().kids[i].clone()) else { return false };
        if !before.kind.same(item) {
            return false;
        }
        let new_item = if *item == Kind::Item { Kind::Item } else { Kind::Task(false) };
        let list = &range.parent().kind;
        let nested = before.kids.last().is_some_and(|b| b.kind.same(list));
        let inner = if nested { vec![Node::Block(make(&new_item, Vec::new()))] } else { Vec::new() };
        // A new list inside counts from one
        let list = match list {
            Kind::Bullets { .. } => Kind::Bullets { tight: true },
            Kind::Numbers { .. } => Kind::Numbers { start: 1, tight: true },
            other => other.clone(),
        };
        let content = vec![Node::Block(make(&new_item, vec![Node::Block(make(&list, inner))]))];
        let open = if nested { 3 } else { 1 };
        let (from, to) = (range.start(), range.end());
        self.step(Step::around(from - open, to, (from, to), Slice { content, start: open, end: 0 }, 1));
        true
    }

    pub fn has_look(&self, look: Look) -> bool {
        let sel = self.sel();
        if sel.is_empty() {
            return self.looks.clone().unwrap_or_else(|| self.from().looks()).has(look);
        }
        let (mut all, mut with, mut barred) = (0, 0, 0);
        self.each_run(|text, looks| {
            let len = text.len() - text.matches('\n').count();
            all += len;
            with += if looks.has(look) { len } else { 0 };
            barred += if look != Look::Code && looks.code { len } else { 0 };
        });
        all > 0 && with > 0 && with + barred >= all
    }

    fn each_run(&self, mut each: impl FnMut(&str, &Looks)) {
        for (from, to) in self.sel().ranges(&self.root) {
            visit(&self.root, from, to, &mut |node, pos| {
                if node.kind.is_text() {
                    let part = node.text.cut(from.max(pos + 1) - pos - 1..to.min(pos + 1 + node.inner()).max(pos + 1) - pos - 1);
                    part.runs().for_each(|(r, looks)| each(&part[r], looks));
                }
                true
            });
        }
    }

    pub fn toggle_look(&mut self, look: Look) -> bool {
        let on = !self.has_look(look);
        let sel = self.sel();
        if sel.is_empty() {
            if self.from().parent().kind.is_code() || !self.from().in_text() {
                return false;
            }
            let mut looks = self.looks.clone().unwrap_or_else(|| self.from().looks());
            looks.set(look, on);
            self.looks = Some(looks);
            return true;
        }
        for (from, to) in sel.ranges(&self.root) {
            self.set_look(from, to, look, on);
        }
        true
    }

    pub fn set_look(&mut self, from: usize, to: usize, look: Look, on: bool) {
        self.change_text(from, to, |text, range| text.change(range, |looks| looks.set(look, on)));
    }

    fn change_text(&mut self, from: usize, to: usize, change: impl Fn(&mut Text, std::ops::Range<usize>)) {
        fn go(b: &Rc<Block>, start: usize, from: usize, to: usize, change: &impl Fn(&mut Text, std::ops::Range<usize>)) -> Rc<Block> {
            if start > to || start + b.inner() < from || b.kind.is_leaf() || b.kind.is_code() {
                return b.clone();
            }
            let mut new = (**b).clone();
            if b.kind.is_text() {
                let range = from.max(start) - start..to.min(start + b.inner()) - start;
                change(&mut new.text, range);
            } else {
                let mut at = start;
                for kid in &mut new.kids {
                    let size = kid.size();
                    *kid = go(kid, at + 1, from, to, change);
                    at += size;
                }
            }
            Rc::new(new)
        }
        let sel = self.sel();
        self.root = go(&self.root, 0, from, to, &change);
        self.sel = sel;
        self.moves.push(Vec::new());
        self.seen = self.moves.len();
        self.changed = true;
    }

    pub fn hard_break(&mut self) -> bool {
        if self.leave_code() {
            return true;
        }
        if self.from().parent().kind.is_closed() {
            return false;
        }
        let looks = self.looks_to_keep();
        let (from, to) = (self.sel().from(&self.root), self.sel().to(&self.root));
        let since = self.moves.len();
        self.replace(from, to, &Slice::of(vec![Node::Text("\n".into())]));
        self.select_inserted(since, false);
        if let Some(looks) = looks {
            self.keep_looks(looks);
        }
        true
    }

    // --- Tables ---

    pub fn insert_table(&mut self, rows: usize, columns: usize) {
        let row = |header: bool| {
            let cell = blank(&Kind::Cell { header, align: Align::Unset });
            Block::of(Kind::Row, vec![cell; columns])
        };
        let table = Block::of(Kind::Table, (0..rows).map(|i| row(i == 0)).collect());
        let pos = self.sel().from(&self.root) + 1;
        self.paste_block(table);
        self.select(Sel::near(&self.root, pos, true));
    }

    /// The cells the selection is in
    pub fn area(&self) -> Option<Area> {
        if let Sel::Cells { anchor, head } = self.sel() {
            return Area::of(&self.root, anchor, head);
        }
        let cell = cell_around(&self.at(self.sel().head(&self.root)))?;
        Area::of(&self.root, cell, cell)
    }

    pub fn add_row(&mut self) -> bool {
        let Some(area) = self.area() else { return false };
        let below = area.rows.end;
        let row = &area.table.kids[below - 1];
        // A row after the header is no header, and one in the body is like it
        let is_header = |b: &Rc<Block>| matches!(b.kind, Kind::Cell { header: true, .. });
        let all_header = row.kids.iter().all(is_header);
        let next = area.table.kids.get(below);
        let cells = row.kids.iter().enumerate().map(|(i, cell)| {
            let Kind::Cell { header, align } = cell.kind else { return cell.clone() };
            let like_next = next.and_then(|r| r.kids.get(i)).is_some_and(is_header);
            blank(&Kind::Cell { header: if all_header { next.is_some() && like_next } else { header }, align })
        });
        let row = Block::of(Kind::Row, cells.collect());
        let pos = area.start + area.table.kids[..below].iter().map(|r| r.size()).sum::<usize>();
        self.step(Step::replace(pos, pos, Slice::of(vec![Node::Block(row)])));
        true
    }

    pub fn delete_row(&mut self) -> bool {
        let Some(area) = self.area() else { return false };
        if area.rows.len() == area.table.kids.len() {
            return false;
        }
        let before = |n: usize| area.start + area.table.kids[..n].iter().map(|r| r.size()).sum::<usize>();
        self.delete(before(area.rows.start), before(area.rows.end));
        true
    }

    pub fn delete_table(&mut self) -> bool {
        let Some(area) = self.area() else { return false };
        self.delete(area.start - 1, area.start + area.table.inner() + 1);
        true
    }

    /// Backspace or Delete with cells selected: they become empty, or the table goes
    pub fn delete_cells(&mut self) -> bool {
        let (Sel::Cells { .. }, Some(area)) = (self.sel(), self.area()) else { return false };
        let cells = area.cells();
        if cells.len() == area.table.kids.iter().map(|r| r.kids.len()).sum::<usize>() {
            return self.delete_table();
        }
        let since = self.moves.len();
        for (pos, cell) in cells {
            if cell.kids.len() != 1 || !cell.kids[0].is_blank() {
                let (from, to) = (self.map(since, pos + 1, true), self.map(since, pos + 1 + cell.inner(), true));
                self.replace(from, to, &Slice::of(vec![Node::Block(blank(&Kind::Paragraph))]));
            }
        }
        true
    }

    /// Tab in a table
    pub fn go_to_cell(&mut self, forward: bool) -> bool {
        let Some(area) = self.area() else { return false };
        let (row, column) = match self.sel() {
            Sel::Cells { anchor, head } if anchor > head => (area.rows.end - 1, area.columns.end - 1),
            Sel::Cells { .. } => (area.rows.end - 1, area.columns.end - 1),
            _ => (area.rows.start, area.columns.start),
        };
        let width = |row: usize| area.table.kids[row].kids.len();
        let next = if forward {
            if column + 1 < width(row) { Some((row, column + 1)) } else { (row + 1 < area.table.kids.len()).then_some((row + 1, 0)) }
        } else if column > 0 {
            Some((row, column - 1))
        } else {
            row.checked_sub(1).map(|r| (r, width(r) - 1))
        };
        let Some((pos, cell)) = next.and_then(|(r, c)| area.cell(r, c)) else { return false };
        self.select(Sel::between(&self.root, pos, pos + cell.size()));
        true
    }

    pub fn tab_in_table(&mut self, forward: bool) -> bool {
        self.go_to_cell(forward) || (forward && self.add_row() && self.go_to_cell(true))
    }

    /// Tables keep a cell in every place, and a selection that leaves a cell takes
    /// whole cells
    pub fn mend(&mut self) {
        if self.changed {
            self.mend_tables();
        }
        let root = &self.root;
        let new = match self.sel() {
            Sel::Block(pos) => match block_at(root, pos) {
                Some(b) if matches!(b.kind, Kind::Cell { .. }) => Some(Sel::Cells { anchor: pos, head: pos }),
                Some(b) if b.kind == Kind::Row && !b.kids.is_empty() => {
                    Some(Sel::Cells { anchor: pos + 1, head: pos + b.size() - 1 - b.kids[b.kids.len() - 1].size() })
                }
                Some(b) if b.kind == Kind::Table => b.kids.last().and_then(|r| r.kids.last()).map(|last| {
                    Sel::Cells { anchor: pos + 2, head: pos + b.size() - 2 - last.size() }
                }),
                _ => None,
            },
            Sel::Text { anchor, head } if anchor != head => {
                let (from, to) = (self.from(), self.to());
                let cell = |p: &Place| p.find(|k| matches!(k, Kind::Cell { .. })).map(|d| p.start(d));
                let end = from.end(from.depth());
                if to.pos - from.pos <= 6 && between_cells(&from, &to) {
                    Some(Sel::at(from.pos))
                } else if cell(&from) != cell(&to) && to.offset() == 0 {
                    Some(Sel::Text { anchor: from.start(from.depth()), head: end })
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(sel) = new {
            let looks = self.looks.take();
            self.select(sel);
            self.looks = looks;
        }
    }

    fn mend_tables(&mut self) {
        let root = self.root.clone();
        let since = self.moves.len();
        visit(&root, 0, root.inner(), &mut |node, pos| {
            if node.kind != Kind::Table {
                return !node.kind.is_text();
            }
            let width = node.kids.iter().map(|r| r.kids.len()).max().unwrap_or(0);
            if width == 0 {
                let (from, to) = (self.map(since, pos, true), self.map(since, pos + node.size(), true));
                self.delete(from, to);
                return false;
            }
            let short = |i: usize| node.kids[i].kids.len() < width;
            let last = (0..node.kids.len()).rev().find(|&i| short(i));
            let first = (0..node.kids.len()).find(|&i| short(i));
            let mut at = pos + 1;
            for (i, row) in node.kids.iter().enumerate() {
                let start = at + 1;
                at += row.size();
                // The first cells are missing when a selection from above ended in this row
                let at_start = last == Some(i) && (i == 0 || first == Some(i - 1));
                let header = row.kids.first().is_some_and(|c| matches!(c.kind, Kind::Cell { header: true, .. }));
                for _ in row.kids.len()..width {
                    let pos = self.map(since, if at_start { start } else { at - 1 }, true);
                    let cell = blank(&Kind::Cell { header, align: Align::Unset });
                    self.step(Step::replace(pos, pos, Slice::of(vec![Node::Block(cell)])));
                }
            }
            true
        });
    }
}

/// Whether a selection only goes from the end of one cell to the start of another
fn between_cells(from: &Place, to: &Place) -> bool {
    let (mut after, mut before) = (from.pos, to.pos);
    let mut depth = None;
    for d in (0..=from.depth()).rev() {
        if d < from.depth() && from.after(d + 1) < from.end(d) {
            depth = Some(d);
            break;
        }
        after += 1;
    }
    for d in (0..=to.depth()).rev() {
        if d < to.depth() && to.before(d + 1) > to.start(d) {
            break;
        }
        before = before.saturating_sub(1);
    }
    after == before && depth.is_some_and(|d| matches!(from.node(d).kind, Kind::Row | Kind::Table))
}

fn cut_before(at: &Place) -> Option<usize> {
    for d in (0..at.depth()).rev() {
        if at.index(d) > 0 {
            return Some(at.before(d + 1));
        }
        if at.node(d).kind.is_closed() {
            break;
        }
    }
    None
}

fn cut_after(at: &Place) -> Option<usize> {
    for d in (0..at.depth()).rev() {
        if at.index(d) + 1 < at.node(d).kids.len() {
            return Some(at.after(d + 1));
        }
        if at.node(d).kind.is_closed() {
            break;
        }
    }
    None
}

/// Whether a block starts (or ends) with text, `only` that text
fn has_text_at(block: &Rc<Block>, end: bool, only: bool) -> bool {
    if block.kind.is_text() {
        return true;
    }
    if only && block.kids.len() != 1 {
        return false;
    }
    let next = if end { block.kids.last() } else { block.kids.first() };
    next.is_some_and(|b| has_text_at(b, end, only))
}

fn lift_target(range: &Range) -> Option<usize> {
    let content: Nodes = range.parent().kids[range.first()..range.last()].iter().cloned().map(Node::Block).collect();
    let (mut before, mut after) = (0, 0);
    for d in (0..=range.depth).rev() {
        let node = range.from.node(d);
        let (index, end) = (range.from.index(d) + before, range.to.index_after(d) - after);
        if d < range.depth && node.can_replace(index, end, &content) {
            return Some(d);
        }
        let can_cut = (index == 0 || node.can_replace(index, node.kids.len(), &[]))
            && (end == node.kids.len() || node.can_replace(0, end, &[]));
        if d == 0 || node.kind.is_closed() || !can_cut {
            return None;
        }
        before = if index > 0 { 1 } else { before };
        after = if end < node.kids.len() { 1 } else { after };
    }
    None
}

fn find_wrapping(range: &Range, kind: &Kind, inner: &Range) -> Option<Vec<Kind>> {
    let parent = range.parent();
    let mut kinds = wrappers(&parent.kind, range.first(), Some(kind))?;
    if !parent.can_hold(range.first(), range.last(), kinds.first().unwrap_or(kind)) {
        return None;
    }
    let kids = &inner.parent().content()[inner.first()..inner.last()];
    let inside = wrappers(kind, 0, kids.first()?.kind())?;
    if !is_valid(inside.last().unwrap_or(kind), kids) {
        return None;
    }
    kinds.push(kind.clone());
    kinds.extend(inside);
    Some(kinds)
}
