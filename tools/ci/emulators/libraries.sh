#!/usr/bin/env bash
# The main workflow keeps only the two packages. Every consumer verifies both before dpkg.
set -euo pipefail
mkdir -p "$1"
cd "$1"
fdt=pool/main/d/device-tree-compiler/libfdt1_1.7.0-2build1_amd64.deb
uring=pool/main/libu/liburing/liburing2_2.5-1build1_amd64.deb
if [[ ! -f "$fdt" || ! -f "$uring" ]]; then
  # The full bundle must stay outside the cache.
  tmp=$(mktemp -d)
  trap 'rm -f "$tmp/bundle.tar"; rmdir "$tmp"' EXIT
  if curl -fsSL --retry 2 -o "$tmp/bundle.tar" \
    https://github.com/BaryonOS/BaryonOS/releases/download/ci-qemu-apt-20261111-r2/qemu-apt-noble.tar; then
    (cd "$tmp" && echo 'f54c031bb8006aca7e8dab3dbd6e457e075e7b29d466a1df478bb0e55c4617d8  bundle.tar' | sha256sum --check)
    tar -xf "$tmp/bundle.tar" "./$fdt" "./$uring"
  else
    echo '::warning::Emulator bundle unavailable. Fetching the same two packages from Ubuntu.'
    for package in "$fdt" "$uring"; do
      curl -fsSL --retry 3 --create-dirs -o "$package" "https://archive.ubuntu.com/ubuntu/$package"
    done
  fi
fi
# Both hashes come from the verified bundle. A mismatch stops the job before dpkg.
echo "274d20dfab9d6b216b5de85446a93f6ce5b2cd82c847b8dfdc508577f76eb96a  $fdt" | sha256sum --check
echo "c2aef62accee92a06263c3ad4ef46132c13e409b54296c44792a20491830a7b0  $uring" | sha256sum --check
if [[ ${2:-} == --install ]]; then
  sudo dpkg --install "$fdt" "$uring"
fi
