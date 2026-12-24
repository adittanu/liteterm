//! A note's blocks to Markdown. The bytes are those of the TipTap editor before
//! this one (prosemirror-markdown with tiptap-markdown on top), so a note does
//! not change by being opened in another version of LiteTerm. Where that editor
//! wrote something it then read back as something else, this one writes what
//! keeps the text: see [`Care`].

use super::doc::{Align, Block, Blocks, Doc, Image, Kind, Link, Look, Looks, Reference, Text};
use super::{inline, parse::parse};
use regex::Regex;
use std::{rc::Rc, sync::LazyLock};

pub fn write(doc: &Doc) -> String {
    let mut w = Writer::default();
    w.blocks(&doc.blocks);
    if w.out.is_empty() {
        w.closed = None;
    }
    for (i, r) in doc.refs.iter().enumerate() {
        if i > 0 {
            w.new_line();
        }
        w.write(&reference(r));
    }
    w.out
}

/// How much is escaped. The first that is read back as the same text is used.
#[derive(Clone, Copy, PartialEq)]
enum Care {
    /// As TipTap did
    Usual,
    /// Also what starts a block at the start of any line
    Lines,
    /// And the look that goes on longest is opened first
    Nested,
    /// Every sign, and no looks
    Everything,
}

#[derive(Default)]
struct Writer<'a> {
    out: String,
    /// What each line starts with here
    delim: String,
    /// A block that ended: the blank line after it is still to come
    closed: Option<&'a Kind>,
    tight: bool,
    /// Nothing follows the marker of this item yet
    bare: bool,
    in_cell: bool,
    /// Marks that were opened, and where they end, to be checked by [`Self::settle_mark`]
    marks: Vec<Span>,
}

#[derive(Clone, Default)]
struct Span {
    start: Option<usize>,
    end: Option<usize>,
    mark: &'static str,
}

/// In the order they nest
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Link(Rc<Link>),
    Bold,
    Code,
    Italic,
    Strike,
}

impl Mark {
    fn of(looks: &Looks) -> Vec<Mark> {
        let link = looks.link.clone().map(Mark::Link);
        let rest = [
            (looks.bold, Mark::Bold),
            (looks.code, Mark::Code),
            (looks.italic, Mark::Italic),
            (looks.strike, Mark::Strike),
        ];
        link.into_iter().chain(rest.into_iter().filter(|(on, _)| *on).map(|(_, m)| m)).collect()
    }

    fn sign(&self) -> Option<&'static str> {
        match self {
            Mark::Bold => Some("**"),
            Mark::Italic => Some("*"),
            Mark::Strike => Some("~~"),
            Mark::Link(_) | Mark::Code => None,
        }
    }

    /// May be opened and closed in another order than the others
    fn mixes(&self) -> bool {
        matches!(self, Mark::Link(_) | Mark::Bold | Mark::Italic)
    }
}

/// A stretch of text with the same marks, or a line break
struct Node<'a> {
    text: Option<&'a str>,
    marks: Vec<Mark>,
}

impl<'a> Writer<'a> {
    fn at_blank(&self) -> bool {
        self.out.is_empty() || self.out.ends_with('\n')
    }

    fn new_line(&mut self) {
        if !self.at_blank() {
            self.out.push('\n');
        }
    }

    fn flush(&mut self, lines: usize) {
        if self.closed.take().is_none() {
            return;
        }
        self.new_line();
        // An item that starts with a blank line ends there
        let lines = if self.bare { 1 } else { lines };
        for _ in 1..lines {
            self.out.push_str(self.delim.trim_end());
            self.out.push('\n');
        }
    }

    fn write(&mut self, content: &str) {
        self.flush(2);
        self.bare = false;
        if self.at_blank() {
            self.out.push_str(&self.delim);
        }
        self.out.push_str(content);
    }

