//! Markdown to a note's blocks. The rules are those of markdown-it 14 (which
//! read notes before this editor did), quirks included, so a note means the same
//! in every version of LiteTerm. HTML is text.

use super::doc::{Align, Block, Blocks, Doc, Kind, Reference, Text};
use super::inline::{self, Piece, Refs};
use std::rc::Rc;

pub fn parse(source: &str) -> Doc {
    let source = source.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "\u{fffd}");
    let mut p = Parser::new(&source);
    let end = p.last;
    let nodes = p.blocks(0, end);
    let refs = p.refs.iter().rev().map(|r| (inline::label_key(&r.label), r.clone())).collect();
    let mut blocks = Builder { refs: &refs }.blocks(nodes).0;
    if blocks.is_empty() {
        blocks = Doc::default().blocks;
    }
    Doc { blocks, refs: p.refs }
}

/// Blocks with their text still to be read, which needs every `[name]: address`
enum Node {
    Paragraph {
        source: String,
        /// Stands in a tight list
        tight: bool,
    },
    Heading(u8, String),
    Code {
        info: String,
        code: String,
    },
    Rule,
    Quote(Vec<Node>),
    List {
        start: Option<u32>,
        items: Vec<Vec<Node>>,
    },
    Table {
        aligns: Vec<Align>,
        rows: Vec<Vec<String>>,
    },
}

#[derive(Clone, Copy, Default)]
struct Line {
    start: usize,
    end: usize,
    /// Bytes from `start` to the first thing that is no space
    shift: usize,
    /// Its column, tabs expanded; negative for a line a quote goes on with
    indent: isize,
    /// Columns before `start`, for tabs after a quote's `>`
    before: isize,
}

#[derive(Clone, Copy, PartialEq)]
enum Within {
    Root,
    Paragraph,
    Other,
}

struct Parser<'a> {
    src: &'a str,
    lines: Vec<Line>,
    /// Where the block being read must begin
    indent: isize,
    list_indent: isize,
    line: usize,
    last: usize,
    tight: bool,
    within: Within,
    depth: usize,
    out: Vec<Node>,
    refs: Vec<Reference>,
}

