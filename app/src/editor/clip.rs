//! Parts of a note on the clipboard: as plain text, as HTML, and what a web page
//! or another editor puts there read back into blocks.

use super::doc::*;
use super::inline::from_entities;
use super::tree::*;
use std::rc::Rc;

/// The words of a part of the note, with blank lines between blocks
pub fn to_text(root: &Rc<Block>, from: usize, to: usize) -> String {
    let mut out = String::new();
    visit(root, from, to, &mut |block, pos| {
        if pos > from {
            out.push_str("\n\n");
        }
        if block.kind.is_text() {
            let start = pos + 1;
            let end = start + block.text.len();
            out.push_str(&block.text[from.clamp(start, end) - start..to.clamp(start, end) - start]);
        }
        true
    });
    out
}

pub fn to_html(nodes: &[Node]) -> String {
    nodes.iter().map(html).collect()
}

fn html(node: &Node) -> String {
    let block = match node {
        Node::Text(text) => return text_html(text),
        Node::Block(block) => block,
    };
    let inside = to_html(&block.content());
    let tag = |name: &str| format!("<{name}>{inside}</{name}>");
    match &block.kind {
        Kind::Note => inside,
        Kind::Paragraph | Kind::Heading(4..) => tag("p"),
        Kind::Heading(level) => tag(&format!("h{level}")),
        Kind::Code(info) => {
            let class = match info.split_whitespace().next() {
                Some(language) => format!(" class=\"language-{}\"", escape(language)),
                None => String::new(),
            };
            format!("<pre><code{class}>{}</code></pre>", escape(&block.text))
        }
        Kind::Quote => tag("blockquote"),
        Kind::Bullets { tight: true } => format!("<ul data-tight=\"true\">{inside}</ul>"),
        Kind::Bullets { .. } => tag("ul"),
        Kind::Numbers { start, tight } => {
            let first = if *start == 1 { String::new() } else { format!(" start=\"{start}\"") };
            let tight = if *tight { " data-tight=\"true\"" } else { "" };
            format!("<ol{first}{tight}>{inside}</ol>")
        }
        Kind::Tasks => format!("<ul data-type=\"taskList\">{inside}</ul>"),
        Kind::Item => tag("li"),
        Kind::Task(done) => {
            let check = if *done { " checked=\"checked\"" } else { "" };
            let label = format!("<label><input type=\"checkbox\"{check}><span></span></label>");
            format!("<li data-checked=\"{done}\" data-type=\"taskItem\">{label}<div>{inside}</div></li>")
        }
        Kind::Table => format!("<table><tbody>{inside}</tbody></table>"),
        Kind::Row => tag("tr"),
        Kind::Cell { header: true, .. } => tag("th"),
        Kind::Cell { .. } => tag("td"),
        Kind::Rule => "<hr>".into(),
        Kind::Image(image) => {
            let part = |name: &str, value: &str| if value.is_empty() { String::new() } else { format!(" {name}=\"{}\"", escape(value)) };
            format!("<img{}{}{}>", part("src", &image.src), part("alt", &image.alt), part("title", &image.title))
        }
    }
}

