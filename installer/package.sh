#!/bin/bash
# Makes everything a release has for a Mac, out of a finished build:
#
#   installer/package.sh --build target/release --out dist --repo owner/hiddenpool \
#     --licenses target/licenses.txt
#
# The files are the disk image for people, HiddenPool.app in a ZIP for updates, their sums and the
# list for updates. The list still has to be signed: see docs/release.md.
#
# The signature names nobody: without a paid account of Apple macOS warns when the program is
# opened for the first time.
set -euo pipefail

while (($#)); do
  case "$1" in
    # The folder with the program.
    --build) build=$2 ;;
    --out) out=$2 ;;
    --repo) repo=$2 ;;
    --licenses) licenses=$2 ;;
    *) echo "unknown: $1" >&2; exit 2 ;;
  esac
  shift 2
done
: "${build:?}" "${out:?}" "${repo:?}" "${licenses:?}"

root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$root/Cargo.toml")
system=$(sed -nE 's/^MACOSX_DEPLOYMENT_TARGET = "([0-9.]+)"$/\1/p' "$root/.cargo/config.toml")
[[ $version && $system ]] || { echo 'no version in Cargo.toml or .cargo/config.toml' >&2; exit 1; }
identifier=$(tr '[:upper:]' '[:lower:]' <<<"io.github.${repo/\//.}")
platform=macos-arm64
name="HiddenPool-$version-$platform"

mkdir -p "$out"
stage=$(mktemp -d)
chmod 755 "$stage"
trap 'rm -rf "$stage"' EXIT
app="$stage/HiddenPool.app"
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$resources"
cp "$build/hiddenpool" "$app/Contents/MacOS/"
sed -e "s/@VERSION@/$version/" -e "s/@SYSTEM@/$system/" -e "s/@IDENTIFIER@/$identifier/" \
  "$root/installer/macos/Info.plist" >"$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
cp -R "$root/installer/macos/ru.lproj" "$root/crates/hp-app/resources/hiddenpool.icns" "$resources/"
cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$root/NOTICE" "$resources/"
# The libraries, then what is not a library: the typeface, the icons and the logos of systems.
assets="$root/crates/hp-ui/assets"
line=$(printf '=%.0s' {1..80})
{
  cat "$licenses"
  for text in fonts/OFL.txt icons/LICENSE-LUCIDE.txt logos/LICENSE-DEVICON.txt \
    logos/LICENSE-HERMES.txt logos/LICENSE-OPENCLAW.txt; do
    printf '\n%s\n' "$line"
    cat "$assets/$text"
  done
} >"$resources/THIRD_PARTY_LICENSES.txt"

# Attributes of files would break the signature on another computer.
xattr -cr "$app"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# The way it lies here it is unpacked by crates/hp-core/src/updates.rs.
zip="$out/$name.zip"
rm -f "$zip"
ditto -c -k --norsrc --noextattr --keepParent "$app" "$zip"

image="$out/$name.dmg"
rm -f "$image"
if command -v dmgbuild >/dev/null; then
  dmgbuild -s "$root/installer/macos/image.py" -D app="$app" -D here="$root/installer/macos" \
    HiddenPool "$image" >/dev/null
else
  echo 'without dmgbuild the image has no picture: installer/macos/requirements.txt' >&2
  ln -s /Applications "$stage/Applications"
  hdiutil create -quiet -ov -fs HFS+ -format UDZO -volname HiddenPool -srcfolder "$stage" "$image"
fi

sum() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
# What crates/hp-core/src/updates.rs reads.
jq -n --arg version "$version" --arg repo "$repo" --arg platform "$platform" \
  --arg at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --arg name "$name.zip" \
  --arg sum "$(sum "$zip")" --argjson size "$(stat -f %z "$zip")" '{
    schema: 1,
    product: "hiddenpool",
    version: $version,
    released_at: $at,
    notes_url: "https://github.com/\($repo)/releases/tag/v\($version)",
    artifacts: {($platform): {portable: {
      name: $name,
      url: "https://github.com/\($repo)/releases/download/v\($version)/\($name)",
      size: $size,
      sha256: $sum
    }}}
  }' >"$out/update-manifest.json"
for file in "$image" "$zip"; do
  printf '%s  %s\n' "$(sum "$file")" "$(basename "$file")"
done >"$out/SHA256SUMS.txt"
ls -l "$out"
