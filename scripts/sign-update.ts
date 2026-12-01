// The release's signer in the job that holds DESKTOP_GPUI_UPDATE_SIGNING_KEY, which compiles and installs nothing
// (#203, the source's desktop-electrobun#458): crates/update-manifest's `sign-update sign`, byte for byte, in Bun. The
// release's build job checks it against the `sign-update` it builds, with a key it makes, before it hands its files on.
//
//   bun --no-install scripts/sign-update.ts <public key> <platform> <version> <manifest-out> <name>=<path>=<file>...
//
// It signs the manifest of those files with the key in DESKTOP_GPUI_UPDATE_SIGNING_KEY (base64 PKCS #8, as
// `sign-update keygen` makes it), checks the signature under <public key> (its 32 raw bytes, base64), and only then
// writes the manifest. It imports Bun's and Node's own modules alone.
import { readFileSync, writeFileSync } from "node:fs";

/** crates/update-manifest's HEADER, the first of the lines a signature covers. */
const HEADER = "duvet desktop-gpui update v1";
/** crates/update-manifest's MOST_FILES and MOST_BYTES. */
const MOST_FILES = 8;
const MOST_BYTES = 512 * 1024 * 1024;

export type File = { name: string; path: string; size: number; sha256: string };

/** A name or a path's part as crates/update-manifest's `segment_ok` takes one. */
const segmentOk = (s: string) => s.length <= 128 && s !== "." && s !== ".." && /^[A-Za-z0-9._-]+$/.test(s);

/** crates/update-manifest's `well_formed`: what `sign-update sign` refuses to sign, and the app to take. */
export function wellFormed(platform: string, version: string, files: File[]): boolean {
	const fileOk = (f: File) => {
		const parts = f.path.split("/");
		return (
			segmentOk(f.name) &&
			parts.length <= 4 &&
			parts.every(segmentOk) &&
			f.size <= MOST_BYTES &&
			/^[0-9a-f]{64}$/.test(f.sha256)
		);
	};
	return (
		/^[a-z]{1,16}-(win|macos|linux)-(x64|arm64)$/.test(platform) &&
		/^(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})$/.test(version) &&
		files.length >= 1 &&
		files.length <= MOST_FILES &&
		files.every(fileOk) &&
		new Set(files.map((f) => f.path)).size === files.length
	);
}

/** The bytes a signature covers, as crates/update-manifest's `bytes` makes them: one line each. */
export function signedBytes(platform: string, version: string, files: File[]): Uint8Array {
	const lines = [HEADER, platform, version, ...files.map((f) => `${f.name} ${f.path} ${f.size} ${f.sha256}`)];
	return new TextEncoder().encode(lines.join("\n"));
}

/** The manifest as `sign-update sign` writes it: serde_json's pretty JSON, in to_json's order, with no last newline. */
export function manifestText(platform: string, version: string, files: File[], signature: string): string {
	const listed = files.map(({ name, path, size, sha256 }) => ({ name, path, size, sha256 }));
	return JSON.stringify({ platform, version, files: listed, signature }, null, 2);
}

// The Ed25519 PKCS #8 forms ring reads (`from_pkcs8_maybe_unchecked`): v1 (RFC 8410), the v2 that `sign-update keygen`
// makes, whose public key follows the seed under an implicit [1], and older ring's v2, under an explicit [1]. Neither
// WebCrypto nor OpenSSL reads either v2, so the seed, all Ed25519 signs from, goes into the v1 form.
const V1 = "302e020100300506032b657004220420";
const FORMS = [
	{ head: V1, size: 48, after: "" },
	{ head: "3051020101300506032b657004220420", size: 83, after: "812100" },
	{ head: "3053020101300506032b657004220420", size: 85, after: "a123032100" },
];

/** The key as v1 PKCS #8, which WebCrypto imports. */
export function asV1(pkcs8: Buffer): Buffer {
	const form = FORMS.find(
		({ head, size, after }) =>
			pkcs8.length === size &&
			pkcs8.subarray(0, 16).toString("hex") === head &&
			pkcs8.subarray(48, 48 + after.length / 2).toString("hex") === after,
	);
	if (!form) throw new Error("the signing key isn't an Ed25519 PKCS #8 key");
	return Buffer.concat([Buffer.from(V1, "hex"), pkcs8.subarray(16, 48)]);
}

/** A file as `sign-update sign` takes it: <name>=<path>=<local file>, the local file being all after the second `=`. */
function listed(spec: string): File {
	const first = spec.indexOf("=");
	const second = spec.indexOf("=", first + 1);
	if (first < 0 || second < 0) throw new Error(`a file is <name>=<path>=<local file>: ${spec}`);
	const bytes = readFileSync(spec.slice(second + 1));
	const sha256 = new Bun.CryptoHasher("sha256").update(bytes).digest("hex");
	return { name: spec.slice(0, first), path: spec.slice(first + 1, second), size: bytes.length, sha256 };
}

async function main([publicKey, platform, version, out, ...specs]: string[]): Promise<void> {
	if (!publicKey || !platform || !version || !out || specs.length === 0) {
		throw new Error("usage: sign-update.ts <public key> <platform> <version> <manifest-out> <name>=<path>=<file>...");
	}
	const files = specs.map(listed);
	if (!wellFormed(platform, version, files)) throw new Error("the update's facts aren't well formed");
	const key = process.env.DESKTOP_GPUI_UPDATE_SIGNING_KEY?.trim();
	if (!key) throw new Error("DESKTOP_GPUI_UPDATE_SIGNING_KEY isn't set");
	const bytes = signedBytes(platform, version, files);
	const signing = await crypto.subtle.importKey("pkcs8", asV1(Buffer.from(key, "base64")), "Ed25519", false, ["sign"]);
	const signature = new Uint8Array(await crypto.subtle.sign("Ed25519", signing, bytes));
	const checking = await crypto.subtle.importKey("raw", Buffer.from(publicKey, "base64"), "Ed25519", false, ["verify"]);
	if (!(await crypto.subtle.verify("Ed25519", checking, signature, bytes))) {
		throw new Error("the signature doesn't verify under the public key: the signing key isn't its other half");
	}
	writeFileSync(out, manifestText(platform, version, files, Buffer.from(signature).toString("base64")));
}

if (import.meta.main) await main(process.argv.slice(2));