fn text_html(text: &Text) -> String {
    let mut out = String::new();
    for (range, looks) in text.runs() {
        let tags = [(looks.bold, "strong"), (looks.italic, "em"), (looks.strike, "s"), (looks.code, "code")];
        let tags: Vec<&str> = tags.iter().filter(|(on, _)| *on).map(|(_, tag)| *tag).collect();
        tags.iter().for_each(|tag| out.push_str(&format!("<{tag}>")));
        out.push_str(&escape(&text[range]).replace('\n', "<br>"));
        tags.iter().rev().for_each(|tag| out.push_str(&format!("</{tag}>")));
    }
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Plain text to paste: each line a paragraph that looks like the text around it
pub fn from_text(text: &str, looks: &Looks, in_code: bool) -> Slice {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if in_code {
        return Slice::of(vec![Node::Text(Text::from(&*text))]);
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    // Blank lines only part the paragraphs, except at the ends
    let last = lines.len() - 1;
    let mut i = 0;
    lines.retain(|line| {
        i += 1;
        !line.is_empty() || i == 1 || i == last + 1
    });
    let paragraph = |line: &str| {
        let mut text = Text::default();
        text.push(line, looks);
        Node::Block(Block::paragraph(text))
    };
    Slice { content: lines.into_iter().map(paragraph).collect(), start: 1, end: 1 }
}

/// How far a part can be open at both ends, so its first and last lines can join
/// what they are pasted between
fn opened(content: Nodes) -> Slice {
    let depth = |end: bool| {
        let mut nodes = content.clone();
        let mut depth = 0;
        while let Some(Node::Block(block)) = if end { nodes.last() } else { nodes.first() } {
            if block.kind.is_leaf() || block.kind.is_closed() {
                break;
            }
            depth += 1;
            nodes = block.content();
        }
        depth
    };
    Slice { start: depth(false), end: depth(true), content }
}

// --- HTML ---

enum Dom {
    Text(String),
    Tag { name: String, attrs: Vec<(String, String)>, kids: Vec<Dom> },
}

const EMPTY: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const HIDDEN: [&str; 6] = ["head", "script", "style", "title", "noscript", "object"];
const INLINE: [&str; 33] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins", "kbd", "label", "mark",
    "q", "ruby", "s", "samp", "small", "span", "strike", "strong", "sub", "sup", "time", "tt", "u", "var", "button",
];

pub fn from_html(html: &str) -> Slice {
    let mut reader = Reader::default();
    reader.read_all(&dom(html), &Looks::default(), false);
    if reader.out.is_empty() {
        let line = trimmed(reader.line);
        return Slice::of(if line.is_empty() { Vec::new() } else { vec![Node::Text(line)] });
    }
    reader.end_line();
    opened(gathered(reader.out))
}

/// Items without a list and cells without a table get one
fn gathered(nodes: Nodes) -> Nodes {
    let mut out: Nodes = Vec::new();
    for node in nodes {
        let kinds = wrappers(&Kind::Note, 0, node.kind()).unwrap_or_default();
        let joined = match (out.last_mut(), kinds.first()) {
            (Some(last), Some(outer)) if kinds.len() == 1 && last.kind() == Some(outer) => {
                let mut content = last.content();
                content.push(node.clone());
                *last = last.around(content);
                true
            }
            _ => false,
        };
        if !joined {
            out.extend(kinds.iter().rev().fold(vec![node], |inner, kind| vec![Node::Block(make(kind, inner))]));
        }
    }
    out
}

/// Tags into a tree, as forgiving as it has to be with what is not closed
fn dom(html: &str) -> Vec<Dom> {
    let mut stack: Vec<(String, Vec<(String, String)>, Vec<Dom>)> = vec![(String::new(), Vec::new(), Vec::new())];
    let close = |stack: &mut Vec<(String, Vec<(String, String)>, Vec<Dom>)>| {
        if let Some((name, attrs, kids)) = stack.pop()
            && let Some(parent) = stack.last_mut()
        {
            parent.2.push(Dom::Tag { name, attrs, kids });
        }
    };
    let mut rest = html;
    while !rest.is_empty() {
        let at = rest.find('<').unwrap_or(rest.len());
        if at > 0 {
            stack.last_mut().expect("the root stays").2.push(Dom::Text(from_entities(&rest[..at])));
            rest = &rest[at..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some((tag, after)) = tag(rest) else {
            stack.last_mut().expect("the root stays").2.push(Dom::Text("<".into()));
            rest = &rest[1..];
            continue;
        };
        rest = after;
        match tag {
            Tag::Other => {}
            Tag::End(name) => {
                if stack.iter().skip(1).any(|(open, ..)| *open == name) {
                    while stack.len() > 1 {
                        let done = stack.last().is_some_and(|(open, ..)| *open == name);
                        close(&mut stack);
                        if done {
                            break;
                        }
                    }
                }
            }
            Tag::Start(name, attrs, closed) => {
                let ends = |open: &str| match &*name {
                    "li" => open == "li",
                    "td" | "th" => open == "td" || open == "th",
                    "tr" => matches!(open, "td" | "th" | "tr"),
                    _ => open == "p" && !INLINE.contains(&&*name) && !EMPTY.contains(&&*name),
                };
                while stack.len() > 1 && stack.last().is_some_and(|(open, ..)| ends(open)) {
                    close(&mut stack);
                }
                if closed || EMPTY.contains(&&*name) {
                    stack.last_mut().expect("the root stays").2.push(Dom::Tag { name, attrs, kids: Vec::new() });
                } else {
                    if HIDDEN.contains(&&*name) {
                        let end = format!("</{name}");
                        rest = rest.to_ascii_lowercase().find(&end).map_or("", |at| &rest[at..]);
                    }
                    stack.push((name, attrs, Vec::new()));
                }
            }
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop().map(|(.., kids)| kids).unwrap_or_default()
}

enum Tag {
    Start(String, Vec<(String, String)>, bool),
    End(String),
    /// `<!doctype ..>`, `<?xml ..>`
    Other,
}

fn tag(s: &str) -> Option<(Tag, &str)> {
    let inner = &s[1..];
    if inner.starts_with(['!', '?']) {
        return Some((Tag::Other, inner.split_once('>').map_or("", |(_, rest)| rest)));
    }
    let (end, inner) = inner.strip_prefix('/').map_or((false, inner), |i| (true, i));
    if !inner.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let len = inner.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(inner.len());
    let name = inner[..len].to_ascii_lowercase();
    let mut rest = &inner[len..];
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix('>') {
            return Some((if end { Tag::End(name) } else { Tag::Start(name, attrs, false) }, after));
        }
        if let Some(after) = rest.strip_prefix("/>") {
            return Some((Tag::Start(name, attrs, true), after));
        }
        let len = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len());
        if len == 0 {
            // A stray sign, or the end of the text
            let mut chars = rest.chars();
            chars.next()?;
            rest = chars.as_str();
            continue;
        }
        let key = rest[..len].to_ascii_lowercase();
        rest = rest[len..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => after[1..].split_once(quote)?,
                _ => after.split_at(after.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(after.len())),
            };
        }
        attrs.push((key, from_entities(value)));
    }
}

/// Reads tags into blocks and lines of text
#[derive(Default)]
struct Reader {
    out: Nodes,
    line: Text,
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}')
}

fn trimmed(text: Text) -> Text {
    text.cut(0..text.trim_end_matches(is_blank).len())
}

impl Reader {
    fn end_line(&mut self) {
        let line = trimmed(std::mem::take(&mut self.line));
        if !line.is_empty() {
            self.out.push(Node::Block(Block::paragraph(line)));
        }
    }

    fn read_all(&mut self, nodes: &[Dom], looks: &Looks, as_is: bool) {
        for (i, node) in nodes.iter().enumerate() {
            match node {
                Dom::Text(text) if as_is => self.line.push(&text.replace("\r\n", "\n"), looks),
                Dom::Text(text) => {
                    let mut out = String::new();
                    let mut after_blank = self.line.is_empty() || self.line.ends_with(is_blank);
                    for c in text.chars() {
                        if !is_blank(c) {
                            out.push(c);
                        } else if !after_blank {
                            out.push(' ');
                        }
                        after_blank = is_blank(c);
                    }
                    self.line.push(&out, looks);
                }
                // The last line break only holds its line open
                Dom::Tag { name, .. } if name == "br" && i + 1 == nodes.len() && !as_is => {}
                Dom::Tag { name, attrs, kids } => self.tag(name, attrs, kids, looks, as_is),
            }
        }
    }

    fn inside(kids: &[Dom], looks: &Looks) -> Nodes {
        let mut reader = Reader::default();
        reader.read_all(kids, looks, false);
        reader.end_line();
        reader.out
    }

    /// A block of its own; the lines in it are its text, or paragraphs in it
    fn block(&mut self, kind: &Kind, kids: &[Dom], looks: &Looks) {
        self.end_line();
        let inner = Self::inside(kids, looks);
        let mut content: Nodes = Vec::new();
        for node in inner {
            let n = content.len();
            match filler(kind, n, std::slice::from_ref(&node), false) {
                Some(before) => {
                    content.extend(before);
                    content.push(node);
                }
                // Rows and items may be inside another tag, as <tbody>
                None if kind.is_text() => content.push(node),
                None => {
                    let kinds = wrappers(kind, n, node.kind()).unwrap_or_default();
                    if !kinds.is_empty() {
                        content.extend(kinds.iter().rev().fold(vec![node], |inner, k| vec![Node::Block(make(k, inner))]));
                    }
                }
            }
        }
        let content = if content.is_empty() { filler(kind, 0, &[], true).unwrap_or_default() } else { content };
        self.out.push(Node::Block(make(kind, content)));
    }

    fn tag(&mut self, name: &str, attrs: &[(String, String)], kids: &[Dom], looks: &Looks, as_is: bool) {
        let attr = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| &**v);
        let mut looks = looks.clone();
        match name {
            "b" | "strong" => looks.set(Look::Bold, true),
            "i" | "em" => looks.set(Look::Italic, true),
            "s" | "del" | "strike" => looks.set(Look::Strike, true),
            "code" => looks.set(Look::Code, true),
            _ => {}
        }
        let tight = || attr("data-tight") == Some("true") || !has_paragraph(kids);
        if let Some(style) = attr("style") {
            styled(style, &mut looks);
        }
        match name {
            _ if HIDDEN.contains(&name) => {}
            "br" => self.line.push("\n", &looks),
            "p" => self.block(&Kind::Paragraph, kids, &looks),
            "h1" => self.block(&Kind::Heading(1), kids, &looks),
            "h2" => self.block(&Kind::Heading(2), kids, &looks),
            "h3" => self.block(&Kind::Heading(3), kids, &looks),
            "blockquote" => self.block(&Kind::Quote, kids, &looks),
            "ul" if attr("data-type") == Some("taskList") => self.block(&Kind::Tasks, kids, &looks),
            "ul" => self.block(&Kind::Bullets { tight: tight() }, kids, &looks),
            "ol" => {
                let start = attr("start").and_then(|n| n.parse().ok()).unwrap_or(1);
                self.block(&Kind::Numbers { start, tight: tight() }, kids, &looks);
            }
            "li" if attr("data-type") == Some("taskItem") => {
                self.block(&Kind::Task(matches!(attr("data-checked"), Some("" | "true"))), kids, &looks);
            }
            "li" => self.block(&Kind::Item, kids, &looks),
            "table" => self.block(&Kind::Table, kids, &looks),
            "tr" => self.block(&Kind::Row, kids, &looks),
            "td" | "th" => self.block(&Kind::Cell { header: name == "th", align: Align::Unset }, kids, &looks),
            "hr" => {
                self.end_line();
                self.out.push(Node::Block(blank(&Kind::Rule)));
            }
            "img" => {
                let Some(src) = attr("src").filter(|src| !src.starts_with("data:")) else { return };
                let text = |key: &str| attr(key).unwrap_or_default().to_string();
                let image = Image { src: src.into(), alt: text("alt"), title: text("title"), link: None };
                self.end_line();
                self.out.push(Node::Block(Block::of(Kind::Image(Rc::new(image)), Vec::new())));
            }
            "pre" => {
                self.end_line();
                let mut reader = Reader::default();
                reader.read_all(kids, &Looks::default(), true);
                let code = reader.line.strip_suffix('\n').unwrap_or(&reader.line).to_string();
                self.out.push(Node::Block(Block::text(Kind::Code(language(kids)), Text::from(&*code))));
            }
            _ if INLINE.contains(&name) => self.read_all(kids, &looks, as_is),
            _ if as_is => self.read_all(kids, &looks, true),
            _ => {
                self.end_line();
                self.read_all(kids, &looks, false);
                self.end_line();
            }
        }
    }
}

