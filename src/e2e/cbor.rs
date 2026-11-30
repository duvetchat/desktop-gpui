//! The CBOR the core writes its signed objects in (lib/e2e/cbor.ts), read only to tell which device a certificate is
//! for and which devices a list names; the core checks every signature. And conventions.ts' canonical base64 and
//! approval frames, which the inbox tells apart from what goes to the core.
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Cbor {
    Int(i128),
    Bytes(Vec<u8>),
    Text(String),
    List(Vec<Cbor>),
    Map(HashMap<String, Cbor>),
    Bool(bool),
    Null,
}

/// canonicalBytes: the bytes of a base64 text that is the one way to write them (padded standard base64), else none.
pub fn canonical_bytes(text: &str) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(text).ok()?;
    (STANDARD.encode(&bytes) == text).then_some(bytes)
}

/// One CBOR value, as the core writes them: definite lengths, text keys, no tags; none for anything else.
pub fn cbor(bytes: &[u8]) -> Option<Cbor> {
    let mut at = 0usize;
    let v = item(bytes, &mut at, 0)?;
    (at == bytes.len()).then_some(v)
}

fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
    let end = at.checked_add(n)?;
    let s = bytes.get(*at..end)?;
    *at = end;
    Some(s)
}

fn uint(bytes: &[u8], at: &mut usize, info: u8) -> Option<u64> {
    if info < 24 {
        return Some(info as u64);
    }
    let size = match info {
        24 => 1,
        25 => 2,
        26 => 4,
        27 => 8,
        _ => return None,
    };
    Some(take(bytes, at, size)?.iter().fold(0u64, |v, b| (v << 8) | *b as u64))
}

fn item(bytes: &[u8], at: &mut usize, depth: usize) -> Option<Cbor> {
    if depth > 32 {
        return None;
    }
    let head = *take(bytes, at, 1)?.first()?;
    let info = head & 31;
    match head >> 5 {
        0 => Some(Cbor::Int(uint(bytes, at, info)? as i128)),
        1 => Some(Cbor::Int(-1 - uint(bytes, at, info)? as i128)),
        2 => {
            let n = usize::try_from(uint(bytes, at, info)?).ok()?;
            Some(Cbor::Bytes(take(bytes, at, n)?.to_vec()))
        }
        3 => {
            let n = usize::try_from(uint(bytes, at, info)?).ok()?;
            Some(Cbor::Text(String::from_utf8(take(bytes, at, n)?.to_vec()).ok()?))
        }
        4 => {
            let n = uint(bytes, at, info)?;
            let mut list = vec![];
            for _ in 0..n {
                list.push(item(bytes, at, depth + 1)?);
            }
            Some(Cbor::List(list))
        }
        5 => {
            let n = uint(bytes, at, info)?;
            let mut map = HashMap::new();
            for _ in 0..n {
                let Cbor::Text(key) = item(bytes, at, depth + 1)? else { return None };
                if map.contains_key(&key) {
                    return None;
                }
                let v = item(bytes, at, depth + 1)?;
                map.insert(key, v);
            }
            Some(Cbor::Map(map))
        }
        7 => match info {
            20 => Some(Cbor::Bool(false)),
            21 => Some(Cbor::Bool(true)),
            22 => Some(Cbor::Null),
            _ => None,
        },
        _ => None,
    }
}

fn as_map(v: Option<&Cbor>) -> Option<&HashMap<String, Cbor>> {
    match v? {
        Cbor::Map(m) => Some(m),
        _ => None,
    }
}

fn as_bytes(v: Option<&Cbor>) -> Option<&[u8]> {
    match v? {
        Cbor::Bytes(b) => Some(b),
        _ => None,
    }
}

