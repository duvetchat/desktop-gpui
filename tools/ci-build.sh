#!/usr/bin/env bash
# Downloads CI's Linux build (ci.yml's artifact duvet-desktop-linux, kept a day) into target/ci/ and prints its path,
# for tools/shot.sh:
#   DUVET_BIN=$(tools/ci-build.sh pr <number>) tools/shot.sh <out.png> [seconds] …
#   tools/ci-build.sh run <run id>
# A pull request's is its head's latest CI run's, which builds the head merged into main. Beside it, native/ links to
# this checkout's, so the app loads the e2e core from there (src/e2e/core.rs's library_path), as a packaged app loads
# the one beside it.
set -euo pipefail
repo=duvetchat/desktop-gpui
here=$(cd "$(dirname "$0")/.." && pwd)
case "${1:-}" in
  pr)
    sha=$(gh pr view "${2:?usage: tools/ci-build.sh pr <number>}" -R "$repo" --json headRefOid -q .headRefOid)
    run=$(gh run list -R "$repo" -w ci.yml -c "$sha" -L 1 --json databaseId -q '.[0].databaseId')
    ;;
  run) run=${2:?usage: tools/ci-build.sh run <id>} ;;
  *) echo "usage: tools/ci-build.sh pr <number> | run <id>" >&2; exit 2 ;;
esac
[[ $run =~ ^[0-9]+$ ]] || { echo "no CI run found" >&2; exit 1; }
dir=$here/target/ci
rm -rf "$dir"
gh run download "$run" -R "$repo" -n duvet-desktop-linux -D "$dir" >&2
chmod +x "$dir/duvet-desktop"
ln -s "$here/native" "$dir/native"
echo "run $run" >&2
echo "$dir/duvet-desktop"
