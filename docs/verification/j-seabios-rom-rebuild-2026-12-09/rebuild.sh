#!/bin/sh
# Disposable exact rebuild of SeaBIOS 1.16.3-2 bios-256k.bin with the Launchpad build 27035009 toolchain.
# Usage: PYTHON311=/path/to/python3.11 rebuild.sh INPUT_DIR WORK_DIR
# INPUT_DIR holds debs/ and src/; WORK_DIR must be new or empty.
set -eu
IN=$(cd "$1" && pwd); mkdir -p "$2"; W=$(cd "$2" && pwd)
[ -z "$(ls -A "$W")" ] || { echo "WORK_DIR not empty" >&2; exit 2; }
mkdir "$W/root" "$W/w"
for d in "$IN"/debs/*.deb; do dpkg-deb -x "$d" "$W/root"; done
dpkg-source -x "$IN/src/seabios_1.16.3-2.dsc" "$W/seabios-1.16.3" >/dev/null 2>&1
# SeaBIOS invokes `cc` (make default), not `gcc`: both must be the pinned GCC 13.
printf '#!/bin/sh\nexec %s/root/usr/bin/gcc-13 "$@"\n' "$W" > "$W/w/cc"
cp "$W/w/cc" "$W/w/gcc"
printf '#!/bin/sh\nexec %s/root/usr/bin/cpp-13 "$@"\n' "$W" > "$W/w/cpp"
ln -s "$PYTHON311" "$W/w/python3"
chmod +x "$W/w/cc" "$W/w/gcc" "$W/w/cpp"
cd "$W/seabios-1.16.3"
env PATH="$W/w:$W/root/usr/bin:/usr/bin:/bin" LD_LIBRARY_PATH="$W/root/usr/lib/x86_64-linux-gnu" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 SOURCE_DATE_EPOCH=1701364826 DEB_BUILD_OPTIONS=parallel=4 DEB_BUILD_PROFILES=noudeb \
  sh -c 'cc --version | head -1; ld -v; python3 --version; make -f debian/rules build/bios-256k.bin V=1' > "$W/build.log" 2>&1
sha256sum build/bios-256k.bin
