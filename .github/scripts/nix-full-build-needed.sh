#!/usr/bin/env bash
# Tells nix-check.yml whether the changes between two commits need the full
# nix build. Prints needed=true or needed=false for $GITHUB_OUTPUT.
#
#   .github/scripts/nix-full-build-needed.sh <base> <head>
#
# Answers false only after a successful diff with no matching file: a null or
# missing base commit, or a failed diff, means true.
set -euo pipefail

base="$1"
head="$2"

# What flake.nix reads by name or patches, the cargo config the nix build
# picks up, and this check itself.
PATTERN='^(flake\.(nix|lock)$|\.?nix/|\.cargo/|bun\.lock$|package\.json$|src-tauri/(Cargo\.(toml|lock)|tauri\.conf\.json|build\.rs)$|\.github/(workflows/nix-check\.yml|scripts/nix-full-build-needed\.sh)$)'

answer() {
  echo "Full nix build needed: $1 ($2)" >&2
  echo "needed=$1"
  exit 0
}

if [[ -z "$base" || "$base" =~ ^0+$ ]]; then
  answer true "no base commit"
fi

# The checkout is shallow, so the base of a push is usually not there yet.
if ! git cat-file -e "$base^{commit}" 2>/dev/null &&
  ! git fetch --quiet --no-tags --depth=1 origin "$base"; then
  answer true "base commit $base not found"
fi

# --no-renames lists both names of a renamed file.
if ! files=$(git -c core.quotePath=false diff --name-only --no-renames "$base" "$head"); then
  answer true "diff $base..$head failed"
fi

if matched=$(grep -E "$PATTERN" <<< "$files"); then
  answer true "changed: ${matched//$'\n'/, }"
fi
answer false "no nix packaging file changed"
