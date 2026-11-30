//! The core's host (src/bun/e2e/core.ts and rpc.ts's halves): the core's C library (duvetchat/e2e's `duvet_e2e_ffi`,
//! vendored in native/core at the commit SOURCE.json names), one database open at a time, each command a JSON in and a
//! JSON out. The engine calls it from its own thread, one command at a time.
//!
//! - **The database:** `<data>/e2e/<user_id>/core.db`; its key in the system's keyring (the Credential Manager, the
//!   Secret Service, the login Keychain) under the service `com.duvet.desktop.gpui` and the user's ID: the port's own,
//!   as one entry keeps one database's key and the Electrobun app's are under `com.duvet.desktop`.
//! - **A second instance** of the app gets `locked` from the core's `<path>.lock`.
//! - **Files and history packages** go part by part, as the source's worker hands them: a file's 64 KiB parts sealed or
//!   opened in turn; a package's parts kept here, by its ID, until they're asked for or dropped.
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;

use serde_json::{Value, json};

/// The core's error reply: its code and the rest of its fields.
#[derive(Clone, Debug)]
pub struct CoreError {
    pub code: String,
    pub message: String,
    pub extra: Value,
}

impl CoreError {
    pub fn new(code: &str, message: &str) -> Self {
        Self { code: code.into(), message: message.into(), extra: json!({}) }
    }

    fn from_reply(error: &Value) -> Self {
        Self {
            code: error.get("code").and_then(Value::as_str).unwrap_or("internal").to_string(),
            message: error.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
            extra: error.clone(),
        }
    }
}

impl std::error::Error for CoreError {}

/// The core's error behind an engine's failure, when that's what it is.
pub fn core_code(err: &anyhow::Error) -> Option<&CoreError> {
    err.downcast_ref::<CoreError>()
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// What `open` answers (host.ts' HostOpened).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    Ready { key_storage: Option<String> },
    Locked,
    /// The core didn't open: `bad_key` for a database its key no longer opens, anything else a failure another open
    /// may get past.
    Failed(String),
    /// No core for this system (an Intel Mac, a library that didn't load).
    Unsupported,
}

type OpenFn = unsafe extern "C" fn(*const c_char) -> *mut c_char;
type HandleFn = unsafe extern "C" fn(u64, *const c_char) -> *mut c_char;
type CloseFn = unsafe extern "C" fn(u64);
type FreeFn = unsafe extern "C" fn(*mut c_char);

struct Library {
    _lib: libloading::Library,
    open: OpenFn,
    handle: HandleFn,
    close: CloseFn,
    destroy: OpenFn,
    free: FreeFn,
}

/// The library's file for this system, in native/core (`DUVET_E2E_FFI` names another, as the source's tests do).
pub fn library_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("DUVET_E2E_FFI") {
        return Some(PathBuf::from(p));
    }
    let rel = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "win-x64/duvet_e2e_ffi.dll"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x64/libduvet_e2e_ffi.so"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-arm64/libduvet_e2e_ffi.dylib"
    } else {
        return None;
    };
    // Packaged, beside the app; from a checkout, the repository's.
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let candidates = [exe_dir.map(|d| d.join("native/core").join(rel)), Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("native/core").join(rel))];
    candidates.into_iter().flatten().find(|p| p.exists())
}

