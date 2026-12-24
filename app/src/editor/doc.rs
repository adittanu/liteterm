//! A note as the editor holds it: blocks inside blocks, and text with looks in
//! the innermost ones.

use std::{ops::Range, rc::Rc};

pub type Blocks = Vec<Rc<Block>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// Never empty: a blank note is one empty paragraph
    pub blocks: Blocks,
    /// `[name]: address` lines. They show nowhere, and go back at the end of the note
    pub refs: Vec<Reference>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub label: String,
    pub href: String,
    pub title: String,
}

/// A block holds text ([`Kind::is_text`]), other blocks, or neither (a picture, a rule)
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub text: Text,
    pub kids: Blocks,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The whole note
    Note,
    Paragraph,
    /// 4 to 6 look like a paragraph, as they always did in notes
    Heading(u8),
    /// What follows the opening fence; its first word is the language
    Code(String),
    Quote,
    /// Tight: no blank line between the items
    Bullets {
        tight: bool,
    },
    Numbers {
        start: u32,
        tight: bool,
    },
    Tasks,
    Item,
    Task(bool),
    Table,
    Row,
    Cell {
        header: bool,
        align: Align,
    },
    Rule,
    Image(Rc<Image>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Unset,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    pub title: String,
    /// The address of a link around the picture
    pub link: Option<Rc<Link>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub href: String,
    pub title: String,
}

/// The looks of a stretch of text
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Code has none of the other three
    pub code: bool,
    pub link: Option<Rc<Link>>,
}

impl Looks {
    pub fn has(&self, look: Look) -> bool {
        match look {
            Look::Bold => self.bold,
            Look::Italic => self.italic,
            Look::Strike => self.strike,
            Look::Code => self.code,
        }
    }

    pub fn set(&mut self, look: Look, on: bool) {
        match look {
            Look::Code if on => *self = Looks { code: true, link: self.link.take(), ..Looks::default() },
            Look::Code => self.code = false,
            _ if on && self.code => {}
            Look::Bold => self.bold = on,
            Look::Italic => self.italic = on,
            Look::Strike => self.strike = on,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Bold,
    Italic,
    Strike,
    Code,
}

/// Text with looks. A line break inside a block is a `\n`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    str: String,
    /// Where each stretch ends, and how it looks. Neighbours differ, none is empty.
    runs: Vec<(usize, Looks)>,
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        let mut text = Text::default();
        text.push(s, &Looks::default());
        text
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.str
    }
}

impl Text {
    pub fn push(&mut self, s: &str, looks: &Looks) {
        if s.is_empty() {
            return;
        }
        self.str.push_str(s);
        let end = self.str.len();
        match self.runs.last_mut() {
            Some((e, l)) if l == looks => *e = end,
            _ => self.runs.push((end, looks.clone())),
        }
    }

    pub fn append(&mut self, other: &Text) {
        for (range, looks) in other.runs() {
            self.push(&other[range], looks);
        }
    }

    pub fn runs(&self) -> impl Iterator<Item = (Range<usize>, &Looks)> {
        let mut from = 0;
        self.runs.iter().map(move |(end, looks)| (std::mem::replace(&mut from, *end)..*end, looks))
    }

    pub fn cut(&self, range: Range<usize>) -> Text {
        let mut out = Text::default();
        for (r, looks) in self.runs() {
            let (a, b) = (r.start.max(range.start), r.end.min(range.end));
            if a < b {
                out.push(&self.str[a..b], looks);
            }
        }
        out
    }

    pub fn replace(&mut self, range: Range<usize>, with: &Text) {
        let mut out = self.cut(0..range.start);
        out.append(with);
        out.append(&self.cut(range.end..self.len()));
        *self = out;
    }

    /// The looks text typed at `at` gets: those of the character before it
    pub fn looks_at(&self, at: usize) -> Looks {
        let run = self.runs().find(|(r, _)| if at == 0 { r.start == 0 } else { r.start < at && at <= r.end });
        let Some((run, looks)) = run else { return Looks::default() };
        let mut looks = looks.clone();
        // A link does not grow at its ends
        if looks.link.is_some() && (at == 0 || at == run.end) {
            let goes_on = self.runs().any(|(r, l)| r.start == at && at > 0 && l.link == looks.link);
            if !goes_on {
                looks.link = None;
            }
        }
        looks
    }

    pub fn change(&mut self, range: Range<usize>, change: impl Fn(&mut Looks)) {
        let mut mid = Text::default();
        let part = self.cut(range.clone());
        for (r, looks) in part.runs() {
            let mut looks = looks.clone();
            change(&mut looks);
            mid.push(&part[r], &looks);
        }
        self.replace(range, &mid);
    }

    pub fn clear_looks(&mut self) {
        *self = Text::from(&*self.str);
    }
}

impl Default for Doc {
    fn default() -> Self {
        Doc { blocks: vec![Block::paragraph("".into())], refs: Vec::new() }
    }
}

impl Kind {
    pub fn is_text(&self) -> bool {
        matches!(self, Kind::Paragraph | Kind::Heading(_) | Kind::Code(_))
    }

    /// Neither text nor blocks inside
    pub fn is_leaf(&self) -> bool {
        matches!(self, Kind::Rule | Kind::Image(_))
    }

    pub fn is_list(&self) -> bool {
        matches!(self, Kind::Bullets { .. } | Kind::Numbers { .. } | Kind::Tasks)
    }

    pub fn is_item(&self) -> bool {
        matches!(self, Kind::Item | Kind::Task(_))
    }

    /// The same sort of block, whatever its details
    pub fn same(&self, other: &Kind) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

impl Block {
    pub fn text(kind: Kind, text: Text) -> Rc<Block> {
        Rc::new(Block { kind, text, kids: Vec::new() })
    }

    pub fn paragraph(text: Text) -> Rc<Block> {
        Block::text(Kind::Paragraph, text)
    }

    pub fn of(kind: Kind, kids: Blocks) -> Rc<Block> {
        Rc::new(Block { kind, text: Text::default(), kids })
    }

    /// A blank paragraph
    pub fn is_blank(&self) -> bool {
        self.kind == Kind::Paragraph && self.text.is_empty()
    }
}
