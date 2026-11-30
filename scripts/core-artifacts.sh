#!/usr/bin/env bash
# The encryption core's libraries, from the release `artifacts-<7 digits>` of duvetchat/e2e that its artifacts.yml
# built for <commit> (the source's scripts/core-artifacts.ts): each file checked against the release's SHA256SUMS before
# any is written, then native/core/SOURCE.json with the repository, the commit and each file's SHA-256.
#
#   scripts/core-artifacts.sh <commit>
set -euo pipefail
commit="${1:?usage: scripts/core-artifacts.sh <commit>}"
short="${commit:0:7}"
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The release's name for each file, and where the app keeps it.
declare -A place=(
  [duvet_e2e_ffi.dll]="native/core/win-x64/duvet_e2e_ffi.dll"
  [libduvet_e2e_ffi.so]="native/core/linux-x64/libduvet_e2e_ffi.so"
  [macos-arm64-libduvet_e2e_ffi.dylib]="native/core/macos-arm64/libduvet_e2e_ffi.dylib"
  [THIRD-PARTY-NOTICES.txt]="native/core/THIRD-PARTY-NOTICES.txt"
)

{
  args=(-p SHA256SUMS)
  for name in "${!place[@]}"; do args+=(-p "$name"); done
  gh release download "artifacts-$short" -R duvetchat/e2e -D "$work" "${args[@]}"
}

for name in "${!place[@]}"; do
  want="$(awk -v n="$name" '$2 == n || $2 == "*"n {print $1}' "$work/SHA256SUMS")"
  [ -n "$want" ] || { echo "$name isn't in the release's SHA256SUMS" >&2; exit 1; }
  got="$(sha256sum "$work/$name" | cut -d' ' -f1)"
  [ "$want" = "$got" ] || { echo "$name: $got, the release says $want" >&2; exit 1; }
done

mkdir -p "$root/native/core"
{
  printf '{\n\t"repository": "duvetchat/e2e",\n\t"commit": "%s",\n\t"files": {\n' "$commit"
  first=1
  for name in duvet_e2e_ffi.dll libduvet_e2e_ffi.so macos-arm64-libduvet_e2e_ffi.dylib THIRD-PARTY-NOTICES.txt; do
    dest="${place[$name]}"
    mkdir -p "$root/$(dirname "$dest")"
    cp "$work/$name" "$root/$dest"
    [ $first = 1 ] || printf ',\n'
    first=0
    printf '\t\t"%s": "%s"' "$dest" "$(sha256sum "$root/$dest" | cut -d' ' -f1)"
  done
  printf '\n\t}\n}\n'
} > "$root/native/core/SOURCE.json"
echo "native/core at duvetchat/e2e@$commit"