    /// Several lines as they are
    fn write_raw(&mut self, text: &str) {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            self.write(line);
        }
    }

    fn wrap(&mut self, delim: &str, first: &str, kind: &'a Kind, inside: impl FnOnce(&mut Self)) {
        self.write(first);
        self.bare = *kind != Kind::Quote;
        let outer = self.delim.len();
        self.delim.push_str(delim);
        inside(self);
        self.delim.truncate(outer);
        self.bare = false;
        self.closed = Some(kind);
    }

    fn blocks(&mut self, blocks: &'a Blocks) {
        for i in 0..blocks.len() {
            self.block(blocks, i);
        }
    }

    fn block(&mut self, siblings: &'a Blocks, index: usize) {
        let block = &*siblings[index];
        let kind = &block.kind;
        // Text goes on right after a picture, everything else needs a line of its own
        if let Some(before) = index.checked_sub(1).map(|i| &siblings[i].kind)
            && matches!(before, Kind::Image(_))
            && !matches!(kind, Kind::Image(_) | Kind::Paragraph)
        {
            self.closed = Some(before);
        }
        match kind {
            Kind::Paragraph => {
                if !block.text.trim_matches([' ', '\t', '\n']).is_empty() {
                    self.text_block(&block.text, "");
                }
            }
            Kind::Heading(level) => {
                let sign = format!("{} ", "#".repeat(usize::from(*level)));
                self.write(&sign);
                // It has one line
                let mut line = Text::default();
                for (range, looks) in block.text.runs() {
                    line.push(&block.text[range].replace('\n', " "), looks);
                }
                self.text_block(&line, &sign);
            }
            Kind::Code(info) => self.code(info, &block.text),
            Kind::Quote => self.wrap("> ", "> ", kind, |w| w.blocks(&block.kids)),
            Kind::Bullets { .. } | Kind::Numbers { .. } | Kind::Tasks => self.list(siblings, index),
            Kind::Note | Kind::Item | Kind::Row | Kind::Cell { .. } => self.blocks(&block.kids),
            Kind::Task(done) => {
                self.write(if *done { "[x] " } else { "[ ] " });
                self.blocks(&block.kids);
            }
            Kind::Table => self.table(block),
            Kind::Rule => {
                // `- ---` is one rule
                let first = self.bare && self.closed.is_none();
                self.write(if first { "___" } else { "---" });
            }
            Kind::Image(image) => {
                self.image(image);
                return;
            }
        }
        self.closed = Some(kind);
    }

    fn list(&mut self, siblings: &'a Blocks, index: usize) {
        let list = &*siblings[index];
        let same = |b: &&Rc<Block>| b.kind.same(&list.kind);
        // Two lists in a row would be read as one, but for another marker
        let before = siblings[..index].iter().rev().filter(|b| !b.is_blank());
        let odd = before.take_while(same).count() % 2 == 1;
        let starts_blank = list.kids.first().is_some_and(|i| i.kind == Kind::Item && i.kids.first().is_none_or(|b| b.is_blank()));
        let (width, tight) = match list.kind {
            Kind::Bullets { tight } => (0, tight),
            Kind::Numbers { start, tight } => ((start as usize + list.kids.len() - 1).to_string().len(), tight),
            _ => (0, false),
        };
        if self.closed.is_some_and(|k| k.same(&list.kind)) {
            self.flush(3);
        } else if self.tight {
            // Right below a line of text, these would be more of that text
            let joins = matches!(list.kind, Kind::Numbers { start, .. } if start != 1) || starts_blank;
            if !(joins && self.closed == Some(&Kind::Paragraph) && !self.bare) {
                self.flush(1);
            }
        }
        let outer = std::mem::replace(&mut self.tight, tight);
        for i in 0..list.kids.len() {
            if i > 0 && tight {
                self.flush(1);
            }
            let (marker, delim) = match list.kind {
                Kind::Numbers { start, .. } => {
                    let number = (start as usize + i).to_string();
                    // Four spaces would make it code
                    let pad = " ".repeat((width - number.len()).min(3));
                    let marker = format!("{pad}{number}{} ", if odd { ")" } else { "." });
                    let delim = " ".repeat(marker.len());
                    (marker, delim)
                }
                _ => (if odd { "* " } else { "- " }.to_string(), "  ".to_string()),
            };
            self.wrap(&delim, &marker, &list.kind, |w| w.block(&list.kids, i));
        }
        self.tight = outer;
    }

    fn code(&mut self, info: &str, code: &str) {
        let sign = if info.contains('`') { '~' } else { '`' };
        let runs = code.lines().map(|l| l.trim_start().chars().take_while(|c| *c == sign).count());
        let fence = sign.to_string().repeat(runs.max().unwrap_or(0).max(2) + 1);
        self.write(&fence);
        self.out.push_str(info);
        self.out.push('\n');
        self.write_raw(code);
        if !code.is_empty() {
            self.out.push('\n');
        }
        self.new_line();
        self.write(&fence);
    }

    fn table(&mut self, table: &'a Block) {
        self.in_cell = true;
        for (i, row) in table.kids.iter().enumerate() {
            self.write("| ");
            for (j, cell) in row.kids.iter().enumerate() {
                if j > 0 {
                    self.write(" | ");
                }
                self.cell(cell);
            }
            self.write(" |");
            self.new_line();
            if i == 0 {
                let dashes = row.kids.iter().map(|c| match c.kind {
                    Kind::Cell { align: Align::Left, .. } => ":---",
                    Kind::Cell { align: Align::Center, .. } => ":---:",
                    Kind::Cell { align: Align::Right, .. } => "---:",
                    _ => "---",
                });
                let dashes = dashes.collect::<Vec<_>>().join(" | ");
                self.write(&format!("| {dashes} |"));
                self.new_line();
            }
        }
        self.in_cell = false;
    }

    /// Everything in a cell on one line: it cannot hold more
    fn cell(&mut self, cell: &Block) {
        let mut line = Text::default();
        let plain = Looks::default();
        let mut some = false;
        for block in &cell.kids {
            let mut part = Text::default();
            match &block.kind {
                Kind::Image(image) => {
                    if !line.trim().is_empty() {
                        self.text_block(&std::mem::take(&mut line), "| ");
                        self.out.push(' ');
                    } else if some {
                        self.out.push(' ');
                    }
                    self.image(image);
                    some = true;
                    continue;
                }
                kind if kind.is_text() && !matches!(kind, Kind::Code(_)) => {
                    for (range, looks) in block.text.runs() {
                        for (i, piece) in block.text[range].split('\n').enumerate() {
                            if i > 0 {
                                part.push(" ", &plain);
                            }
                            part.push(piece, looks);
                        }
                    }
                }
                _ => part.push(&words(block).split_whitespace().collect::<Vec<_>>().join(" "), &plain),
            }
            if !part.is_empty() && !line.is_empty() {
                line.push(" ", &plain);
            }
            line.append(&part);
        }
        if !line.trim().is_empty() {
            if some {
                self.out.push(' ');
            }
            let from = line.len() - line.trim_start().len();
            self.text_block(&line.cut(from..line.trim_end().len()), "| ");
        }
    }

    fn image(&mut self, image: &Image) {
        let alt = self.escape(&image.alt.replace('\n', &format!("\n{}", self.delim)), Care::Usual, false, false);
        let mut out = format!("![{alt}]({}{})", brackets(&image.src), titled(&image.title));
        if let Some(link) = &image.link {
            out = format!("[{out}]({}{})", address(&link.href), titled(&link.title));
        }
        if self.in_cell {
            out = out.replace(&image.src, &image.src.replace('|', "%7C"));
        }
        self.write(&out);
    }

    /// The text of one block. `opening` is what of it stands before the text.
    fn text_block(&mut self, text: &Text, opening: &str) {
        self.write("");
        let start = self.out.len();
        for care in [Care::Usual, Care::Lines, Care::Nested, Care::Everything] {
            self.out.truncate(start);
            self.marks.clear();
            self.line(text, care, opening.is_empty() || self.in_cell);
            while self.settle_mark() {}
            let written = self.out[start..].replace(&format!("\n{}", self.delim), "\n");
            if care == Care::Everything || self.reads_back(text, opening, &written) {
                break;
            }
        }
    }

    /// As the same words, and none of them with a look it did not have
    fn reads_back(&self, text: &Text, opening: &str, written: &str) -> bool {
        let closing = if self.in_cell { " |\n|---|" } else { "" };
        let mut block = parse(&format!("{opening}{written}{closing}")).blocks;
        while block.len() == 1 && !block[0].kids.is_empty() && self.in_cell {
            block = block[0].kids.clone();
        }
        let [block] = &block[..] else { return false };
        block.kind.is_text() && settled(&block.text) == settled(text) && !gained(text, &block.text)
    }

    /// prosemirror-markdown's `renderInline`
    fn line(&mut self, text: &Text, care: Care, mut block_start: bool) {
        let mut nodes = Vec::new();
        for (range, looks) in text.runs() {
            let marks = if care == Care::Everything { Vec::new() } else { Mark::of(looks) };
            for (i, piece) in text[range].split('\n').enumerate() {
                if i > 0 {
                    nodes.push(Node { text: None, marks: marks.clone() });
                }
                if !piece.is_empty() {
                    nodes.push(Node { text: Some(piece), marks: marks.clone() });
                }
            }
        }
        let mut line_start = true;
        let mut active: Vec<Mark> = Vec::new();
        let mut trailing = "";
        for index in 0..=nodes.len() {
            let node = nodes.get(index);
            let mut marks = node.map(|n| n.marks.clone()).unwrap_or_default();
            let mut text = node.and_then(|n| n.text);
            let is_break = node.is_some() && text.is_none();
            if is_break {
                // A mark does not end right after a break
                let next = nodes.get(index + 1);
                marks.retain(|m| next.is_some_and(|n| n.marks.contains(m) && n.text.is_none_or(|t| !t.trim().is_empty())));
            }
            let is_code = marks.last() == Some(&Mark::Code);
            let len = marks.len() - usize::from(is_code);
            if care == Care::Nested {
                nest(&mut marks[..len], &nodes, index, &active);
            } else {
                reorder(&mut marks, len, &active);
            }
            let mut keep = 0;
            while keep < active.len().min(len) && marks[keep] == active[keep] {
                keep += 1;
            }
            // Spaces at the ends of a mark go outside it
            let mut leading = std::mem::take(&mut trailing).to_string();
            if let Some(t) = text
                && marks.iter().any(|m| m.sign().is_some() && !active[..keep].contains(m))
            {
                let rest = t.trim_start();
                if rest.len() < t.len() {
                    leading.push_str(&t[..t.len() - rest.len()]);
                    text = Some(rest).filter(|t| !t.is_empty());
                    if text.is_none() {
                        marks.clone_from(&active);
                    }
                }
            }
            if let Some(t) = text
                && (0..marks.len()).any(|i| marks[i].sign().is_some() && !goes_on(&nodes, index + 1, &marks[..=i], care))
            {
                let rest = t.trim_end();
                if rest.len() < t.len() {
                    trailing = &t[rest.len()..];
                    text = Some(rest).filter(|t| !t.is_empty());
                    if text.is_none() {
                        marks.clone_from(&active);
                    }
                }
            }
            let there = text.is_some() || is_break;
            if there || index == nodes.len() {
                while active.len() > keep {
                    if let Some(mark) = active.pop() {
                        self.close(&mark, &nodes, index);
                    }
                }
            }
            if !leading.is_empty() {
                let leading = self.escape(&leading, care, block_start, line_start);
                self.write(&leading);
                line_start = false;
            }
            if !there {
                continue;
            }
            while active.len() < len {
                let mark = marks[active.len()].clone();
                self.open(&mark, &nodes, index);
                active.push(mark);
                (block_start, line_start) = (false, false);
            }
            match text {
                Some(t) if is_code => {
                    let ticks = ticks(t);
                    let pad = if ticks.len() > 1 || (t.starts_with(' ') && t.ends_with(' ') && care != Care::Usual) { " " } else { "" };
                    let t = if self.in_cell { t.replace('|', "\\|") } else { t.to_string() };
                    self.write(&format!("{ticks}{pad}{t}{pad}{ticks}"));
                    line_start = false;
                }
                Some(t) => {
                    let plain_address = active.last().is_some_and(|m| is_address(m, &nodes, index));
                    let t = if plain_address { t.to_string() } else { self.escape(t, care, block_start, line_start) };
                    self.write(&t);
                    line_start = false;
                    self.settle_mark();
                }
                None => {
                    // Breaks at the end are left out
                    if nodes[index..].iter().any(|n| n.text.is_some()) {
                        self.write("\\\n");
                        line_start = true;
                    }
                    self.settle_mark();
                }
            }
            block_start = false;
        }
        if care == Care::Lines && self.out.ends_with('#') && !self.out.ends_with("\\#") {
            // `# a #` is the heading "a"
            self.out.insert(self.out.len() - 1, '\\');
        }
    }

    fn open(&mut self, mark: &Mark, nodes: &[Node], index: usize) {
        self.write("");
        if let Some(sign) = mark.sign() {
            self.marks.push(Span { start: Some(self.out.len()), end: None, mark: sign });
            self.out.push_str(sign);
        } else if is_address(mark, nodes, index) {
            self.out.push('<');
        } else {
            // `![` would make it a picture
            if self.out.ends_with('!') && !self.out.ends_with("\\!") {
                self.out.insert(self.out.len() - 1, '\\');
            }
            self.out.push('[');
        }
    }

    fn close(&mut self, mark: &Mark, nodes: &[Node], index: usize) {
        if let Some(sign) = mark.sign() {
            let top = self.marks.pop().unwrap_or_default();
            self.marks.push(Span { end: Some(self.out.len()), ..top });
            self.write(sign);
        } else if let Mark::Link(link) = mark {
            let first = nodes[..index].iter().rposition(|n| !n.marks.contains(mark)).map_or(0, |i| i + 1);
            let end = if is_address(mark, nodes, first) {
                ">".to_string()
            } else {
                format!("]({}{})", address(&link.href), titled(&link.title))
            };
            self.write(&end);
        }
    }

    /// `**` beside a sign may not count as one: moves it inwards until it does
    fn settle_mark(&mut self) -> bool {
        let Some(Span { start: Some(start), end: Some(end), mark }) = self.marks.last().cloned() else {
            return false;
        };
        self.marks.pop();
        let blank = self.out[start..].len() - self.out[start..].trim_start().len();
        let (mut from, mut to) = (start + blank, end);
        while from < to && !inline::flank(&self.out, from, true).open {
            let Some(c) = self.out[from + mark.len()..].chars().next() else { break };
            self.out.replace_range(from..from + mark.len() + c.len_utf8(), &format!("{c}{mark}"));
            from += c.len_utf8();
        }
        while to > from && !inline::flank(&self.out, to, true).close {
            let Some(c) = self.out[..to].chars().next_back() else { break };
            to -= c.len_utf8();
            self.out.replace_range(to..to + c.len_utf8() + mark.len(), &format!("{mark}{c}"));
        }
        // Nothing left between the two
        if to - from < mark.len() + 1 {
            self.out.replace_range(from..from + 2 * mark.len(), "");
        }
        true
    }

    fn escape(&self, s: &str, care: Care, block_start: bool, line_start: bool) -> String {
        static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#{1,6}(?:\s|$)").unwrap());
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\d+[.)](?:\s|$)").unwrap());
        static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^&#?[a-zA-Z0-9]{1,32};").unwrap());
        let mut out = String::new();
        // Of the first sign, when it would start a block
        let first = s.len() - s.trim_start().len();
        let rest = &s[first..];
        let at = match care {
            Care::Usual if !block_start => None,
            Care::Usual if first == 0 && (rest.starts_with("+ ") || rest.starts_with('-')) => Some(0),
            Care::Usual if NUMBER.is_match(s) => {
                let dot = first + rest.bytes().take_while(u8::is_ascii_digit).count();
                (s.as_bytes()[dot] == b'.' && dot + 1 < s.len()).then_some(dot)
            }
            Care::Usual => HEADING.is_match(s).then_some(first),
            _ if !line_start => None,
            _ if NUMBER.is_match(s) => Some(first + rest.bytes().take_while(u8::is_ascii_digit).count()),
            _ => rest.starts_with(|c: char| c.is_ascii_punctuation()).then_some(first),
        };
        // Spaces at the start of a line are no text: two are meant, though, and four make it code
        let indented = line_start && !self.in_cell && (s.starts_with("  ") || s.starts_with('\t'));
        let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        for (i, c) in s.char_indices() {
            let after = &s[i + c.len_utf8()..];
            let sign = match c {
                '`' | '*' | '\\' | '~' | '[' | ']' => true,
                '_' if care != Care::Usual => true,
                '_' => !(word(s[..i].chars().next_back()) && word(after.chars().next())),
                '&' => ENTITY.find(&s[i..]).is_some_and(|m| inline::unescape(m.as_str()) != m.as_str()),
                '|' => self.in_cell,
                _ => care == Care::Everything && c.is_ascii_punctuation(),
            };
            match c {
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '\t' if i == 0 && indented => out.push_str("&#9;"),
                _ if i == 0 && indented => out.push_str("&#32;"),
                _ => {
                    if sign || at == Some(i) {
                        out.push('\\');
                    }
                    out.push(c);
                }
            }
        }
        out
    }
}

