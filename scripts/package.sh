#!/usr/bin/env bash
# This system's download, named Duvet (#351): a built app and its encryption library, under one folder, the library
# where the app loads it from (src/e2e/core.rs's library_path: native/core/<platform>/ beside the executable).
#
# - Windows: Duvet-windows-x64.zip, with Duvet/Duvet.exe and Duvet/native/core/win-x64/duvet_e2e_ffi.dll.
# - Linux: Duvet-linux-x64.tar.gz, with Duvet/Duvet and Duvet/native/core/linux-x64/libduvet_e2e_ffi.so.
# - macOS: Duvet-macos-arm64.zip, with Duvet.app: its Info.plist (resources/macos/Info.plist), the executable and the
#   library in Contents/MacOS, the app's icon (resources/macos/AppIcon.icon in Liquid Glass, and icon.iconset for a
#   Mac that can't compile that one), signed ad hoc, as there's no Apple Developer account yet.
#
# The names carry no version, so a link to the release's always gets the newest. The release publishes each beside the
# updater's files, which installed apps keep updating from (src/updates.rs puts the executable in the running one's
# place, whatever it's named), and CI makes each from its debug build. What it makes, it checks: the archive holds those
# files and no other, and on macOS the bundle, as it extracts, has a valid Info.plist and signature, and its executable
# runs.
#
#   scripts/package.sh <built executable> <out folder>
set -euo pipefail
exe="${1:?usage: scripts/package.sh <built executable> <out folder>}"
out="${2:?usage: scripts/package.sh <built executable> <out folder>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    lib=native/core/win-x64/duvet_e2e_ffi.dll
    archive="$out/Duvet-windows-x64.zip"
    expected=(Duvet/Duvet.exe "Duvet/$lib")
    mkdir -p "$work/Duvet/$(dirname "$lib")"
    cp "$exe" "$work/Duvet/Duvet.exe"
    cp "$root/$lib" "$work/Duvet/$lib"
    # Windows' own tar, bsdtar, which writes a zip for a .zip: Git Bash's GNU tar writes none.
    bsdtar="$(cygpath -S)/tar.exe"
    "$bsdtar" -a -cf "$(cygpath -w "$archive")" -C "$(cygpath -w "$work")" Duvet
    list() { "$bsdtar" -tf "$(cygpath -w "$archive")"; }
    ;;
  Linux)
    lib=native/core/linux-x64/libduvet_e2e_ffi.so
    archive="$out/Duvet-linux-x64.tar.gz"
    expected=(Duvet/Duvet "Duvet/$lib")
    mkdir -p "$work/Duvet/$(dirname "$lib")"
    cp "$exe" "$work/Duvet/Duvet"
    cp "$root/$lib" "$work/Duvet/$lib"
    # Owned by root, not by the runner's user, whose ID a root that unpacks it (into /opt) would give the files.
    tar -czf "$archive" --owner=0 --group=0 --numeric-owner -C "$work" Duvet
    list() { tar -tzf "$archive"; }
    ;;
  Darwin)
    lib=native/core/macos-arm64/libduvet_e2e_ffi.dylib
    archive="$out/Duvet-macos-arm64.zip"
    expected=(Duvet.app/Contents/Info.plist Duvet.app/Contents/MacOS/Duvet "Duvet.app/Contents/MacOS/$lib" \
      Duvet.app/Contents/Resources/AppIcon.icns Duvet.app/Contents/_CodeSignature/CodeResources)
    app="$work/Duvet.app"
    mkdir -p "$app/Contents/MacOS/$(dirname "$lib")" "$app/Contents/Resources"
    cp "$exe" "$app/Contents/MacOS/Duvet"
    cp "$root/$lib" "$app/Contents/MacOS/$lib"
    iconutil -c icns -o "$app/Contents/Resources/AppIcon.icns" "$root/resources/macos/icon.iconset"
    # The oldest macOS it runs on: the newest its binaries are built for (their LC_BUILD_VERSION's minos), the
    # library's 14.0 (duvetchat/e2e's artifacts.yml) above the app's own.
    minimum="$(for binary in "$app/Contents/MacOS/Duvet" "$app/Contents/MacOS/$lib"; do
      vtool -show-build "$binary" | awk '$1 == "minos" { print $2 }'
    done | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)"
    [ -n "$minimum" ] || { echo "No macOS version in the binaries' load commands" >&2; exit 1; }
    sed -e "s/@VERSION@/$version/g" -e "s/@MINIMUM@/$minimum/g" "$root/resources/macos/Info.plist" > "$app/Contents/Info.plist"
    # The Liquid Glass icon (#527, the source's scripts/app-icon.ts, desktop#373): AppIcon.icon, an Icon Composer document
    # of the logo's layers, the source's byte for byte, which macOS 26 lights and draws in light, dark and tinted. Xcode's
    # actool compiles it into Assets.car, where the Info.plist's CFBundleIconName finds it. macOS before 26 goes by the
    # name too, and shows the flat drawing actool puts in the same file. A Mac that can't compile it, whose Xcode or macOS
    # is from before 26 (on macOS 15, Xcode 26's actool mostly crashes on a .icon), goes on with the AppIcon.icns alone and
    # says so; on any other, a failure stops here.
    icon="$work/icon"
    mkdir "$icon"
    actool="$(xcrun actool --version --output-format human-readable-text 2> /dev/null | sed -n 's/.*short-bundle-version: \([0-9]*\).*/\1/p' || true)"
    darwin="$(uname -r)"
    if [ "${actool:-0}" -lt 26 ]; then
      echo "actool ${actool:-missing}: AppIcon.icon takes Xcode 26's, so the app has the icon.iconset's icon alone" >&2
    elif xcrun actool "$root/resources/macos/AppIcon.icon" --compile "$icon" --app-icon AppIcon --include-all-app-icons \
      --platform macosx --target-device mac --minimum-deployment-target "$minimum" --development-region en \
      --enable-on-demand-resources NO --output-partial-info-plist "$icon/partial.plist" \
      --output-format human-readable-text --notices --warnings --errors && [ -s "$icon/Assets.car" ]; then
      cp "$icon/Assets.car" "$app/Contents/Resources/Assets.car"
      plutil -insert CFBundleIconName -string AppIcon "$app/Contents/Info.plist"
      expected+=(Duvet.app/Contents/Resources/Assets.car)
    elif [ "${darwin%%.*}" -ge 25 ]; then
      echo "actool $actool made no Assets.car of AppIcon.icon" >&2
      exit 1
    else
      echo "actool $actool made no Assets.car of AppIcon.icon: it takes macOS 26, so the app has the icon.iconset's icon alone" >&2
    fi
    # From the inside out: the library, then the bundle, whose seal takes it in.
    codesign --force --sign - "$app/Contents/MacOS/$lib"
    codesign --force --sign - "$app"
    # The signatures are in the binaries and _CodeSignature: none of the runner's extended attributes goes in.
    ditto -c -k --norsrc --keepParent "$app" "$archive"
    list() { /usr/bin/tar -tf "$archive"; }
    ;;
  *)
    echo "No download for $(uname -s)" >&2
    exit 1
    ;;
