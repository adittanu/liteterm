//! `SnippetVarsDialog`: values for a snippet's {{placeholders}}, asked right
//! before it runs.

use crate::logic::snippets::{SnippetVar, fill_snippet, snippet_vars};
use crate::state::State;
use crate::theme::{R_MD, SM, StyleExt};
use crate::ui::form::{self, Input, select_text};
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, break_all, button, scroll};
use liteterm_core::store::models::Snippet;
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, text};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// The values typed last per snippet, so running it again starts from them.
/// Kept on this computer: they are often host or branch names of this setup.
const MEMORY: &str = "snippetVars";
type Memory = BTreeMap<i64, HashMap<String, String>>;

pub struct SnippetVars {
    id: i64,
    name: String,
    command: String,
    verb: &'static str,
    vars: Vec<SnippetVar>,
    /// One per placeholder
    values: Vec<TextEdit>,
    done: Done,
}
type Done = Rc<dyn Fn(&mut State, String, &mut Tx)>;

impl SnippetVars {
    fn values(&self) -> HashMap<String, String> {
        self.vars.iter().zip(&self.values).map(|(v, edit)| (v.name.clone(), edit.text.clone())).collect()
    }
}

fn memory(s: &State) -> Memory {
    s.prefs.get(MEMORY).and_then(|saved| serde_json::from_str(saved).ok()).unwrap_or_default()
}

fn field_key(i: usize) -> String {
    format!("snippet-value-{i}")
}

impl State {
    /// `done` gets the command ready to send: as it is when it has no
    /// placeholders, else filled in from the dialog. Not called when the
    /// dialog is cancelled. `verb`: "Run" or "Insert", for the button.
    pub fn fill_snippet(
        &mut self,
        snippet: &Snippet,
        verb: &'static str,
        done: impl Fn(&mut State, String, &mut Tx) + 'static,
        tx: &mut Tx,
    ) {
        let vars = snippet_vars(&snippet.command);
        if vars.is_empty() {
            return done(self, snippet.command.clone(), tx);
        }
        let last = memory(self).remove(&snippet.id).unwrap_or_default();
        let values = vars.iter().map(|v| TextEdit::new(last.get(&v.name).unwrap_or(&v.fallback).clone()));
        let mut values: Vec<_> = values.collect();
        values.first_mut().map(select_text);
        self.dialogs.snippet_vars = Some(SnippetVars {
            id: snippet.id,
            name: snippet.name.clone(),
            command: snippet.command.clone(),
            verb,
            values,
            vars,
            done: Rc::new(done),
        });
        tx.animated();
        tx.focus_when_shown(field_key(0), false);
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.snippet_vars = None;
}

fn submit(s: &mut State, tx: &mut Tx) {
    let Some(d) = s.dialogs.snippet_vars.take() else { return };
    tx.animated();
    let values = d.values();
    let command = fill_snippet(&d.command, &values);
    let mut memory = memory(s);
    memory.insert(d.id, values);
    if let Ok(json) = serde_json::to_string(&memory) {
        s.prefs.set(MEMORY, json);
    }
    (d.done)(s, command, tx);
}

/// Enter moves on to the next value; in the last one, or with Ctrl or ⌘, it
/// sends
fn on_key(s: &mut State, i: usize, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.key != Key::Enter {
        return false;
    }
    let next = s.dialogs.snippet_vars.as_mut().and_then(|d| d.values.get_mut(i + 1));
    match next {
        Some(edit) if !(e.mods.ctrl || e.mods.cmd) => {
            select_text(edit);
            tx.focus(field_key(i + 1), false);
        }
        _ => submit(s, tx),
    }
    true
}

/// "service_name" as the label "Service Name"
fn label(name: &str) -> String {
    let words = name.split(['_', '-']).filter(|w| !w.is_empty()).map(|w| {
        let mut chars = w.chars();
        chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
    });
    words.collect::<Vec<_>>().join(" ")
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.snippet_vars.as_ref()?;
    let t = s.theme();
    let mut body = col().w_full().gap(16.0);
    for (i, (v, edit)) in d.vars.iter().zip(&d.values).enumerate() {
        let (key, name) = (field_key(i), label(&v.name));
        let input = Input::mono(t, &key, edit, move |s| {
            match s.dialogs.snippet_vars.as_mut().and_then(|d| d.values.get_mut(i)) {
                Some(edit) => edit,
                None => &mut s.ui.spare_edit,
            }
        })
        .label(&name)
        .placeholder(t, &v.fallback)
        .with(|f| f.on_input_key(move |s: &mut State, e: &KeyEvent, tx: &mut Tx| on_key(s, i, e, tx)));
        body = body.child(form::field_for(t, &name, key, input.view(s)));
    }
    let code = SM.leading(1.55).mono();
    let width = cx.layout("snippet-preview").map_or(430.0, |r| r[2]) - 24.0;
    let preview = text(break_all(&fill_snippet(&d.command, &d.values()), code, width)).font(code).color(t.text_2);
    let preview = scroll(t, "snippet-preview", col().w_full().max_h(158.0).px(12.0).py(8.0).child(preview.wrap_anywhere()));
    let preview = col().w_full().radius(R_MD).fill(t.bg_surface_2).border(1.0, t.border).border_layout().child(preview);
    let body = body.child(form::field(t, "Command", preview)).child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            button(t, Btn::Primary, None, d.verb).on_press(submit),
        ])
        .pt(4.0),
    );
    Some(Modal::new("snippet-vars", d.name.clone(), 480.0).view(s, cx, close, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placeholder_as_a_label() {
        assert_eq!((label("service_name"), label("NS--id")), ("Service Name".into(), "NS Id".into()));
    }
}
