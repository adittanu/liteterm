//! `ForwardDialog`: a port forward to add or change. One form for every type;
//! what each port means depends on it, see `PortForward::kind`.

use crate::icons::{self, Lucide};
use crate::logic::forwards::{DEFAULT_SOCKS_PORT, FORWARD_KINDS, kind_of};
use crate::logic::hosts::is_ssh;
use crate::logic::platform::{THIS_COMPUTER, THIS_COMPUTER_LOWER};
use crate::state::{State, act};
use crate::theme::{BASE, R_MD, SM, StyleExt, XS};
use crate::ui::form::{self, Input, Tab, field_for, hint};
use crate::ui::modal::{Modal, actions};
use crate::ui::select::{Choice, select_field};
use crate::ui::{Btn, Part, button, enabled, lucide, pv, pv_rich, pv_whole_then};
use liteterm_core::store::models::PortForward;
use rune::{Cx, El, TextEdit, TextStyle, Tx, col, row, text};

pub struct ForwardDialog {
    /// The one being changed; `None`: a new one
    saved: Option<PortForward>,
    kind: &'static str,
    host: i64,
    name: TextEdit,
    local_port: TextEdit,
    remote_host: TextEdit,
    remote_port: TextEdit,
    auto_start: bool,
    /// Fields left once: only then is it said what is wrong with them
    touched: Vec<Field>,
    submitted: bool,
    saving: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    LocalPort,
    RemoteHost,
    RemotePort,
}

impl State {
    /// `None`: a new one
    pub fn open_forward(&mut self, saved: Option<PortForward>, tx: &mut Tx) {
        let f = saved.as_ref();
        let port = |port: Option<i64>| TextEdit::new(port.map_or(String::new(), |p| p.to_string()));
        let first = self.data.hosts.iter().find(|h| is_ssh(h) && self.can_edit(h.team_id.as_deref()));
        let dialog = ForwardDialog {
            kind: f.map_or("local", |f| kind_of(&f.kind).id),
            host: f.map(|f| f.host_id).or(first.map(|h| h.id)).unwrap_or(0),
            name: TextEdit::new(f.map_or("", |f| &f.name)),
            local_port: port(f.map(|f| f.local_port)),
            remote_host: TextEdit::new(f.map(|f| f.remote_host.as_str()).filter(|h| !h.is_empty()).unwrap_or("localhost")),
            remote_port: port(f.filter(|f| f.kind != "dynamic").map(|f| f.remote_port)),
            auto_start: f.is_some_and(|f| f.auto_start),
            touched: vec![],
            submitted: false,
            saving: false,
            saved,
        };
        tx.animated();
        self.dialogs.forward = Some(dialog);
    }

    fn forward_host(&self, d: &ForwardDialog) -> &str {
        self.data.host(d.host).map_or("host", |h| &h.label)
    }
}

fn port_error(raw: &str, required: bool) -> Option<&'static str> {
    let raw = raw.trim();
    if raw.is_empty() {
        return required.then_some("Required");
    }
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Some("Numbers only");
    }
    (!raw.parse().is_ok_and(|n: u16| n > 0)).then_some("Use 1–65535")
}

impl ForwardDialog {
    /// An empty second port mirrors the first, the way `ssh -L 5432:db:5432`
    /// usually reads: local mirrors the remote port, remote's destination
    /// port mirrors the server's. A SOCKS proxy without a port takes 1080.
    fn effective_local(&self) -> String {
        match (self.local_port.text.trim(), self.kind) {
            ("", "dynamic") => DEFAULT_SOCKS_PORT.to_string(),
            ("", _) => self.remote_port.text.trim().into(),
            (own, _) => own.into(),
        }
    }

    fn effective_name(&self, host: &str) -> String {
        if !self.name.text.trim().is_empty() {
            return self.name.text.trim().into();
        }
        let dest = match self.remote_host.text.trim() {
            "" => "localhost",
            dest => dest,
        };
        let (port, local) = (or_dots(&self.remote_port.text), self.effective_local());
        match self.kind {
            "dynamic" => format!("{host} SOCKS :{local}"),
            "remote" => format!("{host} :{port} to {dest}:{}", or_dots(&local)),
            _ => format!("{host} {dest}:{port}"),
        }
    }

