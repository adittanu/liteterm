//! Finds how a part of a note can stand between two places: which blocks close
//! or open for it, what gets a block around it, and what has to be left out.
//! This is ProseMirror's own way ("Fitter" and "replaceRange" in it), so pasting
//! and deleting across blocks give what they gave.

use super::doc::*;
use super::tree::*;
use std::rc::Rc;

pub fn fit(root: &Rc<Block>, from: usize, to: usize, slice: &Slice) -> Option<Step> {
    if from == to && slice.size() == 0 {
        return None;
    }
    let (a, b) = (Place::new(root, from), Place::new(root, to));
    if fits_as_is(&a, &b, slice) {
        return Some(Step::replace(from, to, slice.clone()));
    }
    Fitter::new(root, a, b, slice.clone()).run()
}

fn fits_as_is(from: &Place, to: &Place, slice: &Slice) -> bool {
    slice.start == 0
        && slice.end == 0
        && from.start(from.depth()) == to.start(to.depth())
        && from.parent().can_replace(from.index(from.depth()), to.index(to.depth()), &slice.content)
}

struct Fitter<'a> {
    root: &'a Rc<Block>,
    from: Place,
    to: Place,
    /// What has no place yet
    left: Slice,
    /// The open blocks at the end of what has one, and how many children they have
    open: Vec<(Kind, usize)>,
    /// From the outermost open block in
    placed: Nodes,
}

/// Where the first of what is left can go
struct Spot {
    /// How deep it is in what is left
    depth: usize,
    /// How many blocks stay open for it
    open: usize,
    parent: Option<Node>,
    how: How,
}

enum How {
    After(Nodes),
    Inside(Vec<Kind>),
}

/// What closes the gap up to the end place
struct Close {
    depth: usize,
    fill: Nodes,
    to: Place,
}

impl<'a> Fitter<'a> {
    fn new(root: &'a Rc<Block>, from: Place, to: Place, left: Slice) -> Self {
        let open = (0..=from.depth()).map(|d| (from.node(d).kind.clone(), from.index_after(d))).collect();
        let placed = (1..=from.depth()).rev().fold(Vec::new(), |inner, d| vec![Node::Block(make(&from.node(d).kind, inner))]);
        Fitter { root, from, to, left, open, placed }
    }

    fn depth(&self) -> usize {
        self.open.len() - 1
    }

    fn run(mut self) -> Option<Step> {
        while self.left.size() > 0 {
            match self.find() {
                Some(spot) => self.place(spot),
                None => {
                    if !self.open_more() {
                        self.drop_one();
                    }
                }
            }
        }
        // Text right after both ends moves into the last block placed
        let gap_end = self.text_to_move();
        let placed_size = size(&self.placed) as isize - (self.depth() + self.from.depth()) as isize;
        let to = match gap_end {
            Some(pos) => Place::new(self.root, pos),
            None => self.to.clone(),
        };
        let to = self.close(to)?;
        let (mut content, mut start, mut end) = (self.placed, self.from.depth(), to.depth());
        while start > 0 && end > 0 && content.len() == 1 {
            content = content[0].content();
            start -= 1;
            end -= 1;
        }
        let slice = Slice { content, start, end };
        if let Some(gap_end) = gap_end {
            let gap = (self.to.pos, self.to.end(self.to.depth()));
            return Some(Step::around(self.from.pos, gap_end, gap, slice, placed_size.max(0) as usize));
        }
        (slice.size() > 0 || self.from.pos != self.to.pos).then(|| Step::replace(self.from.pos, to.pos, slice))
    }

