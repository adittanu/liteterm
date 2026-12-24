//! Checking for a newer LiteTerm, downloading it and putting it in place.

use crate::state::{State, ToastKind, act};
use liteterm_core::Core;
use liteterm_core::commands::update::{self, UpdateInfo};
use rune::Tx;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// A newer release is one click away
    Available,
    Downloading,
    /// On disk, waiting for a restart
    Ready,
    /// Being put in place; the app restarts when it is
    Installing,
    /// Shown for a moment after a check that found nothing
    UpToDate,
}

#[derive(Default)]
pub struct Updater {
    pub phase: Phase,
    pub info: Option<UpdateInfo>,
    pub downloaded: u64,
    pub total: u64,
    path: Option<String>,
    epoch: u32,
}

impl Updater {
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Checking | Phase::Downloading | Phase::Installing)
    }
    pub fn percent(&self) -> Option<f32> {
        (self.phase == Phase::Downloading && self.total > 0)
            .then(|| (self.downloaded as f64 / self.total as f64 * 100.0).floor().min(100.0) as f32)
    }
    pub fn progress(&mut self, downloaded: u64, total: u64) {
        (self.downloaded, self.total) = (downloaded, total);
    }
    /// The button's tooltip
    pub fn tooltip(&self) -> String {
        let info = self.info.as_ref();
        let current = info.map_or("", |i| &i.current_version);
        let latest = info.map_or("", |i| &i.latest_version);
        let package = info.is_some_and(|i| i.install_method == "package");
        let mb = |b: u64| format!("{:.1}", b as f64 / 1_048_576.0);
        match self.phase {
            Phase::Checking => "Checking for updates…".into(),
            Phase::Available if info.is_some_and(|i| !i.auto_install) => {
                format!("Open the download page for LiteTerm v{latest} (installed v{current})")
            }
            Phase::Available => format!("Download LiteTerm v{latest} (installed v{current})"),
            Phase::Downloading => {
                format!("Downloading v{latest} — {} of {} MB", mb(self.downloaded), mb(self.total))
            }
            Phase::Ready if package => {
                format!("Install LiteTerm v{latest}: your system asks for your password, then LiteTerm restarts")
            }
            Phase::Ready => format!("Restart LiteTerm to finish updating to v{latest}"),
            Phase::Installing if package => {
                format!("Installing v{latest}: enter your password in the system prompt")
            }
            Phase::Installing => format!("Installing v{latest}…"),
            Phase::UpToDate if current.is_empty() => "LiteTerm is up to date".into(),
            Phase::UpToDate => format!("LiteTerm is up to date (v{current})"),
            Phase::Idle if current.is_empty() => "Check for updates".into(),
            Phase::Idle => format!("Check for updates — LiteTerm v{current}"),
        }
    }
}

impl State {
    /// `quiet`: the check at launch, which speaks only when there is something
    pub fn check_update(&mut self, quiet: bool) {
        if matches!(self.updater.phase, Phase::Checking | Phase::Downloading) {
            return;
        }
        self.updater.phase = Phase::Checking;
        self.updater.epoch += 1;
        self.call(
            |c: Core| async move { update::check_update(&c.app).await },
            move |s, result, tx| s.update_checked(quiet, result, tx),
        );
    }

    fn update_checked(&mut self, quiet: bool, result: Result<UpdateInfo, String>, tx: &mut Tx) {
        tx.animated();
        match result {
            Ok(info) if info.available && info.asset.is_some() => {
                let text = format!("LiteTerm {} is available", info.latest_version);
                let label = if info.auto_install { "Download" } else { "Open" };
                self.updater.info = Some(info);
                self.updater.phase = Phase::Available;
                if quiet {
                    self.toast_with(ToastKind::Info, text, Some((label, act(|s, tx| s.download_update(tx)))), 4000);
                } else {
                    // A check asked for flows straight into the download
                    self.download_update(tx);
                }
            }
            Ok(info) => {
                self.updater.info = Some(info);
                self.updater.phase = Phase::UpToDate;
                let epoch = self.updater.epoch;
                self.be.after(Duration::from_millis(2600), move |s, tx| {
                    if s.updater.phase == Phase::UpToDate && s.updater.epoch == epoch {
                        tx.animated();
                        s.updater.phase = Phase::Idle;
                    }
                });
            }
            Err(e) => {
                self.updater.phase = Phase::Idle;
                if !quiet {
                    self.error(e);
                }
            }
        }
    }

    fn open_release_page(&mut self) {
        match self.updater.info.as_ref().and_then(|i| i.release_url.clone()) {
            Some(url) => {
                if let Err(e) = update::open_release_page(url) {
                    self.error(e);
                }
            }
            None => self.error("This release has no page to open"),
        }
    }

    pub fn download_update(&mut self, _tx: &mut Tx) {
        let Some(info) = &self.updater.info else { return };
        let Some(asset) = info.asset.clone() else { return };
        if matches!(self.updater.phase, Phase::Downloading | Phase::Ready) {
            return;
        }
        // This copy can't install an update itself: the release page is the update
        if !info.auto_install {
            return self.open_release_page();
        }
        self.updater.phase = Phase::Downloading;
        self.updater.progress(0, asset.size);
        self.call(
            move |c: Core| async move { update::download_update(&c.app, asset).await },
            |s, result, tx| {
                tx.animated();
                match result {
                    Ok(path) => {
                        s.updater.path = Some(path);
                        s.updater.phase = Phase::Ready;
                    }
                    Err(e) => {
                        s.updater.phase = Phase::Idle;
                        s.error(e);
                    }
                }
            },
        );
    }

