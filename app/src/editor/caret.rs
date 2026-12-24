//! Moving the caret, and which key does what.

use super::doc::*;
use super::edit::*;
use super::tree::*;
use super::typing::*;
use rune::edit::{Key, Mods, next_char, prev_char, prev_word_in};

/// What became of a key press
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Done,
    /// The editor has no use for it
    Not,
    /// Where the lines are only the screen knows: up or down by lines
    Up { lines: isize, extend: bool },
    /// To the start or the end of the line
    Edge { end: bool, extend: bool },
    Copy,
    Cut,
}

impl Draft {
    /// Moves the head of the selection, and the rest with it unless it `extend`s
    pub fn move_to(&mut self, head: usize, extend: bool) {
        let anchor = match self.sel {
            Sel::Text { anchor, .. } if extend => anchor,
            Sel::Block(pos) if extend => if head > pos { pos } else { pos + 1 },
            _ => head,
        };
        self.select(if extend { Sel::between(&self.root, anchor, head) } else { Sel::Text { anchor, head } });
    }

    /// Left and right, by a character or a word
    pub fn step(&mut self, forward: bool, extend: bool, word: bool) {
        let root = self.root.clone();
        let head = self.sel.head(&root);
        let at = self.place(head);
        if let Sel::Cells { anchor, .. } = self.sel {
            match next_cell(&root, head, false, forward) {
                Some(next) if extend => self.select(Sel::Cells { anchor, head: next }),
                _ if extend => {}
                _ => self.select(Sel::near(&root, head, forward)),
            }
            return;
        }
        let caret = self.sel.caret();
        if !extend && caret.is_none() && let Sel::Text { anchor, .. } = self.sel {
            self.move_to(if forward { anchor.max(head) } else { anchor.min(head) }, false);
            return;
        }
        let edge = if forward { at.parent().inner() } else { 0 };
        if at.in_text() && at.offset() != edge {
            let (text, i) = (&at.parent().text, at.offset());
            let to = match (forward, word) {
                (true, false) => next_char(text, i),
                (false, false) => prev_char(text, i),
                (true, true) => next_word(text, i),
                (false, true) => prev_word_in(text, i, &[]),
            };
            self.move_to(head - i + to, extend);
            return;
        }
        if at.in_text() && !word && self.cross_cell(&at, false, forward, extend) {
            return;
        }
        let gap = if extend { None } else { self.gap_beside(forward) };
        if let Some(gap) = gap {
            self.select(Sel::Gap(gap));
            return;
        }
        if forward && !extend && !word && self.leave_inline_code() {
            return;
        }
        // Out of the block, to the next text or picture
        let from = match self.sel {
            Sel::Text { .. } if at.depth() > 0 => if forward { at.after(at.depth()) } else { at.before(at.depth()) },
            _ => if forward { self.sel.to(&root) } else { self.sel.from(&root) },
        };
        match Sel::find(&self.place(from), forward, extend) {
            Some(Sel::Text { head, .. }) => self.move_to(head, extend),
            Some(sel) => self.select(sel),
            None => {}
        }
    }

    fn gap_beside(&self, forward: bool) -> Option<usize> {
        let (from, must_move) = match self.sel {
            Sel::Text { head, .. } => {
                let at = self.place(head);
                let d = at.depth();
                (if forward { at.after(d) } else { at.before(d) }, false)
            }
            Sel::All => return None,
            _ => (if forward { self.sel.to(&self.root) } else { self.sel.from(&self.root) }, self.sel.is_empty()),
        };
        find_gap(&self.root, &self.place(from), forward, must_move)
    }

    /// From the edge of a cell to the next one
    fn cross_cell(&mut self, at: &Place, down: bool, forward: bool, extend: bool) -> bool {
        let Some(cell) = at.find(|k| matches!(k, Kind::Cell { .. })) else { return false };
        let last = |d: usize| if forward { at.index_after(d) == at.node(d).kids.len() } else { at.index(d) == 0 };
        if !(cell..at.depth()).all(last) {
            return false;
        }
        let root = self.root.clone();
        let pos = at.before(cell);
        let next = next_cell(&root, pos, down, forward);
        if extend {
            if let Some(head) = next {
                self.select(Sel::Cells { anchor: pos, head });
            }
            return next.is_some();
        }
        let sel = match next {
            _ if !down => Sel::near(&root, if forward { at.pos + 1 } else { at.pos - 1 }, forward),
            _ if self.sel.caret().is_none() => return false,
            Some(next) => Sel::near(&root, next, true),
            None if forward => Sel::near(&root, at.after(cell - 2), true),
            None => Sel::near(&root, at.before(cell - 2), false),
        };
        let moved = sel != self.sel;
        self.select(sel);
        moved
    }

    /// Up or down from the first or last line of a block. False: the caret goes to
    /// the closest line in the next block.
    pub fn leave_block(&mut self, down: bool, extend: bool) -> bool {
        let root = self.root.clone();
        let head = self.sel.head(&root);
        if let Sel::Cells { anchor, .. } = self.sel {
            match next_cell(&root, head, true, down) {
                Some(next) if extend => self.select(Sel::Cells { anchor, head: next }),
                _ if extend => {}
                _ => self.select(Sel::near(&root, head, down)),
            }
            return true;
        }
        let at = self.place(head);
        if at.in_text() && self.cross_cell(&at, true, down, extend) {
            return true;
        }
        if extend {
            return false;
        }
        if down && self.sel.caret().is_some() && at.parent().kind.is_code() && at.offset() == at.parent().inner() {
            let after = at.after(at.depth());
            return if block_at(&root, after).is_some() {
                self.select(Sel::near(&root, after, true));
                true
            } else {
                self.run(Tr::leave_code)
            };
        }
        if let Some(gap) = self.gap_beside(down) {
            self.select(Sel::Gap(gap));
            return true;
        }
        let from = match self.sel {
            Sel::Text { .. } => {
                let d = at.depth();
                if down { at.after(d) } else { at.before(d) }
            }
            _ => if down { self.sel.to(&root) } else { self.sel.from(&root) },
        };
        match Sel::find(&self.place(from), down, false) {
            Some(Sel::Text { .. }) if at.in_text() => false,
            Some(sel) => {
                self.select(sel);
                true
            }
            None => !at.in_text(),
        }
    }