impl Library {
    fn load() -> Result<Self, String> {
        let path = library_path().ok_or("no core for this system")?;
        // SAFETY: the vendored library's C ABI, as include/duvet_e2e.h declares it.
        unsafe {
            let lib = libloading::Library::new(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let open = *lib.get::<OpenFn>(b"duvet_e2e_open\0").map_err(|e| e.to_string())?;
            let handle = *lib.get::<HandleFn>(b"duvet_e2e_handle\0").map_err(|e| e.to_string())?;
            let close = *lib.get::<CloseFn>(b"duvet_e2e_close\0").map_err(|e| e.to_string())?;
            let destroy = *lib.get::<OpenFn>(b"duvet_e2e_destroy\0").map_err(|e| e.to_string())?;
            let free = *lib.get::<FreeFn>(b"duvet_e2e_free\0").map_err(|e| e.to_string())?;
            Ok(Self { _lib: lib, open, handle, close, destroy, free })
        }
    }

    /// A string the library returned, read and handed back.
    fn take(&self, ptr: *mut c_char) -> Value {
        if ptr.is_null() {
            return json!({ "error": { "code": "internal", "message": "the core answered nothing" } });
        }
        // SAFETY: a NUL-terminated string this library returned and not yet freed.
        let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().to_string();
        unsafe { (self.free)(ptr) };
        serde_json::from_str(&text).unwrap_or_else(|_| json!({ "error": { "code": "internal", "message": "the core's reply didn't read" } }))
    }
}

/// The packages kept at most at once, as the source's worker keeps them.
const KEPT: usize = 8;

/// One user's core.
pub struct Core {
    lib: Option<Library>,
    load_error: Option<String>,
    handle: Option<u64>,
    folder: PathBuf,
    service: String,
    /// A test's key in place of the keyring (32 bytes, base64).
    key: Option<String>,
    shares: HashMap<String, Vec<String>>,
    stashes: HashMap<String, Vec<String>>,
}

impl Drop for Core {
    fn drop(&mut self) {
        self.close();
    }
}

fn reply(v: Value) -> Result<Value, CoreError> {
    if let Some(e) = v.get("error") {
        return Err(CoreError::from_reply(e));
    }
    Ok(v.get("ok").cloned().unwrap_or(Value::Null))
}

impl Core {
    /// The app's core: its databases under `<data>/e2e`, their keys in the keyring.
    pub fn new() -> Self {
        // A debug build may open its databases with a key of its own (`DUVET_E2E_KEY`, 32 bytes in base64) where no
        // keyring runs, as the source's tests do: never a release build.
        let key = if cfg!(debug_assertions) { std::env::var("DUVET_E2E_KEY").ok() } else { None };
        Self::with(crate::storage::data_dir().join("e2e"), "com.duvet.desktop.gpui".into(), key)
    }

    pub fn with(folder: PathBuf, service: String, key: Option<String>) -> Self {
        let (lib, load_error) = match Library::load() {
            Ok(l) => (Some(l), None),
            Err(e) => {
                log::warn!("[e2e] the core didn't load: {e}");
                (None, Some(e))
            }
        };
        Self { lib, load_error, handle: None, folder, service, key, shares: HashMap::new(), stashes: HashMap::new() }
    }

