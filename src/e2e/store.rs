//! The engine's record (engine/store.ts): small and with no secret, by user, under `duvet.e2e.<user_id>.<key>` beside
//! the device client.rs keeps there for the identify. What it holds is the engine's: each reader checks what it reads.
use serde_json::Value;

pub const DEVICE_KEYS: &str = "device_keys";
pub const KEPT_APPROVALS: &str = "approvals";
pub const KEPT_LATER: &str = "later";
pub const KEPT_TRANSFERS: &str = "transfers";
pub const PENDING_SENDS: &str = "pending_sends";
pub const PENDING_CHANGES: &str = "pending_changes";
pub const KEPT_ROTATION: &str = "rotation";
pub const APPROVED_HERE: &str = "approved_here";
pub const KEYS_AGAIN: &str = "keys_again";
pub const RELISTED: &str = "relisted";
pub const KEPT_RESET: &str = "reset";
pub const LISTED: &str = "listed";
pub const REFUSED_GENERATIONS: &str = "refused_generations";
pub const ANOTHER_GROUPS: &str = "another_groups";
pub const SHARE_KEYS: &str = "share_keys";
pub const KEY_CHANGES: &str = "key_changes";
pub const VERIFIED_CONTACTS: &str = "verified_contacts";
pub const BACKUP_RESTORE: &str = "backup_restore";
pub const BACKUP_KEY_SEEN: &str = "backup_key_seen";
pub const BACKUP_REENCRYPT: &str = "backup_reencrypt";
pub const BACKUP_PAUSE: &str = "backup_paused";
pub const BACKUP_SET_ASIDE: &str = "backup_set_aside";
pub const LEGACY_RECORDS: &str = "legacy_records";

/// What a new device of this installation starts without.
pub const DEVICE_RECORD: [&str; 22] = [
    DEVICE_KEYS, KEPT_APPROVALS, KEPT_TRANSFERS, KEPT_LATER, APPROVED_HERE, PENDING_SENDS, PENDING_CHANGES, KEPT_ROTATION, KEYS_AGAIN, RELISTED, KEPT_RESET, LISTED, REFUSED_GENERATIONS, ANOTHER_GROUPS, SHARE_KEYS,
    KEY_CHANGES, VERIFIED_CONTACTS, BACKUP_RESTORE, BACKUP_KEY_SEEN, BACKUP_REENCRYPT, BACKUP_PAUSE, BACKUP_SET_ASIDE,
];

pub const KNOWN_DEVICES: &str = "known_devices";
pub const TOLD_INACTIVE: &str = "told_inactive";
pub const TOLD_ADDED: &str = "told_added";
pub const EXTERNAL_SENDER: &str = "external_sender";

/// The record of one user's engine.
pub trait EngineStore: Send {
    fn read(&self, key: &str) -> Option<Value>;
    /// Keeps a JSON value under the key; null forgets it.
    fn write(&self, key: &str, value: Value);
    /// Which record this is, for what a session holds beside it (legacy.rs): one user's.
    fn scope(&self) -> String;
}

/// The app's record, in its storage.
pub struct PageStore {
    user: String,
}

impl PageStore {
    pub fn new(user: &str) -> Self {
        Self { user: user.to_string() }
    }

    fn name(&self, key: &str) -> String {
        format!("duvet.e2e.{}.{key}", self.user)
    }
}

impl EngineStore for PageStore {
    fn read(&self, key: &str) -> Option<Value> {
        crate::storage::Storage::shared().get(&self.name(key)).and_then(|t| serde_json::from_str(&t).ok())
    }

    fn scope(&self) -> String {
        self.user.clone()
    }

    fn write(&self, key: &str, value: Value) {
        if value.is_null() {
            crate::storage::Storage::shared().remove(&self.name(key));
        } else {
            crate::storage::Storage::shared().set(&self.name(key), &value.to_string());
        }
    }
}

/// A test's record, in memory.
#[cfg(test)]
pub struct MemoryStore(pub std::sync::Mutex<std::collections::HashMap<String, Value>>, u64);

#[cfg(test)]
impl Default for MemoryStore {
    fn default() -> Self {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self(Default::default(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
    }
}

#[cfg(test)]
impl EngineStore for MemoryStore {
    fn read(&self, key: &str) -> Option<Value> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn scope(&self) -> String {
        format!("test-{}", self.1)
    }

    fn write(&self, key: &str, value: Value) {
        let mut m = self.0.lock().unwrap();
        if value.is_null() {
            m.remove(key);
        } else {
            m.insert(key.to_string(), value);
        }
    }
}

/// The device this installation registered for the user (client.ts' deviceOf), which every identify names.
pub fn device_of(user: &str) -> Option<String> {
    crate::storage::Storage::shared().get(&format!("duvet.e2e.{user}.device"))
}

pub fn keep_device(user: &str, device: &str) {
    crate::storage::Storage::shared().set(&format!("duvet.e2e.{user}.device"), device);
}

pub fn forget_device(user: &str) {
    crate::storage::Storage::shared().remove(&format!("duvet.e2e.{user}.device"));
}

/// The user the app last connected as (its READY's), whose device a new session's identify names before READY says.
pub fn last_user() -> Option<String> {
    crate::storage::Storage::shared().get("duvet.e2e.user")
}

pub fn keep_user(user: &str) {
    crate::storage::Storage::shared().set("duvet.e2e.user", user);
}

/// identifyDevice: the device the next identify names.
pub fn identify_device() -> Option<String> {
    last_user().and_then(|u| device_of(&u))
}

/// deviceName: this installation's name among the user's devices.
pub fn device_name() -> String {
    let system = if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    };
    format!("Duvet for {system}")
}
