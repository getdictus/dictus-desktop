#!/usr/bin/env bash
# Turns the `platforms` input of pr-test-build.yml into its build matrix.
#
#   PLATFORMS="windows-x64,ubuntu-22.04" .github/scripts/pr-test-build-matrix.sh
#
# Prints two lines for $GITHUB_OUTPUT: matrix=<json> and platforms=<names>.
# Exits 1 on an unknown name or when no name is left, so a run can never be
# green without having built anything.
set -euo pipefail

# Keep the names in sync with the input description in pr-test-build.yml.
ALL='[
  {"name": "macos-arm64",      "platform": "macos-26",         "args": "--target aarch64-apple-darwin",    "target": "aarch64-apple-darwin"},
  {"name": "macos-x64",        "platform": "macos-latest",     "args": "--target x86_64-apple-darwin",     "target": "x86_64-apple-darwin"},
  {"name": "ubuntu-22.04",     "platform": "ubuntu-22.04",     "args": "--bundles deb",                    "target": "x86_64-unknown-linux-gnu"},
  {"name": "ubuntu-24.04",     "platform": "ubuntu-24.04",     "args": "--bundles appimage,rpm",           "target": "x86_64-unknown-linux-gnu"},
  {"name": "ubuntu-24.04-arm", "platform": "ubuntu-24.04-arm", "args": "--bundles appimage,deb,rpm",       "target": "aarch64-unknown-linux-gnu"},
  {"name": "windows-x64",      "platform": "windows-latest",   "args": "",                                 "target": "x86_64-pc-windows-msvc"},
  {"name": "windows-arm64",    "platform": "windows-11-arm",   "args": "--target aarch64-pc-windows-msvc", "target": "aarch64-pc-windows-msvc"}
]'

wanted=$(jq -cn --arg input "${PLATFORMS-}" \
  '$input | split(",") | map(gsub("^\\s+|\\s+$"; "")) | map(select(. != ""))')
allowed=$(jq -r '["all"] + map(.name) | join(", ")' <<< "$ALL")
unknown=$(jq -r --argjson wanted "$wanted" '$wanted - (["all"] + map(.name)) | map(tojson) | join(", ")' <<< "$ALL")

if [ "$wanted" = "[]" ]; then
  echo "::error::No platform given. Allowed names, comma-separated: $allowed" >&2
  exit 1
fi
if [ -n "$unknown" ]; then
  echo "::error::Unknown platform: $unknown. Allowed names, comma-separated: $allowed" >&2
  exit 1
fi

selected=$(jq -c --argjson wanted "$wanted" \
  'map(select(.name as $name | $wanted | any(. == "all" or . == $name)))' <<< "$ALL")

echo "matrix=$(jq -c '{include: map(del(.name))}' <<< "$selected")"
echo "platforms=$(jq -r 'map(.name) | join(", ")' <<< "$selected")"