/// Puts the marks that are open already first, in the order they were opened
fn reorder(marks: &mut Vec<Mark>, len: usize, active: &[Mark]) {
    let cut = |marks: &[Mark], from: usize, to: usize| {
        let to = to.min(marks.len());
        marks[from.min(to)..to].to_vec()
    };
    for i in 0..len {
        let Some(mark) = marks.get(i).filter(|m| m.mixes()).cloned() else { break };
        for (j, other) in active.iter().enumerate() {
            if !other.mixes() {
                break;
            }
            if mark == *other {
                if i > j {
                    *marks = [cut(marks, 0, j), vec![mark], cut(marks, j, i), cut(marks, i + 1, len)].concat();
                } else if j > i {
                    *marks = [cut(marks, 0, i), cut(marks, i + 1, j), vec![mark], cut(marks, j, len)].concat();
                }
                break;
            }
        }
    }
}

/// Puts the marks in the order that closes the fewest of them early
fn nest(marks: &mut [Mark], nodes: &[Node], index: usize, active: &[Mark]) {
    let kept = active.iter().take_while(|m| marks.contains(m)).count();
    let reach = |m: &Mark| nodes[index..].iter().take_while(|n| n.marks.contains(m)).count();
    marks.sort_by_key(|m| match active[..kept].iter().position(|a| a == m) {
        Some(i) => (0, i),
        None => (1, usize::MAX - reach(m)),
    });
}

