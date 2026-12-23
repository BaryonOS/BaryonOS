#!/usr/bin/env bash
# Build QEMU, swtpm and libtpms from the pinned upstream sources into /opt/baryon-emulators.
#
# Usage: tools/ci/build_emulators.sh tools/ci/emulators/<name>.env
#
# Only for disposable CI machines: it installs build packages. The result is never published;
# .github/workflows/emulators.yml keeps it in the Actions cache (ADR-CI-EMULATORS-20261223).
set -euo pipefail
pins="$(realpath "${1:?pin file}")"
# shellcheck source=/dev/null
. "$pins"
out=/opt/baryon-emulators
sudo install -d -o "$(id -u)" -g "$(id -g)" "$out"
test -z "$(ls -A "$out")"

sudo apt-get -qq update
sudo apt-get -qq install -y --no-install-recommends \
  build-essential ninja-build meson pkg-config python3-venv flex bison bzip2 xz-utils \
  libglib2.0-dev libpixman-1-dev libslirp-dev libfdt-dev libseccomp-dev liburing-dev libaio-dev \
  libcap-ng-dev libattr1-dev libgnutls28-dev libpng-dev zlib1g-dev libzstd-dev \
  autoconf automake libtool libtasn1-6-dev libjson-glib-dev libssl-dev \
  expect gawk socat iproute2 net-tools gnutls-bin > /dev/null

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
get() {  # <url> <sha256> <directory>
  curl -fsSL --retry 5 --retry-all-errors --proto '=https' -o source.tar "$1"
  printf '%s  source.tar\n' "$2" | sha256sum --check --strict
  mkdir "$3"
  tar -xf source.tar -C "$3" --strip-components=1
}
quiet() {  # the log of a failed command only
  "$@" > "$work/log" 2>&1 || { tail -40 "$work/log"; return 1; }
}
get "https://github.com/stefanberger/libtpms/archive/refs/tags/v$LIBTPMS.tar.gz" "$LIBTPMS_SHA256" libtpms
get "https://github.com/stefanberger/swtpm/archive/refs/tags/v$SWTPM.tar.gz" "$SWTPM_SHA256" swtpm
get "https://download.qemu.org/qemu-$QEMU.tar.xz" "$QEMU_SHA256" qemu

cd "$work/libtpms"
quiet ./autogen.sh --prefix="$out" --with-openssl --with-tpm2
quiet make -j"$(nproc)"
quiet make install
cd "$work/swtpm"
export PKG_CONFIG_PATH="$out/lib/pkgconfig" LDFLAGS="-Wl,-rpath,$out/lib"
quiet ./autogen.sh --prefix="$out" --with-openssl --with-gnutls
quiet make -j"$(nproc)"
quiet make install
unset PKG_CONFIG_PATH LDFLAGS
cd "$work/qemu"
# Without hardware support QEMU 11 is 20 to 24 percent slower than the package of 8.2 in the default
# build and about 5 percent with these three flags (ADR-CI-EMULATORS-20261223).
quiet ./configure --prefix="$out" --target-list=x86_64-softmmu --disable-docs --disable-werror \
  --enable-kvm --enable-slirp --enable-tpm --enable-seccomp --enable-linux-io-uring --enable-linux-aio \
  --enable-png --enable-gnutls --enable-tools --disable-gtk --disable-sdl --disable-opengl \
  --enable-lto --extra-cflags=-fzero-call-used-regs=skip --extra-cflags=-ftrivial-auto-var-init=uninitialized
quiet make -j"$(nproc)"
quiet make install
cp "$pins" "$out/pins.env"