    fn find(&self) -> Option<Spot> {
        let mut deepest = self.left.start;
        let mut nodes = self.left.content.clone();
        let mut open_end = self.left.end;
        for d in 0..deepest {
            if nodes.len() > 1 {
                open_end = 0;
            }
            let Some(first) = nodes.first() else { break };
            if first.kind().is_some_and(Kind::is_closed) && open_end <= d {
                deepest = d;
                break;
            }
            nodes = first.content();
        }
        // A block around it only where it has no place without one
        for wrap in [false, true] {
            for depth in (0..=if wrap { self.left.start } else { deepest }).rev() {
                let parent = depth.checked_sub(1).and_then(|d| inside(&self.left.content, d).first().cloned());
                let nodes = parent.as_ref().map_or_else(|| self.left.content.clone(), Node::content);
                let first = nodes.first();
                for open in (0..=self.depth()).rev() {
                    let (kind, n) = &self.open[open];
                    let how = match first {
                        Some(node) if wrap => wrappers(kind, *n, node.kind()).map(How::Inside),
                        Some(node) => filler(kind, *n, std::slice::from_ref(node), false).map(How::After),
                        None if wrap => None,
                        None => {
                            let same = parent.as_ref().and_then(Node::kind).is_some_and(|k| kind.mixes(k));
                            same.then(|| How::After(Vec::new()))
                        }
                    };
                    if let Some(how) = how {
                        return Some(Spot { depth, open, parent, how });
                    }
                    if parent.as_ref().is_some_and(|p| kind.takes(*n, p.kind())) {
                        break;
                    }
                }
            }
        }
        None
    }

    fn open_more(&mut self) -> bool {
        let Slice { content, start, end } = &mut self.left;
        if most_open(content, false) <= *start {
            return false;
        }
        if size(content) - *start - *end > 1 && most_open(content, true) > *end {
            *end += 1;
        }
        *start += 1;
        true
    }

    fn drop_one(&mut self) {
        let Slice { content, start, end } = &self.left;
        let inner = inside(content, *start);
        self.left = if inner.len() <= 1 && *start > 0 {
            let to_end = size(content) - start <= start + size(&inner);
            Slice { content: drop_first(content, start - 1, 1), start: start - 1, end: if to_end { start - 1 } else { *end } }
        } else {
            Slice { content: drop_first(content, *start, 1), start: *start, end: *end }
        };
    }

    fn place(&mut self, spot: Spot) {
        while self.depth() > spot.open {
            self.close_one();
        }
        let mut add = Vec::new();
        match spot.how {
            How::After(nodes) => add = nodes,
            How::Inside(kinds) => kinds.into_iter().for_each(|kind| self.open_one(kind, Vec::new())),
        }
        let at = self.depth();
        let nodes = spot.parent.as_ref().map_or_else(|| self.left.content.clone(), Node::content);
        let open_start = self.left.start - spot.depth;
        let (kind, mut n) = self.open[at].clone();
        n += add.len();
        let mut open_end = (size(&nodes) + spot.depth) as isize - (size(&self.left.content) - self.left.end) as isize;
        let mut taken = 0;
        while let Some(next) = nodes.get(taken) {
            if !kind.takes(n, next.kind()) {
                break;
            }
            taken += 1;
            // An empty block that was open is no more than its opening
            if taken > 1 || open_start == 0 || !next.content().is_empty() {
                n += 1;
                let (start, end) = (if taken == 1 { open_start } else { 0 }, if taken == nodes.len() { open_end } else { -1 });
                add.push(close_start(next, start, end));
            }
        }
        let to_end = taken == nodes.len();
        if !to_end {
            open_end = -1;
        }
        self.placed = add_inside(&self.placed, at, add);
        self.open[at].1 = n;
        // The block it came from ended here, so the one it went into does too
        let same = |k: &Kind| spot.parent.as_ref().and_then(Node::kind).is_some_and(|p| p.same(k));
        if to_end && open_end < 0 && same(&self.open[self.depth()].0) && self.open.len() > 1 {
            self.close_one();
        }
        let mut last = nodes;
        for _ in 0..open_end.max(0) {
            let Some(node) = last.last().cloned() else { break };
            let Some(kind) = node.kind() else { break };
            last = node.content();
            self.open.push((kind.clone(), last.len()));
        }
        let Slice { content, start, end } = &self.left;
        self.left = if !to_end {
            Slice { content: drop_first(content, spot.depth, taken), start: *start, end: *end }
        } else if spot.depth == 0 {
            Slice::default()
        } else {
            let up = spot.depth - 1;
            Slice { content: drop_first(content, up, 1), start: up, end: if open_end < 0 { *end } else { up } }
        };
    }

