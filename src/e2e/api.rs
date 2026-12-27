//! The routes the engine calls (lib/api/e2e.ts' e2eApi), with the session's tokens. Each answers the API's JSON, or an
//! error whose status the engine decides by: a 426's `minimum` is UpdateRequired.
use serde_json::{Value, json};

use crate::api::{ANSWER_MS, ApiError, SLOW_ANSWER_MS, request};

pub type Answer = anyhow::Result<Value>;

/// The status of a refusal (0: no answer), none for an error that isn't the API's.
pub fn status_of(err: &anyhow::Error) -> Option<u16> {
    err.downcast_ref::<ApiError>().map(|e| e.status)
}

/// A 426's word: the lowest version with end-to-end encryption for this platform, none where it has none yet.
pub fn update_required(err: &anyhow::Error) -> Option<Option<String>> {
    let e = err.downcast_ref::<ApiError>()?;
    (e.status == 426).then(|| e.body.as_ref().and_then(|b| b.get("minimum")).and_then(Value::as_str).map(str::to_string))
}

/// What a refusal's Retry-After asks to wait, in milliseconds.
pub fn retry_after_ms(err: &anyhow::Error) -> Option<u64> {
    err.downcast_ref::<ApiError>().and_then(|e| e.retry_after_ms)
}

/// The refusal's JSON body (a 409's fields).
pub fn body_of(err: &anyhow::Error) -> Option<Value> {
    err.downcast_ref::<ApiError>().and_then(|e| e.body.clone())
}

