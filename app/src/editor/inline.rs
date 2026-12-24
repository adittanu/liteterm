//! The text of a block, read as Markdown (see [`super::parse`]).

use super::doc::{Image, Link, Looks, Reference, Text};
use regex::Regex;
use std::{
    collections::HashMap,
    rc::Rc,
    sync::LazyLock,
};

/// `[name]: address` lines by [`label_key`]
pub type Refs = HashMap<String, Reference>;

/// The editor shows a picture as a block, so it splits the text it stands in
#[derive(Debug, PartialEq)]
pub enum Piece {
    Text(Text),
    Image(Image),
}

pub fn pieces(source: &str, refs: &Refs) -> Vec<Piece> {
    let mut out = vec![Text::default().into()];
    let mut looks = Looks::default();
    // *a *b* c* closes the inner one first
    let mut depth = [0usize; 3];
    for token in tokens(source, refs) {
        let text = match token {
            Token::Text(s) | Token::Mark(s) | Token::Special(s) => s,
            Token::Break => "\n".into(),
            Token::Code(s) => {
                let code = Looks { code: true, link: looks.link.clone(), ..Looks::default() };
                push(&mut out, &s, &code);
                continue;
            }
            Token::Open(look) => {
                depth[look as usize] += 1;
                set(&mut looks, look, true);
                continue;
            }
            Token::Close(look) => {
                depth[look as usize] -= 1;
                set(&mut looks, look, depth[look as usize] > 0);
                continue;
            }
            Token::Link(link) => {
                looks.link = link;
                continue;
            }
            Token::Image(image) => {
                out.push(Piece::Image(Image { link: looks.link.clone(), ..image }));
                out.push(Text::default().into());
                continue;
            }
        };
        push(&mut out, &text, &looks);
    }
    if out.len() == 1 {
        return out;
    }
    // Spaces between a picture and the text beside it
    for piece in &mut out {
        if let Piece::Text(text) = piece {
            let from = text.len() - text.trim_start_matches(BLANK).len();
            let to = text.trim_end_matches(BLANK).len().max(from);
            *text = text.cut(from..to);
        }
    }
    out.retain(|p| !matches!(p, Piece::Text(t) if t.is_empty()));
    out
}

const BLANK: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];

impl From<Text> for Piece {
    fn from(text: Text) -> Self {
        Piece::Text(text)
    }
}