    fn text_to_move(&self) -> Option<usize> {
        let depth = self.to.depth();
        let (kind, n) = &self.open[self.depth()];
        if !self.to.in_text() || !kind.is_text() || after_fits(&self.to, depth, kind, *n, false).is_none() {
            return None;
        }
        if depth == self.depth() && self.close_level(&self.to).is_some_and(|c| c.depth == self.depth()) {
            return None;
        }
        let (mut depth, mut after) = (depth, self.to.after(depth));
        while depth > 1 {
            depth -= 1;
            if after != self.to.end(depth) {
                break;
            }
            after += 1;
        }
        Some(after)
    }

    fn close_level(&self, to: &Place) -> Option<Close> {
        (0..=self.depth().min(to.depth())).rev().find_map(|i| {
            let (kind, n) = &self.open[i];
            let inner_done = i < to.depth() && to.end(i + 1) == to.pos + (to.depth() - (i + 1));
            let fill = after_fits(to, i, kind, *n, inner_done)?;
            let outer = (0..i).all(|d| {
                let (kind, n) = &self.open[d];
                after_fits(to, d, kind, *n, true).is_some_and(|fill| fill.is_empty())
            });
            let place = || if inner_done { Place::new(self.root, to.after(i + 1)) } else { to.clone() };
            outer.then(|| Close { depth: i, fill, to: place() })
        })
    }

    fn close(&mut self, to: Place) -> Option<Place> {
        let Close { depth, fill, to } = self.close_level(&to)?;
        while self.depth() > depth {
            self.close_one();
        }
        if !fill.is_empty() {
            self.placed = add_inside(&self.placed, depth, fill);
        }
        for d in depth + 1..=to.depth() {
            let node = to.node(d);
            let rest = &node.content()[to.index(d).min(node.content().len())..];
            let add = filler(&node.kind, 0, rest, true).unwrap_or_default();
            self.open_one(node.kind.clone(), add);
        }
        Some(to)
    }

    fn open_one(&mut self, kind: Kind, content: Nodes) {
        let depth = self.depth();
        self.open[depth].1 += 1;
        let block = Node::Block(make(&kind, content));
        self.placed = add_inside(&self.placed, depth, vec![block]);
        self.open.push((kind, 0));
    }

    fn close_one(&mut self) {
        let Some((kind, n)) = self.open.pop() else { return };
        let add = filler(&kind, n, &[], true).unwrap_or_default();
        if !add.is_empty() {
            self.placed = add_inside(&self.placed, self.open.len(), add);
        }
    }
}

/// The first of the first … of the nodes
fn inside(nodes: &[Node], depth: usize) -> Nodes {
    (0..depth).fold(nodes.to_vec(), |nodes, _| nodes.first().map(Node::content).unwrap_or_default())
}

fn drop_first(nodes: &[Node], depth: usize, count: usize) -> Nodes {
    let mut out = nodes.to_vec();
    if depth == 0 {
        out.drain(..count.min(out.len()));
    } else if let Some(first) = out.first_mut() {
        *first = first.around(drop_first(&first.content(), depth - 1, count));
    }
    out
}

fn add_inside(nodes: &[Node], depth: usize, add: Nodes) -> Nodes {
    let mut out = nodes.to_vec();
    if depth == 0 {
        for node in add {
            push(&mut out, node);
        }
    } else if let Some(last) = out.last_mut() {
        *last = last.around(add_inside(&last.content(), depth - 1, add));
    }
    out
}

/// How many levels can be open at one end
fn most_open(nodes: &[Node], at_end: bool) -> usize {
    let mut nodes = nodes.to_vec();
    let mut count = 0;
    loop {
        let next = if at_end { nodes.last() } else { nodes.first() };
        match next {
            Some(node @ Node::Block(b)) if !b.kind.is_leaf() => nodes = node.content(),
            _ => return count,
        }
        count += 1;
    }
}

fn close_start(node: &Node, start: usize, end: isize) -> Node {
    let Some(kind) = node.kind().filter(|_| start > 0) else { return node.clone() };
    let mut nodes = node.content();
    if start > 1 && !nodes.is_empty() {
        nodes[0] = close_start(&nodes[0], start - 1, if nodes.len() == 1 { end - 1 } else { 0 });
    }
    let mut all = filler(kind, 0, &nodes, false).unwrap_or_default();
    all.append(&mut nodes);
    if end <= 0 {
        all.extend(filler(kind, all.len(), &[], true).unwrap_or_default());
    }
    node.around(all)
}

