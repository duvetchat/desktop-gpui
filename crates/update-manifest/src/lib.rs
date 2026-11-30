//! The manifest the release workflow signs for each update of the app (the source's update-manifest.ts, desktop#456):
//! the platform it's for, the version, and each file it puts in place, by its release asset's name, where it goes beside
//! the executable, its size and its SHA-256, signed with Ed25519. The app takes an update only once this manifest
//! verifies under the public key it ships, is for its platform, is newer than its version, and each file it downloads
//! has the size and the SHA-256 the manifest names.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const HEADER: &str = "duvet desktop-gpui update v1";
/// The most files an update puts in place, and the most bytes one has.
pub const MOST_FILES: usize = 8;
pub const MOST_BYTES: u64 = 512 << 20;

/// A file of an update: its release asset, where it goes (relative to the executable's folder, `/`-separated), its size
/// and its SHA-256 in hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// What a signature covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The channel, the system and the architecture: stable-win-x64, stable-linux-x64, stable-macos-arm64.
    pub platform: String,
    /// x.y.z.
    pub version: String,
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub facts: Facts,
    /// The Ed25519 signature of `bytes(facts)`, in base64.
    pub signature: String,
}

fn platform_ok(p: &str) -> bool {
    let mut parts = p.split('-');
    let (Some(channel), Some(os), Some(arch), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return false };
    (1..=16).contains(&channel.len()) && channel.bytes().all(|b| b.is_ascii_lowercase()) && ["win", "macos", "linux"].contains(&os) && ["x64", "arm64"].contains(&arch)
}

/// x.y.z, each without a leading zero.
fn version_parts(v: &str) -> Option<[u64; 3]> {
    let mut out = [0u64; 3];
    let mut parts = v.split('.');
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn segment_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// A file as a signature may cover it: one line, no part passing for another, and a path that stays in the app's folder.
fn file_ok(f: &File) -> bool {
    let segments: Vec<&str> = f.path.split('/').collect();
    segment_ok(&f.name) && (1..=4).contains(&segments.len()) && segments.iter().all(|s| segment_ok(s)) && f.size <= MOST_BYTES && f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether facts are shaped as a signature may cover them.
pub fn well_formed(facts: &Facts) -> bool {
    let mut paths: Vec<&str> = facts.files.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    platform_ok(&facts.platform) && version_parts(&facts.version).is_some() && (1..=MOST_FILES).contains(&facts.files.len()) && facts.files.iter().all(file_ok) && paths.len() == facts.files.len()
}

/// The bytes a signature covers: one line each.
pub fn bytes(facts: &Facts) -> Vec<u8> {
    let mut lines = vec![HEADER.to_string(), facts.platform.clone(), facts.version.clone()];
    lines.extend(facts.files.iter().map(|f| format!("{} {} {} {}", f.name, f.path, f.size, f.sha256)));
    lines.join("\n").into_bytes()
}

/// A manifest as fetched, or none when it isn't one: any JSON goes in.
pub fn parse(json: &Value) -> Option<Manifest> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let files = json
        .get("files")?
        .as_array()?
        .iter()
        .map(|f| Some(File { name: s(f, "name")?, path: s(f, "path")?, size: f.get("size")?.as_u64()?, sha256: s(f, "sha256")? }))
        .collect::<Option<Vec<File>>>()?;
    let facts = Facts { platform: s(json, "platform")?, version: s(json, "version")?, files };
    let signature = s(json, "signature")?;
    (well_formed(&facts) && signature.len() == 88 && STANDARD.decode(&signature).is_ok_and(|b| b.len() == 64)).then_some(Manifest { facts, signature })
}

pub fn to_json(m: &Manifest) -> Value {
    json!({
        "platform": m.facts.platform,
        "version": m.facts.version,
        "files": m.facts.files.iter().map(|f| json!({ "name": f.name, "path": f.path, "size": f.size, "sha256": f.sha256 })).collect::<Vec<_>>(),
        "signature": m.signature,
    })
}

/// Signs facts with an Ed25519 private key (PKCS #8, its DER).
pub fn sign(pkcs8: &[u8], facts: Facts) -> anyhow::Result<Manifest> {
    anyhow::ensure!(well_formed(&facts), "the update's facts aren't well formed");
    let key = ring::signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(pkcs8).map_err(|e| anyhow::anyhow!("the signing key doesn't read: {e}"))?;
    let signature = STANDARD.encode(key.sign(&bytes(&facts)).as_ref());
    Ok(Manifest { facts, signature })
}

/// Whether a manifest's signature verifies under an Ed25519 public key (its 32 raw bytes).
pub fn verifies(public: &[u8], m: &Manifest) -> bool {
    let Ok(signature) = STANDARD.decode(&m.signature) else { return false };
    well_formed(&m.facts) && ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public).verify(&bytes(&m.facts), &signature).is_ok()
}

/// Whether a version x.y.z is newer than another; anything that isn't one is never newer.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (version_parts(candidate), version_parts(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// A new key pair: its private half (PKCS #8 DER) and its public half (32 raw bytes).
pub fn new_key() -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    use ring::signature::KeyPair as _;
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(|e| anyhow::anyhow!("no key was made: {e}"))?;
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| anyhow::anyhow!("the key doesn't read: {e}"))?;
    Ok((pkcs8.as_ref().to_vec(), pair.public_key().as_ref().to_vec()))
}

/// The SHA-256 of bytes, in hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            platform: "stable-win-x64".into(),
            version: "1.2.3".into(),
            files: vec![
                File { name: "stable-win-x64-duvet-desktop.exe".into(), path: "duvet-desktop.exe".into(), size: 10, sha256: "a".repeat(64) },
                File { name: "stable-win-x64-duvet_e2e_ffi.dll".into(), path: "native/core/win-x64/duvet_e2e_ffi.dll".into(), size: 5, sha256: "b".repeat(64) },
            ],
        }
    }

    #[test]
    fn a_signed_manifest_verifies_and_reads_back() {
        let (private, public) = new_key().unwrap();
        let m = sign(&private, facts()).unwrap();
        assert!(verifies(&public, &m));
        let back = parse(&to_json(&m)).unwrap();
        assert_eq!(back, m);
        assert!(verifies(&public, &back));
        let (_, other) = new_key().unwrap();
        assert!(!verifies(&other, &m));
    }

    #[test]
    fn a_changed_fact_doesnt_verify() {
        let (private, public) = new_key().unwrap();
        let m = sign(&private, facts()).unwrap();
        for change in 0..4 {
            let mut t = m.clone();
            match change {
                0 => t.facts.version = "1.2.4".into(),
                1 => t.facts.platform = "stable-linux-x64".into(),
                2 => t.facts.files[0].sha256 = "c".repeat(64),
                _ => t.facts.files[1].path = "duvet_e2e_ffi.dll".into(),
            }
            assert!(!verifies(&public, &t), "change {change}");
        }
    }

    #[test]
    fn paths_stay_in_the_apps_folder() {
        for path in ["../evil", "/etc/passwd", "a//b", "a/./b", "a\\b", "", "native/core/x/y/z"] {
            let mut f = facts();
            f.files[0].path = path.into();
            assert!(!well_formed(&f), "{path}");
        }
        let mut twice = facts();
        twice.files[1].path = twice.files[0].path.clone();
        assert!(!well_formed(&twice));
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(!is_newer("1.2.3", "1.2.3"));
        assert!(!is_newer("1.2.03", "1.2.2"));
        assert!(!is_newer("1.2", "1.1.9"));
        assert!(!is_newer("2.0.0-beta", "1.0.0"));
    }
}
