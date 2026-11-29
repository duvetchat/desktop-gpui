//! The page's localStorage, as a JSON file in the app's data folder (`~/.local/share/duvet/<channel>/storage.json`):
//! read once, written through on every change.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub struct Storage {
    path: PathBuf,
    map: Mutex<BTreeMap<String, String>>,
}

impl Storage {
    pub fn shared() -> &'static Storage {
        static S: OnceLock<Storage> = OnceLock::new();
        S.get_or_init(|| {
            let dir = data_dir();
            let path = dir.join("storage.json");
            let map = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            Storage { path, map: Mutex::new(map) }
        })
    }

    pub fn get_item(&self, key: &str) -> Option<String> {
        self.map.lock().ok().and_then(|m| m.get(key).cloned())
    }

    /// Short for get_item.
    pub fn get(&self, key: &str) -> Option<String> {
        self.get_item(key)
    }

    pub fn set(&self, key: &str, value: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.insert(key.to_string(), value.to_string());
            self.flush(&m);
        }
    }

    pub fn remove(&self, key: &str) {
        if let Ok(mut m) = self.map.lock() {
            if m.remove(key).is_some() {
                self.flush(&m);
            }
        }
    }

    fn flush(&self, m: &BTreeMap<String, String>) {
        if let Some(dir) = self.path.parent() {
            if let Err(err) = std::fs::create_dir_all(dir) {
                eprintln!("storage: {err}");
                return;
            }
        }
        match serde_json::to_string_pretty(m) {
            Ok(text) => {
                let tmp = self.path.with_extension("json.tmp");
                if let Err(err) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.path)) {
                    eprintln!("storage: {err}");
                }
            }
            Err(err) => eprintln!("storage: {err}"),
        }
    }
}

/// The app's data folder for its channel (`DUVET_CHANNEL`, `stable` by default), as Electrobun's Utils.paths.userData.
pub fn data_dir() -> PathBuf {
    let channel = std::env::var("DUVET_CHANNEL").unwrap_or_else(|_| "stable".into());
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("duvet").join(channel)
}
