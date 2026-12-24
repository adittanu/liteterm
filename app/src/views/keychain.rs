//! Saved logins and keys.

use crate::dialogs::install_key::KeySource;
use crate::icons::{self, Lucide};
use crate::logic::host_form::file_name;
use crate::logic::platform::SECRET_STORE;
use crate::logic::{by_name, matches_query, plural};
use crate::state::State;
use crate::theme::{ElTheme, R_LG, SM, StyleExt, XS, type_};
use crate::ui::form::search_field;
use crate::ui::menu::{At, Item};
use crate::ui::page;
use crate::ui::{Btn, HOVER, PRESS, Tone, btn_icon, button, lucide, pv, pv_whole};
use liteterm_core::commands::{credentials, keys};
use liteterm_core::store::models::Credential;
use rune::{Cx, El, TextEdit, TextStyle, Tx, col, el, row, text};

#[derive(Default)]
pub struct Keychain {
    query: TextEdit,
}

pub fn entered(s: &mut State) {
    s.keychain = Keychain::default();
}

fn used_by(s: &State, c: &Credential) -> usize {
    s.data.hosts.iter().filter(|h| h.credential_id == Some(c.id)).count()
}

fn key_file(c: &Credential) -> &str {
    c.key_path.as_deref().map_or("", file_name)
}

/// What a credential signs in with, in a few words
fn secret_state(c: &Credential) -> (&str, Tone) {
    match c.auth_method.as_str() {
        "key" if c.key_stored => ("Key stored in LiteTerm", Tone::Success),
        "key" if key_file(c).is_empty() => ("Private key", Tone::Neutral),
        "key" => (key_file(c), Tone::Neutral),
        "agent" => ("SSH agent", Tone::Neutral),
        _ if c.has_password => ("Password saved", Tone::Success),
        _ => ("Asks on connect", Tone::Warning),
    }
}

// ---- actions ----

fn edit(s: &mut State, c: &Credential, tx: &mut Tx) {
    // A team credential this account only views can't be changed here
    if s.can_edit(c.team_id.as_deref()) {
        s.open_credential(Some(c.clone()), tx);
    }
}

/// The public half of the credential's key
fn public_key(s: &mut State, c: &Credential, done: impl FnOnce(&mut State, String, &mut Tx) + Send + 'static) {
    let (id, path) = (c.id, c.key_path.clone().filter(|_| !c.key_stored));
    s.db(
        move |core| match path {
            Some(path) => keys::public_key_of(path),
            None => credentials::credential_public_key(&core.db, id),
        },
        move |s, result, tx| match result {
            Ok(key) => done(s, key, tx),
            Err(e) => {
                tx.animated();
                s.error(e);
            }
        },
    );
}

fn install(s: &mut State, c: &Credential) {
    let name = if key_file(c).is_empty() { &c.name } else { key_file(c) }.to_string();
    // A stored key has no file: hosts switch to it through the credential
    let path = c.key_path.clone().filter(|_| !c.key_stored).unwrap_or_default();
    let credential = Some(c.id);
    public_key(s, c, move |s, public_key, tx| {
        s.open_install_key(KeySource { public_key, path, passphrase: None, credential }, name, tx);
    });
}

fn menu(s: &mut State, c: &Credential, at: At, tx: &mut Tx) {
    let read_only = !s.can_edit(c.team_id.as_deref());
    let own = || c.clone();
    let mut items = vec![{
        let c = own();
        Item::new("Edit", &icons::PENCIL, move |s, tx| edit(s, &c, tx)).disabled(read_only)
    }];
    if c.auth_method == "key" && (c.key_stored || c.key_path.is_some()) {
        let (one, two) = (own(), own());
        items.push(Item::new("Copy public key", &icons::COPY, move |s, _| {
            public_key(s, &one, |s, key, tx| s.copy(tx, key, "Public key copied"));
        }));
        items.push(Item::new("Install on a host…", &icons::UPLOAD, move |s, _| install(s, &two)));
    }
    let c = own();
    items.push(Item::new("Delete", &icons::TRASH_2, move |s, _| remove(s, &c)).danger().disabled(read_only));
    s.open_menu(at, items, tx);
}

