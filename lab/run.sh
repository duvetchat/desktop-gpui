#!/bin/bash
# Temporary: the packaged Duvet.app of main and of this branch, as macOS 26 draws them.
set -u
out=$PWD/lab-out; mkdir -p "$out"; exec > >(tee "$out/log.txt") 2>&1
lim() { perl -e 'alarm shift; exec @ARGV or die' "$@"; }
exe=$PWD/target/debug/duvet-desktop; work=$RUNNER_TEMP/lab; mkdir -p "$work"
sw_vers -productVersion; xcodebuild -version | head -1
git worktree add -q "$work/main" origin/main
"$work/main/scripts/package.sh" "$exe" "$work/before" > "$out/before.txt" 2>&1; echo "main's package.sh: $?"
scripts/package.sh "$exe" "$work/after" > "$out/after.txt" 2>&1; echo "this branch's: $?"; cat "$out/after.txt"
for w in before after; do ditto -x -k "$work/$w/Duvet-macos-arm64.zip" "$work/$w"; ls -la "$work/$w"/*.zip "$work/$w/Duvet.app/Contents/Resources"; done
after=$work/after/Duvet.app
plutil -p "$after/Contents/Info.plist"; codesign --verify --deep --strict --verbose=2 "$after"; codesign -dv "$after" 2>&1 | grep -i "ident\|sealed\|signature"
grep -A8 "Assets.car" "$after/Contents/_CodeSignature/CodeResources" | head -20
shasum -a 256 "$after/Contents/Resources/Assets.car"
echo "=== a Mac that can't compile it"
shim() { mkdir -p "$work/$1"; printf '#!/bin/bash\n%s\n' "$3" > "$work/$1/$2"; chmod +x "$work/$1/$2"; }
shim none xcrun 'exit 72'
shim old xcrun 'echo "short-bundle-version: 16.4"'
crash='case "$*" in *--version*) echo "short-bundle-version: 26.3";; *) echo "The tool closed the connection"; exit 255;; esac'
shim crash15 xcrun "$crash"; shim crash15 uname '[ "$1" = -r ] && echo 24.6.0 || exec /usr/bin/uname "$@"'
shim crash26 xcrun "$crash"
for s in none old crash15 crash26; do
  PATH="$work/$s:$PATH" scripts/package.sh "$exe" "$work/out-$s" > "$work/$s.txt" 2>&1; echo "$s: exit $?"; grep -i "actool\|Resources" "$work/$s.txt"
  [ -f "$work/out-$s/Duvet-macos-arm64.zip" ] && { ditto -x -k "$work/out-$s/Duvet-macos-arm64.zip" "$work/out-$s"; plutil -extract CFBundleIconName raw "$work/out-$s/Duvet.app/Contents/Info.plist"; }
done
echo "=== renders"
# macOS keeps icons by bundle ID: main's gets one of its own.
cp -R "$work/before/Duvet.app" "$work/before.app"; cp -R "$after" "$work/final.app"
plutil -replace CFBundleIdentifier -string com.duvet.desktop.before "$work/before.app/Contents/Info.plist"; codesign --force --sign - "$work/before.app"
for a in before final; do /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$work/$a.app"; done
shot=$work/shot; xcrun swiftc -O lab/shot.swift -o "$shot"; "$shot" "$out/sys" "$work"/{before,final}.app | grep "^before\|^final"
dock() { # name app
  defaults write com.apple.dock persistent-apps -array; defaults write com.apple.dock persistent-others -array
  for a in /System/Applications/Notes.app /System/Applications/Music.app "$2" /System/Applications/Messages.app /System/Applications/Podcasts.app; do
    defaults write com.apple.dock persistent-apps -array-add "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>$a</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>"; done
  defaults write com.apple.dock tilesize -int 96; defaults write com.apple.dock show-recents -bool false
  killall Dock; sleep 5; lim 30 screencapture -x "$out/dock-$1.png"; echo "dock $1: $?"
}
dock light-before "$work/before.app"; dock light-after "$work/final.app"
for theme in RegularDark TintedLight TintedDark; do
  defaults write -g AppleIconAppearanceTheme -string $theme; killall iconservicesagent 2>/dev/null; sleep 3
  "$shot" "$out/sys-$theme" "$work"/{before,final}.app > /dev/null
  dock "$theme-before" "$work/before.app"; dock "$theme-after" "$work/final.app"
done
