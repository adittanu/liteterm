//! Places in a note, and one part of it put in the place of another. The model
//! is ProseMirror's, which edited the notes until now: a position counts the
//! bytes of text and one for each start and end of a block, so what a key does
//! can be checked against it.

use super::doc::*;
use std::rc::Rc;

/// What a block holds: blocks, or its text in one piece
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Block(Rc<Block>),
    Text(Text),
}

pub type Nodes = Vec<Node>;

impl Node {
    pub fn kind(&self) -> Option<&Kind> {
        match self {
            Node::Block(b) => Some(&b.kind),
            Node::Text(_) => None,
        }
    }

    pub fn size(&self) -> usize {
        match self {
            Node::Block(b) => b.size(),
            Node::Text(t) => t.len(),
        }
    }

    pub fn content(&self) -> Nodes {
        match self {
            Node::Block(b) => b.content(),
            Node::Text(_) => Vec::new(),
        }
    }

    /// The same block around something else
    pub fn around(&self, content: Nodes) -> Node {
        match self {
            Node::Block(b) => Node::Block(make(&b.kind, content)),
            Node::Text(_) => self.clone(),
        }
    }
}

pub fn size(nodes: &[Node]) -> usize {
    nodes.iter().map(Node::size).sum()
}

impl Block {
    /// From the start of its content to the end of it
    pub fn inner(&self) -> usize {
        if self.kind.is_text() { self.text.len() } else { self.kids.iter().map(|b| b.size()).sum() }
    }

    pub fn size(&self) -> usize {
        if self.kind.is_leaf() { 1 } else { self.inner() + 2 }
    }

    pub fn content(&self) -> Nodes {
        match self.kind.is_text() {
            true if self.text.is_empty() => Vec::new(),
            true => vec![Node::Text(self.text.clone())],
            false => self.kids.iter().cloned().map(Node::Block).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.kids.is_empty()
    }
}

/// A block of these nodes; text between blocks gets a paragraph of its own
pub fn make(kind: &Kind, content: Nodes) -> Rc<Block> {
    if kind.is_text() {
        let mut text = Text::default();
        for node in &content {
            match node {
                Node::Text(t) => text.append(t),
                Node::Block(b) => text.append(&b.text),
            }
        }
        if matches!(kind, Kind::Code(_)) {
            text.clear_looks();
        }
        return Block::text(kind.clone(), text);
    }
    let kids = content.into_iter().map(|n| match n {
        Node::Block(b) => b,
        Node::Text(t) => Block::paragraph(t),
    });
    Block::of(kind.clone(), kids.collect())
}

/// An empty block that is allowed as it is
pub fn blank(kind: &Kind) -> Rc<Block> {
    make(kind, filler(kind, 0, &[], true).unwrap_or_default())
}

// --- What may stand where ---

impl Kind {
    /// Nothing that starts inside it reaches out of it
    pub fn is_closed(&self) -> bool {
        matches!(self, Kind::Table | Kind::Cell { .. })
    }

    /// It stays when all that is in it is replaced
    pub fn is_firm(&self) -> bool {
        matches!(self, Kind::Quote | Kind::Item | Kind::Task(_) | Kind::Heading(_) | Kind::Code(_))
    }

    pub fn is_code(&self) -> bool {
        matches!(self, Kind::Code(_))
    }

    /// May stand between others anywhere in a note
    fn is_free(&self) -> bool {
        !matches!(self, Kind::Note | Kind::Item | Kind::Task(_) | Kind::Row | Kind::Cell { .. })
    }

    /// Whether its child number `n` may be this one (none: text)
    pub fn takes(&self, n: usize, kid: Option<&Kind>) -> bool {
        let Some(kid) = kid else { return self.is_text() };
        match self {
            Kind::Note | Kind::Quote | Kind::Cell { .. } => kid.is_free(),
            Kind::Item | Kind::Task(_) => if n == 0 { *kid == Kind::Paragraph } else { kid.is_free() },
            Kind::Bullets { .. } | Kind::Numbers { .. } => *kid == Kind::Item,
            Kind::Tasks => matches!(kid, Kind::Task(_)),
            Kind::Table => *kid == Kind::Row,
            Kind::Row => matches!(kid, Kind::Cell { .. }),
            _ => false,
        }
    }

