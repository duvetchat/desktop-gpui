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

/// readApprovalFrame's first test: the inbox's approval frames (`{"duvet":"approval",...}` in base64) are the approval
/// flow's, never the core's.
pub fn is_approval_frame(message: &str) -> bool {
    let Some(bytes) = canonical_bytes(message) else { return false };
    let Ok(text) = std::str::from_utf8(&bytes) else { return false };
    let Ok(serde_json::Value::Object(v)) = serde_json::from_str::<serde_json::Value>(text) else { return false };
    v.get("duvet").and_then(|d| d.as_str()) == Some("approval") && v.keys().all(|k| matches!(k.as_str(), "duvet" | "step" | "data" | "name"))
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
    fn approval_frames_are_told_apart() {
        assert!(is_approval_frame(&b64(br#"{"duvet":"approval","step":"hello","data":"AA=="}"#)));
        assert!(!is_approval_frame(&b64(br#"{"duvet":"other"}"#)));
        assert!(!is_approval_frame("garbage"));
    }
}
