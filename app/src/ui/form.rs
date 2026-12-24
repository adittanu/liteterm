//! Form fields: `.field`, `.field-input`, `SearchField`, the segmented
//! toggle.

use super::select::select_field;
use super::{HOVER, InkExt, PRESS, drawing, lucide, scroll_bars};
use crate::icons::{self, Lucide};
use crate::state::{Act, State};
use crate::theme::{BASE, ElTheme, MD, R_MD, SM, StyleExt, Theme, XS, from_srgb};
use rune::color::srgb_encode;
use rune::el::{Drag, Phase};
use rune::{Color, Cursor, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, icon, row, text, text_input};
use rune_kit_core::ScrollBar;
use std::rc::Rc;

/// `.field`: a label over its control. Known by its label, as the fields of a
/// form come and go with the choices above them.
pub fn field(t: &Theme, label: &str, control: El) -> El {
    col().key(format!("field-{label}")).w_full().gap(4.0).child(field_label(t, label)).child(control)
}
/// [`field`] whose label puts the keyboard in the text field with this key, as
/// `<label for>` does
pub fn field_for(t: &Theme, label: &str, key: impl Into<String>, control: El) -> El {
    let key = key.into();
    field_on(t, label, move |_, tx| tx.focus(&*key, false), control)
}
/// [`field`] whose label does this when it is pressed
pub fn field_on(t: &Theme, label: &str, press: impl Fn(&mut State, &mut Tx) + 'static, control: El) -> El {
    let id = format!("field-{label}");
    col().key(id).w_full().gap(4.0).child(field_label(t, label).on_background_press(press)).child(control)
}
pub fn field_label(t: &Theme, label: &str) -> El {
    text(label.to_string()).font(SM.w(500.0)).color(t.text_2)
}
/// `VaultField`: where a new item goes, the personal vault or a team's. Shows
/// only when there is a team to choose.
pub fn vault_field(
    s: &State,
    key: &str,
    team: &Option<String>,
    pick: impl Fn(&mut State, Option<String>, &mut Tx) + 'static,
) -> Option<El> {
    s.cloud.writable().next()?;
    let t = s.theme();
    let mut b = select_field(s, "Vault", key, s.vault_choices(), team, pick);
    if let Some(id) = team {
        b = b.child(hint(t, format!("Everyone in {} gets it, saved passwords included.", s.team_name(Some(id)))));
    }
    Some(b)
}
/// `.field-hint`
pub fn hint(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(XS).color(t.text_3).wrap()
}
/// `.field-error`
pub fn error(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(XS).color(t.danger).wrap()
}

type Edit = Rc<dyn for<'a> Fn(&'a mut State) -> &'a mut TextEdit>;

/// `input.select()`: typing replaces what is there
pub fn select_text(edit: &mut TextEdit) {
    edit.set_selection(0, edit.text.len());
}