fn after_fits(to: &Place, depth: usize, kind: &Kind, n: usize, inner_done: bool) -> Option<Nodes> {
    let node = to.node(depth);
    if node.kind.is_text() {
        return kind.is_text().then(Vec::new);
    }
    let index = if inner_done { to.index_after(depth) } else { to.index(depth) };
    if index == node.kids.len() && !kind.mixes(&node.kind) {
        return None;
    }
    filler(kind, n, &node.content()[index..], true)
}

// --- Replacing with a mind to what the blocks mean ---

/// Puts a part in the place of `from..to`. A heading or a list keeps being one,
/// and one that is wholly selected goes with its content.
pub fn replace_range(root: &Rc<Block>, from: usize, to: usize, slice: &Slice) -> Option<Step> {
    if slice.size() == 0 {
        return delete_range(root, from, to);
    }
    let (a, b) = (Place::new(root, from), Place::new(root, to));
    if fits_as_is(&a, &b, slice) {
        return Some(Step::replace(from, to, slice.clone()));
    }
    // Depths whose block may be replaced as a whole; negative: only from its start
    let mut targets: Vec<isize> = covered(&a, &b).into_iter().map(|d| d as isize).collect();
    if targets.last() == Some(&0) {
        targets.pop();
    }
    let mut preferred = -(a.depth() as isize + 1);
    targets.insert(0, preferred);
    let mut pos = a.pos as isize - 1;
    for d in (1..=a.depth()).rev() {
        let kind = &a.node(d).kind;
        if kind.is_firm() || kind.is_closed() {
            break;
        }
        if targets.contains(&(d as isize)) {
            preferred = d as isize;
        } else if a.before(d) as isize == pos {
            targets.insert(1, -(d as isize));
        }
        pos -= 1;
    }
    let first_target = targets.iter().position(|&t| t == preferred).unwrap_or(0);
    let mut left = Vec::new();
    let mut nodes = slice.content.clone();
    for _ in 0..=slice.start {
        let node = nodes.first().cloned();
        nodes = node.as_ref().map(Node::content).unwrap_or_default();
        left.push(node);
    }
    let mut best = slice.start;
    for d in (0..slice.start).rev() {
        let Some(kind) = left[d].as_ref().and_then(Node::kind) else { break };
        if kind.is_firm() && *kind != a.node(preferred.unsigned_abs() - 1).kind {
            best = d;
        } else if kind.is_firm() || !kind.is_text() {
            break;
        }
    }
    for j in (0..=slice.start).rev() {
        let open = (j + best + 1) % (slice.start + 1);
        let Some(insert) = &left[open] else { continue };
        for i in 0..targets.len() {
            let target = targets[(i + first_target) % targets.len()];
            let (whole, depth) = (target > 0, target.unsigned_abs());
            let (parent, index) = (a.node(depth - 1), a.index(depth - 1));
            let allowed = match insert.kind() {
                Some(kind) => parent.can_hold(index, index, kind),
                None => parent.kind.is_text(),
            };
            if allowed {
                let content = close_to(&slice.content, 0, slice.start, open, None);
                let from = if depth > a.depth() { a.pos } else { a.before(depth) };
                let to = if whole { b.after(depth) } else { to };
                return fit(root, from, to, &Slice { content, start: open, end: slice.end });
            }
        }
    }
    let (mut from, mut to) = (from, to);
    for &depth in targets.iter().rev() {
        if let Some(step) = fit(root, from, to, slice) {
            return Some(step);
        }
        if depth > 0 {
            (from, to) = (a.before(depth as usize), b.after(depth as usize));
        }
    }
    None
}

fn close_to(nodes: &[Node], depth: usize, old: usize, new: usize, parent: Option<&Kind>) -> Nodes {
    let mut out = nodes.to_vec();
    if depth < old && let Some(first) = out.first_mut() {
        *first = first.around(close_to(&first.content(), depth + 1, old, new, first.kind()));
    }
    if depth > new && let Some(kind) = parent {
        let mut all = filler(kind, 0, &out, false).unwrap_or_default();
        all.append(&mut out);
        all.extend(filler(kind, all.len(), &[], true).unwrap_or_default());
        return all;
    }
    out
}

