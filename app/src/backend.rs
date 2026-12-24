//! The way from the interface to the core and back. Work runs on tokio's
//! threads; what comes of it is handed to the interface's own thread.

use crate::state::State;
use liteterm_core::{Core, Event};
use rune::{AppHandle, Tx};
use std::future::Future;
use std::time::Duration;

/// Without a core (sample data, tests) requests go nowhere
#[derive(Default, Clone)]
pub struct Backend {
    live: Option<Live>,
}

#[derive(Clone)]
struct Live {
    core: Core,
    rt: tokio::runtime::Handle,
    ui: AppHandle<State>,
}

impl Backend {
    pub fn new(core: Core, rt: tokio::runtime::Handle, ui: AppHandle<State>) -> Backend {
        Backend { live: Some(Live { core, rt, ui }) }
    }

    pub fn core(&self) -> Option<&Core> {
        self.live.as_ref().map(|l| &l.core)
    }

    /// Run `job`, then `done` with what it returned
    pub fn call<T, Fut>(
        &self,
        job: impl FnOnce(Core) -> Fut + Send + 'static,
        done: impl FnOnce(&mut State, T, &mut Tx) + Send + 'static,
    ) where
        T: Send + 'static,
        Fut: Future<Output = T> + Send + 'static,
    {
        let Some(Live { core, rt, ui }) = self.live.clone() else { return };
        rt.spawn(async move {
            let out = job(core).await;
            ui.update(move |s, tx| done(s, out, tx));
        });
    }

    /// [`Backend::call`] for work that blocks: the database, the disk
    pub fn blocking<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Core) -> T + Send + 'static,
        done: impl FnOnce(&mut State, T, &mut Tx) + Send + 'static,
    ) {
        let Some(Live { core, rt, ui }) = self.live.clone() else { return };
        rt.spawn_blocking(move || {
            let out = job(&core);
            ui.update(move |s, tx| done(s, out, tx));
        });
    }

    /// Start work nobody waits for
    pub fn spawn<Fut: Future<Output = ()> + Send + 'static>(&self, job: impl FnOnce(Core) -> Fut + Send + 'static) {
        if let Some(l) = self.live.clone() {
            l.rt.spawn(job(l.core));
        }
    }

    pub fn after(&self, wait: Duration, f: impl FnOnce(&mut State, &mut Tx) + Send + 'static) {
        self.call(move |_| tokio::time::sleep(wait), move |s, (), tx| f(s, tx));
    }
}

impl State {
    /// Run an async command, then `done` with its result
    pub fn call<T, Fut>(
        &self,
        job: impl FnOnce(Core) -> Fut + Send + 'static,
        done: impl FnOnce(&mut State, Result<T, String>, &mut Tx) + Send + 'static,
    ) where
        T: Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.be.call(job, done);
    }

    /// Run a command that reads or writes the database, then `done` with its result
    pub fn db<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut State, Result<T, String>, &mut Tx) + Send + 'static,
    ) {
        self.be.blocking(job, done);
    }

    /// The core reports something
    pub fn on_event(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Stdout { session_id, data } => self.terminal_output(session_id, &data, tx),
            Event::SessionStatus(e) => self.session_status(e, tx),
            Event::HostKeyPending(e) => self.host_key_pending(e),
            Event::HostOs(e) => {
                if let Some(h) = self.data.hosts.iter_mut().find(|h| h.id == e.host_id) {
                    h.os = Some(e.os);
                }
            }
            Event::SudoFilled(e) => self.sudo_filled(e, tx),
            Event::ForwardStarted(e) => {
                tx.animated();
                self.forward_started(e.id);
            }
            Event::ForwardStopped(e) => self.forward_stopped(e.id, e.error, tx),
            Event::TransferProgress(e) => self.transfer_progress(e, tx),
            Event::CloudStatus(status) => self.cloud_status(status),
            Event::CloudChanged(kinds) => self.cloud_changed(&kinds),
            Event::CloudTeams => self.teams_changed(),
            Event::UpdateProgress(p) => {
                tx.animated();
                self.updater.progress(p.downloaded, p.total);
            }
        }
    }
}