fn remove(s: &mut State, c: &Credential) {
    let message = match used_by(s, c) {
        0 => "No hosts use this credential. The saved secret is removed from this machine.".into(),
        n => format!("{} use this credential and will fall back to their own login details.", plural(n, "host")),
    };
    let (id, name) = (c.id, c.name.clone());
    s.confirm(format!("Delete “{name}”?"), message, "Delete", true, move |s, _| {
        let name = name.clone();
        s.remove_credential(id, move |s, result, tx| {
            tx.animated();
            match result {
                Ok(()) => s.info(format!("Deleted “{name}”")),
                Err(e) => s.error(format!("Could not delete: {e}")),
            }
        });
    });
}

// ---- drawing ----

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = s.theme();
    let all = &s.data.credentials;
    let new = || {
        button(t, Btn::Primary, Some((&icons::PLUS, 14.0, 2.0)), "New credential")
            .on_press(|s: &mut State, tx: &mut Tx| s.open_credential(None, tx))
    };
    let generate = button(t, Btn::Secondary, Some((&icons::KEY_ROUND, 14.0, 1.75)), "Generate key")
        .on_press(|s: &mut State, tx: &mut Tx| s.open_generate_key(tx));
    let about = format!("Save a login once, reuse it on any host. Secrets stay in the {SECRET_STORE}.");
    let mut page = page::page().child(page::header(t, "Keychain", all.len(), Some(&about), vec![generate, new()]));
    if !all.is_empty() {
        let search = search_field(
            s,
            "keychain-search",
            &s.keychain.query,
            "Search by name, user or key",
            "Search credentials",
            |s| &mut s.keychain.query,
        );
        page = page.child(page::toolbar(vec![search.w(320.0).shrink()]));
    }
    let query = &s.keychain.query.text;
    let mut listed: Vec<_> =
        all.iter().filter(|c| matches_query(query, &[&c.name, &c.username, key_file(c)])).collect();
    listed.sort_by(|a, b| by_name(&a.name, &b.name));
    let content = if all.is_empty() {
        page::empty_hero(
            t,
            &icons::ID_CARD,
            "No credentials yet",
            "A credential is a username plus a password or private key. Attach it to many hosts and update it in one \
             place.",
            vec![new()],
        )
    } else if listed.is_empty() {
        page::no_results(t, format!("No credentials match “{}”", query.trim()))
    } else {
        el().w_full().auto_fill_columns(260.0).gaps(12.0, 12.0).children(listed.into_iter().map(|c| card(s, c)))
    };
    page.child(page::page_scroll(t, "keychain-scroll", content))
}

/// `.cred-text`
const NAME: TextStyle = type_(13.0, 600.0).lh(17.55);
const USER: TextStyle = SM.lh(16.2).mono();