    /// With all of the note selected, the keys that move the caret find it behind the last word
    fn all_as_text(&mut self) {
        let edge = |pos, forward| match Sel::find(&self.place(pos), forward, true) {
            Some(Sel::Text { head, .. }) => Some(head),
            _ => None,
        };
        if let (Some(anchor), Some(head)) = (edge(0, true), edge(self.root.inner(), false)) {
            self.select(Sel::Text { anchor, head });
        }
    }

    pub fn to_edge_of_note(&mut self, end: bool, extend: bool) {
        let pos = if end { self.root.inner() } else { 0 };
        if let Some(Sel::Text { head, .. }) = Sel::find(&self.place(pos), !end, true) {
            self.move_to(head, extend);
        }
    }
}

/// `letter` is the one the key has on a US keyboard, for shortcuts
pub fn press(draft: &mut Draft, key: &Key, mods: Mods, letter: Option<char>, mac: bool) -> Pressed {
    let main = if mac { mods.logo } else { mods.ctrl };
    let word = if mac { mods.alt } else { mods.ctrl };
    let much = if mac && mods.logo { Much::Line } else if word { Much::Word } else { Much::Character };
    let shift = mods.shift;
    if draft.sel == Sel::All && matches!(key, Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End) {
        draft.all_as_text();
        if !shift && matches!(key, Key::Up | Key::Down) {
            draft.step(*key == Key::Down, false, false);
            return Pressed::Done;
        }
    }
    match key {
        Key::Enter if main || shift => {
            draft.run(Tr::hard_break);
        }
        Key::Enter => draft.enter(),
        Key::Backspace => draft.backspace(much),
        Key::Delete => draft.delete(much),
        Key::Tab if mods.ctrl || mods.logo || mods.alt => return Pressed::Not,
        Key::Tab => return if draft.tab(shift) { Pressed::Done } else { Pressed::Not },
        Key::Left | Key::Right if mac && mods.logo => return Pressed::Edge { end: *key == Key::Right, extend: shift },
        Key::Left | Key::Right => draft.step(*key == Key::Right, shift, word),
        Key::Up | Key::Down if mac && mods.logo => draft.to_edge_of_note(*key == Key::Down, shift),
        Key::Up => return Pressed::Up { lines: 1, extend: shift },
        Key::Down => return Pressed::Up { lines: -1, extend: shift },
        Key::Home | Key::End if mods.ctrl => draft.to_edge_of_note(*key == Key::End, shift),
        Key::Home | Key::End => return Pressed::Edge { end: *key == Key::End, extend: shift },
        Key::Command(_) | Key::Text(_) if main || (mac && mods.ctrl) => {
            let typed = match key {
                Key::Command(c) => Some(*c),
                Key::Text(t) => t.chars().next(),
                _ => None,
            };
            let typed = typed.map(|c| c.to_ascii_lowercase());
            let letter = typed.filter(char::is_ascii_lowercase).or(letter).or(typed);
            return letter.map_or(Pressed::Not, |c| shortcut(draft, c, mods, main, mac));
        }
        _ => return Pressed::Not,
    }
    Pressed::Done
}

fn shortcut(draft: &mut Draft, letter: char, mods: Mods, main: bool, mac: bool) -> Pressed {
    if mac && !main {
        // The Emacs keys every text on a Mac knows
        match letter {
            'h' => draft.backspace(Much::Character),
            'd' => draft.delete(Much::Character),
            'a' => return Pressed::Edge { end: false, extend: false },
            'e' => return Pressed::Edge { end: true, extend: false },
            _ => return Pressed::Not,
        }
        return Pressed::Done;
    }
    let look = |draft: &mut Draft, look| draft.run(|tr| tr.toggle_look(look));
    match (letter, mods.shift, mods.alt) {
        ('b', false, false) => look(draft, Look::Bold),
        ('i', false, false) => look(draft, Look::Italic),
        ('e', false, false) => look(draft, Look::Code),
        ('s', true, false) => look(draft, Look::Strike),
        ('b', true, false) => draft.run(Tr::toggle_quote),
        ('1'..='3', false, true) => draft.run(|tr| tr.toggle_block(&Kind::Heading(letter as u8 - b'0'))),
        ('0', false, true) => draft.run(|tr| tr.set_paragraph()),
        ('c', false, true) => draft.run(|tr| tr.toggle_block(&Kind::Code(String::new()))),
        ('7', true, false) => draft.run(|tr| tr.toggle_list(&Kind::Numbers { start: 1, tight: true })),
        ('8', true, false) => draft.run(|tr| tr.toggle_list(&Kind::Bullets { tight: true })),
        ('9', true, false) => draft.run(|tr| tr.toggle_list(&Kind::Tasks)),
        ('z', false, false) => draft.undo(),
        ('z', true, false) | ('y', false, false) => draft.redo(),
        ('a', false, false) => {
            draft.select(Sel::All);
            true
        }
        ('c', false, false) => return Pressed::Copy,
        ('x', false, false) => return Pressed::Cut,
        _ => return Pressed::Not,
    };
    Pressed::Done
}
