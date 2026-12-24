//! LiteTerm without a user interface: sessions, files, tunnels, the local
//! database and cloud sync. A UI calls [`start`], then the functions in
//! [`commands`], and shows the [`Event`]s that come back.

mod app;
pub mod applog;
pub mod cloud;
pub mod commands;
mod history_import;
pub mod import;
pub mod local;
pub mod paths;
pub mod ssh;
pub mod store;
pub mod stream;
mod trace;

pub use app::{start, AppHandle, Config, Core, Db, Event};