/// A 16-byte string as a UUID's text.
pub fn as_uuid(v: Option<&Cbor>) -> Option<String> {
    let b = as_bytes(v).filter(|b| b.len() == 16)?;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// The body of a signed object (`{body, sig}`, in base64), read.
fn signed_body(signed: &str) -> Option<HashMap<String, Cbor>> {
    let bytes = canonical_bytes(signed)?;
    let outer = cbor(&bytes)?;
    let body = as_bytes(as_map(Some(&outer))?.get("body"))?;
    match cbor(body)? {
        Cbor::Map(m) => Some(m),
        _ => None,
    }
}

/// The device a certificate names, or none.
pub fn certificate_device(certificate: &str) -> Option<String> {
    as_uuid(signed_body(certificate)?.get("device"))
}

/// The device an approval's commitment asks to have approved (its CBOR map in base64, its `device`).
pub fn commitment_device(commitment: &str) -> Option<String> {
    let bytes = canonical_bytes(commitment)?;
    as_uuid(as_map(cbor(&bytes).as_ref())?.get("device"))
}

/// The devices a device list names, with its `version`, or none.
pub fn list_devices(list: &str) -> Option<Vec<String>> {
    let body = signed_body(list)?;
    if !matches!(body.get("version"), Some(Cbor::Int(_))) {
        return None;
    }
    let Some(Cbor::List(devices)) = body.get("devices") else { return None };
    let ids: Vec<String> = devices.iter().filter_map(|d| as_uuid(Some(d))).collect();
    (ids.len() == devices.len()).then_some(ids)
}

/// A step of a device's approval, as one device sends it to another through the inbox: the core's bytes in base64, and
/// the new device's name, which the device approving it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalFrame {
    pub step: String,
    pub data: String,
    pub name: Option<String>,
}

const STEPS: [&str; 4] = ["commitment", "offer", "reveal", "transfer"];
/// The most characters a device's name has, counted by code point.
pub const MAX_DEVICE_NAME: usize = 64;

/// What a name loses (conventions.ts' visible): control characters, the line and paragraph separators, and every
/// format character but the zero-width joiner, which holds an emoji sequence together.
pub fn visible(text: &str) -> String {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    text.chars()
        .filter(|&c| c == '\u{200D}' || !matches!(c.general_category(), GeneralCategory::Control | GeneralCategory::LineSeparator | GeneralCategory::ParagraphSeparator | GeneralCategory::Format))
        .collect()
}

fn letter_or_digit(c: char) -> bool {
    use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
    matches!(c.general_category_group(), GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number)
}

/// LIKE_FINGERPRINT: four hex digits, then anything but a letter or a digit, then four hex digits again.
fn like_fingerprint(name: &str) -> bool {
    let c: Vec<char> = name.chars().collect();
    let hex = |i: usize| c.get(i).is_some_and(|x| x.is_ascii_hexdigit());
    (0..c.len()).any(|i| {
        if !(0..4).all(|k| hex(i + k)) {
            return false;
        }
        let mut j = i + 4;
        let gap = j;
        while c.get(j).is_some_and(|&x| !letter_or_digit(x)) {
            j += 1;
        }
        j > gap && (0..4).all(|k| hex(j + k))
    })
}

/// LIKE_CODE: six decimal digits, of any script, that no letter or digit touches.
fn like_code(name: &str) -> bool {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    let c: Vec<char> = name.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(|x| x.general_category() == GeneralCategory::DecimalNumber);
    (0..c.len()).any(|i| (0..6).all(|k| digit(i + k)) && (i == 0 || !letter_or_digit(c[i - 1])) && c.get(i + 6).is_none_or(|&x| !letter_or_digit(x)))
}

/// approvalFrameMessage: an approval frame as the inbox's message carries it: its JSON in UTF-8, its fields in this
/// order, in base64.
pub fn approval_frame_message(step: &str, data: &str, name: Option<&str>) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut json = format!("{{\"duvet\":\"approval\",\"step\":{},\"data\":{}", q(step), q(data));
    if let Some(name) = name {
        json.push_str(&format!(",\"name\":{}", q(name)));
    }
    json.push('}');
    STANDARD.encode(json.as_bytes())
}

/// readApprovalFrame: the approval frame an inbox message is, or none, when it's a message of the core between devices.
/// A frame is JSON with duvet "approval", one of the four steps, its data in base64, a name of 64 characters at most if
/// any, which looks like neither a fingerprint nor a code, and nothing else.
pub fn read_approval_frame(message: &str) -> Option<ApprovalFrame> {
    let bytes = canonical_bytes(message)?;
    let text = std::str::from_utf8(&bytes).ok()?;
    // A byte order mark stays for JSON to refuse.
    if text.starts_with('\u{FEFF}') {
        return None;
    }
    let serde_json::Value::Object(v) = serde_json::from_str::<serde_json::Value>(text).ok()? else { return None };
    if !v.keys().all(|k| matches!(k.as_str(), "duvet" | "step" | "data" | "name")) {
        return None;
    }
    if v.get("duvet").and_then(|d| d.as_str()) != Some("approval") {
        return None;
    }
    let step = v.get("step").and_then(|s| s.as_str()).filter(|s| STEPS.contains(s))?;
    let data = v.get("data").and_then(|d| d.as_str()).filter(|d| !d.is_empty() && canonical_bytes(d).is_some())?;
    let name = match v.get("name") {
        None => None,
        Some(serde_json::Value::String(n)) => {
            let shown = visible(n).trim().to_string();
            if shown.is_empty() || shown.chars().count() > MAX_DEVICE_NAME || like_fingerprint(&shown) || like_code(&shown) {
                return None;
            }
            Some(shown)
        }
        Some(_) => return None,
    };
    Some(ApprovalFrame { step: step.to_string(), data: data.to_string(), name })
}

