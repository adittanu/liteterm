//! What the mouse tells a program that asked for it.

use super::emu::Emu;
use alacritty_terminal::term::TermMode;
use rune::Mods;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left = 0,
    Middle = 1,
    Right = 2,
    None = 3,
    WheelUp = 64,
    WheelDown = 65,
}
impl Button {
    pub fn wheel(self) -> bool {
        matches!(self, Button::WheelUp | Button::WheelDown)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Down,
    Up,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub button: Button,
    pub did: Did,
    /// The cell, counted from 0
    pub col: usize,
    pub row: usize,
    /// The pointer in points from the screen's corner
    pub x: f32,
    pub y: f32,
    pub mods: Mods,
}

/// The program on the screen takes the mouse
pub fn wanted(emu: &Emu) -> bool {
    emu.x10_mouse() || emu.has(TermMode::MOUSE_MODE)
}
/// It wants to hear about moves without a button too
pub fn wants_moves(emu: &Emu) -> bool {
    emu.has(TermMode::MOUSE_MOTION)
}

fn heard(emu: &Emu, e: &Event) -> bool {
    if emu.x10_mouse() {
        return e.did == Did::Down && !e.button.wheel();
    }
    let mode = emu.mode();
    mode.contains(TermMode::MOUSE_MOTION)
        || (mode.contains(TermMode::MOUSE_DRAG) && !(e.did == Did::Move && e.button == Button::None))
        || (mode.contains(TermMode::MOUSE_REPORT_CLICK) && e.did != Did::Move)
}

/// The sequence for this event, if the program wants to hear of it
pub fn report(emu: &Emu, e: Event) -> Option<String> {
    if !heard(emu, &e) || e.col >= emu.cols() || e.row >= emu.rows() {
        return None;
    }
    let mut code = e.button as u32;
    if !emu.x10_mouse() {
        code += u32::from(e.mods.shift) * 4 + u32::from(e.mods.alt) * 8 + u32::from(e.mods.ctrl) * 16;
    }
    if e.did == Did::Move {
        code += 32;
    }
    let (col, row) = (e.col + 1, e.row + 1);
    let end = if e.did == Did::Up && !e.button.wheel() { 'm' } else { 'M' };
    if emu.sgr_pixels() {
        return Some(format!("\x1b[<{code};{};{}{end}", e.x.round().max(1.0), e.y.round().max(1.0)));
    }
    if emu.has(TermMode::SGR_MOUSE) {
        return Some(format!("\x1b[<{code};{col};{row}{end}"));
    }
    if end == 'm' {
        code |= 3;
    }
    // One byte each, and what is sent is text: farther out there is no way to say it
    let byte = |n: usize| u8::try_from(n + 32).ok().filter(u8::is_ascii).map(char::from);
    Some(format!("\x1b[M{}{}{}", byte(code as usize)?, byte(col)?, byte(row)?))
}

#[cfg(test)]
mod tests {
    use super::super::emu::tests::emu;
    use super::*;

    fn at(button: Button, did: Did, mods: Mods) -> Event {
        Event { button, did, col: 4, row: 2, x: 33.4, y: 40.0, mods }
    }

    #[test]
    fn programs_hear_what_they_asked_for() {
        let click = at(Button::Left, Did::Down, Mods::NONE);
        let up = at(Button::Left, Did::Up, Mods::NONE);
        let drag = at(Button::Left, Did::Move, Mods::NONE);
        let hover = at(Button::None, Did::Move, Mods::NONE);
        let e = emu(80, 24, "");
        assert_eq!(report(&e, click), None);
        let e = emu(80, 24, "\x1b[?1000h");
        assert_eq!(report(&e, click).as_deref(), Some("\x1b[M %#"));
        assert_eq!(report(&e, up).as_deref(), Some("\x1b[M#%#"));
        assert_eq!(report(&e, drag), None);
        let e = emu(80, 24, "\x1b[?1002h\x1b[?1006h");
        assert_eq!(report(&e, click).as_deref(), Some("\x1b[<0;5;3M"));
        assert_eq!(report(&e, up).as_deref(), Some("\x1b[<0;5;3m"));
        assert_eq!(report(&e, drag).as_deref(), Some("\x1b[<32;5;3M"));
        assert_eq!(report(&e, hover), None);
        let e = emu(80, 24, "\x1b[?1003h\x1b[?1016h");
        assert_eq!(report(&e, hover).as_deref(), Some("\x1b[<35;33;40M"));
        let e = emu(80, 24, "\x1b[?9h");
        assert_eq!(report(&e, at(Button::Left, Did::Down, Mods::SHIFT)).as_deref(), Some("\x1b[M %#"));
        assert_eq!(report(&e, up), None);
    }

    #[test]
    fn modifiers_and_the_wheel_are_part_of_the_code() {
        let e = emu(80, 24, "\x1b[?1000h\x1b[?1006h");
        let wheel = at(Button::WheelDown, Did::Down, Mods::CTRL);
        assert_eq!(report(&e, wheel).as_deref(), Some("\x1b[<81;5;3M"));
        assert_eq!(report(&e, at(Button::Right, Did::Down, Mods::ALT)).as_deref(), Some("\x1b[<10;5;3M"));
    }
}
