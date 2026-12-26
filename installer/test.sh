#!/bin/bash
# Installs from the disk image, starts, ends and removes, and looks each time at what is there:
#
#   installer/test.sh dist/HiddenPool-0.1.0-macos-arm64.dmg
#
# The program and its data lie in a folder of their own, and no window appears. The home folder is
# there as well, with a keychain of its own: nothing of whoever runs this is touched.
set -euo pipefail

image=$1
zip=${image%.dmg}.zip
place=$(cd "$(mktemp -d)" && pwd -P)
export HOME="$place/home" HIDDENPOOL_DATA_DIR="$place/data" HIDDENPOOL_HEADLESS=1
app="$place/HiddenPool.app"
program="$app/Contents/MacOS/hiddenpool"
volume="$place/volume"

finish() {
  "$program" cli app_quit >/dev/null 2>&1 || true
  hdiutil detach -quiet "$volume" 2>/dev/null || true
  rm -rf "$place"
}
trap finish EXIT

ok() { echo "ok: $1"; }
fail() { echo "it is not so: $1" >&2; exit 1; }
is() { local what=$1; shift; if "$@"; then ok "$what"; else fail "$what"; fi; }
is_not() { local what=$1; shift; if "$@"; then fail "$what"; else ok "$what"; fi; }
start() {
  "$program" --background >/dev/null 2>&1 &
  for _ in {1..60}; do
    if "$program" cli system_status >/dev/null 2>&1; then return; fi
    sleep 0.5
  done
  fail 'the program starts'
}
quit() {
  "$program" cli app_quit >/dev/null
  for _ in {1..60}; do
    if "$program" instance-status; then return; fi
    sleep 0.5
  done
  fail 'the program ends'
}

mkdir -p "$HOME/Library/Keychains" "$HOME/Library/Preferences" "$volume"
security create-keychain -p '' "$HOME/Library/Keychains/login.keychain-db"
security default-keychain -s "$HOME/Library/Keychains/login.keychain-db"

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$image"
is 'the way to Applications is beside the program' test -L "$volume/Applications"
pictures="$(dirname "$0")/macos"
is 'the picture behind the window is the moving one' cmp "$volume/.background.png" "$pictures/background.png"
is 'the disk has its own icon' cmp "$volume/.VolumeIcon.icns" "$pictures/disk.icns"
is 'the desktop shows that icon' test "$(GetFileInfo -aC "$volume")" = 1
ditto "$volume/HiddenPool.app" "$app"
hdiutil detach -quiet "$volume"
is 'the signature is whole' codesign --verify --strict "$app"
for file in hiddenpool.icns NOTICE THIRD_PARTY_LICENSES.txt ru.lproj/InfoPlist.strings; do
  is "$file is there" test -f "$app/Contents/Resources/$file"
done
is 'it tells its version' grep -qE '^hiddenpool [0-9]' <("$program" --version)

start
ok 'the program runs'
is 'it makes its data' test -f "$HIDDENPOOL_DATA_DIR/hiddenpool.db"
quit
ok 'the program ends'

# What an update puts in place.
mkdir "$place/new"
ditto -x -k "$zip" "$place/new"
is 'the version for updates is the same one' diff -r "$app" "$place/new/HiddenPool.app"

is 'its traces are gone' "$program" uninstall-cleanup
is 'the data are still there' test -f "$HIDDENPOOL_DATA_DIR/hiddenpool.db"
is 'it goes with its data' "$program" uninstall-cleanup --remove-data
is_not 'the data are gone' test -e "$HIDDENPOOL_DATA_DIR"