/// Whether an inbox message is an approval frame: the approval flow's, never the core's.
pub fn is_approval_frame(message: &str) -> bool {
    read_approval_frame(message).is_some()
}

/// approvalFingerprint (Ruling 35): SHA-256 over `duvet approval fingerprint v1` and the commitment's bytes; its first
/// 8 bytes in 16 lowercase hex digits, in four groups of four.
pub fn approval_fingerprint(commitment: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"duvet approval fingerprint v1");
    h.update(commitment);
    let hex: String = h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{} {} {} {}", &hex[0..4], &hex[4..8], &hex[8..12], &hex[12..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    #[test]
    fn a_list_names_its_devices() {
        // body: {"version": 1, "devices": [16 bytes of 0x11]}
        let mut body = vec![0xa2, 0x67];
        body.extend_from_slice(b"version");
        body.push(0x01);
        body.push(0x67);
        body.extend_from_slice(b"devices");
        body.push(0x81);
        body.push(0x50);
        body.extend_from_slice(&[0x11; 16]);
        let mut signed = vec![0xa2, 0x64];
        signed.extend_from_slice(b"body");
        signed.push(0x58);
        signed.push(body.len() as u8);
        signed.extend_from_slice(&body);
        signed.push(0x63);
        signed.extend_from_slice(b"sig");
        signed.push(0x41);
        signed.push(0x00);
        assert_eq!(list_devices(&b64(&signed)), Some(vec!["11111111-1111-1111-1111-111111111111".to_string()]));
        // Not the one way to write it: none.
        assert_eq!(canonical_bytes("YQ"), None);
        assert_eq!(list_devices("not base64"), None);
    }

    #[test]
    fn frames_go_both_ways() {
        let m = approval_frame_message("commitment", "AAEC", Some("Duvet for Linux"));
        assert_eq!(String::from_utf8(STANDARD.decode(&m).unwrap()).unwrap(), r#"{"duvet":"approval","step":"commitment","data":"AAEC","name":"Duvet for Linux"}"#);
        assert_eq!(read_approval_frame(&m), Some(ApprovalFrame { step: "commitment".into(), data: "AAEC".into(), name: Some("Duvet for Linux".into()) }));
        // A name loses what doesn't show, and may look like neither a fingerprint nor a code.
        let named = |n: &str| read_approval_frame(&approval_frame_message("offer", "AA==", Some(n))).map(|f| f.name);
        assert_eq!(named(" Pixel\u{202E}8 "), Some(Some("Pixel8".into())));
        assert_eq!(named("ab12 cd34"), None);
        assert_eq!(named("code 123456"), None);
        assert_eq!(named("22041219NY"), Some(Some("22041219NY".into())));
        assert_eq!(named("\u{200B}"), None);
        assert_eq!(named(&"x".repeat(65)), None);
    }

    #[test]
    fn a_fingerprint_is_four_groups() {
        let f = approval_fingerprint(b"");
        assert_eq!(f.len(), 19);
        assert_eq!(f.split(' ').count(), 4);
    }

    #[test]
    fn approval_frames_are_told_apart() {
        assert!(is_approval_frame(&b64(br#"{"duvet":"approval","step":"offer","data":"AA=="}"#)));
        assert!(!is_approval_frame(&b64(br#"{"duvet":"approval","step":"hello","data":"AA=="}"#)));
        assert!(!is_approval_frame(&b64(br#"{"duvet":"approval","step":"offer","data":"AA"}"#)));
        assert!(!is_approval_frame(&b64(br#"{"duvet":"approval","step":"offer","data":"AA==","more":1}"#)));
        assert!(!is_approval_frame(&b64(br#"{"duvet":"other"}"#)));
        assert!(!is_approval_frame("garbage"));
    }
}