    /// Whether `n` children are enough
    pub fn is_done(&self, n: usize) -> bool {
        n > 0 || self.is_text() || self.is_leaf() || *self == Kind::Row
    }

    /// Whether what one holds could stand in the other
    pub fn mixes(&self, other: &Kind) -> bool {
        let sort = |k: &Kind| match k {
            Kind::Paragraph | Kind::Heading(_) | Kind::Code(_) => 1,
            Kind::Note | Kind::Quote | Kind::Cell { .. } | Kind::Item | Kind::Task(_) => 2,
            Kind::Bullets { .. } | Kind::Numbers { .. } => 3,
            Kind::Tasks => 4,
            Kind::Table => 5,
            Kind::Row => 6,
            Kind::Rule => 7,
            Kind::Image(_) => 8,
        };
        sort(self) == sort(other)
    }

    fn first_kid(&self) -> Option<Rc<Block>> {
        match self {
            Kind::Note | Kind::Quote | Kind::Cell { .. } | Kind::Item | Kind::Task(_) => Some(blank(&Kind::Paragraph)),
            Kind::Bullets { .. } | Kind::Numbers { .. } => Some(blank(&Kind::Item)),
            Kind::Tasks => Some(blank(&Kind::Task(false))),
            Kind::Table => Some(blank(&Kind::Row)),
            _ => None,
        }
    }
}

pub fn fits(kind: &Kind, n: usize, nodes: &[Node]) -> bool {
    nodes.iter().enumerate().all(|(i, node)| kind.takes(n + i, node.kind()))
}

pub fn is_valid(kind: &Kind, nodes: &[Node]) -> bool {
    fits(kind, 0, nodes) && kind.is_done(nodes.len())
}

/// What has to stand after `n` children so that `after` can follow them
pub fn filler(kind: &Kind, n: usize, after: &[Node], to_end: bool) -> Option<Nodes> {
    let good = |added: usize| fits(kind, n + added, after) && (!to_end || kind.is_done(n + added + after.len()));
    if good(0) {
        return Some(Vec::new());
    }
    let kid = Node::Block(kind.first_kid()?);
    (kind.takes(n, kid.kind()) && good(1)).then(|| vec![kid])
}

/// The blocks that have to be around `kid` to make it child number `n`
pub fn wrappers(kind: &Kind, n: usize, kid: Option<&Kind>) -> Option<Vec<Kind>> {
    if kind.takes(n, kid) {
        return Some(Vec::new());
    }
    let free = |kid: Option<&Kind>| match kid {
        None => vec![Kind::Paragraph],
        Some(Kind::Item) => vec![Kind::Bullets { tight: true }],
        Some(Kind::Task(_)) => vec![Kind::Tasks],
        Some(Kind::Row) => vec![Kind::Table],
        Some(Kind::Cell { .. }) => vec![Kind::Table, Kind::Row],
        _ => Vec::new(),
    };
    let cell = Kind::Cell { header: false, align: Align::Unset };
    let mut out = match kind {
        Kind::Note | Kind::Quote | Kind::Cell { .. } => return Some(free(kid)),
        Kind::Item | Kind::Task(_) if n > 0 => return Some(free(kid)),
        Kind::Item | Kind::Task(_) => return kid.is_none().then(|| vec![Kind::Paragraph]),
        Kind::Bullets { .. } | Kind::Numbers { .. } | Kind::Tasks => {
            let item = if *kind == Kind::Tasks { Kind::Task(false) } else { Kind::Item };
            return match kid {
                None => Some(vec![item, Kind::Paragraph]),
                Some(Kind::Paragraph) => Some(vec![item]),
                Some(_) => None,
            };
        }
        Kind::Table if matches!(kid, Some(Kind::Cell { .. })) => return Some(vec![Kind::Row]),
        Kind::Table => vec![Kind::Row, cell],
        Kind::Row => vec![cell],
        _ => return None,
    };
    out.extend(free(kid));
    Some(out)
}

impl Block {
    /// Whether `with` may stand in the place of its children `from..to`
    pub fn can_replace(&self, from: usize, to: usize, with: &[Node]) -> bool {
        if self.kind.is_text() {
            return with.iter().all(|n| n.kind().is_none());
        }
        // What was there before is left alone, even where it could not be made here
        let rest = &self.kids[to..];
        fits(&self.kind, from, with)
            && (from + with.len() == to || rest.iter().enumerate().all(|(i, b)| self.kind.takes(from + with.len() + i, Some(&b.kind))))
            && self.kind.is_done(from + with.len() + rest.len())
    }