/// A query's value, its reserved characters escaped (encodeURIComponent's set).
fn q(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn conv(id: &str) -> String {
    format!("/api/users/@me/conversations/{id}")
}

fn get(path: &str) -> Answer {
    request("GET", path, None, ANSWER_MS)
}
fn post(path: &str, body: Value) -> Answer {
    request("POST", path, Some(&body), ANSWER_MS)
}
fn put(path: &str, body: Value) -> Answer {
    request("PUT", path, Some(&body), ANSWER_MS)
}

pub fn config() -> Answer {
    get("/api/e2e")
}
pub fn device_challenge() -> Answer {
    request("POST", "/api/users/@me/devices/challenge", None, ANSWER_MS)
}
/// 201 for a new device, 200 for the same one again with the same keys, which binds the session to it.
pub fn register_device(device: Value) -> Answer {
    post("/api/users/@me/devices", device)
}
pub fn bind_device(device_id: &str, proof: &str) -> Answer {
    post(&format!("/api/users/@me/devices/{device_id}/bind"), json!({ "proof": proof }))
}
pub fn devices() -> Answer {
    get("/api/users/@me/devices")
}
pub fn delete_device(device_id: &str) -> Answer {
    request("DELETE", &format!("/api/users/@me/devices/{device_id}"), None, ANSWER_MS)
}
pub fn put_identity(identity: Value) -> Answer {
    put("/api/users/@me/identity", identity)
}
pub fn put_device_list(list: Value) -> Answer {
    put("/api/users/@me/device-list", list)
}
/// A 404 (`no identity`) for a user without one.
pub fn identity(user: &str) -> Answer {
    get(&format!("/api/users/{user}/identity"))
}
/// 50 users at most.
pub fn identities(users: &[String]) -> Answer {
    get(&format!("/api/users/identities?ids={}", q(&users.join(","))))
}
pub fn identity_backup() -> Answer {
    get("/api/users/@me/identity/backup")
}
pub fn put_key_packages(key_packages: Value) -> Answer {
    put("/api/users/@me/devices/@me/key-packages", json!({ "key_packages": key_packages }))
}
pub fn claim_key_packages(user: &str) -> Answer {
    request("POST", &format!("/api/users/{user}/key-packages/claim"), None, ANSWER_MS)
}
pub fn conversations() -> Answer {
    get("/api/users/@me/conversations")
}
pub fn create_conversation(made: Value) -> Answer {
    post("/api/users/@me/conversations", made)
}
pub fn group_info(conversation: &str) -> Answer {
    get(&format!("{}/mls/group-info", conv(conversation)))
}
pub fn commit(conversation: &str, commit: Value) -> Answer {
    post(&format!("{}/mls/commits", conv(conversation)), commit)
}
pub fn queue(conversation: &str, after: i64, limit: Option<u32>) -> Answer {
    let limit = limit.map(|l| format!("&limit={l}")).unwrap_or_default();
    get(&format!("{}/mls/queue?after={after}{limit}", conv(conversation)))
}
pub fn add_member(conversation: &str, user: &str, commit: Value) -> Answer {
    let mut body = commit;
    body["user_id"] = json!(user);
    post(&format!("{}/members", conv(conversation)), body)
}
pub fn remove_member(conversation: &str, user: &str, commit: Value) -> Answer {
    request("DELETE", &format!("{}/members/{user}", conv(conversation)), Some(&commit), ANSWER_MS)
}
pub fn leave(conversation: &str, statement: Option<&str>) -> Answer {
    let body = statement.map(|s| json!({ "statement": s }));
    request("DELETE", &format!("{}/members/@me", conv(conversation)), body.as_ref(), ANSWER_MS)
}
/// A message, its sealed files (if any) in a form after its fields, in the order its attachment_ids name them.
/// Posts a message, its files' upload given up once `stop` is set.
pub fn send_message(conversation: &str, message: &Value, files: Vec<Vec<u8>>, stop: &std::sync::atomic::AtomicBool) -> Answer {
    let path = format!("{}/messages", conv(conversation));
    if files.is_empty() {
        return post(&path, message.clone());
    }
    let mut parts = vec![];
    if let Some(fields) = message.as_object() {
        for (field, value) in fields {
            let values: Vec<&Value> = match value {
                Value::Array(a) => a.iter().collect(),
                v => vec![v],
            };
            for one in values {
                if one.is_null() {
                    continue;
                }
                let text = one.as_str().map(str::to_string).unwrap_or_else(|| one.to_string());
                parts.push(crate::api::Part::Text(field.clone(), text));
            }
        }
    }
    for f in files {
        parts.push(crate::api::Part::File { name: "files".into(), filename: "file".into(), content_type: "application/octet-stream".into(), bytes: f });
    }
    crate::api::send_form_until("POST", &path, &parts, stop)
}
pub fn edit_message(conversation: &str, message: &str, ciphertext: &str) -> Answer {
    request("PATCH", &format!("{}/messages/{message}", conv(conversation)), Some(&json!({ "ciphertext": ciphertext })), ANSWER_MS)
}
pub fn delete_message(conversation: &str, message: &str, ciphertext: &str) -> Answer {
    request("DELETE", &format!("{}/messages/{message}", conv(conversation)), Some(&json!({ "ciphertext": ciphertext })), ANSWER_MS)
}
pub fn message(conversation: &str, message: &str) -> Answer {
    get(&format!("{}/messages/{message}", conv(conversation)))
}
pub fn deleted_messages(conversation: &str, after: Option<&str>, limit: Option<usize>) -> Answer {
    let mut query: Vec<String> = after.map(|a| format!("after={}", q(a))).into_iter().collect();
    query.extend(limit.map(|l| format!("limit={l}")));
    let query = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };
    get(&format!("{}/messages/deleted{query}", conv(conversation)))
}
pub fn send_to_device(device: &str, message: &str) -> Answer {
    post(&format!("/api/devices/{device}/inbox"), json!({ "message": message }))
}
/// This device's inbox after `after`, oldest first, 100 at most.
pub fn inbox(after: Option<&str>) -> Answer {
    let after = after.map(|a| format!("?after={a}")).unwrap_or_default();
    get(&format!("/api/users/@me/devices/@me/inbox{after}"))
}
pub fn clear_inbox(through: &str) -> Answer {
    request("DELETE", &format!("/api/users/@me/devices/@me/inbox?through={through}"), None, ANSWER_MS)
}
pub fn put_share(conversation: &str, share: &str, upload: Value) -> Answer {
    put(&format!("{}/history-shares/{share}", conv(conversation)), upload)
}
pub fn put_share_part(conversation: &str, share: &str, n: usize, part: &[u8]) -> Answer {
    crate::api::request_bytes("PUT", &format!("{}/history-shares/{share}/parts/{n}", conv(conversation)), part, SLOW_ANSWER_MS)
}
pub fn complete_share(conversation: &str, share: &str) -> Answer {
    request("POST", &format!("{}/history-shares/{share}/complete", conv(conversation)), None, ANSWER_MS)
}
pub fn shares() -> Answer {
    get("/api/users/@me/history-shares")
}
pub fn share_part_url(share: &str, n: usize) -> Answer {
    get(&format!("/api/history-shares/{share}/parts/{n}"))
}
pub fn ack_share(share: &str) -> Answer {
    request("POST", &format!("/api/history-shares/{share}/ack"), None, ANSWER_MS)
}
pub fn segments(query: &[(&str, &str)]) -> Answer {
    let qs: Vec<String> = query.iter().map(|(k, v)| format!("{k}={}", q(v))).collect();
    let qs = if qs.is_empty() { String::new() } else { format!("?{}", qs.join("&")) };
    get(&format!("/api/users/@me/backup/segments{qs}"))
}
pub fn put_segment(conversation: &str, day: &str, segment: &[u8], replaces: Option<&str>) -> Answer {
    crate::api::request_bytes("PUT", &format!("/api/users/@me/backup/segments/{conversation}/{day}?replaces={}", replaces.unwrap_or("none")), segment, SLOW_ANSWER_MS)
}
pub fn segment_url(segment: &str) -> Answer {
    get(&format!("/api/users/@me/backup/segments/{segment}"))
}
pub fn report_decrypt_failure(kind: &str, count: Option<u32>) -> Answer {
    post("/api/e2e/decrypt-failures", json!({ "kind": kind, "count": count }))
}