const MAX_DEPTH: usize = 100;

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r'])
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for text in src.split_inclusive('\n') {
            let (mut shift, mut indent) = (0, 0);
            for c in text.bytes().take_while(|c| is_space(*c)) {
                shift += 1;
                indent += if c == b'\t' { 4 - indent % 4 } else { 1 };
            }
            let end = start + text.trim_end_matches('\n').len();
            lines.push(Line { start, end, shift, indent, before: 0 });
            start += text.len();
        }
        let last = lines.len();
        // One more, so looking a line ahead needs no check
        lines.push(Line { start: src.len(), end: src.len(), ..Line::default() });
        Parser {
            src,
            lines,
            indent: 0,
            list_indent: -1,
            line: 0,
            last,
            tight: false,
            within: Within::Root,
            depth: 0,
            out: Vec::new(),
            refs: Vec::new(),
        }
    }

    /// 0 past the end
    fn at(&self, pos: usize) -> u8 {
        self.src.as_bytes().get(pos).copied().unwrap_or(0)
    }

    fn first(&self, line: usize) -> usize {
        self.lines[line].start + self.lines[line].shift
    }

    fn is_empty(&self, line: usize) -> bool {
        self.first(line) >= self.lines[line].end
    }

    fn is_code(&self, line: usize) -> bool {
        self.lines[line].indent - self.indent >= 4
    }

    fn skip(&self, mut pos: usize, what: impl Fn(u8) -> bool) -> usize {
        while pos < self.src.len() && what(self.at(pos)) {
            pos += 1;
        }
        pos
    }

    /// The lines without their first `indent` columns
    fn text(&self, begin: usize, end: usize, indent: isize, last_break: bool) -> String {
        let mut out = String::new();
        for n in begin..end {
            let line = self.lines[n];
            let stop = if n + 1 < end || last_break { (line.end + 1).min(self.src.len()) } else { line.end };
            let (mut pos, mut column) = (line.start, 0);
            while pos < stop && column < indent {
                match self.at(pos) {
                    b'\t' => column += 4 - (column + line.before) % 4,
                    b' ' => column += 1,
                    // A quote's or a list's marker counts as spaces
                    _ if pos - line.start < line.shift => column += 1,
                    _ => break,
                }
                pos += 1;
            }
            for _ in indent..column {
                out.push(' ');
            }
            out.push_str(&self.src[pos.min(stop)..stop]);
        }
        out
    }

    /// The blocks of these lines
    fn blocks(&mut self, begin: usize, end: usize) -> Vec<Node> {
        let before = std::mem::take(&mut self.out);
        let mut line = begin;
        let mut blank = false;
        while line < end {
            while line < self.last && self.is_empty(line) {
                line += 1;
            }
            self.line = line;
            if line >= end || self.lines[line].indent < self.indent {
                break;
            }
            if self.depth >= MAX_DEPTH {
                let source = trim(&self.text(line, end, self.indent, false)).to_string();
                self.out.push(Node::Paragraph { source, tight: false });
                self.line = end;
                break;
            }
            let _ = self.table(line, end, false)
                || self.indented(line, end)
                || self.fence(line, end, false)
                || self.quote(line, end, false)
                || self.rule(line, false)
                || self.list(line, end, false)
                || self.reference(line)
                || self.heading(line, false)
                || self.underlined(line, end)
                || self.paragraph(line, end);
            self.tight = !blank;
            blank |= self.is_empty(self.line - 1);
            line = self.line;
            if line < end && self.is_empty(line) {
                blank = true;
                line += 1;
                self.line = line;
            }
        }
        std::mem::replace(&mut self.out, before)
    }

    /// Whether the line starts something that ends the block before it. A list
    /// it does not end: that takes something else than one more item.
    fn ends_list(&mut self, line: usize, end: usize) -> bool {
        self.fence(line, end, true) || self.quote(line, end, true) || self.rule(line, true)
    }

    fn ends_quote(&mut self, line: usize, end: usize) -> bool {
        self.ends_list(line, end) || self.heading(line, true) || self.list(line, end, true)
    }

    fn ends_text(&mut self, line: usize, end: usize) -> bool {
        self.table(line, end, true) || self.ends_quote(line, end)
    }

    fn indented(&mut self, start: usize, end: usize) -> bool {
        if !self.is_code(start) {
            return false;
        }
        let mut last = start + 1;
        for line in start + 1..end {
            if self.is_empty(line) {
                continue;
            }
            if !self.is_code(line) {
                break;
            }
            last = line + 1;
        }
        self.line = last;
        let code = self.text(start, last, 4 + self.indent, false);
        self.out.push(Node::Code { info: String::new(), code });
        true
    }

    fn fence(&mut self, start: usize, end: usize, silent: bool) -> bool {
        let (pos, stop) = (self.first(start), self.lines[start].end);
        let marker = self.at(pos);
        if self.is_code(start) || pos + 3 > stop || (marker != b'~' && marker != b'`') {
            return false;
        }
        let after = self.skip(pos, |c| c == marker);
        let info = &self.src[after..stop.max(after)];
        if after - pos < 3 || (marker == b'`' && info.contains('`')) {
            return false;
        }
        if silent {
            return true;
        }
        let mut line = start;
        let mut closed = false;
        loop {
            line += 1;
            if line >= end {
                break;
            }
            let (from, stop) = (self.first(line), self.lines[line].end);
            if from < stop && self.lines[line].indent < self.indent {
                break;
            }
            if self.at(from) != marker || self.is_code(line) {
                continue;
            }
            let to = self.skip(from, |c| c == marker);
            if to - from >= after - pos && self.skip(to, is_space) >= stop {
                closed = true;
                break;
            }
        }
        let mut code = self.text(start + 1, line, self.lines[start].indent, true);
        if code.ends_with('\n') {
            code.pop();
        }
        self.line = line + usize::from(closed);
        self.out.push(Node::Code { info: trim(info).to_string(), code });
        true
    }

    fn heading(&mut self, line: usize, silent: bool) -> bool {
        let (pos, stop) = (self.first(line), self.lines[line].end);
        if self.is_code(line) || pos >= stop {
            return false;
        }
        let after = self.skip(pos, |c| c == b'#');
        if !(1..=6).contains(&(after - pos)) || (after < stop && !is_space(self.at(after))) {
            return false;
        }
        if silent {
            return true;
        }
        let mut text = self.src[after..stop].trim_end_matches([' ', '\t']);
        let open = text.trim_end_matches('#');
        if open.ends_with([' ', '\t']) {
            text = open;
        }
        self.line = line + 1;
        self.out.push(Node::Heading((after - pos) as u8, trim(text).to_string()));
        true
    }

    fn rule(&mut self, line: usize, silent: bool) -> bool {
        let text = &self.src[self.first(line).min(self.lines[line].end)..self.lines[line].end];
        let marker = text.bytes().next().unwrap_or(0);
        if self.is_code(line) || !matches!(marker, b'*' | b'-' | b'_') {
            return false;
        }
        if !text.bytes().all(|c| c == marker || is_space(c)) || text.bytes().filter(|c| *c == marker).count() < 3 {
            return false;
        }
        if !silent {
            self.line = line + 1;
            self.out.push(Node::Rule);
        }
        true
    }

    /// Where the text that starts here ends. With `underline`, a line of `===` or
    /// `---` ends it too, and makes it a heading of that level.
    fn text_end(&mut self, start: usize, end: usize, within: Within, mut underline: Option<&mut u8>) -> usize {
        let within = std::mem::replace(&mut self.within, within);
        let mut line = start + 1;
        while line < end && !self.is_empty(line) {
            // Too far in to start a block: the paragraph goes on
            if self.lines[line].indent - self.indent > 3 {
                line += 1;
                continue;
            }
            if let Some(level) = &mut underline
                && self.lines[line].indent >= self.indent
                && matches!(self.at(self.first(line)), b'-' | b'=')
            {
                let marker = self.at(self.first(line));
                let after = self.skip(self.first(line), |c| c == marker);
                if self.skip(after, is_space) >= self.lines[line].end {
                    **level = if marker == b'=' { 1 } else { 2 };
                    break;
                }
            }
            if self.lines[line].indent >= 0 && self.ends_text(line, end) {
                break;
            }
            line += 1;
        }
        self.within = within;
        line
    }

    fn underlined(&mut self, start: usize, end: usize) -> bool {
        if self.is_code(start) {
            return false;
        }
        let mut level = 0;
        let line = self.text_end(start, end, Within::Paragraph, Some(&mut level));
        if level == 0 {
            return false;
        }
        let text = trim(&self.text(start, line, self.indent, false)).to_string();
        self.line = line + 1;
        self.out.push(Node::Heading(level, text));
        true
    }

    fn paragraph(&mut self, start: usize, end: usize) -> bool {
        let line = self.text_end(start, end, Within::Paragraph, None);
        let source = trim(&self.text(start, line, self.indent, false)).to_string();
        self.line = line;
        self.out.push(Node::Paragraph { source, tight: false });
        true
    }

    fn quote(&mut self, start: usize, end: usize, silent: bool) -> bool {
        if self.is_code(start) || self.at(self.first(start)) != b'>' {
            return false;
        }
        if silent {
            return true;
        }
        let mut kept = Vec::new();
        let last = self.last;
        let within = std::mem::replace(&mut self.within, Within::Other);
        let mut blank = false;
        let mut line = start;
        while line < end {
            let l = self.lines[line];
            let mut pos = self.first(line);
            if pos >= l.end {
                break;
            }
            if self.at(pos) == b'>' && l.indent >= self.indent {
                pos += 1;
                let mut initial = l.indent + 1;
                let mut spaced = 1;
                // Part of a tab stays when it is wider than the one space after `>`
                let mut rest = 0;
                match self.at(pos) {
                    b' ' => (pos, initial) = (pos + 1, initial + 1),
                    b'\t' if (l.before + initial) % 4 == 3 => (pos, initial) = (pos + 1, initial + 1),
                    b'\t' => rest = 1,
                    _ => spaced = 0,
                }
                kept.push(l);
                let mut offset = initial;
                let from = pos;
                while pos < l.end && is_space(self.at(pos)) {
                    offset += if self.at(pos) == b'\t' { 4 - (offset + l.before + rest) % 4 } else { 1 };
                    pos += 1;
                }
                blank = pos >= l.end;
                self.lines[line] = Line {
                    start: from,
                    end: l.end,
                    shift: pos - from,
                    indent: offset - initial,
                    before: l.indent + 1 + spaced,
                };
                line += 1;
                continue;
            }
            if blank {
                break;
            }
            if self.ends_quote(line, end) {
                // So that a paragraph in the quote does not go on below it
                self.last = line;
                if self.indent != 0 {
                    kept.push(l);
                    self.lines[line].indent -= self.indent;
                }
                break;
            }
            kept.push(l);
            self.lines[line].indent = -1;
            line += 1;
        }
        let indent = std::mem::take(&mut self.indent);
        self.depth += 1;
        let inside = self.blocks(start, line);
        self.depth -= 1;
        self.out.push(Node::Quote(inside));
        self.last = last;
        self.within = within;
        self.indent = indent;
        self.lines[start..start + kept.len()].copy_from_slice(&kept);
        true
    }

    /// Where the marker `-`, `+` or `*` ends
    fn bullet(&self, line: usize) -> Option<usize> {
        let (pos, stop) = (self.first(line), self.lines[line].end);
        let marked = matches!(self.at(pos), b'*' | b'-' | b'+') && pos < self.src.len();
        (marked && (pos + 1 >= stop || is_space(self.at(pos + 1)))).then_some(pos + 1)
    }

    /// Where the marker `1.` or `1)` ends
    fn number(&self, line: usize) -> Option<usize> {
        let (start, stop) = (self.first(line), self.lines[line].end);
        let digits = self.src[start.min(stop)..stop].bytes().take_while(u8::is_ascii_digit).count();
        let pos = start + digits;
        let marked = (1..=9).contains(&digits) && pos < stop && matches!(self.at(pos), b'.' | b')');
        (marked && (pos + 1 >= stop || is_space(self.at(pos + 1)))).then_some(pos + 1)
    }

    fn list(&mut self, start: usize, end: usize, silent: bool) -> bool {
        let indent = self.lines[start].indent;
        if self.is_code(start) {
            return false;
        }
        // Deeper than the items around it, but not deep enough to be in one
        if self.list_indent >= 0 && indent - self.list_indent >= 4 && indent < self.indent {
            return false;
        }
        let after_text = silent && self.within == Within::Paragraph && indent >= self.indent;
        let number = self.number(start);
        let Some(mut after) = number.or_else(|| self.bullet(start)) else { return false };
        let first = number.map(|n| self.src[self.first(start)..n - 1].parse().unwrap_or(1));
        if after_text && (first.is_some_and(|n| n != 1) || self.skip(after, is_space) >= self.lines[start].end) {
            return false;
        }
        if silent {
            return true;
        }
        let marker = self.at(after - 1);
        let mut tight = true;
        let mut blank_end = false;
        let mut items: Vec<Vec<Node>> = Vec::new();
        let within = std::mem::replace(&mut self.within, Within::Other);
        let mut line = start;
        while line < end {
            let kept = self.lines[line];
            let initial = kept.indent + (after - self.first(line)) as isize;
            let mut offset = initial;
            let mut pos = after;
            while pos < kept.end && is_space(self.at(pos)) {
                offset += if self.at(pos) == b'\t' { 4 - (offset + kept.before) % 4 } else { 1 };
                pos += 1;
            }
            // More than four spaces: one, and an indented block of code
            let gap = if pos >= kept.end || offset - initial > 4 { 1 } else { offset - initial };
            let outer = (self.tight, self.list_indent, self.indent);
            (self.tight, self.list_indent, self.indent) = (true, self.indent, initial + gap);
            self.lines[line].shift = pos - kept.start;
            self.lines[line].indent = offset;
            self.depth += 2;
            if pos >= kept.end && self.is_empty(line + 1) {
                // An empty item ends with the blank line after it
                self.line = (line + 2).min(end);
                items.push(Vec::new());
            } else {
                let inside = self.blocks(line, end);
                items.push(inside);
            }
            self.depth -= 2;
            if !self.tight || blank_end {
                tight = false;
            }
            blank_end = self.line - line > 1 && self.is_empty(self.line - 1);
            (self.tight, self.list_indent, self.indent) = outer;
            self.lines[line] = kept;
            line = self.line;
            if line >= end || self.lines[line].indent < self.indent || self.is_code(line) {
                break;
            }
            if self.ends_list(line, end) {
                break;
            }
            let next = if first.is_some() { self.number(line) } else { self.bullet(line) };
            match next {
                Some(next) if self.at(next - 1) == marker => after = next,
                _ => break,
            }
        }
        self.line = line;
        self.within = within;
        if tight {
            for node in items.iter_mut().flatten() {
                if let Node::Paragraph { tight, .. } = node {
                    *tight = true;
                }
            }
        }
        self.out.push(Node::List { start: first, items });
        true
    }

    fn table(&mut self, start: usize, end: usize, silent: bool) -> bool {
        if start + 2 > end || self.lines[start + 1].indent < self.indent || self.is_code(start + 1) {
            return false;
        }
        let row = |p: &Self, line: usize| p.src[p.first(line).min(p.lines[line].end)..p.lines[line].end].to_string();
        let under = row(self, start + 1);
        let b = under.as_bytes();
        if b.len() < 2 || !matches!(b[0], b'|' | b'-' | b':') || (b[0] == b'-' && is_space(b[1])) {
            return false;
        }
        if !b.iter().all(|c| matches!(c, b'|' | b'-' | b':') || is_space(*c)) {
            return false;
        }
        let mut aligns = Vec::new();
        let columns: Vec<&str> = under.split('|').map(str::trim).collect();
        for (i, column) in columns.iter().enumerate() {
            if column.is_empty() {
                if i == 0 || i == columns.len() - 1 {
                    continue;
                }
                return false;
            }
            let dashes = column.strip_prefix(':').unwrap_or(column);
            let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
            if dashes.is_empty() || !dashes.bytes().all(|c| c == b'-') {
                return false;
            }
            aligns.push(match (column.starts_with(':'), column.ends_with(':')) {
                (true, true) => Align::Center,
                (_, true) => Align::Right,
                (true, _) => Align::Left,
                _ => Align::Unset,
            });
        }
        let head = row(self, start);
        if !head.contains('|') || self.is_code(start) {
            return false;
        }
        let head = cells(&head);
        if head.is_empty() || head.len() != aligns.len() {
            return false;
        }
        if silent {
            return true;
        }
        let within = std::mem::replace(&mut self.within, Within::Other);
        let count = head.len();
        let mut rows = vec![head];
        let mut line = start + 2;
        while line < end && self.lines[line].indent >= self.indent && !self.ends_quote(line, end) {
            let text = row(self, line);
            if text.trim().is_empty() || self.is_code(line) {
                break;
            }
            let mut row = cells(&text);
            row.resize(count, String::new());
            rows.push(row);
            line += 1;
        }
        self.within = within;
        self.line = line;
        self.out.push(Node::Table { aligns, rows });
        true
    }

    /// `[name]: address "title"`
    fn reference(&mut self, start: usize) -> bool {
        let first = self.first(start);
        if self.is_code(start) || self.at(first) != b'[' {
            return false;
        }
        // Everything up to the next blank line or block, as one text
        let end = self.text_end(start, self.last, Within::Other, None);
        let mut source = String::new();
        // Where each line of it ends
        let mut breaks = Vec::new();
        for line in start..end {
            source.push_str(&self.src[self.first(line).min(self.lines[line].end)..self.lines[line].end]);
            source.push('\n');
            breaks.push(source.len());
        }
        let Some((reference, used)) = inline::reference(&source) else { return false };
        self.line = start + breaks.iter().position(|b| *b >= used).unwrap_or(breaks.len() - 1) + 1;
        self.refs.push(reference);
        true
    }
}