    pub fn can_hold(&self, from: usize, to: usize, kind: &Kind) -> bool {
        !self.kind.is_text()
            && self.kind.takes(from, Some(kind))
            && self.kids[to..].iter().enumerate().all(|(i, b)| self.kind.takes(from + 1 + i, Some(&b.kind)))
    }
}

// --- Places ---

/// A position with the blocks around it, the note itself first
#[derive(Clone, Debug)]
pub struct Place {
    pub pos: usize,
    levels: Vec<Level>,
}

#[derive(Clone, Debug)]
struct Level {
    node: Rc<Block>,
    /// Where its content starts
    start: usize,
    /// Of the child around the position or right after it
    index: usize,
}

impl Place {
    pub fn new(root: &Rc<Block>, pos: usize) -> Self {
        let pos = pos.min(root.inner());
        let mut levels = Vec::new();
        let (mut node, mut start) = (root.clone(), 0);
        loop {
            let (mut at, mut index, mut into) = (start, 0, None);
            for kid in &node.kids {
                let end = at + kid.size();
                if pos < end {
                    into = (pos > at).then(|| (kid.clone(), at + 1));
                    break;
                }
                at = end;
                index += 1;
            }
            levels.push(Level { node, start, index });
            match into {
                Some(next) => (node, start) = next,
                None => return Place { pos, levels },
            }
        }
    }

    pub fn depth(&self) -> usize {
        self.levels.len() - 1
    }

    pub fn node(&self, depth: usize) -> &Rc<Block> {
        &self.levels[depth].node
    }

    pub fn parent(&self) -> &Rc<Block> {
        self.node(self.depth())
    }

    pub fn in_text(&self) -> bool {
        self.parent().kind.is_text()
    }

    /// How far into its parent
    pub fn offset(&self) -> usize {
        self.pos - self.start(self.depth())
    }

    pub fn index(&self, depth: usize) -> usize {
        self.levels[depth].index
    }

    /// Of the first child after the position
    pub fn index_after(&self, depth: usize) -> usize {
        self.index(depth) + usize::from(depth < self.depth())
    }

    pub fn start(&self, depth: usize) -> usize {
        self.levels[depth].start
    }

    pub fn end(&self, depth: usize) -> usize {
        self.start(depth) + self.node(depth).inner()
    }

    /// Right before the block at this depth (not the note). One deeper than the
    /// place is, it is the place.
    pub fn before(&self, depth: usize) -> usize {
        if depth > self.depth() { self.pos } else { self.start(depth) - 1 }
    }

    pub fn after(&self, depth: usize) -> usize {
        if depth > self.depth() { self.pos } else { self.end(depth) + 1 }
    }

    pub fn node_before(&self) -> Option<&Rc<Block>> {
        let index = self.index(self.depth());
        index.checked_sub(1).and_then(|i| self.parent().kids.get(i))
    }

    pub fn node_after(&self) -> Option<&Rc<Block>> {
        self.parent().kids.get(self.index(self.depth()))
    }

    pub fn shared_depth(&self, pos: usize) -> usize {
        (0..=self.depth()).rev().find(|&d| self.start(d) <= pos && self.end(d) >= pos).unwrap_or(0)
    }

    pub fn same_parent(&self, other: &Place) -> bool {
        self.pos - self.offset() == other.pos - other.offset() && self.depth() == other.depth()
    }

    /// The innermost depth that is of such a kind
    pub fn find(&self, is: impl Fn(&Kind) -> bool) -> Option<usize> {
        (1..=self.depth()).rev().find(|&d| is(&self.node(d).kind))
    }