/// How many times a download waits out the API's budget of bytes an IP downloads (a 429), and the longest wait.
const BUDGET_WAITS: u32 = 3;
const BUDGET_WAIT_MOST_S: u64 = 60;

/// The bytes at a signed URL, through the API itself (`stream=1`), with none of the app's headers: no session token,
/// cookie or X-Duvet-Client, which a redirect would carry to the storage's host. `most` bytes at most.
pub fn download(url: &str, most: u64) -> anyhow::Result<Vec<u8>> {
    let signed = if url.starts_with("http") { url.to_string() } else { format!("{}{url}", crate::common::host_url()) };
    let at = format!("{signed}{}stream=1", if signed.contains('?') { "&" } else { "?" });
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_millis(SLOW_ANSWER_MS)).timeout_read(std::time::Duration::from_millis(SLOW_ANSWER_MS)).redirects(0).build();
    let mut waited = 0;
    loop {
        match agent.get(&at).call() {
            Ok(res) => {
                let mut bytes = vec![];
                std::io::Read::read_to_end(&mut std::io::Read::take(res.into_reader(), most + 1), &mut bytes)?;
                if bytes.len() as u64 > most {
                    anyhow::bail!("the file is larger than {most} bytes");
                }
                return Ok(bytes);
            }
            Err(ureq::Error::Status(429, res)) if waited < BUDGET_WAITS => {
                let secs = res.header("Retry-After").and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.).ceil() as u64;
                std::thread::sleep(std::time::Duration::from_secs(secs.min(BUDGET_WAIT_MOST_S)));
                waited += 1;
            }
            Err(ureq::Error::Status(status, _)) => return Err(ApiError { status, said: None, detail: format!("Request failed with status {status}"), body: None, retry_after_ms: None }.into()),
            Err(e) => return Err(ApiError { status: 0, said: None, detail: e.to_string(), body: None, retry_after_ms: None }.into()),
        }
    }
}

/// A message's sealed file at its signed URL, `most` bytes at most: one the API refuses (403, a signature older than
/// its 24 hours) is signed again, once.
pub fn sealed_file(url: &str, most: u64) -> anyhow::Result<Vec<u8>> {
    match download(url, most) {
        Ok(b) => Ok(b),
        Err(e) if status_of(&e) == Some(403) => {
            let re = regex_lite_attachment_id(url).ok_or(e)?;
            let signed = request("POST", &format!("/attachments/{re}/resign"), None, ANSWER_MS)?;
            download(signed.get("url").and_then(Value::as_str).unwrap_or_default(), most)
        }
        Err(e) => Err(e),
    }
}

fn regex_lite_attachment_id(url: &str) -> Option<String> {
    let at = url.find("/attachments/")? + "/attachments/".len();
    let id: String = url[at..].chars().take(36).collect();
    (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(id)
}
