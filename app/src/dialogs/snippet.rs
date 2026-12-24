//! `SnippetDialog`: a new command, or a saved one to change.

use crate::logic::platform::MOD_KEY;
use crate::state::State;
use crate::theme::{SM, StyleExt, XS};
use crate::ui::form::{self, Input};
use crate::ui::modal::{Modal, actions};
use crate::ui::{Btn, button, enabled};
use rune::{Cx, El, Span, TextEdit, Tx, col, rich};

pub struct SnippetDialog {
    /// `None`: a new one
    id: Option<i64>,
    pub command: TextEdit,
    name: TextEdit,
    /// The vault a new snippet goes in; an existing one stays where it is
    team: Option<String>,
    /// The command box, once its corner was dragged
    height: Option<f32>,
    submitted: bool,
    saving: bool,
}

impl State {
    /// `None`: a new one
    pub fn open_snippet(&mut self, id: Option<i64>, tx: &mut Tx) {
        let saved = id.and_then(|id| self.data.snippets.iter().find(|x| x.id == id));
        let filled = |text: &str| {
            let mut edit = TextEdit::new(text);
            edit.set_caret(text.len());
            edit
        };
        let dialog = SnippetDialog {
            id: saved.map(|x| x.id),
            command: filled(saved.map_or("", |x| &x.command)),
            name: filled(saved.map_or("", |x| &x.name)),
            team: None,
            height: None,
            submitted: false,
            saving: false,
        };
        tx.animated();
        self.dialogs.snippet = Some(dialog);
    }
}

impl SnippetDialog {
    /// Stands in for an empty name: the command's first line
    fn derived_name(&self) -> String {
        let first = self.command.text.trim().lines().next().unwrap_or_default().trim();
        match first.char_indices().nth(40) {
            Some((end, _)) => format!("{}…", &first[..end]),
            None => first.to_string(),
        }
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.snippet = None;
}

fn save(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.snippet else { return };
    d.submitted = true;
    if d.saving || d.command.text.trim().is_empty() {
        return;
    }
    d.saving = true;
    let name = match d.name.text.trim() {
        "" => d.derived_name(),
        name => name.to_string(),
    };
    let (id, command, team) = (d.id, d.command.text.trim_end().to_string(), d.team.clone());
    s.save_snippet(id, name, command, team, |s, result, tx| {
        // It may have been closed, and another opened, while this was saved
        let mine = s.dialogs.snippet.as_mut().filter(|d| d.saving);
        match result {
            Ok(_) if mine.is_some() => close(s, tx),
            Ok(_) => {}
            Err(e) => {
                if let Some(d) = mine {
                    d.saving = false;
                }
                tx.animated();
                s.error(format!("Could not save: {e}"));
            }
        }
    });
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.snippet.as_ref()?;
    let t = s.theme();
    let missing = d.submitted && d.command.text.trim().is_empty();
    let grip = form::grip(cx.layout("snippet-box").map_or(0.0, |r| r[3]), |s, height| {
        if let Some(d) = &mut s.dialogs.snippet {
            d.height = Some(height);
        }
    });

    let command = Input::styled(t, "snippet-command", &d.command, SM.leading(1.55).mono(), |s| {
        match &mut s.dialogs.snippet {
            Some(d) => &mut d.command,
            None => &mut s.ui.spare_edit,
        }
    })
    .label("Command")
    .placeholder(t, "sudo systemctl restart nginx")
    .area(d.command.text.split('\n').count().clamp(3, 10), d.height, grip)
    .invalid(missing)
    .with(|f| f.autofocus().on_submit(save));
    let below = if missing {
        form::error(t, "Enter a command")
    } else {
        let (lead, one, or, other) = ("Multiple lines run one after another. ", "{{name}}", " or ", "{{name:default}}");
        let at = |from: usize, code: &str| Span::new(from, from + code.len()).mono();
        let spans = vec![at(lead.len(), one), at(lead.len() + one.len() + or.len(), other)];
        let hint = format!("{lead}{one}{or}{other} asks for a value each run. {MOD_KEY}Enter to save.");
        rich(hint, spans).font(XS).color(t.text_3).wrap()
    };

    let derived = d.derived_name();
    let name = Input::new(t, "snippet-name", &d.name, |s| match &mut s.dialogs.snippet {
        Some(d) => &mut d.name,
        None => &mut s.ui.spare_edit,
    })
    .label("Name")
    .placeholder(t, if derived.is_empty() { "Restart nginx" } else { &derived })
    .with(|f| f.on_submit(save));

    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(form::field_for(t, "Command", "snippet-command", command.view(s).key("snippet-box")).child(below))
        .child(form::field_for(t, "Name", "snippet-name", name.view(s)));
    if d.id.is_none() {
        body = body.children(form::vault_field(s, "snippet-vault", &d.team, |s, team, _| {
            if let Some(d) = &mut s.dialogs.snippet {
                d.team = team;
            }
        }));
    }
    let (title, label) = match d.id {
        Some(_) => ("Edit Snippet", "Save changes"),
        None => ("New Snippet", "Add snippet"),
    };
    let label = if d.saving { "Saving…" } else { label };
    let body = body.child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(button(t, Btn::Primary, None, label), !d.saving).on_press(save),
        ])
        .pt(4.0),
    );
    Some(Modal::new("snippet", title, 520.0).view(s, cx, close, body))
}
