//! `QuickNoteDialog`: jot something down without leaving the terminal.

use crate::editor::{Body, Which, draw};
use crate::icons;
use crate::logic::shortcuts;
use crate::state::State;
use crate::theme::{XS, heading};
use crate::ui::lucide;
use crate::ui::modal::Modal;
use rune::{Cx, El, TextEdit, Tx, col, row, text, text_input};
use std::sync::{Arc, Mutex, PoisonError};

pub struct QuickNote {
    title: TextEdit,
    pub body: Body,
    /// The note, once there is something to keep
    id: Option<i64>,
    /// Title and text while the note is being created. The dialog may close
    /// before it is there.
    typed: Option<Typed>,
}

type Typed = Arc<Mutex<(String, String)>>;

impl State {
    pub fn toggle_quick_note(&mut self, tx: &mut Tx) {
        if self.dialogs.quick_note.is_some() {
            return close(self, tx);
        }
        tx.animated();
        self.dialogs.quick_note = Some(QuickNote {
            title: TextEdit::new(""),
            body: Body::new("", "Write something… #tag to organize"),
            id: None,
            typed: None,
        });
    }

    /// The note is created with the first thing typed, never on opening: one
    /// that is closed again at once leaves nothing behind
    pub fn quick_note_edited(&mut self) {
        let Some(q) = &mut self.dialogs.quick_note else { return };
        let now = (q.title.text.clone(), q.body.markdown());
        if let Some(id) = q.id {
            return self.edit_note(id, now.0, now.1);
        }
        if let Some(typed) = &q.typed {
            *typed.lock().unwrap_or_else(PoisonError::into_inner) = now;
            return;
        }
        if now.0.trim().is_empty() && now.1.trim().is_empty() {
            return;
        }
        let typed: Typed = Arc::new(Mutex::new(now.clone()));
        q.typed = Some(typed.clone());
        self.create_note(now.0.clone(), now.1.clone(), None, move |s, result, tx| {
            let open = s.dialogs.quick_note.as_mut();
            let open = open.filter(|q| q.typed.as_ref().is_some_and(|t| Arc::ptr_eq(t, &typed)));
            if let Some(q) = open {
                q.typed = None;
                q.id = result.as_ref().ok().map(|note| note.id);
            }
            match result {
                Ok(note) => {
                    let last = typed.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    if last != now {
                        s.edit_note(note.id, last.0, last.1);
                    }
                }
                Err(e) => {
                    tx.animated();
                    s.error(format!("Could not create note: {e}"));
                }
            }
        });
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.quick_note = None;
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let q = s.dialogs.quick_note.as_ref()?;
    let t = s.theme();
    let title = text_input(&q.title, heading(17.0, 600.0))
        .key("quick-note-title")
        .single_line()
        .w_full()
        .placeholder("Title", t.text_4)
        .color(t.text_1)
        .caret(t.text_1, t.accent_bg_hover)
        .label("Note title")
        .autofocus()
        .on_edit(|s: &mut State| match &mut s.dialogs.quick_note {
            Some(q) => &mut q.title,
            None => &mut s.ui.spare_edit,
        })
        .on_input_change(|s: &mut State, _: &mut Tx| s.quick_note_edited())
        .on_submit(|s: &mut State, tx: &mut Tx| s.focus_end(Which::Quick, tx));
    let hint = format!("Saves automatically to Notes · {} opens this from anywhere", shortcuts::keys("quickNote", &s.settings));
    let hint = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .mt(12.0)
        .pt(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(lucide(&icons::STICKY_NOTE, 12.0, 1.5).color(t.text_4))
        .child(text(hint).font(XS).color(t.text_4).wrap());
    let body = col()
        .w_full()
        .child(title)
        .child(draw::view(s, cx, Which::Quick, 140.0).mt(8.0_f32.max(draw::space_above(&q.body.draft.root))))
        .child(hint);
    let modal = Modal::new("quick-note", "Quick Note", 560.0).drag_scroll(q.body.is_selecting());
    Some(modal.view(s, cx, close, body))
}
