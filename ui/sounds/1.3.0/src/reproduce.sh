#!/bin/bash
# Read-only inputs, no network, disposable output. The review checklist is optional.
set -euo pipefail
cd "$(dirname "$0")/.."
design="$PWD/../../design"
if [[ ! -f "$design/system/tokens.css" ]]; then design="$PWD/reference/design"; fi
review=()
if [[ -n ${ECC_SKILL:-} ]]; then
    test -r "$ECC_SKILL/SKILL.md"
    review=(--ro-bind "$ECC_SKILL" /review)
fi
bwrap --clearenv --unshare-all --die-with-parent --new-session --ro-bind /usr /usr \
 --symlink usr/lib /lib --symlink usr/lib64 /lib64 --symlink usr/bin /bin "${review[@]}" \
 --dev /dev --proc /proc --tmpfs /tmp --setenv PATH /usr/bin --setenv LC_ALL C.UTF-8 \
 --setenv OPENBLAS_NUM_THREADS 1 \
 --setenv LD_LIBRARY_PATH /usr/lib/x86_64-linux-gnu/blas:/usr/lib/x86_64-linux-gnu/lapack \
 --ro-bind "$design/system/tokens.css" "/design/system/tokens.css" \
 --ro-bind "$design/fonts/Inter[opsz,wght].ttf" "/design/fonts/Inter[opsz,wght].ttf" \
 --ro-bind "$design/fonts/OFL-Inter.txt" "/design/fonts/OFL-Inter.txt" \
 --ro-bind "$PWD" /baseline --tmpfs /lab --chdir /lab /bin/bash -euo pipefail -c '
test ! -e /home && test ! -e /run
test ! -w /baseline
if [[ -d /review ]]; then test -r /review/SKILL.md && test ! -w /review || exit 1; fi
printf "Isolated reproduction. No home or network. Blank output tree.\n"
cp -r /baseline/src /baseline/reference .
mkdir -p records
python3 -B -m compileall -q src
python3 -B src/reference_check.py
python3 -B src/compose.py
python3 -B src/revision.py
python3 -B src/audit.py
python3 -B src/listening.py
python3 -B src/page.py
sha256sum --quiet -c /baseline/records/generated.sha256
echo "Byte match for every master, period file, draft, voice, sequence, score, map, measurement and standalone HTML."
'