/// `.field-input`: a box to type in, bound to a [`TextEdit`] in the state
pub struct Input<'a> {
    edit: &'a TextEdit,
    font: TextStyle,
    private: bool,
    area: Option<Area>,
    disabled: bool,
    invalid: bool,
    field: El,
}
impl<'a> Input<'a> {
    /// `on_edit` finds `edit` in the state again
    pub fn new(
        t: &Theme,
        key: &str,
        edit: &'a TextEdit,
        on_edit: impl for<'b> Fn(&'b mut State) -> &'b mut TextEdit + 'static,
    ) -> Input<'a> {
        Self::styled(t, key, edit, MD, on_edit)
    }
    pub fn mono(
        t: &Theme,
        key: &str,
        edit: &'a TextEdit,
        on_edit: impl for<'b> Fn(&'b mut State) -> &'b mut TextEdit + 'static,
    ) -> Input<'a> {
        Self::styled(t, key, edit, MD.mono(), on_edit)
    }
    pub fn styled(
        t: &Theme,
        key: &str,
        edit: &'a TextEdit,
        font: TextStyle,
        on_edit: impl for<'b> Fn(&'b mut State) -> &'b mut TextEdit + 'static,
    ) -> Input<'a> {
        let on_edit: Edit = Rc::new(on_edit);
        let field = text_input(edit, font)
            .key(key.to_string())
            .color(t.text_1)
            .caret(t.text_1, t.accent_bg_hover)
            .on_edit(move |s: &mut State| on_edit(s));
        Input { edit, font, private: false, area: None, disabled: false, invalid: false, field }
    }
    pub fn placeholder(mut self, t: &Theme, content: &str) -> Self {
        self.field = self.field.placeholder(content.to_string(), t.text_4);
        self
    }
    pub fn label(mut self, label: &str) -> Self {
        self.field = self.field.label(label.to_string());
        self
    }
    /// Holds a real name or address: blurred in privacy mode until focused
    pub fn private(mut self) -> Self {
        self.private = true;
        self
    }
    /// Dots instead of the text, unless `shown`
    pub fn secure(mut self, shown: bool) -> Self {
        if !shown {
            self.field = self.field.secure();
        }
        self
    }
    /// A text area of `rows` lines, with more in it it scrolls. Enter starts a
    /// new line, Ctrl or ⌘ Enter submits. `height`: what its corner was
    /// dragged to.
    pub fn area(mut self, rows: usize, height: Option<f32>, grip: El) -> Self {
        self.area = Some(Area { rows, height, grip });
        self
    }
    pub fn disabled(mut self, off: bool) -> Self {
        self.disabled = off;
        self
    }
    /// What it holds can't be saved: a red border
    pub fn invalid(mut self, on: bool) -> Self {
        self.invalid = on;
        self
    }
    /// Anything else on the text field itself: `on_submit`, `on_input_key`,
    /// `autofocus`
    pub fn with(mut self, f: impl FnOnce(El) -> El) -> Self {
        self.field = f(self.field);
        self
    }

    pub fn view(self, s: &State) -> El {
        let t = s.theme();
        let focused = self.edit.focused;
        // The padding is the field's own, so that a click there lands in it
        let field = self.field.px(10.0).py(7.0);
        let mut field = match &self.area {
            Some(_) => field.w_full().wrap_anywhere().return_inserts_newline(true),
            None => field.grow(1.0).single_line(),
        };
        if self.private && s.privacy.enabled && !focused {
            // The text only, not the box: `text-shadow: 0 0 7px`
            field = field.blur(3.5);
        }
        let mut grip = None;
        if let Some(area) = self.area {
            let (min, max) = match area.height {
                Some(_) => (1, usize::MAX),
                None => (area.rows, area.rows),
            };
            let tall = |lines: usize| lines as f32 * self.font.line_px() + AREA_PADDING;
            let least = area.height.map_or(tall(min), |h| h - 2.0);
            field = rune::auto_grow(field.min_h(least), min, max)
                .min_h(tall(min))
                .max_h(tall(max.min(10_000)))
                .scroll_bar_styled(scroll_bars(t));
            if let Some(h) = area.height {
                field = field.h(h - 2.0);
            }
            grip = Some(area.grip);
        }
        let mut b = row()
            .w_full()
            .items_center()
            .gap(6.0)
            .radius(R_MD)
            .fill(t.bg_input)
            .border(1.0, if focused { t.accent } else { t.border })
            .border_layout()
            .hover_motion(HOVER, HOVER)
            .cursor(Cursor::Text)
            .child(field);
        b = if focused { b.outline(3.0, 0.0, t.accent_bg) } else { b.hover_border(t.border_strong) };
        if self.invalid {
            b = b.border(1.0, t.danger).hover_border(t.danger);
            if focused {
                b = b.outline(3.0, 0.0, t.danger_bg);
            }
        }
        if let Some(grip) = grip {
            b = b.min_h(AREA_MIN).items_start().child(grip);
        }
        if self.disabled { b.disabled(true) } else { b }
    }
}

struct Area {
    rows: usize,
    height: Option<f32>,
    grip: El,
}
/// The least a text area can be dragged to
const AREA_MIN: f32 = 72.0;
/// Above and below its text
const AREA_PADDING: f32 = 14.0;

/// `resize: vertical`: the corner that changes a text area's height. `now` is
/// the height on screen.
pub fn grip(now: f32, set: impl Fn(&mut State, f32) + 'static) -> El {
    // Chrome's two lines, each dark with a light edge
    let lines = |name: &str, width: f32, d: &str| {
        let body = format!(r#"<path transform="scale(1.2)" fill="none" stroke="currentColor" stroke-width="{width}" d="{d}"/>"#);
        icon(drawing(name.into(), || body), 10.0).pin(Some(0.0), Some(0.0), None, None)
    };
    el().pin(None, None, Some(0.0), Some(0.0))
        .size(10.0, 10.0)
        .cursor(Cursor::ResizeRow)
        .child(lines("grip-dark", 1.5, "M2.5 15L15.5 2M9.5 15L15.5 9").color(Color::BLACK.alpha(0.6)))
        .child(lines("grip-light", 2.1, "M5 15L17 3M12 15L17 10").color(Color::WHITE.alpha(0.6)))
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Down => d.data = now,
            _ => set(s, (d.data + d.dy).max(AREA_MIN)),
        })
}

