use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Host {
    pub id: i64,
    pub group_id: Option<i64>,
    pub label: String,
    pub address: String,
    pub port: i64,
    pub username: String,
    pub auth_method: String, // "password" | "key" | "agent"
    pub password_saved: bool,
    pub has_password: bool,
    pub key_path: Option<String>,
    pub credential_id: Option<i64>,
    pub credential_name: Option<String>,
    pub os: Option<String>, // detected distro id ("ubuntu", "debian", "macos", …)
    pub sort: i64,
    pub last_used_at: Option<i64>, // ms since epoch, bumped on connect
    /// Saved host to hop through (ProxyJump); None = direct
    pub jump_host_id: Option<i64>,
    /// Typed into the shell after every login, reconnects included
    pub startup_command: Option<String>,
    /// Let programs on this server use this computer's SSH agent (ssh -A)
    pub agent_forwarding: bool,
    /// "ssh", "telnet" or "serial". A serial host keeps its device (COM3,
    /// /dev/ttyUSB0) in `address` and its speed in `baud_rate`
    pub protocol: String,
    pub baud_rate: Option<i64>,
    /// The team vault it belongs to; None = the personal vault
    pub team_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HostInput {
    pub id: Option<i64>,
    pub group_id: Option<i64>,
    pub label: String,
    pub address: String,
    pub port: i64,
    pub username: String,
    pub auth_method: String,
    pub password: Option<String>,
    pub save_password: Option<bool>,
    pub key_path: Option<String>,
    pub key_passphrase: Option<String>,
    pub credential_id: Option<i64>,
    pub create_credential: Option<CredentialInput>,
    #[serde(default)]
    pub jump_host_id: Option<i64>,
    #[serde(default)]
    pub startup_command: Option<String>,
    /// None leaves it as it is (off for a new host), so a caller that
    /// doesn't know the field can't switch it off by saving
    #[serde(default)]
    pub agent_forwarding: Option<bool>,
    /// None leaves protocol and baud rate as they are ("ssh" for a new
    /// host). When it is set, `baud_rate` is written too, None clearing it.
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub baud_rate: Option<i64>,
    /// The vault a new host goes in (None: personal), together with the
    /// credential it creates. Ignored on an update: moving is its own command.
    #[serde(default)]
    pub team_id: Option<String>,
}

pub const HOST_PROTOCOLS: [&str; 3] = ["ssh", "telnet", "serial"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    pub id: i64,
    pub name: String,
    pub username: String,
    pub auth_method: String, // "password" | "key"
    pub password_saved: bool,
    pub has_password: bool,
    pub key_path: Option<String>,
    pub team_id: Option<String>,
    /// Its private key is stored in LiteTerm (then `key_path` is unused)
    pub key_stored: bool,
}

#[derive(Debug, Deserialize)]
pub struct CredentialInput {
    pub name: String,
    pub username: String,
    pub auth_method: String,
    pub password: Option<String>,
    pub save_password: Option<bool>,
    pub key_path: Option<String>,
    pub key_passphrase: Option<String>,
    /// The vault a new credential goes in (None: personal); ignored on an update
    #[serde(default)]
    pub team_id: Option<String>,
    /// Some(true): read `key_path` and store the key in LiteTerm. Some(false):
    /// drop a stored key. None: leave it as it is.
    #[serde(default)]
    pub store_key: Option<bool>,
    /// The unlocked key to store, read by stored_keys::prepare; never sent
    #[serde(skip)]
    pub key_text: Option<zeroize::Zeroizing<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostGroup {
    pub id: i64,
    pub name: String,
    pub sort: i64,
    pub team_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub id: i64,
    pub name: String,
    pub command: String,
    pub sort: i64,
    pub team_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Host this note belongs to (shown in its details panel); None = unlinked
    pub host_id: Option<i64>,
    /// Position in the manual order (lower = higher in the list)
    pub sort: i64,
    /// Hidden from All Notes; lives in the Archive
    pub archived: bool,
    pub team_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortForward {
    pub id: i64,
    pub host_id: i64,
    pub name: String,
    /// "local" (-L), "remote" (-R) or "dynamic" (-D). The other columns mean:
    /// - local: listen on this computer's `local_port`, reach
    ///   `remote_host:remote_port` from the server
    /// - remote: the server listens on `remote_port`, connections reach
    ///   `remote_host:local_port` from this computer
    /// - dynamic: a SOCKS proxy on this computer's `local_port`; the remote
    ///   columns are unused ("" and 0)
    pub kind: String,
    pub local_port: i64,
    pub remote_host: String,
    pub remote_port: i64,
    pub auto_start: bool,
    /// Always its host's vault
    pub team_id: Option<String>,
}

pub const FORWARD_KINDS: [&str; 3] = ["local", "remote", "dynamic"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub kind: String, // "file" | "dir" | "symlink" | "other"
    pub size: i64,
    pub mtime: i64,
    pub permissions: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String, // "system" | "light" | "dark" | "catppuccin-mocha" | ...
    pub terminal_font_size: i64,
    pub confirm_delete_file: bool,
    pub auto_sudo_password: bool,
    #[serde(default)]
    pub keybindings: HashMap<String, String>, // action id -> combo ("Ctrl+K")
    #[serde(default = "default_hosts_layout")]
    pub hosts_layout: String, // "modern" | "classic" (Termius-style folders)
    /// Re-establish SSH sessions that drop (network change, sleep) with backoff
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    /// Desktop notice when a long command finishes in a tab you're not looking at
    #[serde(default = "default_true")]
    pub notify_command_done: bool,
    /// Hold off idle sleep while a terminal tab runs a command
    #[serde(default = "default_true")]
    pub keep_awake: bool,
    /// Grey suggestions from this host's history while typing at a prompt
    #[serde(default = "default_true")]
    pub autosuggest: bool,
    /// Seed a host's suggestions from its own shell history on first connect
    #[serde(default = "default_true")]
    pub autosuggest_import: bool,
}

fn default_hosts_layout() -> String {
    "modern".into()
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            terminal_font_size: 13,
            confirm_delete_file: true,
            auto_sudo_password: true,
            keybindings: HashMap::new(),
            hosts_layout: default_hosts_layout(),
            auto_reconnect: true,
            notify_command_done: true,
            keep_awake: true,
            autosuggest: true,
            autosuggest_import: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyEvent {
    pub session_id: u32,
    pub fingerprint: String,
    pub key_type: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionLog {
    pub id: i64,
    pub host_id: Option<i64>,
    pub label: String,
    pub username: String,
    pub address: String,
    pub started_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownHostRow {
    pub host: String,
    pub key_type: String,
    pub public_key: String,
    pub fingerprint: String,
    pub added_at: String,
}
