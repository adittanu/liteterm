//! Settings, the terminal.

use super::{row_desc, row_text, setting, switch_row, toggle};
use crate::logic::shortcuts::{FONT_SIZE_MAX, FONT_SIZE_MIN};
use crate::state::State;
use crate::theme::{R_MD, type_};
use crate::ui::form::range;
use crate::ui::{Btn, button};
use liteterm_core::commands::history;
use rune::{El, Tx, col, row, text};

fn clear_history(s: &mut State) {
    let message = "Suggestions start over on every host. History already read from servers is not read again.";
    s.confirm("Clear command history?", message, "Clear history", true, |s, _| {
        s.db(
            |c| history::history_clear(&c.db),
            |s, result, tx| {
                tx.animated();
                match result {
                    Ok(()) => {
                        s.reload_histories();
                        s.ok("Command history cleared");
                    }
                    Err(e) => s.error(format!("Could not clear history: {e}")),
                }
            },
        );
    });
}

pub fn view(s: &State) -> El {
    let t = s.theme();
    let size = s.settings.terminal_font_size;
    let slider = range(t, "Terminal font size", size, (FONT_SIZE_MIN, FONT_SIZE_MAX), |s, size| {
        s.update_settings(|all| all.terminal_font_size = size);
    });
    let sample = row()
        .w_full()
        .mt(16.0)
        .padding(16.0)
        .radius(R_MD)
        .fill(t.bg_surface)
        .border(1.0, t.border)
        .border_layout()
        .child(
            text("user@web-01:~$ systemctl status nginx")
                .font(type_(size as f32, 400.0).mono())
                .color(t.text_2)
                .shrink()
                .truncate(),
        );

    let suggest = s.settings.autosuggest;
    let label = "Learn from the server's history";
    let learn = toggle(t, label, s.settings.autosuggest_import, suggest, |s, on, _| {
        s.update_settings(|all| all.autosuggest_import = on);
    });
    let about = "On the first connect to a host, read its bash, zsh and fish history so suggestions work from the start.";
    let learn = setting(t, true, row_text(t, label, row_desc(t, about)), Some(learn));

    let clear = button(t, Btn::Secondary, None, "Clear history").on_press(|s: &mut State, _: &mut Tx| clear_history(s));
    let about = "What suggestions come from, for every host.";
    let label = "Bold text uses bold weight";
    let bold = toggle(t, label, s.real_bold(), true, |s, on, _| s.set_real_bold(on));
    col()
        .child(setting(t, false, row_text(t, "Font size", row_desc(t, format!("{size} px"))), Some(slider)))
        .child(sample)
        .child(switch_row(
            s,
            false,
            "Notify when a command finishes",
            "When a command that ran for 10 seconds or more ends in a tab you aren't looking at, or a program there rings \
             the bell, say so. Outside LiteTerm this is a desktop notification.",
            |all| &mut all.notify_command_done,
        ))
        .child(switch_row(
            s,
            true,
            "Stay awake while a command runs",
            "Keep the computer from going to sleep on its own while a tab runs a command, so a long build or an agent \
             isn't cut off. Closing the lid still puts it to sleep.",
            |all| &mut all.keep_awake,
        ))
        .child(switch_row(
            s,
            true,
            "Suggest commands as you type",
            "Show the rest of a command you ran on this host before, in grey, the way fish does. → or End takes it, \
             Alt+→ one word. Kept on this computer only.",
            |all| &mut all.autosuggest,
        ))
        .child(if suggest { learn } else { learn.opacity(0.55) })
        // This button follows its words
        .child(setting(t, true, row_text(t, "Command history", row_desc(t, about)), Some(clear)).justify_start())
        .child(setting(
            t,
            true,
            row_text(t, label, row_desc(t, "Draw SGR bold with the heavy face, as Windows Terminal does here.")),
            Some(bold),
        ))
}