/// `SearchField`: Escape clears it first, then leaves it
pub fn search_field(
    s: &State,
    key: &str,
    edit: &TextEdit,
    placeholder: &str,
    label: &str,
    on_edit: impl for<'b> Fn(&'b mut State) -> &'b mut TextEdit + Clone + 'static,
) -> El {
    let t = s.theme();
    let focused = edit.focused;
    let quiet = if focused { t.text_3 } else { t.text_4 };
    let (find, clear) = (on_edit.clone(), on_edit.clone());
    let input = text_input(edit, BASE)
        .key(key.to_string())
        .single_line()
        .grow(1.0)
        // What Chrome gives an <input>
        .px(2.0)
        .py(1.0)
        .placeholder(placeholder.to_string(), t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label(label.to_string())
        .on_edit(on_edit)
        .on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            if e.key != Key::Escape {
                return false;
            }
            let edit = find(s);
            if edit.text.is_empty() {
                tx.blur();
            } else {
                edit.replace_text("");
            }
            true
        });
    let mut b = row()
        .items_center()
        .gap(7.0)
        .h(32.0)
        .pl(10.0)
        .pr(8.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, if focused { t.accent } else { t.border })
        .border_layout()
        .hover_motion(HOVER, HOVER)
        .cursor(Cursor::Text)
        .child(lucide(&icons::SEARCH, 14.0, 1.5).color(quiet))
        .child(input);
    b = if focused { b.outline(3.0, 0.0, t.accent_bg) } else { b.hover_border(t.border_strong) };
    if !edit.text.is_empty() {
        let key = key.to_string();
        b = b.child(clear_button(t).on_press(move |s: &mut State, tx: &mut Tx| {
            clear(s).replace_text("");
            tx.focus(key.clone(), false);
        }));
    }
    b
}

/// The round X inside a search box
pub fn clear_button(t: &Theme) -> El {
    row()
        .size(18.0, 18.0)
        .items_center()
        .justify_center()
        .radius(9.0)
        .fill(t.bg_surface_3)
        .hover_fill(t.bg_active)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.9)
        .press_motion(PRESS, PRESS)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Clear search")
        .child(lucide(&icons::X, 11.0, 2.0).ink((t.text_2, t.text_1)))
}