fn cells(row: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut escaped = false;
    for c in row.trim().chars() {
        let cell = out.last_mut().expect("starts with one");
        if c != '|' {
            cell.push(c);
        } else if escaped {
            cell.pop();
            cell.push('|');
        } else {
            out.push(String::new());
        }
        escaped = c == '\\';
    }
    if out.first().is_some_and(String::is_empty) {
        out.remove(0);
    }
    if out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.into_iter().map(|c| c.trim().to_string()).collect()
}

/// Turns what was read into the note's blocks
struct Builder<'a> {
    refs: &'a Refs,
}

impl Builder<'_> {
    /// Also whether a paragraph stands in there with room around it, which makes
    /// the lists around it loose
    fn blocks(&self, nodes: Vec<Node>) -> (Blocks, bool) {
        let mut out = Vec::new();
        let mut airy = false;
        for node in nodes {
            airy |= self.block(node, &mut out);
        }
        (out, airy)
    }

    fn block(&self, node: Node, out: &mut Blocks) -> bool {
        match node {
            Node::Paragraph { source, tight } => {
                let before = out.len();
                self.text(Kind::Paragraph, &source, out);
                return !tight && out[before..].iter().any(|b| b.kind == Kind::Paragraph);
            }
            Node::Heading(level, source) => self.text(Kind::Heading(level), &source, out),
            Node::Code { info, code } => out.push(Block::text(Kind::Code(info), Text::from(&*code))),
            Node::Rule => out.push(Block::of(Kind::Rule, Vec::new())),
            Node::Quote(nodes) => {
                let (mut kids, airy) = self.blocks(nodes);
                if kids.is_empty() {
                    kids = Doc::default().blocks;
                }
                out.push(Block::of(Kind::Quote, kids));
                return airy;
            }
            Node::List { start, items } => return self.list(start, items, out),
            Node::Table { aligns, rows } => {
                let rows = rows.into_iter().enumerate().map(|(i, row)| {
                    let cells = row.into_iter().zip(&aligns).map(|(source, align)| {
                        let mut kids = Vec::new();
                        self.text(Kind::Paragraph, &source, &mut kids);
                        Block::of(Kind::Cell { header: i == 0, align: *align }, kids)
                    });
                    Block::of(Kind::Row, cells.collect())
                });
                out.push(Block::of(Kind::Table, rows.collect()));
            }
        }
        false
    }

    /// Text, and the pictures in it as blocks of their own
    fn text(&self, kind: Kind, source: &str, out: &mut Blocks) {
        let mut pieces = inline::pieces(source, self.refs);
        if pieces.is_empty() {
            pieces.push(Piece::Text(Text::default()));
        }
        // What follows a picture in a heading is no heading any more
        let mut kind = Some(kind);
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push(Block::text(kind.take().unwrap_or(Kind::Paragraph), text)),
                Piece::Image(image) => {
                    kind = None;
                    out.push(Block::of(Kind::Image(Rc::new(image)), Vec::new()));
                }
            }
        }
    }

    /// An item with a checkbox makes a task list of its own out of the list it is in
    fn list(&self, start: Option<u32>, items: Vec<Vec<Node>>, out: &mut Blocks) -> bool {
        let mut airy = false;
        let mut lists: Blocks = Vec::new();
        let mut mixed = false;
        for (i, mut nodes) in items.into_iter().enumerate() {
            let task = match nodes.first_mut() {
                Some(Node::Paragraph { source, .. }) => checkbox(source),
                _ => None,
            };
            let (mut kids, item_airy) = self.blocks(nodes);
            airy |= item_airy;
            // The marker needs a line to stand on
            if kids.first().is_none_or(|b| b.kind.is_list()) || (task.is_some() && kids[0].kind != Kind::Paragraph) {
                kids.insert(0, Block::paragraph(Text::default()));
            }
            let (item, list) = match (task, start) {
                (Some(done), _) => (Kind::Task(done), Kind::Tasks),
                (None, None) => (Kind::Item, Kind::Bullets { tight: true }),
                (None, Some(n)) => (Kind::Item, Kind::Numbers { start: n + i as u32, tight: true }),
            };
            mixed |= task.is_some();
            let item = Block::of(item, kids);
            match lists.last_mut() {
                Some(last) if last.kind.same(&list) => Rc::make_mut(last).kids.push(item),
                _ => lists.push(Block::of(list, vec![item])),
            }
        }
        if airy && !mixed {
            for list in &mut lists {
                if let Kind::Bullets { tight } | Kind::Numbers { tight, .. } = &mut Rc::make_mut(list).kind {
                    *tight = false;
                }
            }
        }
        out.extend(lists);
        airy
    }
}

/// Takes `[ ] ` or `[x] ` off the front of an item: whether it is done
fn checkbox(source: &mut String) -> Option<bool> {
    let done = match source.get(..3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    let rest = &source[3..];
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    *source = rest.trim_start_matches([' ', '\t', '\n']).to_string();
    Some(done)
}
