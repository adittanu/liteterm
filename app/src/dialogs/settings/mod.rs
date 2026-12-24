//! `SettingsDialog`: sections at the left, the open one at the right.

pub mod account;
mod appearance;
pub mod shortcuts;
pub mod teams;
mod terminal;
#[cfg(all(test, feature = "fixtures"))]
mod tests;

use crate::icons::{self, Lucide};
use crate::logic::privacy::PrivacyStyle;
use crate::logic::shortcuts::keys;
use crate::state::State;
use crate::theme::{R_LG, R_MD, SM, StyleExt, Theme, XS};
use crate::ui::modal::Modal;
use crate::ui::{self, HOVER, InkExt, PRESS, lucide, scroll};
use liteterm_core::Core;
use liteterm_core::store::models::AppSettings;
use rune::{Color, Curve, Cx, Easing, El, Spring, Transition, Tx, col, el, row, text};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    General,
    Appearance,
    Terminal,
    Shortcuts,
    Account,
    Teams,
}

const TABS: [(Tab, &str, &Lucide); 6] = [
    (Tab::General, "General", &icons::SLIDERS_HORIZONTAL),
    (Tab::Appearance, "Appearance", &icons::PALETTE),
    (Tab::Terminal, "Terminal", &icons::TERMINAL_SQUARE),
    (Tab::Shortcuts, "Shortcuts", &icons::KEYBOARD),
    (Tab::Account, "Account & sync", &icons::CLOUD),
    (Tab::Teams, "Teams", &icons::USERS),
];

#[derive(Default)]
pub struct Settings {
    recording: Option<shortcuts::Recording>,
    pub account: account::Section,
    pub teams: teams::Section,
}

impl State {
    pub fn open_settings(&mut self, tx: &mut Tx) {
        tx.animated();
        self.dialogs.settings = Some(Settings::default());
        self.open_settings_tab(self.dialogs.settings_tab, tx);
    }

    fn open_settings_tab(&mut self, tab: Tab, tx: &mut Tx) {
        let Some(d) = &mut self.dialogs.settings else { return };
        d.recording = None;
        self.dialogs.settings_tab = tab;
        match tab {
            Tab::Account => account::entered(self, tx),
            Tab::Teams => teams::entered(self, tx),
            _ => {}
        }
    }

    /// The account signed in or out, or its vault was locked or opened: the
    /// sections start over
    pub fn cloud_state_changed(&mut self) {
        account::state_changed(self);
        teams::state_changed(self);
    }
}

fn close(s: &mut State, _: &mut Tx) {
    s.dialogs.settings = None;
}

// ---- requests of the account and teams sections ----

/// What a section is doing, one thing at a time, and what went wrong with it
#[derive(Default)]
struct Work {
    busy: bool,
    error: Option<String>,
    /// Tells an answer for a section that was closed since
    id: u64,
}
type Find = fn(&mut State) -> Option<&mut Work>;

impl Work {
    fn new() -> Work {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Work { id: NEXT.fetch_add(1, Ordering::Relaxed), ..Work::default() }
    }

    /// Busy from here to [`Work::end`]; `None` when something runs already
    fn start(s: &mut State, find: Find) -> Option<u64> {
        let w = find(s).filter(|w| !w.busy)?;
        w.busy = true;
        w.error = None;
        Some(w.id)
    }
    /// What [`Work::start`] began is over. An error is shown under the section.
    fn end(s: &mut State, find: Find, id: u64, error: Option<String>) {
        if let Some(w) = find(s).filter(|w| w.id == id) {
            w.busy = false;
            w.error = error;
        }
    }

    /// Run `job` unless something runs already, then `done` with what it
    /// returned
    fn run<T, Fut>(
        s: &mut State,
        find: Find,
        job: impl FnOnce(Core) -> Fut + Send + 'static,
        done: impl FnOnce(&mut State, T, &mut Tx) + Send + 'static,
    ) where
        T: Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        let Some(id) = Self::start(s, find) else { return };
        s.call(job, move |s, result, tx| {
            let error = result.map(|v| done(s, v, tx)).err();
            Self::end(s, find, id, error);
        });
    }
}

// ---- parts every section is made of ----