fn push(out: &mut [Piece], s: &str, looks: &Looks) {
    if let Some(Piece::Text(text)) = out.last_mut() {
        text.push(s, looks);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Bold,
    Italic,
    Strike,
}

fn set(looks: &mut Looks, mark: Mark, on: bool) {
    match mark {
        Mark::Bold => looks.bold = on,
        Mark::Italic => looks.italic = on,
        Mark::Strike => looks.strike = on,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    /// A `*`, `_` or `~~` that may still become a mark
    Mark(String),
    /// Text that was escaped
    Special(String),
    Code(String),
    Break,
    Open(Mark),
    Close(Mark),
    Link(Option<Rc<Link>>),
    Image(Image),
}

struct Delimiter {
    marker: u8,
    /// Of the whole `***`
    length: usize,
    token: usize,
    end: Option<usize>,
    open: bool,
    close: bool,
}

struct Scanner<'a> {
    src: &'a str,
    refs: &'a Refs,
    pos: usize,
    end: usize,
    depth: usize,
    pending: String,
    tokens: Vec<Token>,
    /// Those of the text itself, then of each link in it
    delimiters: Vec<Vec<Delimiter>>,
    list: usize,
    /// Where the thing that starts here ends
    skips: HashMap<usize, usize>,
    /// The last place a run of so many backticks was seen at
    ticks: HashMap<usize, usize>,
    ticks_known: bool,
}

const MAX_DEPTH: usize = 100;

fn tokens(source: &str, refs: &Refs) -> Vec<Token> {
    let mut s = Scanner {
        src: source,
        refs,
        pos: 0,
        end: source.len(),
        depth: 0,
        pending: String::new(),
        tokens: Vec::new(),
        delimiters: vec![Vec::new()],
        list: 0,
        skips: HashMap::new(),
        ticks: HashMap::new(),
        ticks_known: false,
    };
    s.read();
    let mut lists = std::mem::take(&mut s.delimiters);
    lists.iter_mut().for_each(|l| pair(l));
    lists.iter().for_each(|l| strikes(&mut s.tokens, l));
    lists.iter().for_each(|l| emphasis(&mut s.tokens, l));
    s.tokens
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// Characters text can go past without a look
fn is_plain(c: u8) -> bool {
    !matches!(
        c,
        b'\n' | b'!' | b'#' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b':' | b'<' | b'=' | b'>' | b'@' | b'['
            | b'\\' | b']' | b'^' | b'_' | b'`' | b'{' | b'}' | b'~'
    )
}

impl Scanner<'_> {
    /// 0 past the end
    fn at(&self, pos: usize) -> u8 {
        self.src.as_bytes().get(pos).copied().unwrap_or(0)
    }

    fn skip_blank(&self, mut pos: usize) -> usize {
        while pos < self.end && (is_space(self.at(pos)) || self.at(pos) == b'\n') {
            pos += 1;
        }
        pos
    }

    fn push(&mut self, token: Token) {
        if !self.pending.is_empty() {
            self.tokens.push(Token::Text(std::mem::take(&mut self.pending)));
        }
        self.tokens.push(token);
    }

    fn read(&mut self) {
        while self.pos < self.end {
            if self.depth >= MAX_DEPTH || !self.one(false) {
                self.pending.push(self.src[self.pos..].chars().next().unwrap_or(' '));
                self.pos += self.src[self.pos..].chars().next().map_or(1, char::len_utf8);
            }
        }
        if !self.pending.is_empty() {
            self.tokens.push(Token::Text(std::mem::take(&mut self.pending)));
        }
    }

    /// Goes past one thing. Silent: without a token for it.
    fn one(&mut self, silent: bool) -> bool {
        match self.at(self.pos) {
            c if is_plain(c) => {
                let rest = &self.src.as_bytes()[self.pos..self.end];
                let len = rest.iter().position(|c| !is_plain(*c)).unwrap_or(rest.len());
                if !silent {
                    self.pending.push_str(&self.src[self.pos..self.pos + len]);
                }
                self.pos += len;
                len > 0
            }
            b'\n' => self.line_break(silent),
            b'\\' => self.escape(silent),
            b'`' => self.code(silent),
            b'~' | b'*' | b'_' if !silent => self.marks(),
            b'[' => self.link(silent),
            b'!' => self.image(silent),
            b'<' => self.address(silent),
            b'&' => self.entity(silent),
            _ => false,
        }
    }

    fn skip_one(&mut self) {
        let pos = self.pos;
        if let Some(end) = self.skips.get(&pos) {
            self.pos = *end;
            return;
        }
        if self.depth >= MAX_DEPTH {
            self.pos = self.end;
        } else {
            self.depth += 1;
            let ok = self.one(true);
            self.depth -= 1;
            if !ok {
                self.pos += 1;
            }
        }
        self.skips.insert(pos, self.pos);
    }

    fn line_break(&mut self, silent: bool) -> bool {
        if !silent {
            let kept = if self.pending.ends_with("  ") {
                self.pending.trim_end_matches(' ').len()
            } else {
                self.pending.strip_suffix(' ').unwrap_or(&self.pending).len()
            };
            self.pending.truncate(kept);
            self.push(Token::Break);
        }
        self.pos += 1;
        self.skip_spaces();
        true
    }

    fn skip_spaces(&mut self) {
        while self.pos < self.end && is_space(self.at(self.pos)) {
            self.pos += 1;
        }
    }

    fn escape(&mut self, silent: bool) -> bool {
        if self.pos + 1 >= self.end {
            return false;
        }
        let Some(c) = self.src[self.pos + 1..].chars().next() else { return false };
        if c == '\n' {
            if !silent {
                self.push(Token::Break);
            }
            self.pos += 2;
            self.skip_spaces();
            return true;
        }
        if !silent {
            let text = if c.is_ascii_punctuation() {
                c.to_string()
            } else if c == ' ' {
                "\\".into()
            } else {
                format!("\\{c}")
            };
            self.push(Token::Special(text));
        }
        // The space is left, so that two before a line break still count
        self.pos += 1 + if c == ' ' { 0 } else { c.len_utf8() };
        true
    }

    fn code(&mut self, silent: bool) -> bool {
        let start = self.pos;
        let run = |s: &Self, from: usize| s.src.as_bytes()[from..s.end].iter().take_while(|c| **c == b'`').count();
        let open = run(self, start);
        let from = start + open;
        let mut found = None;
        if !(self.ticks_known && self.ticks.get(&open).copied().unwrap_or(0) <= start) {
            let mut pos = from;
            while let Some(next) = self.src[pos..].find('`').map(|n| n + pos) {
                // The search goes on past the end of a link's text, as it did in markdown-it
                let close = run(self, next.min(self.end)).max(1);
                pos = next + close;
                if close == open {
                    found = Some((next, pos));
                    break;
                }
                self.ticks.insert(close, next);
            }
            self.ticks_known |= found.is_none();
        }
        let Some((to, end)) = found else {
            if !silent {
                self.pending.push_str(&self.src[start..from]);
            }
            self.pos = from;
            return true;
        };
        if !silent {
            let code = self.src[from..to].replace('\n', " ");
            let inner = code.strip_prefix(' ').and_then(|c| c.strip_suffix(' ')).filter(|c| !c.is_empty());
            let code = inner.map(str::to_string).unwrap_or(code);
            self.push(Token::Code(code));
        }
        self.pos = end;
        true
    }

    /// A run of `*`, `_` or `~`
    fn marks(&mut self) -> bool {
        let marker = self.at(self.pos);
        let run = flank(&self.src[..self.end], self.pos, marker != b'_');
        let mut left = run.length;
        let step = if marker == b'~' { 2 } else { 1 };
        if left < step {
            return false;
        }
        if left % step == 1 {
            self.push(Token::Mark("~".into()));
            left -= 1;
        }
        for _ in 0..left / step {
            self.push(Token::Mark(char::from(marker).to_string().repeat(step)));
            let token = self.tokens.len() - 1;
            self.delimiters[self.list].push(Delimiter {
                marker,
                length: if marker == b'~' { 0 } else { run.length },
                token,
                end: None,
                open: run.open,
                close: run.close,
            });
        }
        self.pos += run.length;
        true
    }

    /// Where the `]` for the `[` at `start` is
    fn label_end(&mut self, start: usize, no_links: bool) -> Option<usize> {
        let kept = self.pos;
        self.pos = start + 1;
        let mut level = 1;
        let mut found = None;
        while self.pos < self.end {
            let c = self.at(self.pos);
            if c == b']' {
                level -= 1;
                if level == 0 {
                    found = Some(self.pos);
                    break;
                }
            }
            let before = self.pos;
            self.skip_one();
            if c == b'[' {
                if self.pos == before + 1 {
                    level += 1;
                } else if no_links {
                    break;
                }
            }
        }
        self.pos = kept;
        found
    }

    /// The `(address "title")` or `[name]` after a label, and where it ends
    fn target(&mut self, label: (usize, usize)) -> Option<(Link, usize)> {
        let after = label.1 + 1;
        if after < self.end && self.at(after) == b'(' {
            if let Some(found) = self.inline_target(after + 1) {
                return Some(found);
            }
            // A picture's address in brackets never falls back to a name
            if self.at(self.pos) == b'!' {
                return None;
            }
        }
        let mut name = &self.src[label.0..label.1];
        let mut end = after;
        if after < self.end
            && self.at(after) == b'['
            && let Some(close) = self.label_end(after, false)
        {
            if close > after + 1 {
                name = &self.src[after + 1..close];
            }
            end = close + 1;
        }
        let found = self.refs.get(&label_key(name))?;
        Some((Link { href: found.href.clone(), title: found.title.clone() }, end))
    }

    fn inline_target(&self, from: usize) -> Option<(Link, usize)> {
        let mut pos = self.skip_blank(from);
        let src = &self.src[..self.end];
        let mut link = Link { href: String::new(), title: String::new() };
        if let Some((href, end)) = destination(src, pos) {
            if !is_safe(&href) {
                return None;
            }
            link.href = href;
            pos = end;
            let next = self.skip_blank(pos);
            if next > pos
                && let Some((title, end)) = title(src, next)
            {
                link.title = title;
                pos = end;
            }
        }
        pos = self.skip_blank(pos);
        (pos < self.end && self.at(pos) == b')').then_some((link, pos + 1))
    }

    fn link(&mut self, silent: bool) -> bool {
        let start = self.pos + 1;
        let Some(close) = self.label_end(self.pos, true) else { return false };
        let Some((link, end)) = self.target((start, close)) else { return false };
        if !silent {
            let outer = (self.end, self.list);
            self.push(Token::Link(Some(Rc::new(link))));
            self.delimiters.push(Vec::new());
            self.list = self.delimiters.len() - 1;
            (self.pos, self.end) = (start, close);
            self.depth += 1;
            self.read();
            self.depth -= 1;
            (self.end, self.list) = outer;
            self.push(Token::Link(None));
        }
        self.pos = end;
        true
    }

    fn image(&mut self, silent: bool) -> bool {
        if self.at(self.pos + 1) != b'[' || self.pos + 1 >= self.end {
            return false;
        }
        let start = self.pos + 2;
        let Some(close) = self.label_end(self.pos + 1, false) else { return false };
        let Some((link, end)) = self.target((start, close)) else { return false };
        if !silent {
            let alt = plain(&tokens(&self.src[start..close], self.refs));
            self.push(Token::Image(Image { src: encode(&link.href), alt, title: link.title, link: None }));
        }
        self.pos = end;
        true
    }

    /// `<https://…>` and `<me@example.com>`
    fn address(&mut self, silent: bool) -> bool {
        static URL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]{1,31}:[^<>\x00-\x20]*$").unwrap());
        static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?",
                r"(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$"
            ))
            .unwrap()
        });
        let inside = &self.src[self.pos + 1..self.end];
        let Some(len) = inside.find(['<', '>']).filter(|n| inside.as_bytes()[*n] == b'>') else { return false };
        let url = &inside[..len];
        let href = if URL.is_match(url) {
            url.to_string()
        } else if EMAIL.is_match(url) {
            format!("mailto:{url}")
        } else {
            return false;
        };
        if !is_safe(&href) {
            return false;
        }
        if !silent {
            let text = url.to_string();
            self.push(Token::Link(Some(Rc::new(Link { href, title: String::new() }))));
            self.push(Token::Special(text));
            self.push(Token::Link(None));
        }
        self.pos += len + 2;
        true
    }

    fn entity(&mut self, silent: bool) -> bool {
        static ENTITY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^&(?:#[xX][a-fA-F0-9]{1,6}|#[0-9]{1,7}|[a-zA-Z][a-zA-Z0-9]{1,31});").unwrap()
        });
        let Some(m) = ENTITY.find(&self.src[self.pos..]) else { return false };
        let Some(text) = entity(&m.as_str()[1..m.len() - 1]) else { return false };
        if !silent {
            self.push(Token::Special(text));
        }
        self.pos += m.len();
        true
    }
}