fn card(s: &State, c: &Credential) -> El {
    let t = s.theme();
    let key = format!("cred-{}", c.id);
    let own = || c.clone();

    let (icon, tone): (&'static Lucide, _) = match c.auth_method.as_str() {
        "key" => (&icons::KEY_ROUND, Tone::Warning),
        "agent" => (&icons::FINGERPRINT, Tone::Accent),
        _ => (&icons::LOCK_KEYHOLE, Tone::Accent),
    };
    let (bg, fg) = tone.colors(t);
    let tile = row()
        .size(40.0, 40.0)
        .items_center()
        .justify_center()
        .radius(10.0)
        .fill(bg)
        .child(lucide(icon, 17.0, 1.5).color(fg));
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(pv(s, &c.name, NAME, t.text_1))
        .child(pv(s, &c.username, USER, t.text_2));
    let more_key = format!("cred-more-{}", c.id);
    let more = btn_icon(t, &icons::MORE_HORIZONTAL, 15.0, 1.5, s.pv(&format!("Options for {}", c.name)))
        .key(more_key.clone())
        .mt(-4.0)
        .mr(-6.0)
        .self_start()
        .on_press({
            let c = own();
            move |s: &mut State, tx: &mut Tx| {
                let at = At::pressed(tx, more_key.clone());
                menu(s, &c, at, tx);
            }
        });
    let more = page::stay_with_focus(s, more, &key);

    let (label, tone) = secret_state(c);
    let (bg, fg) = tone.colors(t);
    let font = XS.w(500.0).leading(1.5);
    let from_file = c.auth_method == "key" && !c.key_stored;
    let label = if from_file {
        pv_whole(s, label, font.mono(), fg)
    } else {
        text(label.to_string()).font(font).color(fg).shrink().truncate()
    };
    let mut secret = row().max_w_frac(0.6).shrink().px(7.0).py(1.0).radius(999.0).fill(bg).child(label);
    // A tooltip can't be blurred
    if let Some(path) = c.key_path.as_deref().filter(|_| from_file && !s.privacy.blur()) {
        secret = secret.help(s.pv(path));
    }
    let usage = match used_by(s, c) {
        0 => text("Not in use").color(t.text_4),
        n => text(format!("Used by {}", plural(n, "host"))).color(t.text_3),
    };
    let foot = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .pt(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .border_layout()
        .child(secret)
        .children(page::vault_chip(s, c.team_id.as_deref()))
        .child(usage.font(XS.features("'tnum' 1")));

    let (one, two) = (own(), own());
    page::knows_focus(col(), key)
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .px(14.0)
        .pt(14.0)
        .pb(12.0)
        .radius(R_LG)
        .fill(t.bg_surface)
        .hover_fill(t.bg_hover)
        .border(1.0, t.border)
        .border_layout()
        .hover_border(t.border_strong)
        .elevation(t.shadow_1)
        .hover_group_pointer()
        .hover_motion(HOVER, HOVER)
        .press_scale(0.985)
        .press_motion(PRESS, PRESS)
        .cursor(crate::ui::HAND)
        .role("button")
        .label(s.pv(&format!("Edit credential {}", c.name)))
        .focusable(true)
        .focus_ring(2.0, 1.0, t.accent)
        .on_press(move |s: &mut State, tx: &mut Tx| edit(s, &one, tx))
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| menu(s, &two, at.into(), tx))
        .child(row().w_full().min_w(0.0).items_center().gap(12.0).child(tile).child(names).child(more))
        .child(foot)
}

#[cfg(all(test, feature = "fixtures"))]
mod tests {
    use super::*;
    use crate::state::View;
    use crate::testing::Ui;
    use rune::Key;