    fn error(&self, field: Field) -> Option<&'static str> {
        let dynamic = self.kind == "dynamic";
        match field {
            Field::LocalPort => port_error(&self.local_port.text, false),
            _ if dynamic => None,
            Field::RemoteHost => self.remote_host.text.trim().is_empty().then_some("Required"),
            Field::RemotePort => port_error(&self.remote_port.text, true),
        }
    }
    /// [`Self::error`], once there was a chance to type
    fn shown_error(&self, field: Field) -> Option<&'static str> {
        self.error(field).filter(|_| self.submitted || self.touched.contains(&field))
    }

    fn row(&self, host: &str) -> PortForward {
        let dynamic = self.kind == "dynamic";
        let number = |port: &str| port.trim().parse().unwrap_or(0);
        PortForward {
            id: self.saved.as_ref().map_or(0, |f| f.id),
            host_id: self.host,
            name: self.effective_name(host),
            kind: self.kind.into(),
            local_port: number(&self.effective_local()),
            remote_host: if dynamic { String::new() } else { self.remote_host.text.trim().into() },
            remote_port: if dynamic { 0 } else { number(&self.remote_port.text) },
            auto_start: self.auto_start,
            team_id: None,
        }
    }
}

fn or_dots(value: &str) -> &str {
    match value.trim() {
        "" => "…",
        value => value,
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    tx.animated();
    s.dialogs.forward = None;
}

fn save(s: &mut State, _: &mut Tx) {
    let Some(d) = &mut s.dialogs.forward else { return };
    d.submitted = true;
    let wrong = [Field::LocalPort, Field::RemoteHost, Field::RemotePort].into_iter().any(|f| d.error(f).is_some());
    if wrong || d.host == 0 || d.saving {
        return;
    }
    d.saving = true;
    let Some(d) = &s.dialogs.forward else { return };
    let row = d.row(s.forward_host(d));
    s.save_forward(row, |s, result, tx| {
        // It may have been closed, and another opened, while this was saved
        let mine = s.dialogs.forward.as_mut().filter(|d| d.saving);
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

// ---- drawing ----

fn edit(s: &mut State, pick: fn(&mut ForwardDialog) -> &mut TextEdit) -> &mut TextEdit {
    match &mut s.dialogs.forward {
        Some(d) => pick(d),
        None => &mut s.ui.spare_edit,
    }
}

/// A text field that shows what is wrong with it once it was left
fn checked<'a>(input: Input<'a>, d: &ForwardDialog, field: Field) -> Input<'a> {
    input.invalid(d.shown_error(field).is_some()).with(|f| {
        f.on_submit(save).on_focus_change(move |s: &mut State, focused, _: &mut Tx| {
            let focused = focused || s.in_field_menu();
            if let Some(d) = s.dialogs.forward.as_mut().filter(|d| !focused && !d.touched.contains(&field)) {
                d.touched.push(field);
            }
        })
    })
}

pub fn view(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let d = s.dialogs.forward.as_ref()?;
    let t = s.theme();
    let host = s.forward_host(d);
    let (local, dynamic, remote) = (d.kind == "local", d.kind == "dynamic", d.kind == "remote");
    // What is wrong with the field, else what it is for
    let below = |field: Field, about: Option<El>| match d.shown_error(field) {
        Some(e) => Some(form::error(t, e)),
        None => about,
    };
    let pair = |wide: El, narrow: El| row().w_full().items_start().gap(12.0).child(wide.grow(1.0).min_w(0.0)).child(narrow.w(120.0));

    let kinds = FORWARD_KINDS.iter().map(|k| {
        let on = d.kind == k.id;
        let pick = act(|s, _| {
            if let Some(d) = &mut s.dialogs.forward {
                d.kind = k.id;
            }
        });
        let flag = text(k.flag).font(XS.w(500.0).mono()).color(if on { t.text_3 } else { t.text_4 });
        form::auth_option(t, Tab { icon: None, label: k.label.into(), on, act: pick }).help(k.hint).child(flag)
    });
    let kinds = form::auth_toggle_of(t, kinds).role("radiogroup").label("Forward type");

    let choices = s.data.hosts.iter().filter(|h| {
        // A forward is in its host's vault: an existing one keeps to its
        // vault, and a team this account only views gets no new ones
        is_ssh(h)
            && match &d.saved {
                Some(f) => h.team_id == f.team_id,
                None => s.can_edit(h.team_id.as_deref()),
            }
    });
    let choices = choices.map(|h| Choice::new(h.id, &h.label).hint(&h.address)).collect();
    let mut through = select_field(s, "Through host", "forward-host", choices, &d.host, |s, id, _| {
        if let Some(d) = &mut s.dialogs.forward {
            d.host = id;
        }
    });
    if d.submitted && d.host == 0 {
        through = through.child(form::error(t, "Choose a host"));
    }

    let mut body = col()
        .w_full()
        .gap(16.0)
        .child(col().w_full().gap(4.0).child(kinds).child(hint(t, kind_of(d.kind).hint)))
        .child(route(s, d, host))
        .child(through);

    let remote_port = |hint: &str| {
        let input = Input::mono(t, "forward-remote-port", &d.remote_port, |s| edit(s, |d| &mut d.remote_port));
        checked(input.placeholder(t, hint), d, Field::RemotePort)
    };
    let local_port = |label: &str, hint: &str| {
        let input = Input::mono(t, "forward-local-port", &d.local_port, |s| edit(s, |d| &mut d.local_port));
        checked(input.label(label).placeholder(t, hint), d, Field::LocalPort)
    };
    let typed_remote = d.remote_port.text.trim();
    if remote {
        // The port the server opens comes first
        let about = pv_rich(s, XS, &[
            Part::plain("Programs on ", t.text_3),
            Part::pv(host, t.text_3),
            Part::plain(" connect to localhost on this port", t.text_3),
        ]);
        let port = remote_port("8080").label("Server port").view(s).max_w(160.0);
        body = body.child(
            field_for(t, "Server port", "forward-remote-port", port).children(below(Field::RemotePort, Some(about))),
        );
    }
    if !dynamic {
        let dest = Input::mono(t, "forward-remote-host", &d.remote_host, |s| edit(s, |d| &mut d.remote_host));
        let dest = checked(dest.label("Destination host").placeholder(t, "localhost").private(), d, Field::RemoteHost);
        let seen = if remote { format!("As seen from {THIS_COMPUTER_LOWER}") } else { "As seen from the SSH host".into() };
        let dest = field_for(t, "Destination host", "forward-remote-host", dest.view(s))
            .children(below(Field::RemoteHost, Some(hint(t, seen))));
        let port = if local {
            field_for(t, "Port", "forward-remote-port", remote_port("5432").label("Port").view(s))
                .children(below(Field::RemotePort, None))
        } else {
            let mirrored = if typed_remote.is_empty() { "3000" } else { typed_remote };
            field_for(t, "Port", "forward-local-port", local_port("Port", mirrored).view(s))
                .children(below(Field::LocalPort, Some(hint(t, "Empty = same"))))
        };
        body = body.child(pair(dest, port).key("destination"));
    }

    let name = Input::new(t, "forward-name", &d.name, |s| edit(s, |d| &mut d.name))
        .label("Name")
        .placeholder(t, &s.pv(&d.effective_name(host)))
        .private()
        .with(|f| f.on_submit(save));
    let name = field_for(t, "Name", "forward-name", name.view(s));
    let named = if remote {
        pair(name, col())
    } else {
        let default = DEFAULT_SOCKS_PORT.to_string();
        let (mirrored, empty) = match typed_remote {
            _ if dynamic => (default.as_str(), format!("Empty = {default}")),
            "" => ("same", "Empty = same".into()),
            port => (port, "Empty = same".into()),
        };
        let port = field_for(t, "Local port", "forward-local-port", local_port("Local port", mirrored).view(s));
        pair(name, port.children(below(Field::LocalPort, Some(hint(t, empty)))))
    };
    body = body.child(named.key("named"));

    let note = SM.leading(1.5);
    if dynamic {
        let proxy = format!("localhost:{}", d.effective_local());
        body = body.child(pv_rich(s, note, &[
            Part::plain("Point a browser or app at the SOCKS5 proxy ", t.text_3),
            Part::plain(&proxy, t.text_2).mono(),
            Part::plain(". Its connections leave from ", t.text_3),
            Part::pv(host, t.text_3),
            Part::plain(", so sites see that server's address.", t.text_3),
        ]).key("note"));
    } else if remote {
        body = body.child(pv_rich(s, note, &[
            Part::plain("The server's sshd must allow forwarding (", t.text_3),
            Part::plain("AllowTcpForwarding", t.text_2).mono(),
            Part::plain(", the default). Only programs on the server itself can reach the port.", t.text_3),
        ]).key("note"));
    }

    let auto_start = pv_rich(s, BASE, &[
        Part::plain("Start automatically ", t.text_1),
        Part::plain("whenever ", t.text_3),
        Part::pv(host, t.text_3),
        Part::plain(" connects", t.text_3),
    ]);
    let label = format!("Start automatically whenever {} connects", s.pv(host));
    let auto_start = form::check_with(t, d.auto_start, true, label, auto_start.shrink())
        .w_full()
        .gap(8.0)
        .on_press(|s: &mut State, _: &mut Tx| {
            if let Some(d) = &mut s.dialogs.forward {
                d.auto_start = !d.auto_start;
            }
        })
        .on_key(form::enter(save));

    let (title, label) = match d.saved {
        Some(_) => ("Edit Forward", "Save changes"),
        None => ("New Forward", "Add forward"),
    };
    let label = if d.saving { "Saving…" } else { label };
    let body = body.child(auto_start).child(
        actions([
            button(t, Btn::Ghost, None, "Cancel").on_press(close),
            enabled(button(t, Btn::Primary, None, label), !d.saving).on_press(save),
        ])
        .pt(4.0),
    );
    Some(Modal::new("forward", title, 520.0).view(s, cx, close, body))
}

/// The way a connection goes, drawn as it is typed
fn route(s: &State, d: &ForwardDialog, host: &str) -> El {
    const LABEL: TextStyle = TextStyle::new(10.0, 600.0).lh(14.5).tracking(0.4);
    let t = s.theme();
    let node = |icon: &'static Lucide, via: bool, label: &str, value: El| {
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .child(text(label.to_uppercase()).font(LABEL).color(t.text_4))
            .child(row().w_full().min_w(0.0).child(value));
        let icon = lucide(icon, 14.0, 1.5).color(if via { t.accent } else { t.text_3 });
        row().grow(1.0).min_w(0.0).items_center().gap(6.0).child(icon).child(words)
    };
    let arrow = |icon| lucide(icon, 14.0, 1.5).color(t.text_4);
    let words = |value: String| text(value).font(SM).color(t.text_1).shrink().truncate();
    let code = |value: String| text(value).font(SM.mono()).color(t.text_1);
    let dest = |port: &str| {
        let at = match d.remote_host.text.trim() {
            "" => "…".into(),
            at => s.privacy.host_text(at),
        };
        pv_whole_then(s, &at, &format!(":{}", or_dots(port)), SM.mono(), t.text_1)
    };
    let (local, remote) = (d.effective_local(), &d.remote_port.text);
    let through = || node(&icons::SERVER, true, "via SSH", pv(s, host, SM, t.text_1));
    let parts = match d.kind {
        "remote" => {
            let listens = pv(s, &format!("{host}:{}", or_dots(remote)), SM.mono(), t.text_1);
            [
                node(&icons::SERVER, true, "Listens on", listens),
                arrow(&icons::ARROW_LEFT),
                node(&icons::LAPTOP, false, &format!("via {THIS_COMPUTER_LOWER}"), words("SSH".into())),
                arrow(&icons::ARROW_RIGHT),
                node(&icons::GLOBE, false, "Destination", dest(&local)),
            ]
        }
        "dynamic" => [
            node(&icons::APP_WINDOW, false, "SOCKS proxy", code(format!("localhost:{local}"))),
            arrow(&icons::ARROW_RIGHT),
            through(),
            arrow(&icons::ARROW_RIGHT),
            node(&icons::GLOBE, false, "Destination", words("Any address".into())),
        ],
        _ => [
            node(&icons::LAPTOP, false, THIS_COMPUTER, code(format!(":{}", or_dots(&local)))),
            arrow(&icons::ARROW_RIGHT),
            through(),
            arrow(&icons::ARROW_RIGHT),
            node(&icons::GLOBE, false, "Destination", dest(remote)),
        ],
    };
    row()
        .w_full()
        .items_center()
        .gap(6.0)
        .padding(10.0)
        .radius(R_MD)
        .fill(t.bg_input)
        .border(1.0, t.border)
        .border_layout()
        .children(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(kind: &'static str, remote_port: &str, local_port: &str) -> ForwardDialog {
        ForwardDialog {
            saved: None,
            kind,
            host: 7,
            name: TextEdit::new(""),
            local_port: TextEdit::new(local_port),
            remote_host: TextEdit::new(" db.internal "),
            remote_port: TextEdit::new(remote_port),
            auto_start: false,
            touched: vec![],
            submitted: false,
            saving: false,
        }
    }

    #[test]
    fn ports_left_empty_and_names_made_up() {
        let row = dialog("local", "5432", "").row("web");
        assert_eq!((row.local_port, row.remote_port, row.name.as_str()), (5432, 5432, "web db.internal:5432"));
        let row = dialog("remote", "8080", "3000").row("web");
        assert_eq!((row.local_port, row.name.as_str()), (3000, "web :8080 to db.internal:3000"));
        assert_eq!(row.remote_host, "db.internal");
        let row = dialog("dynamic", "8080", "").row("web");
        assert_eq!((row.local_port, row.remote_port, row.remote_host.as_str()), (1080, 0, ""));
        assert_eq!(row.name, "web SOCKS :1080");
    }

    #[test]
    fn ports_out_of_range() {
        assert_eq!(["", "x1", "0", "65535", " 22 ", "65536"].map(|p| port_error(p, false)), [
            None,
            Some("Numbers only"),
            Some("Use 1–65535"),
            None,
            None,
            Some("Use 1–65535"),
        ]);
        assert_eq!(port_error(" ", true), Some("Required"));
        // A SOCKS proxy has no destination to get wrong
        assert_eq!(dialog("dynamic", "x", "").error(Field::RemotePort), None);
    }
}