/// The text of a picture's description
fn plain(tokens: &[Token]) -> String {
    let part = |t: &Token| match t {
        Token::Text(s) | Token::Mark(s) | Token::Special(s) => s.clone(),
        Token::Break => "\n".into(),
        Token::Image(i) => i.alt.clone(),
        _ => String::new(),
    };
    tokens.iter().map(part).collect()
}

/// A run of one of `*_~`, and what the characters beside it let it do
pub struct Run {
    pub length: usize,
    pub open: bool,
    pub close: bool,
}

pub fn flank(src: &str, pos: usize, inside_words: bool) -> Run {
    let marker = src.as_bytes()[pos];
    let length = src.as_bytes()[pos..].iter().take_while(|c| **c == marker).count();
    let last = src[..pos].chars().next_back().unwrap_or(' ');
    let next = src[pos + length..].chars().next().unwrap_or(' ');
    let (last_punct, next_punct) = (is_punct(last), is_punct(next));
    let left = !is_white(next) && (!next_punct || is_white(last) || last_punct);
    let right = !is_white(last) && (!last_punct || is_white(next) || next_punct);
    Run {
        length,
        open: left && (inside_words || !right || last_punct),
        close: right && (inside_words || !left || next_punct),
    }
}

fn is_punct(c: char) -> bool {
    static PUNCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{P}\p{S}]").unwrap());
    if c.is_ascii() { c.is_ascii_punctuation() } else { PUNCT.is_match(c.encode_utf8(&mut [0; 4])) }
}