/// `.row-text`
fn row_text(t: &Theme, label: &str, desc: El) -> El {
    col().shrink().min_w(0.0).gap(2.0).child(text(label.to_string()).font(SM.w(500.0)).color(t.text_1).wrap()).child(desc)
}
/// `.row-desc`
fn row_desc(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(XS).color(t.text_3).wrap()
}
/// `.row`: a setting and its control at the right end. `line`: another row is
/// above it.
fn setting(t: &Theme, line: bool, words: El, control: Option<El>) -> El {
    let r = row().w_full().items_center().justify_between().gap(16.0).py(12.0).child(words).children(control);
    if line { r.border_sides([1.0, 0.0, 0.0, 0.0], t.border).border_layout() } else { r }
}

/// `.switch`, in the accent colour. Off limits when not `enabled`.
fn toggle(t: &Theme, label: &str, on: bool, enabled: bool, set: impl Fn(&mut State, bool, &mut Tx) + 'static) -> El {
    let thumb = el()
        .absolute(if on { 18.0 } else { 2.0 }, 2.0)
        .size(16.0, 16.0)
        .radius(8.0)
        .fill(Color::WHITE)
        .shadow(1.0, 2.0, Color::BLACK.alpha(0.3));
    row()
        .size(36.0, 20.0)
        .radius(10.0)
        .fill(if on { t.accent } else { t.bg_active })
        .animated_changes()
        .motion(Spring::new(0.15, 0.0))
        .cursor(ui::HAND)
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .focus_ring(2.0, 2.0, t.border_focus)
        .disabled(!enabled)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            tx.animated();
            set(s, !on, tx);
        })
        .child(thumb)
}

/// A yes or no among the stored settings
fn switch_row(
    s: &State,
    line: bool,
    label: &str,
    desc: impl Into<String>,
    of: fn(&mut AppSettings) -> &mut bool,
) -> El {
    let t = s.theme();
    let on = *of(&mut s.settings.clone());
    let control = toggle(t, label, on, true, move |s, on, _| s.update_settings(|all| *of(all) = on));
    setting(t, line, row_text(t, label, row_desc(t, desc)), Some(control))
}

/// A card to pick one of several looks
fn choice(t: &Theme, on: bool, label: &str) -> El {
    let c = col()
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .radius(R_LG)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.bg_hover)
        .hover_motion(HOVER, HOVER)
        .border(1.0, if on { t.accent } else { t.border })
        .border_layout()
        .press_scale(0.98)
        .press_motion(PRESS, PRESS)
        .role("radio")
        .label(label.to_string())
        .checked(on)
        .focusable(true);
    if on { c.outline(3.0, 0.0, t.accent_bg) } else { c }
}

/// `.desc`, no wider than 60 characters
fn desc(t: &Theme, content: impl Into<String>) -> El {
    text(content.into()).font(XS.leading(1.5)).color(t.text_3).wrap().max_w(378.0)
}
fn intro(t: &Theme, label: &str, content: &str) -> El {
    col().w_full().gap(4.0).child(text(label.to_string()).font(SM.w(500.0)).color(t.text_1)).child(desc(t, content))
}
/// `.notice`
fn notice(t: &Theme, content: impl Into<String>) -> El {
    row()
        .w_full()
        .px(10.0)
        .py(8.0)
        .radius(R_MD)
        .fill(t.warning_bg)
        .role("status")
        .child(text(content.into()).font(XS).color(t.text_1).shrink().wrap())
}
/// `.form`
fn form(children: impl IntoIterator<Item = El>) -> El {
    col().w_full().max_w(360.0).gap(12.0).children(children)
}
/// `.actions`
fn actions(buttons: impl IntoIterator<Item = El>) -> El {
    row().w_full().flex_wrap().gap(8.0).children(buttons)
}

