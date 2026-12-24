//! The whole interface without a window, over the sample data: tests press
//! its buttons and type into it as a person would.

use crate::state::State;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

pub struct Ui(pub Runtime<State>);

impl Ui {
    /// The app at the hosts page, after `prepare`
    pub fn new(prepare: impl FnOnce(&mut State)) -> Ui {
        let mut s = crate::fixtures::state();
        prepare(&mut s);
        let mut ui = Ui(Runtime::new(s, crate::shell::view, (1200.0, 760.0), Env::new(true, 1.0)));
        ui.0.hooks.on_field_menu = Some(crate::ui::menu::for_field);
        ui.settle();
        ui
    }

    pub fn s(&self) -> &State {
        &self.0.state
    }

    /// Let everything that moves come to rest
    pub fn settle(&mut self) {
        for _ in 0..60 {
            if !self.0.frame(1.0 / 30.0) {
                break;
            }
        }
    }

    fn at(&self, name: &str) -> (f32, f32) {
        let all = self.0.elements();
        let shown = || all.iter().filter(|e| e.rect[2] > 0.0);
        // A control by its name before plain words that happen to be the same
        let control = shown().filter(|e| e.label.as_deref() == Some(name)).next_back();
        let e = control.or_else(|| shown().filter(|e| e.text.as_deref() == Some(name)).next_back()).unwrap_or_else(|| panic!("nothing on screen is called {name:?}"));
        (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0)
    }

    pub fn sees(&self, text: &str) -> bool {
        self.0.elements().iter().any(|e| {
            e.rect[2] > 0.0 && [e.label.as_deref(), e.text.as_deref()].into_iter().flatten().any(|t| t.contains(text))
        })
    }

    /// Press the control with this label, or else these words; the last one drawn
    pub fn click(&mut self, name: &str) {
        let (x, y) = self.at(name);
        self.click_at(x, y);
    }

    pub fn click_at(&mut self, x: f32, y: f32) {
        self.0.pointer_move(x, y);
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.settle();
    }

    pub fn double_click(&mut self, name: &str) {
        let (x, y) = self.at(name);
        for _ in 0..2 {
            self.0.pointer_move(x, y);
            self.0.pointer_down(x, y);
            self.0.pointer_up(x, y);
        }
        self.settle();
    }

    /// Turn the wheel over the middle of the window until this is in it
    pub fn scroll_to(&mut self, name: &str) {
        let (w, h) = (1200.0, 760.0);
        for _ in 0..60 {
            let (_, y) = self.at(name);
            if (h * 0.3..h * 0.75).contains(&y) {
                break;
            }
            self.0.wheel(w / 2.0, h / 2.0, if y > h / 2.0 { -60.0 } else { 60.0 });
            self.settle();
        }
    }

    pub fn right_click(&mut self, name: &str) {
        let (x, y) = self.at(name);
        self.0.pointer_move(x, y);
        self.0.secondary_down(x, y);
        self.0.secondary_up(x, y);
        self.settle();
    }

    pub fn key(&mut self, key: Key) {
        self.press(key, Mods::default());
    }

    pub fn press(&mut self, key: Key, mods: Mods) {
        let e = KeyEvent { key, mods };
        // As the app does: its own shortcuts first, then whatever has the keyboard
        let mut taken = false;
        self.0.update(|s, tx| taken = crate::actions::on_key(s, &e, tx));
        if !taken {
            self.0.key(e.clone());
        }
        self.settle();
    }

    /// Type into the field with the keyboard
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.0.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        }
        self.settle();
    }
}