    /// The looks of text typed here
    pub fn looks(&self) -> Looks {
        if self.in_text() { self.parent().text.looks_at(self.offset()) } else { Looks::default() }
    }
}

/// The blocks between two places, all in one parent
#[derive(Clone, Debug)]
pub struct Range {
    pub from: Place,
    pub to: Place,
    pub depth: usize,
}

impl Range {
    pub fn new(from: &Place, to: &Place, is: impl Fn(&Block) -> bool) -> Option<Range> {
        let (from, to) = if to.pos < from.pos { (to, from) } else { (from, to) };
        let own = from.in_text() || from.pos == to.pos;
        let top = from.depth().checked_sub(usize::from(own))?;
        let depth = (0..=top).rev().find(|&d| to.pos <= from.end(d) && is(from.node(d)))?;
        Some(Range { from: from.clone(), to: to.clone(), depth })
    }

    pub fn parent(&self) -> &Rc<Block> {
        self.from.node(self.depth)
    }

    pub fn first(&self) -> usize {
        self.from.index(self.depth)
    }

    /// One after the last
    pub fn last(&self) -> usize {
        self.to.index_after(self.depth)
    }

    pub fn start(&self) -> usize {
        self.from.before(self.depth + 1)
    }

    pub fn end(&self) -> usize {
        self.to.after(self.depth + 1)
    }
}

/// Goes through the blocks that touch `from..to`, outer ones first, with where
/// each starts. It stays out of a block for which `visit` says false.
pub fn visit(root: &Rc<Block>, from: usize, to: usize, visit: &mut impl FnMut(&Rc<Block>, usize) -> bool) {
    fn go(node: &Block, start: usize, from: usize, to: usize, visit: &mut impl FnMut(&Rc<Block>, usize) -> bool) {
        let mut at = start;
        for kid in &node.kids {
            if at >= to {
                break;
            }
            let end = at + kid.size();
            if end > from && visit(kid, at) {
                go(kid, at + 1, from, to, visit);
            }
            at = end;
        }
    }
    go(root, 0, from, to, visit);
}

/// The block that starts at `pos`
pub fn block_at(root: &Rc<Block>, pos: usize) -> Option<Rc<Block>> {
    Place::new(root, pos).node_after().cloned()
}

// --- Parts ---

/// A part of a note. It may begin and end inside blocks: that many levels of
/// them are open at the start and at the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slice {
    pub content: Nodes,
    pub start: usize,
    pub end: usize,
}

impl Slice {
    pub fn of(content: Nodes) -> Self {
        Slice { content, start: 0, end: 0 }
    }

    pub fn size(&self) -> usize {
        (size(&self.content)).saturating_sub(self.start + self.end)
    }

    /// What is between two positions, with all the blocks around it
    pub fn with_parents(root: &Rc<Block>, from: usize, to: usize) -> Slice {
        let depth = |pos| Place::new(root, pos).depth();
        Slice { content: part(&root.content(), from, to), start: depth(from), end: depth(to) }
    }
}

/// What is between two positions, with the blocks it cuts through closed again
fn part(nodes: &[Node], from: usize, to: usize) -> Nodes {
    let mut out = Vec::new();
    let mut at = 0;
    for node in nodes {
        let end = at + node.size();
        if from <= at && end <= to {
            out.push(node.clone());
        } else if from < end && at < to {
            out.push(match node {
                Node::Text(t) => Node::Text(t.cut(from.max(at) - at..to.min(end) - at)),
                Node::Block(b) => node.around(part(&b.content(), from.saturating_sub(at + 1), to.saturating_sub(at + 1))),
            });
        }
        at = end;
    }
    out
}

/// A note taken apart, as far as needed
#[derive(Clone, Debug)]
enum Token {
    Open(Kind),
    Close,
    Node(Node),
}