// ---- the dialog ----

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.settings.as_ref()?;
    let t = s.theme();
    let open = s.dialogs.settings_tab;
    let (_, h) = cx.window_size();

    let nav = col()
        .w(168.0)
        .h_full()
        .gap(2.0)
        .px(8.0)
        .pt(8.0)
        .pb(12.0)
        .fill(t.bg)
        .corners([0.0, 0.0, 0.0, R_LG])
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .border_layout()
        .role("navigation")
        .label("Settings sections")
        .children(TABS.iter().map(|&(tab, label, icon)| nav_item(t, label, icon, tab == open, tab)))
        .child(rune::spacer())
        .child(row().px(8.0).pt(8.0).child(
            text(concat!("LiteTerm ", env!("CARGO_PKG_VERSION"))).font(XS).color(t.text_4),
        ));

    let page = match open {
        Tab::General => general(s),
        Tab::Appearance => appearance::view(s),
        Tab::Terminal => terminal::view(s),
        Tab::Shortcuts => shortcuts::view(s, d.recording.as_ref()),
        Tab::Account => account::view(s, &d.account),
        Tab::Teams => teams::view(s, &d.teams),
    };
    // The section that is left goes before the new one comes
    let fade = Curve::tween(0.12, Easing::EASE);
    let page = col().w_full().h_full().px(24.0).py(16.0).child(page.w_full().instant_changes());
    let pane = scroll(t, &format!("settings-{open:?}"), page)
        .animated_changes()
        .transition(Transition::opacity())
        .transition_motion(fade, fade)
        .enter_delay(0.12);
    let body = row()
        .w_full()
        .h((h - 220.0).clamp(300.0, 460.0))
        .items_stretch()
        .child(nav)
        .child(col().grow(1.0).min_w(0.0).h_full().mount_whole().child(pane));
    Some(Modal::new("settings", "Settings", 700.0).flush().view(s, cx, close, body))
}

fn nav_item(t: &Theme, label: &str, icon: &'static Lucide, on: bool, tab: Tab) -> El {
    let ink = if on { (t.text_1, t.text_1) } else { (t.text_2, t.text_1) };
    row()
        .key(label.to_string())
        .w_full()
        .items_center()
        .gap(9.0)
        .px(10.0)
        .py(7.0)
        .radius(R_MD)
        .fill(if on { t.bg_surface_3 } else { Color::TRANSPARENT })
        .hover_fill(if on { t.bg_surface_3 } else { t.bg_hover })
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .role("tab")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .on_press(move |s: &mut State, tx: &mut Tx| s.open_settings_tab(tab, tx))
        .child(lucide(icon, 15.0, 1.5).ink(ink))
        .child(text(label.to_string()).font(SM.w(500.0)).ink(ink))
}

fn general(s: &State) -> El {
    let t = s.theme();
    let privacy = format!(
        "Hide host names, addresses, logins and group names so a screenshot is safe to share. Only the screen changes; \
         your hosts stay as they are. Toggle it from the eye in the title bar or with {}.",
        keys("privacyMode", &s.settings)
    );
    let on = s.privacy.enabled;
    let hide = toggle(t, "Privacy mode", on, true, |s, _, _| s.toggle_privacy());
    let style = |style: PrivacyStyle, name: &str, sample: &str, about: &str| {
        let sample = text(sample.to_string()).font(XS.mono()).color(t.text_2);
        choice(t, s.privacy.style == style, name)
            .gap(4.0)
            .px(12.0)
            .py(10.0)
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.privacy.style = style;
                s.save_privacy();
            })
            .child(text(name.to_string()).font(SM.w(600.0)).color(t.text_1))
            .child(if style == PrivacyStyle::Blur { sample.blur(3.0) } else { sample })
            .child(text(about.to_string()).font(XS.leading(1.4)).color(t.text_3).wrap())
    };
    col()
        .child(switch_row(
            s,
            false,
            "Auto-fill sudo password",
            "Answer sudo password prompts with the host's saved password (only when the login user matches).",
            |all| &mut all.auto_sudo_password,
        ))
        .child(switch_row(
            s,
            true,
            "Reconnect dropped sessions",
            "When the network drops or the PC wakes from sleep, redial SSH sessions in the same tab — scrollback stays \
             put. Retries for about 3½ minutes.",
            |all| &mut all.auto_reconnect,
        ))
        .child(switch_row(
            s,
            true,
            "Confirm file deletion",
            "Ask before deleting files or folders in the SFTP file browser.",
            |all| &mut all.confirm_delete_file,
        ))
        .child(setting(t, true, row_text(t, "Privacy mode", row_desc(t, privacy)), Some(hide)))
        .child(
            row()
                .w_full()
                .items_stretch()
                .gap(12.0)
                .pb(12.0)
                .role("radiogroup")
                .label("Privacy mode style")
                .child(style(
                    PrivacyStyle::Dummy,
                    "Dummy names",
                    "deploy@server-01",
                    "Swap in stand-ins that keep the screenshot readable",
                ))
                .child(style(
                    PrivacyStyle::Blur,
                    "Blur",
                    "admin@prod-db-01",
                    "Keep the real text, blurred where it sits",
                )),
        )
}
