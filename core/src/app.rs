//! The seam between the core and whichever UI runs it. The core reports what
//! happens as [`Event`]s and never knows how they are shown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

use crate::cloud::engine::{Cloud, Status};
use crate::commands::update::ProgressEvent;
use crate::ssh::pool::{AppState, ForwardEvent, HostOsEvent, StatusEvent, SudoFilledEvent, TransferEvent};
use crate::store::db;
use crate::store::models::HostKeyEvent;

pub struct Db(pub Mutex<Connection>);

/// Something the UI should show or react to
pub enum Event {
    /// Terminal output, in order. Losing one corrupts that terminal's screen.
    Stdout { session_id: u32, data: Vec<u8> },
    SessionStatus(StatusEvent),
    /// A server's key needs an answer: `commands::session::confirm_host_key`
    HostKeyPending(HostKeyEvent),
    HostOs(HostOsEvent),
    SudoFilled(SudoFilledEvent),
    ForwardStarted(ForwardEvent),
    ForwardStopped(ForwardEvent),
    TransferProgress(TransferEvent),
    CloudStatus(Status),
    /// A sync changed these kinds of rows; reload them
    CloudChanged(Vec<&'static str>),
    /// The teams this computer is in changed
    CloudTeams,
    UpdateProgress(ProgressEvent),
}

/// Reaches the UI and the app's shared data from anywhere in the core
#[derive(Clone)]
pub struct AppHandle(Arc<Shared>);

struct Shared {
    db: Arc<Db>,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    version: String,
    sink: Box<dyn Fn(Event) + Send + Sync>,
}

impl AppHandle {
    /// Hands an event to the UI. Called from any thread, so the UI's side
    /// must return quickly.
    pub fn emit(&self, event: Event) {
        (self.0.sink)(event);
    }

    pub fn db(&self) -> &Db {
        &self.0.db
    }

    /// Holds hosts.db and the note images
    pub fn data_dir(&self) -> &Path {
        &self.0.data_dir
    }

    pub fn cache_dir(&self) -> &Path {
        &self.0.cache_dir
    }

    pub fn version(&self) -> &str {
        &self.0.version
    }
}

pub struct Config {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    /// The app's own version, which updates are compared with
    pub version: String,
}

/// The running core: what the functions in `commands` take
#[derive(Clone)]
pub struct Core {
    pub app: AppHandle,
    pub db: Arc<Db>,
    pub state: Arc<AppState>,
    pub cloud: Arc<Cloud>,
}

/// Opens the database and starts the sync loop. Call it inside a tokio
/// runtime; `sink` receives every event from then on.
pub fn start(config: Config, sink: impl Fn(Event) + Send + Sync + 'static) -> Result<Core, String> {
    let conn = db::open_db(&config.data_dir).map_err(|e| format!("Could not open database: {e}"))?;
    // Optional account: picks up a session this device kept
    let cloud = Cloud::new(&conn);
    let db = Arc::new(Db(Mutex::new(conn)));
    let db_path = config.data_dir.join("hosts.db");
    let app = AppHandle(Arc::new(Shared {
        db: db.clone(),
        data_dir: config.data_dir,
        cache_dir: config.cache_dir,
        version: config.version,
        sink: Box::new(sink),
    }));
    let state = Arc::new(AppState {
        app: app.clone(),
        db_path,
        next_session_id: AtomicU32::new(1),
        next_transfer_id: AtomicU32::new(1),
        sessions: Mutex::new(HashMap::new()),
        local_sessions: Mutex::new(HashMap::new()),
        stream_sessions: Mutex::new(HashMap::new()),
        pending_hostkey: Mutex::new(HashMap::new()),
        forwards: Mutex::new(HashMap::new()),
        remote_targets: Mutex::new(HashMap::new()),
        forward_starts: Mutex::new(HashMap::new()),
    });
    cloud.clone().start(app.clone());
    Ok(Core { app, db, state, cloud })
}
