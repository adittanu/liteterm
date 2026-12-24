//! Desktop notices, for what happens while LiteTerm is not in front.

use crate::backend::Backend;
use rune_notify::{Identity, Notification};
use std::sync::atomic::{AtomicU64, Ordering};

/// Names the app to the system, once at the start
pub fn setup() {
    // Without a name nothing posts on Windows; elsewhere this is harmless
    let _ = rune_notify::register(&Identity::new("com.liteterm.app", "LiteTerm").icon_name("liteterm"));
    rune_notify::prepare();
}

/// Show a notice. A click brings LiteTerm to the front, on its own.
pub fn show(be: &Backend, title: String, body: String) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = format!("liteterm-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    be.spawn(move |_| async move {
        rune_notify::post(&Notification::new(id, title).body(body));
    });
}