    fn install_update(&mut self) {
        let Some(path) = self.updater.path.clone() else { return };
        self.flush();
        // Until the app quits the button says so: on a Mac the new app is
        // copied out of the disk image first, and a Linux package waits for
        // the system's password prompt
        self.updater.phase = Phase::Installing;
        self.call(
            move |c: Core| async move { update::install_update(&c.app, path).await },
            |s, result, tx| match result {
                // What starts LiteTerm again gets a moment to come alive first
                Ok(()) => s.be.after(Duration::from_millis(250), |_, tx| tx.quit()),
                Err(e) => {
                    tx.animated();
                    s.updater.phase = Phase::Ready;
                    let page = s.updater.info.as_ref().is_some_and(|i| i.release_url.is_some());
                    let open = page.then(|| ("Download page", act(|s, _| s.open_release_page())));
                    s.toast_with(ToastKind::Error, e, open, 4000);
                }
            },
        );
    }

    /// The button in the navigation: go on from whatever it shows
    pub fn run_update(&mut self, tx: &mut Tx) {
        tx.animated();
        match self.updater.phase {
            Phase::Checking | Phase::Downloading | Phase::Installing => {}
            Phase::Ready => self.install_update(),
            Phase::Available => self.download_update(tx),
            Phase::Idle | Phase::UpToDate => self.check_update(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Phase, UpdateInfo};
    use crate::testing::Ui;
    use liteterm_core::commands::update::UpdateAsset;

    fn found(auto_install: bool) -> UpdateInfo {
        UpdateInfo {
            available: true,
            current_version: "1.14.0".into(),
            latest_version: "1.15.0".into(),
            release_url: None,
            notes: None,
            asset: Some(UpdateAsset { name: "LiteTerm.exe".into(), size: 4 << 20, url: String::new(), sha256: None }),
            auto_install,
            install_method: if auto_install { "installer" } else { "page" },
        }
    }

    /// The app after a check that ended with this
    fn checked(quiet: bool, result: Result<UpdateInfo, String>) -> Ui {
        let mut ui = Ui::new(|_| {});
        ui.0.update(|s, tx| {
            s.check_update(quiet);
            assert!(s.updater.busy());
            s.update_checked(quiet, result, tx);
        });
        ui.settle();
        ui
    }

    #[test]
    fn the_check_at_launch_offers_and_a_press_downloads() {
        let mut ui = checked(true, Ok(found(true)));
        assert!(ui.sees("LiteTerm 1.15.0 is available") && ui.sees("Download LiteTerm v1.15.0 (installed v1.14.0)"));
        ui.click("Download");
        assert!(ui.s().updater.phase == Phase::Downloading && ui.s().updater.percent() == Some(0.0));
        ui.0.update(|s, _| s.updater.progress((4 << 20) - 1, 4 << 20));
        ui.settle();
        assert!(ui.sees("Downloading v1.15.0 — 4.0 of 4.0 MB") && ui.s().updater.percent() == Some(99.0));
        // The server didn't say how much there is
        ui.0.update(|s, _| s.updater.progress(1 << 20, 0));
        assert_eq!(ui.s().updater.percent(), None);
        // Nothing starts over while it downloads
        ui.0.update(|s, tx| {
            s.check_update(false);
            s.run_update(tx);
        });
        assert!(ui.s().updater.phase == Phase::Downloading && ui.s().updater.downloaded == 1 << 20);
    }

    #[test]
    fn a_check_asked_for_goes_straight_on() {
        assert_eq!(checked(false, Ok(found(true))).s().updater.phase, Phase::Downloading);
        // A copy that can't replace itself has a page to open instead
        let ui = checked(false, Ok(found(false)));
        assert!(ui.s().updater.phase == Phase::Available && ui.sees("This release has no page to open"));
        assert!(ui.sees("Open the download page for LiteTerm v1.15.0 (installed v1.14.0)"));
        let ui = checked(false, Ok(UpdateInfo { available: false, ..found(true) }));
        assert!(ui.sees("LiteTerm is up to date (v1.14.0)"));
    }

    #[test]
    fn only_a_check_asked_for_says_that_it_failed() {
        assert!(checked(false, Err("No network".into())).sees("No network"));
        let mut ui = checked(true, Err("No network".into()));
        assert!(!ui.sees("No network"));
        ui.click("Check for updates — LiteTerm v1.14.0");
        assert!(ui.sees("Checking for updates…"));
    }

    #[test]
    fn a_package_says_that_a_password_is_asked() {
        let mut ui = checked(true, Ok(UpdateInfo { install_method: "package", ..found(true) }));
        ui.0.update(|s, _| s.updater.phase = Phase::Ready);
        ui.settle();
        assert!(ui.sees("Install LiteTerm v1.15.0: your system asks for your password, then LiteTerm restarts"));
        ui.0.update(|s, _| s.updater.phase = Phase::Installing);
        ui.settle();
        assert!(ui.sees("Installing v1.15.0: enter your password in the system prompt"));
    }
}