/// Whether the text after `index` has these marks too
fn goes_on(nodes: &[Node], mut index: usize, marks: &[Mark], care: Care) -> bool {
    loop {
        let Some(next) = nodes.get(index) else { return false };
        if next.text.is_some() {
            return match care {
                Care::Nested => marks.iter().all(|m| next.marks.contains(m)),
                _ => next.marks.starts_with(marks),
            };
        }
        // Two at once, as prosemirror-markdown does
        index += 2;
    }
}

/// A link that shows its own address, for `<https://…>`
fn is_address(mark: &Mark, nodes: &[Node], index: usize) -> bool {
    let Mark::Link(link) = mark else { return false };
    let Some(Node { text: Some(text), marks }) = nodes.get(index) else { return false };
    let scheme = link.href.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.bytes().all(|c| c.is_ascii_alphanumeric()));
    let shown = *text == link.href || link.href.strip_prefix("mailto:") == Some(*text);
    link.title.is_empty()
        && scheme
        && shown
        && !text.contains(|c: char| c.is_whitespace() || c == '<' || c == '>')
        && marks.last() == Some(mark)
        && nodes.get(index + 1).is_none_or(|n| !n.marks.contains(mark))
        && index.checked_sub(1).is_none_or(|i| !nodes[i].marks.contains(mark))
}

