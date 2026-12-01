//! sign-update: the manifest's signer (the source's scripts/sign-update.ts). The release signs with this repository's
//! scripts/sign-update.ts, in a job that compiles nothing, which its build job first holds byte for byte to this one's
//! `sign`, under a key it makes (#203).
//!
//! - `sign-update keygen <private-key-file>`: a new key pair; the private half (PKCS #8, base64) goes to the file, made
//!   readable by this user alone, and the public half (32 raw bytes, base64) is printed, for the app to ship.
//! - `sign-update sign <platform> <version> <manifest-out> <name>=<path>=<local file>...`: the manifest of those files,
//!   signed with the key in DESKTOP_GPUI_UPDATE_SIGNING_KEY (base64 PKCS #8), which is never printed.
//! - `sign-update verify <public key> <manifest> <local file>...`: the manifest verifies under the public key, and each
//!   local file is the one it names, in its order.
use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use update_manifest::{Facts, File, new_key, parse, sha256_hex, sign, to_json, verifies};

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("sign-update: {e}");
        std::process::exit(1);
    }
}

fn run(args: Vec<String>) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let [_, out] = args.as_slice() else { anyhow::bail!("usage: sign-update keygen <private-key-file>") };
            let (private, public) = new_key()?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(out)?;
            file.write_all(STANDARD.encode(&private).as_bytes())?;
            println!("{}", STANDARD.encode(&public));
            Ok(())
        }
        Some("sign") => {
            let [_, platform, version, out, files @ ..] = args.as_slice() else { anyhow::bail!("usage: sign-update sign <platform> <version> <manifest-out> <name>=<path>=<file>...") };
            let key = std::env::var("DESKTOP_GPUI_UPDATE_SIGNING_KEY").map_err(|_| anyhow::anyhow!("DESKTOP_GPUI_UPDATE_SIGNING_KEY isn't set"))?;
            let pkcs8 = STANDARD.decode(key.trim()).map_err(|_| anyhow::anyhow!("the signing key isn't base64"))?;
            let mut listed = vec![];
            for spec in files {
                let mut parts = spec.splitn(3, '=');
                let (Some(name), Some(path), Some(local)) = (parts.next(), parts.next(), parts.next()) else { anyhow::bail!("a file is <name>=<path>=<local file>: {spec}") };
                let bytes = std::fs::read(local)?;
                listed.push(File { name: name.into(), path: path.into(), size: bytes.len() as u64, sha256: sha256_hex(&bytes) });
            }
            let manifest = sign(&pkcs8, Facts { platform: platform.clone(), version: version.clone(), files: listed })?;
            std::fs::write(out, serde_json::to_string_pretty(&to_json(&manifest))?)?;
            Ok(())
        }
        Some("verify") => {
            let [_, public, manifest, locals @ ..] = args.as_slice() else { anyhow::bail!("usage: sign-update verify <public key> <manifest> <file>...") };
            let public = STANDARD.decode(public.trim()).map_err(|_| anyhow::anyhow!("the public key isn't base64"))?;
            let json: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest)?)?;
            let m = parse(&json).ok_or_else(|| anyhow::anyhow!("the manifest isn't well formed"))?;
            anyhow::ensure!(verifies(&public, &m), "the manifest doesn't verify under the app's public key");
            anyhow::ensure!(locals.len() == m.facts.files.len(), "the manifest names {} files", m.facts.files.len());
            for (file, local) in m.facts.files.iter().zip(locals) {
                let bytes = std::fs::read(local)?;
                anyhow::ensure!(bytes.len() as u64 == file.size && sha256_hex(&bytes) == file.sha256, "{local} isn't the file the manifest names as {}", file.name);
            }
            println!("{} {}: verified", m.facts.platform, m.facts.version);
            Ok(())
        }
        _ => anyhow::bail!("usage: sign-update keygen|sign|verify …"),
    }
}