    pub fn supported(&self) -> bool {
        self.lib.is_some()
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    fn config(&self, user: &str) -> Value {
        let path = self.folder.join(user).join("core.db").to_string_lossy().to_string();
        match &self.key {
            Some(k) => json!({ "path": path, "db_key": k }),
            None => json!({ "path": path, "keyring": { "service": self.service, "account": user } }),
        }
    }

    /// Opens this user's database on this device, or makes it (another one open is closed first).
    pub fn open(&mut self, user: &str) -> Opened {
        self.close();
        let Some(lib) = &self.lib else { return Opened::Unsupported };
        if let Err(e) = std::fs::create_dir_all(self.folder.join(user)) {
            log::warn!("[e2e] no folder for the database: {e}");
            return Opened::Failed("internal".into());
        }
        let config = CString::new(self.config(user).to_string()).unwrap_or_default();
        // SAFETY: a NUL-terminated string valid for the call.
        let opened = lib.take(unsafe { (lib.open)(config.as_ptr()) });
        if let Some(e) = opened.get("error") {
            let code = e.get("code").and_then(Value::as_str).unwrap_or("internal").to_string();
            if code == "locked" {
                return Opened::Locked;
            }
            log::warn!("[e2e] the core didn't open: {code}");
            return Opened::Failed(code);
        }
        self.handle = opened.pointer("/ok/handle").and_then(Value::as_u64);
        let key_storage = self.handle(&json!({ "cmd": "status" })).ok().and_then(|s| s.get("key_storage").and_then(Value::as_str).map(str::to_string));
        Opened::Ready { key_storage }
    }

    /// Runs one command: its reply's `ok`, or the core's error. With none open, `internal`: the core's own `not_found`
    /// would read as a group or a message missing.
    pub fn handle(&self, command: &Value) -> Result<Value, CoreError> {
        let (Some(lib), Some(handle)) = (&self.lib, self.handle) else { return Err(CoreError::new("internal", "no core is open")) };
        let text = CString::new(command.to_string()).map_err(|_| CoreError::new("bad_command", "a NUL in the command"))?;
        // SAFETY: an open handle and a NUL-terminated string valid for the call.
        reply(lib.take(unsafe { (lib.handle)(handle, text.as_ptr()) }))
    }

    /// sealParts and openParts: a file's parts (base64) through `attachment_encrypt` or `attachment_decrypt`, from
    /// part `index` on, the last one marked when `last`.
    pub fn file_parts(&self, seal: bool, key: &str, attachment_id: &str, index: u64, parts: &[String], last: bool) -> Result<Vec<String>, CoreError> {
        let cmd = if seal { "attachment_encrypt" } else { "attachment_decrypt" };
        let mut out = Vec::with_capacity(parts.len());
        for (n, data) in parts.iter().enumerate() {
            let done = self.handle(&json!({ "cmd": cmd, "key": key, "attachment_id": attachment_id, "index": index + n as u64, "last": last && n == parts.len() - 1, "data": data }))?;
            out.push(done.get("data").and_then(Value::as_str).unwrap_or_default().to_string());
        }
        Ok(out)
    }

    /// share: `history_share` or `catch_up`, its parts kept here, its reply without them (their count in `parts`).
    pub fn share(&mut self, command: &Value) -> Result<Value, CoreError> {
        if self.shares.len() >= KEPT {
            return Err(CoreError { code: "too_large".into(), message: format!("{KEPT} packages are kept at most"), extra: json!({ "limit": KEPT }) });
        }
        let mut made = self.handle(command)?;
        let parts: Vec<String> = made.get("parts").and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let id = made.get("share_id").and_then(Value::as_str).unwrap_or_default().to_string();
        made["parts"] = json!(parts.len());
        self.shares.insert(id, parts);
        Ok(made)
    }

    pub fn share_part(&self, share_id: &str, n: usize) -> Result<String, CoreError> {
        self.shares.get(share_id).and_then(|p| p.get(n)).cloned().ok_or_else(|| CoreError { code: "not_found".into(), message: "no such part".into(), extra: json!({ "what": "share" }) })
    }

    pub fn drop_share(&mut self, share_id: &str) {
        self.shares.remove(share_id);
    }

    /// stash: a received package's part, in its order.
    pub fn stash(&mut self, share_id: &str, n: usize, part: String) -> Result<(), CoreError> {
        if !self.stashes.contains_key(share_id) && self.stashes.len() >= KEPT {
            return Err(CoreError { code: "too_large".into(), message: format!("{KEPT} packages are kept at most"), extra: json!({ "limit": KEPT }) });
        }
        let parts = self.stashes.entry(share_id.to_string()).or_default();
        if n != parts.len() {
            return Err(CoreError { code: "bad_command".into(), message: "a package's parts go in in their order".into(), extra: json!({ "field": "n" }) });
        }
        parts.push(part);
        Ok(())
    }

    /// importShare: `history_import` with the parts stashed.
    pub fn import_share(&mut self, share_id: &str) -> Result<Value, CoreError> {
        let parts = self.stashes.remove(share_id).unwrap_or_default();
        self.handle(&json!({ "cmd": "history_import", "share_id": share_id, "parts": parts }))
    }

    pub fn close(&mut self) {
        if let (Some(lib), Some(h)) = (&self.lib, self.handle.take()) {
            // SAFETY: a handle open opened.
            unsafe { (lib.close)(h) };
        }
        self.shares.clear();
        self.stashes.clear();
    }

    /// Closes, then deletes this user's database and its key.
    pub fn destroy(&mut self, user: &str) -> Result<(), CoreError> {
        self.close();
        let Some(lib) = &self.lib else { return Err(CoreError::new("unsupported", "no core for this system")) };
        let config = CString::new(self.config(user).to_string()).unwrap_or_default();
        // SAFETY: a NUL-terminated string valid for the call.
        reply(lib.take(unsafe { (lib.destroy)(config.as_ptr()) })).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The vendored library opens a database with a test's key, answers `status`, and deletes it again.
    #[test]
    fn the_vendored_core_opens_answers_and_goes() {
        if library_path().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("duvet-core-test-{}", std::process::id()));
        let key = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [7u8; 32]);
        let mut core = Core::with(dir.clone(), "unused".into(), Some(key));
        assert!(core.supported(), "{:?}", core.load_error());
        assert_eq!(core.open("u1"), Opened::Ready { key_storage: Some("provided".into()) });
        let status = core.handle(&json!({ "cmd": "status" })).unwrap();
        assert!(status.is_object());
        assert_eq!(core.handle(&json!({ "cmd": "no_such_command" })).unwrap_err().code, "bad_command");
        core.destroy("u1").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