/// One option of [`auth_toggle`]
pub struct Tab {
    pub icon: Option<(&'static Lucide, f32, f32)>,
    pub label: String,
    pub on: bool,
    pub act: Act,
}

/// `.auth-toggle`: a row of options, one of them on
pub fn auth_toggle(t: &Theme, options: Vec<Tab>) -> El {
    auth_toggle_of(t, options.into_iter().map(|o| auth_option(t, o)))
}
/// [`auth_toggle`] of options that show more than their label
pub fn auth_toggle_of(t: &Theme, options: impl IntoIterator<Item = El>) -> El {
    let track = row().w_full().gap(4.0).padding(3.0).radius(R_MD).fill(t.bg_input).border(1.0, t.border).border_layout();
    track.children(options.into_iter().enumerate().map(|(i, o)| o.key(i.to_string())))
}
/// `.auth-option`
pub fn auth_option(t: &Theme, o: Tab) -> El {
    let ink = if o.on { (t.text_1, t.text_1) } else { (t.text_3, t.text_1) };
    let act = o.act;
    let mut b = row()
        .grow(1.0)
        .items_center()
        .justify_center()
        .gap(6.0)
        .px(10.0)
        .py(6.0)
        .radius(6.0)
        .fill(if o.on { t.bg_selected } else { Color::TRANSPARENT })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("radio")
        .label(o.label.clone())
        .checked(o.on)
        .focusable(true)
        .on_press(move |s: &mut State, tx: &mut Tx| act(s, tx));
    if o.on {
        b = b.elevation(t.shadow_1);
    }
    if let Some((i, size, stroke)) = o.icon {
        b = b.child(lucide(i, size, stroke).ink(ink));
    }
    b.child(text(o.label).font(BASE.w(500.0)).ink(ink))
}

/// Chrome's shades of an accent colour for a hovered or pressed control: `by`
/// more or less lightness (HSL)
fn shade(c: Color, by: f32) -> Color {
    let rgb = [c.r, c.g, c.b].map(srgb_encode);
    let l = (rgb.iter().copied().fold(0.0, f32::max) + rgb.iter().copied().fold(1.0, f32::min)) / 2.0;
    let to = (l + by).clamp(0.0, 1.0);
    let room = |l: f32| 1.0 - (2.0 * l - 1.0).abs();
    let k = if room(l) > 0.0 { room(to) / room(l) } else { 1.0 };
    let [r, g, b] = rgb.map(|v| (v - l) * k + to);
    from_srgb([r, g, b, c.a])
}

/// The box of a checkbox, as Chrome draws one with `accent-color`. The label
/// around it is what takes the press: a `hover_group_pointer` and `press_group`.
pub fn checkbox(t: &Theme, on: bool, enabled: bool) -> El {
    checkbox_of(t, on, enabled, 14.0, t.accent)
}
fn checkbox_of(t: &Theme, on: bool, enabled: bool, size: f32, accent: Color) -> El {
    let grey = |v: u32| Color::srgb(v * 0x01_01_01);
    let b = row().size(size, size).radius(2.0).group_press().focus_ring(2.0, 1.0, t.border_focus);
    if !on {
        let (fill, border, hover, press) = if t.dark {
            (grey(0x3b), grey(0x85), grey(0xac), grey(0x6e))
        } else {
            (Color::WHITE, grey(0x76), grey(0x4f), grey(0x8d))
        };
        let b = b.fill(fill).border_layout();
        return if enabled {
            b.border(1.0, border).group_border(hover).press_border(press)
        } else {
            b.border(1.0, border.alpha(0.33))
        };
    }
    // The mark is the scheme's own colour unless the accent hides it
    let light = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    let contrast = |a: Color, b: Color| {
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    };
    let (own, other) = if t.dark { (grey(0x3b), Color::WHITE) } else { (Color::WHITE, grey(0x3b)) };
    let hidden = contrast(accent, own) < 3.0 && contrast(accent, own) < contrast(accent, other);
    let mark = icon(
        drawing("checkbox".into(), || {
            r#"<path fill="none" stroke="currentColor" stroke-width="3.84" d="M4.8 12L9.6 16.8L19.2 4.8"/>"#.into()
        }),
        size,
    );
    if !enabled {
        return b.fill(if t.dark { grey(0x75) } else { grey(0x76).alpha(0.33) }).child(mark.color(own.alpha(0.6)));
    }
    let by = if t.dark { 0.11 } else { -0.11 };
    b.fill(accent)
        .group_fill(shade(accent, by))
        .press_fill(shade(accent, -by))
        .child(mark.color(if hidden { other } else { own }))
}

/// `<input type="range">`, as Chrome draws one with `accent-color`
pub fn range(t: &Theme, label: &str, value: i64, (min, max): (i64, i64), set: impl Fn(&mut State, i64) + 'static) -> El {
    const WIDTH: f32 = 180.0;
    const THUMB: f32 = 16.0;
    let grey = |v: u32| Color::srgb(v * 0x01_01_01);
    let (rest, edge, by) = if t.dark {
        (grey(0x3b), grey(0x85), 0.11)
    } else {
        (grey(0xef), grey(0x76).alpha(0.5), -0.11)
    };
    let steps = (max - min) as f32;
    let left = (value - min) as f32 / steps * (WIDTH - THUMB);
    let bar = |width: f32| el().absolute(0.5, 4.0).size(width, 8.0);
    let filled = |e: El| e.fill(t.accent).group_fill(shade(t.accent, by)).press_fill(shade(t.accent, -by));
    let set = Rc::new(set);
    let by_key = set.clone();
    el().size(WIDTH, THUMB)
        .hover_group_pointer()
        .press_group()
        .role("slider")
        .label(label.to_string())
        .range_value(value as f64, min as f64, max as f64)
        .focusable(true)
        .focus_ring(2.0, 2.0, t.border_focus)
        .child(bar(WIDTH - 1.0).radius(4.0).fill(rest))
        .child(filled(bar(left + THUMB / 2.0).corners([4.0, 0.0, 0.0, 4.0]).group_press()))
        .child(bar(WIDTH - 1.0).radius(4.0).border(1.0, edge))
        .child(filled(el().absolute(left, 0.0).size(THUMB, THUMB).radius(THUMB / 2.0).group_press()))
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| {
            if d.phase == Phase::Down {
                // A press on the thumb keeps it under the pointer where it was
                let off = d.x - left - THUMB / 2.0;
                d.data = if off.abs() <= THUMB / 2.0 { off } else { 0.0 };
            }
            let at = (d.x - d.data - THUMB / 2.0) / (WIDTH - THUMB);
            let to = min + (at.clamp(0.0, 1.0) * steps).round() as i64;
            if to != value {
                set(s, to);
            }
        })
        .on_key(move |s: &mut State, e: &KeyEvent, _: &mut Tx| {
            let to = match e.key {
                Key::Left | Key::Down | Key::PageDown => value - 1,
                Key::Right | Key::Up | Key::PageUp => value + 1,
                Key::Home => min,
                Key::End => max,
                _ => return false,
            };
            by_key(s, to.clamp(min, max));
            true
        })
}

