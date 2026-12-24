#!/usr/bin/env bash
# Put the pinned firmware packages in directory $1. Files that are there with the right hash stay.
set -euo pipefail
pins="$(dirname "$(realpath "$0")")/emulators/firmware.sha256"
mkdir -p "$1"
cd "$1"
if ! sha256sum --check --quiet "$pins" &> /dev/null; then
  grep -v '^#' "$pins" | while read -r _ path; do
    # The snapshot keeps every version; the date only has to be later than the package.
    curl -fsSL --retry 5 --retry-all-errors --create-dirs -o "$path" \
      "https://snapshot.debian.org/archive/debian/20261222T000000Z/$path"
  done
  sha256sum --check --quiet "$pins"
fi