    #[test]
    fn a_card_opens_its_credential_and_its_menu() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        assert!(ui.sees("Used by 2 hosts") && ui.sees("Key stored in LiteTerm"));
        ui.right_click("Edit credential Deploy key");
        assert!(ui.sees("Copy public key") && ui.s().dialogs.credential.is_none());
        ui.click("Delete");
        assert!(ui.sees("2 hosts use this credential and will fall back to their own login details."));
        ui.key(Key::Escape);
        // The button on the card opens the menu, not the card
        ui.click("Options for Admin password");
        assert!(ui.sees("Delete") && !ui.sees("Install on a host…") && ui.s().dialogs.credential.is_none());
        ui.click("Edit");
        assert!(ui.sees("Edit Credential") && ui.sees("Admin password"));
    }

    #[test]
    fn a_new_login_says_what_is_missing() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        ui.click("New credential");
        ui.click("Private key");
        ui.click("Save credential");
        assert!(ui.sees("Name this credential") && ui.sees("Username is required"));
        assert!(ui.sees("Choose a private key file"));
        // A team's credential always carries its key
        ui.click("Vault");
        ui.click("Nusantara Ops");
        assert!(ui.sees("so everyone in the team can sign in"));
        // What was wrong stays on show until the next save finds something else
        assert!(ui.sees("Choose a private key file") && !ui.sees("Choose the private key file to store"));
        ui.click("Save credential");
        assert!(ui.sees("Choose the private key file to store"));
        ui.click("SSH agent");
        ui.click("Name");
        ui.type_text("Ops");
        ui.click("Username");
        ui.type_text("ops");
        ui.key(Key::Enter);
        assert!(ui.sees("Saving…"));
    }

    #[test]
    fn what_a_page_opened_closes_with_it() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        ui.click("New credential");
        ui.click("Vault");
        assert!(ui.sees("Nusantara Ops") && ui.s().ui.select.is_some());
        ui.0.update(|s, tx| s.run_action("viewSnippets", tx));
        ui.settle();
        assert!(!ui.sees("New Credential") && ui.s().ui.select.is_none());
        ui.click("Options for Disk usage");
        ui.0.update(|s, tx| s.run_action("viewKeychain", tx));
        ui.settle();
        assert!(!ui.sees("Copy command") && !ui.sees("New Credential"));
        // A question belongs to the window, not to the page
        ui.right_click("Edit credential Deploy key");
        ui.click("Delete");
        ui.0.update(|s, tx| s.run_action("viewHosts", tx));
        ui.settle();
        assert!(ui.sees("2 hosts use this credential"));
    }

    #[test]
    fn a_stored_key_is_kept_unless_replaced() {
        let mut ui = Ui::new(|s| {
            s.data.credentials[0].key_stored = true;
            s.open_view(View::Keychain);
        });
        ui.click("Edit credential Deploy key");
        assert!(ui.sees("Stored in LiteTerm") && !ui.sees("Private key file"));
        ui.click("Use a key file");
        assert!(ui.sees("Private key file") && !ui.sees("Unlocks the key once"));
        ui.click("Cancel");
        // In a team there is no file to go back to
        ui.click("Edit credential Ops team key");
        assert!(ui.sees("Replace…") && !ui.sees("Use a key file"));
    }

    #[test]
    fn a_key_is_made_with_what_was_typed() {
        let mut ui = Ui::new(|s| s.open_view(View::Keychain));
        ui.click("Generate key");
        // The name is selected: typing replaces it
        ui.0.update(|s, _| {
            let d = s.dialogs.generate_key.as_mut().unwrap();
            d.suggest(Some(("id_ed25519".into(), "sari@laptop".into(), "/home/sari/.ssh".into())));
        });
        ui.settle();
        ui.type_text("work key");
        assert!(ui.sees("/home/sari/.ssh/work key and .pub · Ed25519"));
        // Nothing to repeat yet: this goes nowhere
        ui.click("Repeat passphrase");
        ui.type_text("one");
        ui.click("Passphrase");
        ui.type_text("one");
        // A click beside the fields: Enter does nothing, least of all close it
        ui.click("Generate SSH key");
        ui.key(Key::Enter);
        ui.click("Repeat passphrase");
        ui.key(Key::Enter);
        for wrong in ["Letters, digits, dots, dashes or underscores", "The passphrases differ", "The login this key is for"] {
            assert!(ui.sees(wrong), "{wrong}");
        }
        assert!(ui.sees("The passphrase is kept in the"));
    }

    #[test]
    fn installing_asks_which_host() {
        let mut ui = Ui::new(|s| {
            s.open_view(View::Keychain);
            let source =
                KeySource { public_key: "ssh-ed25519 AAAA".into(), path: "~/.ssh/id_ed25519".into(), passphrase: None, credential: Some(1) };
            s.open_install_key(source, "id_ed25519".into(), &mut Tx::default());
        });
        assert!(ui.sees("Install id_ed25519 on a host") && !ui.sees("Log in to this host with the key"));
        ui.click("Host");
        ui.click("web-01");
        // It uses this key already
        assert!(!ui.sees("Log in to this host with the key"));
        ui.click("Host");
        ui.click("staging-api");
        assert!(ui.sees("Log in to this host with the key"));
        ui.click("Install key");
        assert!(ui.sees("Installing the key on staging-api…") && ui.s().dialogs.install_key.is_none());
    }
}