fn cut(nodes: &[Node], from: usize, to: usize) -> Vec<Token> {
    let mut out = Vec::new();
    let mut at = 0;
    for node in nodes {
        let end = at + node.size();
        if from <= at && end <= to {
            out.push(Token::Node(node.clone()));
        } else if from < end && at < to {
            match node {
                Node::Text(t) => out.push(Token::Node(Node::Text(t.cut(from.max(at) - at..to.min(end) - at)))),
                Node::Block(b) => {
                    if from <= at {
                        out.push(Token::Open(b.kind.clone()));
                    }
                    if to > at + 1 {
                        out.extend(cut(&b.content(), from.saturating_sub(at + 1), to - at - 1));
                    }
                    if end <= to {
                        out.push(Token::Close);
                    }
                }
            }
        }
        at = end;
    }
    out
}

/// Puts blocks together again. A block has the kind that was before its content,
/// so where two parts meet inside one the first decides.
fn build(tokens: Vec<Token>) -> Nodes {
    let mut open: Vec<(Kind, Nodes)> = Vec::new();
    let mut out: Nodes = Vec::new();
    for token in tokens {
        match token {
            Token::Open(kind) => open.push((kind, std::mem::take(&mut out))),
            Token::Close => {
                let Some((kind, before)) = open.pop() else { continue };
                let block = make(&kind, std::mem::replace(&mut out, before));
                out.push(Node::Block(block));
            }
            Token::Node(node) => push(&mut out, node),
        }
    }
    out
}

pub fn push(nodes: &mut Nodes, node: Node) {
    match (nodes.last_mut(), node) {
        (Some(Node::Text(before)), Node::Text(t)) => before.append(&t),
        (_, node) => nodes.push(node),
    }
}

/// One change: a part in the place of `from..to`. With a gap, what is in the gap
/// stays, that far into the part.
#[derive(Clone, Debug)]
pub struct Step {
    pub from: usize,
    pub to: usize,
    pub gap: Option<Gap>,
    pub slice: Slice,
}

#[derive(Clone, Copy, Debug)]
pub struct Gap {
    pub from: usize,
    pub to: usize,
    pub insert: usize,
}

impl Step {
    pub fn replace(from: usize, to: usize, slice: Slice) -> Self {
        Step { from, to, gap: None, slice }
    }

    pub fn around(from: usize, to: usize, gap: (usize, usize), slice: Slice, insert: usize) -> Self {
        Step { from, to, gap: Some(Gap { from: gap.0, to: gap.1, insert }), slice }
    }

    pub fn apply(&self, root: &Rc<Block>) -> Rc<Block> {
        let all = root.content();
        let s = &self.slice;
        let (first, last) = (s.start, size(&s.content) - s.end);
        let mut tokens = cut(&all, 0, self.from);
        match self.gap {
            None => tokens.extend(cut(&s.content, first, last)),
            Some(gap) => {
                tokens.extend(cut(&s.content, first, first + gap.insert));
                tokens.extend(cut(&all, gap.from, gap.to));
                tokens.extend(cut(&s.content, first + gap.insert, last));
            }
        }
        tokens.extend(cut(&all, self.to, root.inner()));
        make(&root.kind, build(tokens))
    }

    /// What it replaced: where, how much, and by how much
    pub fn moves(&self) -> Moves {
        match self.gap {
            None => vec![(self.from, self.to - self.from, self.slice.size())],
            Some(g) => vec![(self.from, g.from - self.from, g.insert), (g.to, self.to - g.to, self.slice.size() - g.insert)],
        }
    }
}

pub type Moves = Vec<(usize, usize, usize)>;

/// Where a position is after a change, and whether what was there is gone. In new
/// content it goes to the start, or to the end (`after`).
pub fn moved(moves: &Moves, pos: usize, after: bool) -> (usize, bool) {
    let mut diff = 0isize;
    for &(start, old, new) in moves {
        if start > pos {
            break;
        }
        let end = start + old;
        if pos <= end {
            let gone = if after { pos != end } else { pos != start };
            let after = if old > 0 && (pos == start || pos == end) { pos == end } else { after };
            return ((start as isize + diff) as usize + if after { new } else { 0 }, gone);
        }
        diff += new as isize - old as isize;
    }
    ((pos as isize + diff) as usize, false)
}