esac

# The archive's files (its folders left out), which must be the ones above.
listed="$(list | tr -d '\r' | grep -v '/$' | LC_ALL=C sort)"
echo "$archive:"
echo "$listed"
if [ "$listed" != "$(printf '%s\n' "${expected[@]}" | LC_ALL=C sort)" ]; then
  echo "It should hold just: ${expected[*]}" >&2
  exit 1
fi

if [ "$(uname -s)" = Darwin ]; then
  # The bundle as a download gives it: its Info.plist, its signature, and the library where the app looks for it,
  # which the signature seals.
  ditto -x -k "$archive" "$work/extracted"
  app="$work/extracted/Duvet.app"
  plutil -lint "$app/Contents/Info.plist"
  codesign --verify --deep --strict --verbose=2 "$app"
  # Its executable runs, its signature taken by macOS and its libraries found by dyld, which lists them
  # (DYLD_PRINT_LIBRARIES): before anything else, and so before any window, it waits up to 15 s for the process
  # DUVET_UPDATED_FROM names, as a version an update opened does (src/updates.rs's wait_for_previous). Still running
  # 3 s on, it's stopped.
  sleep 30 &
  previous=$!
  DYLD_PRINT_LIBRARIES=1 DUVET_UPDATED_FROM="$previous" "$app/Contents/MacOS/Duvet" 2> "$work/run.log" &
  running=$!
  sleep 3
  kill "$running" 2> /dev/null || true
  status=0
  wait "$running" || status=$?
  kill "$previous"
  echo "Duvet.app's executable ran, with $(grep -c '' "$work/run.log") lines from dyld:"
  head -5 "$work/run.log"
  if [ "$status" != 143 ]; then
    cat "$work/run.log"
    echo "Duvet.app's executable ended before it was stopped (status $status)" >&2
    exit 1
  fi
fi