/// The same for one block. Where it cannot stand it goes next to the text block
/// the place is at the start or the end of.
pub fn insert_block(root: &Rc<Block>, from: usize, to: usize, block: Rc<Block>) -> Option<Step> {
    let (mut from, mut to) = (from, to);
    if from == to && Place::new(root, from).parent().inner() > 0
        && let Some(point) = insert_point(&Place::new(root, from), &block.kind)
    {
        (from, to) = (point, point);
    }
    replace_range(root, from, to, &Slice::of(vec![Node::Block(block)]))
}

fn insert_point(at: &Place, kind: &Kind) -> Option<usize> {
    let index = at.index(at.depth());
    if at.parent().can_hold(index, index, kind) {
        return Some(at.pos);
    }
    if at.offset() == 0 {
        for d in (0..at.depth()).rev() {
            let index = at.index(d);
            if at.node(d).can_hold(index, index, kind) {
                return Some(at.before(d + 1));
            }
            if index > 0 {
                return None;
            }
        }
    }
    if at.offset() == at.parent().inner() {
        for d in (0..at.depth()).rev() {
            let index = at.index_after(d);
            if at.node(d).can_hold(index, index, kind) {
                return Some(at.after(d + 1));
            }
            if index < at.node(d).kids.len() {
                return None;
            }
        }
    }
    None
}

/// Deletes, with the blocks that are left without content
pub fn delete_range(root: &Rc<Block>, from: usize, to: usize) -> Option<Step> {
    let (mut from, mut to) = (from, to);
    let (mut a, mut b) = (Place::new(root, from), Place::new(root, to));
    let delete = |from, to| fit(root, from, to, &Slice::default());
    if a.in_text() && b.in_text() && a.start(a.depth()) != b.start(b.depth()) && a.offset() == 0 && b.offset() == 0 {
        let shared = a.shared_depth(to);
        let closed = |p: &Place| (shared + 1..=p.depth()).any(|d| p.node(d).kind.is_closed());
        if !closed(&a) && !closed(&b) {
            for d in (1..=a.depth()).rev().take_while(|&d| a.start(d) == a.pos - (a.depth() - d)) {
                from = a.before(d);
            }
            for d in (1..=b.depth()).rev().take_while(|&d| b.start(d) == b.pos - (b.depth() - d)) {
                to = b.before(d);
            }
            (a, b) = (Place::new(root, from), Place::new(root, to));
        }
    }
    let covered = covered(&a, &b);
    for (i, &d) in covered.iter().enumerate() {
        let last = i + 1 == covered.len();
        if (last && d == 0) || a.node(d).kind.is_done(0) {
            return delete(a.start(d), b.end(d));
        }
        if d > 0 && (last || a.node(d - 1).can_replace(a.index(d - 1), b.index_after(d - 1), &[])) {
            return delete(a.before(d), b.after(d));
        }
    }
    for d in 1..=a.depth().min(b.depth()) {
        if from - a.start(d) == a.depth() - d
            && to > a.end(d)
            && b.end(d) - to != b.depth() - d
            && a.start(d - 1) == b.start(d - 1)
            && a.node(d - 1).can_replace(a.index(d - 1), b.index(d - 1), &[])
        {
            return delete(a.before(d), to);
        }
    }
    delete(from, to)
}

/// The depths at which a range takes the whole block, innermost first
fn covered(from: &Place, to: &Place) -> Vec<usize> {
    let mut out = Vec::new();
    for d in (0..=from.depth().min(to.depth())).rev() {
        let start = from.start(d);
        if start + (from.depth() - d) < from.pos
            || to.end(d) > to.pos + (to.depth() - d)
            || from.node(d).kind.is_closed()
            || to.node(d).kind.is_closed()
        {
            break;
        }
        let texts = d == from.depth() && d == to.depth() && from.in_text() && to.in_text();
        if start == to.start(d) || (texts && d > 0 && to.start(d - 1) == start - 1) {
            out.push(d);
        }
    }
    out
}