/// `.check`: a checkbox with its label. Give it an `on_press`.
pub fn check(t: &Theme, on: bool, label: impl Into<String>) -> El {
    let label = label.into();
    check_with(t, on, true, label.clone(), text(label).font(SM).color(t.text_2).shrink().wrap())
}
/// [`check`] whose label is more than plain text, or that can be off limits
pub fn check_with(t: &Theme, on: bool, enabled: bool, label: impl Into<String>, content: El) -> El {
    check_of(checkbox(t, on, enabled), on, enabled, label, content)
}
/// A checkbox the CSS leaves alone: Chrome's own size and blue
pub fn check_plain(t: &Theme, on: bool, label: &str) -> El {
    let blue = Color::srgb(if t.dark { 0x99_c8_ff } else { 0x00_75_ff });
    check_of(checkbox_of(t, on, true, 13.0, blue), on, true, label, text(label.to_string()).font(SM).color(t.text_1))
        .w_full()
        .gap(8.0)
}
fn check_of(checkbox: El, on: bool, enabled: bool, label: impl Into<String>, content: El) -> El {
    row()
        .items_center()
        .gap(7.0)
        .hover_group_pointer()
        .press_group()
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .label(label.into())
        .checked(on)
        .focusable(true)
        // The box wears the ring
        .focus_ring(0.0, 0.0, Color::TRANSPARENT)
        .disabled(!enabled)
        .child(checkbox)
        .child(content)
}
/// Enter on a control that isn't a text field sends the form too, as in a
/// `<form>`. For `on_key`.
pub fn enter(submit: impl Fn(&mut State, &mut Tx) + 'static) -> impl Fn(&mut State, &KeyEvent, &mut Tx) -> bool {
    move |s, e, tx| {
        let enter = e.key == Key::Enter;
        if enter {
            submit(s, tx);
        }
        enter
    }
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use crate::state::View;
    use crate::testing::Ui;

    /// The box of the field with this label
    fn area(ui: &Ui, label: &str) -> [f32; 4] {
        ui.0.elements().iter().rfind(|e| e.label.as_deref() == Some(label)).expect("a field").rect
    }

    #[test]
    fn a_click_anywhere_in_a_field_lands_in_it() {
        let mut ui = Ui::new(|_| {});
        ui.click("New host");
        let [x, y, w, h] = area(&ui, "Host");
        assert!(h > 33.0, "{h} high");
        ui.click_at(x + w / 2.0, y + 1.0);
        ui.type_text("b");
        ui.click_at(x + 1.0, y + h - 1.0);
        ui.type_text("a");
        assert!(ui.sees("ab"));
    }

    #[test]
    fn so_does_one_below_the_text_of_an_area_and_on_an_icon() {
        let mut ui = Ui::new(|s| s.open_view(View::Snippets));
        ui.click("New snippet");
        let [x, y, w, h] = area(&ui, "Command");
        ui.click_at(x + w / 2.0, y + h - 4.0);
        ui.type_text("uptime");
        assert!(ui.sees("uptime"));

        let mut ui = Ui::new(|s| s.settings.hosts_layout = "classic".into());
        let [x, y, _, h] = area(&ui, "Find a host");
        ui.click_at(x + 18.0, y + h / 2.0);
        ui.type_text("web");
        assert!(ui.sees("web"));
    }
}
