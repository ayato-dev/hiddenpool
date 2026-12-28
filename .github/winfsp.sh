#!/bin/bash
# Installs the driver that keeps disposable profiles in memory on Windows: the one the program itself
# brings, with the same sum. Needs the rights of an administrator.
set -euo pipefail
file=$(jq -c '.components[] | select(.id == "winfsp") | .platforms["windows-x64"]' "$(dirname "$0")/../index/tools-index.json")
read -r url sum < <(jq -r '[.url, .sha256] | join(" ")' <<< "$file" | tr -d '\r')
installer=$(mktemp -d)/winfsp.msi
curl -sSfL --retry 3 -o "$installer" "$url"
echo "$sum *$installer" | sha256sum -c
MSYS2_ARG_CONV_EXCL='*' msiexec.exe /i "$(cygpath -w "$installer")" /qn /norestart
