//! LiteTerm: an SSH client. The interface is drawn by Rune; sessions, files,
//! storage and sync live in `liteterm-core`.

// Release builds on Windows open no console window
#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

mod actions;
mod backend;
mod cloud;
mod data;
mod dialogs;
mod editor;
#[cfg(feature = "fixtures")]
mod fixtures;
mod icons;
mod logic;
mod notice;
mod prefs;
#[cfg(feature = "fixtures")]
mod scenes;
mod sessions;
mod shell;
mod smart;
mod state;
mod term;
#[cfg(all(test, feature = "fixtures"))]
mod testing;
mod theme;
mod ui;
mod updater;
mod vaults;
mod views;

use backend::Backend;
use liteterm_core::{Config, applog, paths};
use prefs::Prefs;
use rune::{App, AppSpec, ImageLimits, Titlebar, Tx};
use state::State;

const SANS: &str = "system-ui, Segoe UI Variable Text, Segoe UI, sans-serif";
const MONO: &str = "ui-monospace, Cascadia Code, Cascadia Mono, Consolas, Menlo, DejaVu Sans Mono, monospace";

/// The clouds under the navigation, decoded
async fn rail_art() -> Option<(u32, u32, Vec<u8>)> {
    let png: &[u8] = include_bytes!("../assets/rail-art.png");
    rune::decode_rgba_scaled(png, 616, ImageLimits::default()).await.ok()
}

fn spec() -> AppSpec<State> {
    AppSpec {
        min_size: Some((900.0, 560.0)),
        families: (SANS, MONO),
        on_key: Some(views::on_key),
        #[cfg(feature = "fixtures")]
        scenes: scenes::ALL,
        #[cfg(feature = "fixtures")]
        init: fixtures::state,
        ..AppSpec::new("LiteTerm", (1200.0, 760.0), State::default, shell::view)
    }
}

/// The app ends, whichever way: its window closed, Quit, an update, a logout
fn quitting(s: &mut State, _: &mut Tx) {
    s.flush();
}

fn focus_changed(s: &mut State, focused: bool, tx: &mut Tx) {
    s.ui.window_focused = focused;
    s.terminals_window_focus(focused, tx);
}

fn main() {
    // First thing: the installed build has no console, so a panic would
    // otherwise leave nothing behind (see applog.rs)
    applog::install_panic_hook();

    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    // Elsewhere the desktop finds it through the app's desktop entry or
    // bundle; X11 without one shows this
    #[cfg(target_os = "linux")]
    let _ = rune::set_app_icon(include_bytes!("../icons/128x128@2x.png").as_slice());

    let app = App::new(spec())
        .app_id("com.liteterm.app")
        // The top bar has its own window buttons, except on macOS
        .titlebar(Titlebar::new(theme::TOPBAR).controls(cfg!(target_os = "macos")).own_frame(true))
        .centered()
        // Edit and Window in the macOS menu bar; the open and save panels need Edit
        .standard_menus()
        // A mistake in one page must not end the sessions in the others
        .recover_panics(true)
        .srgb_blend(true)
        .on_key_capture(actions::on_key)
        .on_quit(quitting)
        .on_focus(focus_changed)
        .on_ime(|s: &mut State, ime, tx| s.terminal_ime(ime, tx) || editor::body::on_ime(s, ime, tx))
        .on_field_menu(ui::menu::for_field)
        .on_file_drag(State::files_dragged);
    if cfg!(feature = "fixtures") {
        return app.run();
    }

    let rt = tokio::runtime::Runtime::new().expect("start the async runtime");
    let ui = app.handle();
    let config = Config {
        data_dir: paths::data_dir().expect("find the user's data folder"),
        cache_dir: paths::cache_dir().expect("find the user's cache folder"),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let prefs = config.data_dir.join("ui.json");
    let events = ui.clone();
    let core = {
        let _in = rt.enter();
        liteterm_core::start(config, move |event| {
            events.update(move |s, tx| s.on_event(event, tx));
        })
    };
    let core = match core {
        Ok(core) => core,
        Err(e) => {
            applog::write(&format!("could not start: {e}"));
            eprintln!("LiteTerm could not start: {e}");
            std::process::exit(1);
        }
    };
    notice::setup();

    let be = Backend::new(core, rt.handle().clone(), ui);
    app.init(move || {
        let mut s = State { be, prefs: Prefs::load(prefs), ..State::default() };
        s.load_privacy();
        s.be.call(|_| rail_art(), |s, art, _| s.set_rail_art(art));
        s.load_all();
        s.load_cloud();
        s.check_update(true);
        s
    })
    .run();
    // Sessions and tunnels end with the window
    rt.shutdown_background();
}
