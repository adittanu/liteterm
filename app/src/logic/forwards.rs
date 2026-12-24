//! Port forwards in words.

use liteterm_core::store::models::PortForward;

pub struct ForwardKind {
    pub id: &'static str,
    pub label: &'static str,
    pub flag: &'static str,
    pub hint: &'static str,
}

pub const FORWARD_KINDS: [ForwardKind; 3] = [
    ForwardKind { id: "local", label: "Local", flag: "-L", hint: "Open a service on the server from this computer" },
    ForwardKind { id: "remote", label: "Remote", flag: "-R", hint: "Let the server reach a service on this computer" },
    ForwardKind { id: "dynamic", label: "SOCKS", flag: "-D", hint: "Send apps through the server with a SOCKS proxy" },
];

/// A SOCKS proxy left without a port listens where most apps expect one
pub const DEFAULT_SOCKS_PORT: i64 = 1080;

pub fn kind_of(id: &str) -> &'static ForwardKind {
    FORWARD_KINDS.iter().find(|k| k.id == id).unwrap_or(&FORWARD_KINDS[0])
}

/// The address worth copying: what an app on this computer connects to
/// (local, SOCKS), or what a program on the server connects to (remote,
/// `on_server`)
pub struct ForwardAddress {
    pub address: String,
    pub on_server: bool,
}
pub fn forward_address(f: &PortForward) -> ForwardAddress {
    let on_server = f.kind == "remote";
    let port = if on_server { f.remote_port } else { f.local_port };
    ForwardAddress { address: format!("localhost:{port}"), on_server }
}

/// One line for the toast after a forward starts
pub fn started_text(f: &PortForward, host_label: &str) -> String {
    match f.kind.as_str() {
        "remote" => format!("{host_label} now listens on localhost:{}", f.remote_port),
        "dynamic" => format!("SOCKS proxy on localhost:{}", f.local_port),
        _ => format!("Listening on localhost:{}", f.local_port),
    }
}
