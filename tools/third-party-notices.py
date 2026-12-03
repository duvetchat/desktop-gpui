#!/usr/bin/env python3
"""Writes assets/licenses.json: the notices of what the app ships, which Settings → Licenses and /licenses show
(src/mainview/third-party-notices.ts and licenses/notices.ts at the pinned commit, for this build).

- page: every crate linked into the app (cargo tree's normal edges for Linux x64, no proc-macros), each with the text of
  the licence it ships under: MIT where its expression offers it, else the expression's first, from the crate's own
  licence files, else that licence's standard text (tools/licenses/). A NOTICE file comes with it.
- assets: the fonts, the emoji and the icons kept in assets/, with their own licence files.
- core: null, as this build carries no encryption core.

Run it from the repository's root after a dependency changes: python3 tools/third-party-notices.py
"""
import glob
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REGISTRY = glob.glob(os.path.expanduser("~/.cargo/registry/src/index.crates.io-*"))
STANDARD = os.path.join(ROOT, "tools", "licenses")
# What the build refuses, as the source's MANIFEST.accepted: never the GPL, the AGPL or the LGPL.
REFUSED = re.compile(r"\b(A?GPL|LGPL)")
# C a crate compiles into the app from sources it carries, under a licence of its own that the crate's files don't give:
# its text follows the crate's (Oniguruma, which syntect's grammars run on; Cisco's OpenH264, the camera's codec).
BUNDLED = {"onig_sys": ["oniguruma/COPYING"], "openh264-sys2": ["upstream/LICENSE"]}


def crates():
    out = subprocess.run(
        ["cargo", "tree", "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}|{l}", "--target", "x86_64-unknown-linux-gnu"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    seen = {}
    for line in out.splitlines():
        line = line.replace(" (*)", "").strip()
        if not line or "|" not in line:
            continue
        p, lic = line.split("|", 1)
        parts = p.split(" ")
        name, version = parts[0], parts[1].lstrip("v")
        path = parts[2].strip("()") if len(parts) > 2 else None
        if name == "duvet-desktop":
            continue
        seen[(name, version)] = (lic.strip(), path)
    return seen


def chosen(expression):
    """The licence an expression is taken under: MIT where it's offered, else its first."""
    options = [o.strip("() ") for o in re.split(r"\s+OR\s+|/", expression) if o.strip("() ")]
    return "MIT" if "MIT" in options else (options[0] if options else expression)


def crate_dir(name, version, path):
    if path and os.path.isdir(path):
        return path
    for reg in REGISTRY:
        d = os.path.join(reg, f"{name}-{version}")
        if os.path.isdir(d):
            return d
    return None


def licence_files(d):
    """A crate's licence files: LICENSE*, COPYING*, UNLICENSE*, and those in a LICENSES folder (REUSE's layout)."""
    out = []
    for f in os.listdir(d):
        path = os.path.join(d, f)
        if os.path.isdir(path):
            if f.lower() == "licenses":
                out += [os.path.join(f, g) for g in os.listdir(path) if os.path.isfile(os.path.join(path, g))]
        elif re.match(r"(?i)^(licen[cs]e|copying|unlicense)", f):
            out.append(f)
    return sorted(out)


def licence_text(d, licence, name):
    files = licence_files(d) if d else []
    key = licence.lower().replace("-2.0", "").replace("-", "")
    pick = [f for f in files if key in f.lower().replace("-", "").replace("_", "")]
    if not pick and len(files) == 1:
        pick = files
    if not pick:
        # LICENSE.md beside LICENSE-APACHE.md: the file no other licence names is this one's.
        others = [f for f in files if not re.search(r"(?i)apache|mit|bsd|zlib|unlicense|cc0|isc|boost|mpl", f)]
        if len(others) == 1 and len(files) > 1:
            pick = others
    if not pick:
        # A crate whose files name no licence (LICENSE alone, or LICENSE.md and LICENSE.txt): the first that says it.
        pick = [f for f in files if licence.split("-")[0].lower() in open(os.path.join(d, f), errors="replace").read(4000).lower()][:1]
    if pick:
        return open(os.path.join(d, pick[0]), errors="replace").read().strip()
    std = os.path.join(STANDARD, f"{licence}.txt")
    if os.path.exists(std):
        return open(std).read().replace("{name}", name).strip()
    return None


def notice_text(d):
    if not d:
        return ""
    files = sorted(f for f in os.listdir(d) if re.match(r"(?i)^notice", f))
    return "\n\n".join(open(os.path.join(d, f), errors="replace").read().strip() for f in files)


def assets():
    a = lambda *p: os.path.join(ROOT, "assets", *p)
    entries = [
        ("Inter", None, "OFL-1.1", [a("fonts", "Inter-OFL.txt")]),
        ("Roboto", None, "OFL-1.1", [a("fonts", "Roboto-OFL.txt")]),
        ("Fraunces", None, "OFL-1.1", [a("fonts", "Fraunces-OFL.txt")]),
        ("Fira Mono", None, "OFL-1.1", [a("fonts", "OFL-FiraMono.txt")]),
        ("Twemoji", None, "CC-BY-4.0 AND Apache-2.0", [a("fonts", "Twemoji-LICENSE.md")]),
        ("Lucide", None, "ISC", [a("icons", "LICENSE-lucide.txt")]),
        ("emoji-datasource", None, "MIT", [a("emoji", "LICENSE-emoji-datasource")]),
        ("Shiki's GitHub themes", "4.0.2", "MIT", [a("code-themes", "LICENSE")]),
    ]
    out = []
    for name, version, licence, texts in entries:
        e = {"name": name, "license": licence, "text": "\n\n".join(open(t).read().strip() for t in texts)}
        if version:
            e["version"] = version
        out.append(e)
    return out


def main():
    page, missing, refused = [], [], []
    for (name, version), (expression, path) in sorted(crates().items()):
        if REFUSED.search(expression) and not re.search(r"\bOR\b|/", expression):
            refused.append(f"{name} {version}: {expression}")
            continue
        d = crate_dir(name, version, path)
        if " AND " in expression and d:
            # Several licences at once (encoding_rs's WHATWG part): every licence file the crate has.
            files = sorted(f for f in os.listdir(d) if re.match(r"(?i)^(licen[cs]e|copying|copyright)", f))
            text = "\n\n".join(open(os.path.join(d, f), errors="replace").read().strip() for f in files) or None
        else:
            text = licence_text(d, chosen(expression), name)
        if not text:
            missing.append(f"{name} {version}: {expression}")
            continue
        notice = notice_text(d)
        for f in BUNDLED.get(name, []):
            path = os.path.join(d, f) if d else None
            if not path or not os.path.isfile(path):
                missing.append(f"{name} {version}: its bundled {f}")
                continue
            notice = "\n\n".join(t for t in [notice, open(path, errors="replace").read().strip()] if t)
        page.append({"name": name, "version": version, "license": expression, "text": text + ("\n\n" + notice if notice else "")})
    if missing or refused:
        for m in missing:
            print("no licence text:", m, file=sys.stderr)
        for r in refused:
            print("refused licence:", r, file=sys.stderr)
        sys.exit(1)
    data = {"page": page, "bun": [], "runtime": [], "assets": assets(), "core": None}
    with open(os.path.join(ROOT, "assets", "licenses.json"), "w") as f:
        json.dump(data, f, ensure_ascii=False, separators=(",", ":"))
    print(f"{len(page)} crates, {len(data['assets'])} assets")


if __name__ == "__main__":
    main()