/// The backticks around code: one more than in it
fn ticks(code: &str) -> String {
    let runs = code.split(|c| c != '`').map(str::len);
    "`".repeat(runs.max().unwrap_or(0) + 1)
}

fn brackets(address: &str) -> String {
    address.replace('(', "\\(").replace(')', "\\)")
}

fn address(href: &str) -> String {
    if href.contains(|c: char| c.is_whitespace() || c.is_control()) {
        format!("<{}>", href.replace(['\n', '\r'], " ").replace('<', "%3C").replace('>', "%3E"))
    } else if inline::unescape(&brackets(href)) == href {
        brackets(href)
    } else {
        brackets(&href.replace('\\', "\\\\").replace('&', "&amp;"))
    }
}

fn titled(title: &str) -> String {
    if title.is_empty() { String::new() } else { format!(" \"{}\"", title.replace('\\', "\\\\").replace('"', "\\\"")) }
}

fn reference(r: &Reference) -> String {
    format!("[{}]: {}{}", r.label.split_whitespace().collect::<Vec<_>>().join(" "), if r.href.is_empty() { "<>".into() } else { address(&r.href) }, titled(&r.title))
}

/// All words in a block
fn words(block: &Block) -> String {
    let inside = block.kids.iter().map(|b| words(b)).collect::<Vec<_>>().join(" ");
    format!("{}{inside}", &*block.text)
}

/// Whether a letter has a look in `now` that it did not have
fn gained(before: &Text, now: &Text) -> bool {
    let letters = |text: &Text| -> Vec<Looks> {
        let each = |(range, looks): (std::ops::Range<usize>, &Looks)| {
            vec![looks.clone(); text[range].chars().filter(|c| !c.is_whitespace()).count()]
        };
        text.runs().flat_map(each).collect()
    };
    letters(before).iter().zip(letters(now)).any(|(before, now)| {
        [Look::Bold, Look::Italic, Look::Strike, Look::Code].iter().any(|l| now.has(*l) && !before.has(*l))
            || (now.link.is_some() && now.link != before.link)
    })
}

/// The text as it is after a visit to the disk: spaces at the ends of lines and
/// one at the start do not last, nor do breaks at the end
fn settled(text: &str) -> String {
    let lines = text.trim_end().split('\n').map(|l| {
        let l = l.trim_end();
        if l.starts_with("  ") { l } else { l.trim_start_matches(' ') }
    });
    lines.collect::<Vec<_>>().join("\n")
}