fn is_white(c: char) -> bool {
    matches!(
        c,
        '\u{2000}'..='\u{200a}' | '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Finds the opening mark for each closing one
fn pair(list: &mut [Delimiter]) {
    // Per marker, whether the closer can open too and its length modulo 3: no
    // opener was found from there down
    let mut bottoms: HashMap<(u8, bool, usize), isize> = HashMap::new();
    let mut header = 0;
    let mut last_token = None;
    let mut jumps: Vec<usize> = Vec::new();
    for closer in 0..list.len() {
        jumps.push(0);
        let (marker, length, token) = (list[closer].marker, list[closer].length, list[closer].token);
        if list[header].marker != marker || last_token.is_none_or(|t: usize| t + 1 != token) {
            header = closer;
        }
        last_token = Some(token);
        if !list[closer].close {
            continue;
        }
        let bottom = bottoms.get(&(marker, list[closer].open, length % 3)).copied().unwrap_or(-1);
        let mut opener = header as isize - jumps[header] as isize - 1;
        let first = opener;
        let mut found = false;
        while opener > bottom {
            let at = opener as usize;
            let (o, c) = (&list[at], &list[closer]);
            if o.marker == marker && o.open && o.end.is_none() {
                // The rule of three: `**a*` is no emphasis
                let odd = (o.close || c.open)
                    && (o.length + c.length).is_multiple_of(3)
                    && !(o.length.is_multiple_of(3) && c.length.is_multiple_of(3));
                if !odd {
                    let jump = if at > 0 && !list[at - 1].open { jumps[at - 1] + 1 } else { 0 };
                    jumps[closer] = closer - at + jump;
                    jumps[at] = jump;
                    list[closer].open = false;
                    list[at].end = Some(closer);
                    list[at].close = false;
                    found = true;
                    last_token = None;
                    break;
                }
            }
            opener -= jumps[at] as isize + 1;
        }
        if !found {
            bottoms.insert((marker, list[closer].open, length % 3), first);
        }
    }
}

fn strikes(tokens: &mut [Token], list: &[Delimiter]) {
    let mut lone = Vec::new();
    for start in list.iter().filter(|d| d.marker == b'~') {
        let Some(end) = start.end.map(|e| list[e].token) else { continue };
        tokens[start.token] = Token::Open(Mark::Strike);
        tokens[end] = Token::Close(Mark::Strike);
        if end > 0 && tokens[end - 1] == Token::Mark("~".into()) {
            lone.push(end - 1);
        }
    }
    // The odd one of `~~~~~` belongs after the marks it stands before
    while let Some(i) = lone.pop() {
        let mut j = i + 1;
        while tokens.get(j) == Some(&Token::Close(Mark::Strike)) {
            j += 1;
        }
        tokens.swap(i, j - 1);
    }
}

fn emphasis(tokens: &mut [Token], list: &[Delimiter]) {
    let mut i = list.len();
    while i > 0 {
        i -= 1;
        let start = &list[i];
        let Some(end) = start.end.filter(|_| start.marker != b'~') else { continue };
        // Two in a row on both sides
        let strong = i > 0
            && list[i - 1].end == Some(end + 1)
            && list[i - 1].marker == start.marker
            && list[i - 1].token + 1 == start.token
            && list[end + 1].token == list[end].token + 1;
        let mark = if strong { Mark::Bold } else { Mark::Italic };
        tokens[start.token] = Token::Open(mark);
        tokens[list[end].token] = Token::Close(mark);
        if strong {
            tokens[list[i - 1].token] = Token::Mark(String::new());
            tokens[list[end + 1].token] = Token::Mark(String::new());
            i -= 1;
        }
    }
}

/// The address of a link, and where it ends
fn destination(src: &str, start: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    let mut pos = start;
    if b.get(pos) == Some(&b'<') {
        pos += 1;
        while pos < b.len() {
            match b[pos] {
                b'\n' | b'<' => return None,
                b'>' => return Some((unescape(&src[start + 1..pos]), pos + 1)),
                b'\\' if pos + 1 < b.len() => pos += 2,
                _ => pos += 1,
            }
        }
        return None;
    }
    let mut level = 0;
    while pos < b.len() {
        match b[pos] {
            0..=0x20 | 0x7f => break,
            b'\\' if pos + 1 < b.len() => {
                pos += if b[pos + 1] == b' ' { 1 } else { 2 };
                continue;
            }
            b'(' if level == 32 => return None,
            b'(' => level += 1,
            b')' if level == 0 => break,
            b')' => level -= 1,
            _ => {}
        }
        pos += 1;
    }
    (pos > start && level == 0).then(|| (unescape(&src[start..pos]), pos))
}

fn title(src: &str, start: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    let close = match b.get(start)? {
        b'(' => b')',
        c @ (b'"' | b'\'') => *c,
        _ => return None,
    };
    let mut pos = start + 1;
    while pos < b.len() {
        match b[pos] {
            c if c == close => return Some((unescape(&src[start + 1..pos]), pos + 1)),
            b'(' if close == b')' => return None,
            b'\\' => pos += 2,
            _ => pos += 1,
        }
    }
    None
}

/// Names are the same whatever their case and spaces
pub fn label_key(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().to_uppercase()
}

/// Reads `[name]: address "title"` off the front of a text, and how much that was
pub fn reference(src: &str) -> Option<(Reference, usize)> {
    let b = src.as_bytes();
    let mut pos = 1;
    loop {
        match b.get(pos)? {
            b'[' => return None,
            b']' => break,
            b'\\' => pos += 2,
            _ => pos += 1,
        }
    }
    let label = src.get(1..pos)?.to_string();
    if b.get(pos + 1) != Some(&b':') || label.trim().is_empty() || label.chars().count() > 999 {
        return None;
    }
    let blank = |mut pos: usize| {
        while pos < b.len() && (is_space(b[pos]) || b[pos] == b'\n') {
            pos += 1;
        }
        pos
    };
    let line_end = |mut pos: usize| {
        while pos < b.len() && is_space(b[pos]) {
            pos += 1;
        }
        (pos >= b.len() || b[pos] == b'\n').then_some(pos)
    };
    let (href, after) = destination(src, blank(pos + 2))?;
    if !is_safe(&href) {
        return None;
    }
    let from = blank(after);
    if from > after
        && let Some((title, end)) = title(src, from)
        && let Some(end) = line_end(end)
    {
        return Some((Reference { label, href, title }, end));
    }
    let end = line_end(after)?;
    Some((Reference { label, href, title: String::new() }, end))
}

/// Addresses that would run something are no links
fn is_safe(href: &str) -> bool {
    let href = href.trim().to_lowercase();
    let bad = ["vbscript:", "javascript:", "file:", "data:"].iter().any(|p| href.starts_with(p));
    !bad || ["gif", "png", "jpeg", "webp"].iter().any(|k| href.starts_with(&format!("data:image/{k};")))
}

/// What an entity (`amp`, `#8203`) stands for
fn entity(name: &str) -> Option<String> {
    static NAMED: LazyLock<HashMap<&str, &str>> =
        LazyLock::new(|| include_str!("../../assets/entities.txt").lines().filter_map(|l| l.split_once(' ')).collect());
    let Some(number) = name.strip_prefix('#') else {
        return Some(match *NAMED.get(name)? {
            // A break in the source is a space
            "\\n" => " ".into(),
            "\\t" => "\t".into(),
            s => s.into(),
        });
    };
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    let c = code.ok().and_then(char::from_u32).filter(|c| {
        let n = *c as u32;
        let private = (0xfdd0..=0xfdef).contains(&n) || n & 0xfffe == 0xfffe;
        !private && (!c.is_control() || matches!(c, '\t' | '\n' | '\x0c' | '\r'))
    });
    let c = c.unwrap_or('\u{fffd}');
    Some(if matches!(c, '\n' | '\r') { ' ' } else { c }.to_string())
}

/// Text without its `\` escapes and entities
pub fn unescape(s: &str) -> String {
    static ESCAPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r##"\\([!"#$%&'()*+,\-./:;<=>?@\[\\\]^_`{|}~])|&([a-zA-Z#][a-zA-Z0-9]{1,31});"##).unwrap());
    let part = |c: &regex::Captures| match (c.get(1), c.get(2)) {
        (Some(c), _) => c.as_str().to_string(),
        (_, Some(name)) => entity(name.as_str()).unwrap_or_else(|| c[0].to_string()),
        _ => String::new(),
    };
    ESCAPE.replace_all(s, part).into_owned()
}

/// The text of a piece of HTML
pub fn from_entities(s: &str) -> String {
    let mut parts = s.split('&');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        match part.split_once(';').and_then(|(name, rest)| Some((entity(name)?, rest))) {
            Some((text, rest)) => out.extend([&text, rest]),
            None => out.extend(["&", part]),
        }
    }
    out
}

/// An address with what an address cannot hold as `%20`
pub fn encode(url: &str) -> String {
    let b = url.as_bytes();
    let mut out = String::new();
    for (i, c) in b.iter().enumerate() {
        let escape = *c == b'%' && b.len() > i + 2 && b[i + 1..i + 3].iter().all(u8::is_ascii_hexdigit);
        if escape || c.is_ascii_alphanumeric() || b";/?:@&=+$,-_.!~*'()#".contains(c) {
            out.push(char::from(*c));
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}
