//! The window: top bar, navigation, the open view, and what floats above.

mod rail;
mod toasts;
mod topbar;

use crate::dialogs;
use crate::state::{State, View};
use crate::theme::{R_SM, SM, TOPBAR};
use crate::ui::{menu, select};
use crate::views;
use rune::{Cursor, Cx, El, HelpLook, col, row};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    s.ui.system_dark.set(cx.system_dark());
    let t = s.theme();
    cx.foreground(t.text_1);
    cx.press_cursor(Cursor::Pointer);
    cx.focus_ring(2.0, 1.0, t.border_focus);
    // Enter presses the focused button, as on a web page
    cx.press_on_return();
    // As WebView2 draws `title`: a small bordered box under the pointer
    cx.help_look(
        HelpLook::system(t.dark).fill(t.bg_surface_2).ink(t.text_1).ring(1.0, t.border_strong).radius(R_SM).font(SM),
    );

    let main = match s.ui.view {
        View::Hosts if s.settings.hosts_layout == "classic" => views::hosts_classic::view(s, cx),
        View::Hosts => views::hosts::view(s, cx),
        View::Keychain => views::keychain::view(s, cx),
        View::Forwards => views::forwards::view(s, cx),
        View::Snippets => views::snippets::view(s, cx),
        View::Notes => views::notes::view(s, cx),
        View::Known => views::known::view(s, cx),
        View::Logs => views::logs::view(s, cx),
        View::Sftp => views::sftp::view(s, cx),
        View::Session(id) => views::session::view(s, cx, id),
    };

    // Every page is one of its own; the tabs share theirs
    let page = match s.ui.view {
        View::Session(_) => "page-session".to_string(),
        view => format!("page-{view:?}"),
    };
    let main = col().key(page).w_full().h_full().child(main);

    let (_, h) = cx.window_size();
    let window = col()
        .w_full()
        .h_full()
        .fill(t.bg)
        // Views and values change at once; what opens and closes over them
        // asks for its own motion
        .instant_changes()
        .child(topbar::view(s, cx))
        .child(
            row()
                .w_full()
                .h(h - TOPBAR)
                .items_stretch()
                .child(rail::view(s, cx))
                .child(col().key("main").grow(1.0).min_w(0.0).h_full().child(main)),
        )
        .children(dialogs::layers(s, cx))
        .child(toasts::view(s, cx))
        .children(select::layer(s, cx))
        .children(menu::layer(s, cx));
    if s.ui.view == View::Sftp { views::sftp::takes_files(window) } else { window }
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use crate::sessions::Kind;
    use crate::testing::Ui;
    use liteterm_core::ssh::pool::StatusEvent;
    use rune::{Key, Mods};

    fn focused(ui: &Ui) -> Option<String> {
        ui.0.elements().iter().find(|e| e.focused).and_then(|e| e.label.clone())
    }

    #[test]
    fn the_keyboard_goes_back_to_the_terminal_after_a_dialog() {
        let mut ui = Ui::new(|_| {});
        ui.0.update(|s, tx| {
            s.attach(1, Kind::Ssh, Some(1), "web-01".into(), "192.0.2.10".into(), None, false, tx);
            let connected = StatusEvent {
                session_id: 1,
                status: "connected".into(),
                error: None,
                attempt: None,
                max_attempts: None,
                retry_in_ms: None,
                reason: None,
            };
            s.session_status(connected, tx);
        });
        ui.settle();
        let back = |ui: &Ui, after: &str| assert_eq!(focused(ui).as_deref(), Some("Terminal for web-01"), "{after}");
        back(&ui, "connecting");
        ui.0.update(|s, _| s.confirm("Sure?", "", "Do it", true, |_, _| {}));
        ui.settle();
        assert_ne!(focused(&ui).as_deref(), Some("Terminal for web-01"));
        ui.click("Cancel");
        back(&ui, "a question");
        // One dialog that opens another
        ui.0.update(|s, tx| s.open_palette(tx));
        ui.settle();
        ui.type_text("settings");
        ui.key(Key::Enter);
        assert!(ui.s().dialogs.settings.is_some());
        ui.key(Key::Escape);
        back(&ui, "the settings");
        ui.press(Key::Text("q".into()), Mods { alt: true, ..Mods::default() });
        assert_eq!(focused(&ui).as_deref(), Some("Note title"));
        ui.key(Key::Escape);
        back(&ui, "a quick note");
    }

    #[test]
    fn tab_goes_through_the_title_bar_then_the_navigation() {
        let mut ui = Ui::new(|_| {});
        let mut seen = vec![];
        for _ in 0..7 {
            ui.key(Key::Tab);
            seen.extend(focused(&ui));
        }
        let bar = ["Collapse navigation", "New session", "Privacy mode", "Minimize", "Maximize", "Close", "Hosts"];
        assert_eq!(seen, bar);
    }
}