fn has_paragraph(nodes: &[Dom]) -> bool {
    nodes.iter().any(|node| matches!(node, Dom::Tag { name, kids, .. } if name == "p" || has_paragraph(kids)))
}

fn styled(style: &str, looks: &mut Looks) {
    for rule in style.split(';') {
        let Some((key, value)) = rule.split_once(':') else { continue };
        let value = value.trim();
        match key.trim() {
            "font-weight" if matches!(value, "bold" | "bolder") || value.parse().is_ok_and(|n: u32| (500..1000).contains(&n)) => {
                looks.set(Look::Bold, true);
            }
            "font-weight" if matches!(value, "normal" | "400") => looks.set(Look::Bold, false),
            "font-style" if value == "italic" => looks.set(Look::Italic, true),
            "font-style" if value == "normal" => looks.set(Look::Italic, false),
            "text-decoration" | "text-decoration-line" if value.contains("line-through") => looks.set(Look::Strike, true),
            _ => {}
        }
    }
}

/// `<pre><code class="language-sh">`
fn language(kids: &[Dom]) -> String {
    let Some(Dom::Tag { attrs, .. }) = kids.first() else { return String::new() };
    let class = attrs.iter().find(|(k, _)| k == "class").map_or("", |(_, v)| v);
    class.split_whitespace().find_map(|c| c.strip_prefix("language-")).unwrap_or_default().into()
}
