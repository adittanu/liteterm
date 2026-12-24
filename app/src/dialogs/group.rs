//! `GroupDialog`: add or rename a group.

use crate::icons;
use crate::state::State;
use crate::ui::form::{self, Input};
use crate::ui::modal::Modal;
use crate::ui::{Btn, button, enabled};
use rune::{Cx, El, TextEdit, Tx, col, row};

pub struct GroupDialog {
    /// `None`: a new one
    id: Option<i64>,
    pub name: TextEdit,
    /// The vault a new group goes in; a renamed one stays where it is
    team: Option<String>,
    unnamed: bool,
    saving: bool,
}

impl State {
    /// `team_id`: the vault it starts in
    pub fn new_group(&mut self, team_id: Option<String>, tx: &mut Tx) {
        let team = team_id.filter(|t| self.can_edit(Some(t)));
        self.open_group_dialog(None, "", team, tx);
    }
    pub fn rename_group(&mut self, id: i64, tx: &mut Tx) {
        let Some(name) = self.data.group(id).map(|g| g.name.clone()) else { return };
        self.open_group_dialog(Some(id), &name, None, tx);
    }

    fn open_group_dialog(&mut self, id: Option<i64>, name: &str, team: Option<String>, tx: &mut Tx) {
        let mut edit = TextEdit::new(name);
        edit.set_caret(name.len());
        tx.animated();
        self.dialogs.group = Some(GroupDialog { id, name: edit, team, unnamed: false, saving: false });
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.group = None;
}

fn save(s: &mut State, tx: &mut Tx) {
    let Some(d) = &mut s.dialogs.group else { return };
    if d.saving {
        return;
    }
    let name = d.name.text.trim().to_string();
    if name.is_empty() {
        d.unnamed = true;
        return tx.focus("gd-name", false);
    }
    d.saving = true;
    let (id, team) = (d.id, d.team.clone());
    s.save_group(id, name, team, |s, result, tx| {
        // It may have been closed, and another opened, while this was saved
        let mine = s.dialogs.group.as_mut().filter(|d| d.saving);
        match result {
            Ok(_) if mine.is_some() => close(s, tx),
            Ok(_) => {}
            Err(e) => {
                if let Some(d) = mine {
                    d.saving = false;
                }
                tx.animated();
                s.error(format!("Could not save group: {e}"));
            }
        }
    });
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.group.as_ref()?;
    let t = s.theme();
    let name = Input::new(t, "gd-name", &d.name, |s| match &mut s.dialogs.group {
        Some(d) => &mut d.name,
        None => &mut s.ui.spare_edit,
    })
    .label("Name")
    .placeholder(t, "e.g. Production")
    .private()
    .invalid(d.unnamed)
    .with(|f| f.autofocus().on_submit(save));
    let below = if d.unnamed {
        form::error(t, "Give this group a name")
    } else {
        form::hint(t, "Hosts inside a group show up when you open it.")
    };

    let mut body = col().w_full().gap(16.0).child(form::field_for(t, "Name", "gd-name", name.view(s)).child(below));
    if d.id.is_none() {
        body = body.children(form::vault_field(s, "gd-vault", &d.team, |s, team, _| {
            if let Some(d) = &mut s.dialogs.group {
                d.team = team;
            }
        }));
    }
    let (title, label) = match d.id {
        Some(_) => ("Rename Group", "Save changes"),
        None => ("New Group", "Create group"),
    };
    let label = if d.saving { "Saving…" } else { label };
    let save = button(t, Btn::Primary, Some((&icons::FOLDER_PLUS, 14.0, 1.5)), label).on_press(save);
    // This dialog's footer never had a style: its buttons follow one another
    // as words do, the icon standing on the line of "Cancel"
    let body = body.child(
        row()
            .w_full()
            .items_start()
            .child(button(t, Btn::Ghost, None, "Cancel").mt(2.42).on_press(close))
            .child(enabled(save, !d.saving)),
    );
    Some(Modal::new("group", title, 400.0).view(s, cx, close, body))
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::testing::Ui;
    use rune::Key;

    fn dialog(ui: &Ui) -> &GroupDialog {
        ui.s().dialogs.group.as_ref().expect("the dialog is open")
    }

    #[test]
    fn a_new_group_needs_a_name() {
        let mut ui = Ui::new(|s| s.new_group(None, &mut Tx::default()));
        assert!(ui.sees("Hosts inside a group show up when you open it.") && ui.sees("Vault"));
        // The name has the keyboard from the start
        ui.type_text("  ");
        ui.key(Key::Enter);
        assert!(ui.sees("Give this group a name") && !dialog(&ui).saving);
        ui.type_text("Lab");
        ui.click("Create group");
        assert!(dialog(&ui).saving && ui.sees("Saving…"));
    }

    #[test]
    fn a_renamed_group_stays_in_its_vault() {
        let mut ui = Ui::new(|s| s.rename_group(1, &mut Tx::default()));
        assert!(ui.sees("Rename Group") && ui.sees("Save changes") && !ui.sees("Vault"));
        ui.type_text("!");
        assert_eq!(dialog(&ui).name.text, "Production!");
        ui.key(Key::Escape);
        assert!(ui.s().dialogs.group.is_none());
    }
}
