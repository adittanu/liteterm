//! Small choices the interface remembers on this computer (a layout, the last
//! group shown), in one file beside the database. What syncs or matters more
//! is in the settings table.

use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default)]
pub struct Prefs {
    path: Option<PathBuf>,
    values: BTreeMap<String, String>,
    new: bool,
}

impl Prefs {
    pub fn load(path: PathBuf) -> Prefs {
        let values = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let new = !path.exists();
        Prefs { path: Some(path), values, new }
    }
    /// There was no file yet. True once: from here on there is one.
    pub fn first_start(&mut self) -> bool {
        let new = std::mem::take(&mut self.new);
        if new {
            self.write();
        }
        new
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
    pub fn is(&self, key: &str, value: &str) -> bool {
        self.get(key) == Some(value)
    }
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if self.get(key) == Some(&value) {
            return;
        }
        self.values.insert(key.to_string(), value);
        self.write();
    }
    fn write(&self) {
        let Some(path) = &self.path else { return };
        // A layout choice that can't be written is not worth an error
        if let Ok(json) = serde_json::to_vec_pretty(&self.values) {
            let tmp = path.with_extension("tmp");
            let _ = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_there_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("liteterm-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui.json");
        let mut prefs = Prefs::load(path.clone());
        assert!(prefs.first_start() && !prefs.first_start());
        assert!(!Prefs::load(path.clone()).first_start());
        prefs.set("hosts.layout", "list");
        assert!(Prefs::load(path).is("hosts.layout", "list"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
