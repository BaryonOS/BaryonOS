#!/bin/bash
# Local paths generalised on 2 December 2026 (project-owner privacy decision); behaviour is otherwise unchanged.
for v in R02_SCRATCH R02_WORKTREES; do [[ ${!v:-} == /* && ${!v} != *[[:space:]]* ]] || { echo "$v must be an absolute path without whitespace" >&2; exit 2; }; done
set -uo pipefail
W=${R02_WORKTREES:?set R02_WORKTREES}/r-track
S=${R02_SCRATCH:?set R02_SCRATCH}
export NOS_BUILD_DIR=$W/build/r NOS_TARGET_DIR=$W/build/r-target CARGO_TARGET_DIR=$W/build/r-target NOS_QEMU_ACCEL=kvm CARGO_NET_OFFLINE=true
cd "$W" || exit 1
mkdir -p "$S/baseline2" || exit 1
echo "head $(git rev-parse HEAD)" > $S/baseline2/meta.txt
python3 -B -u tools/build.py --kernel-feature native-window-session-probe > $S/baseline2/build.log 2>&1; rc=$?; echo "build_exit $rc" >> $S/baseline2/meta.txt; [ $rc = 0 ] || exit 1
for i in 1 2 3 4 5; do
  echo "run$i load_before $(cat /proc/loadavg)" >> $S/baseline2/meta.txt
  rm -f "$NOS_BUILD_DIR/window-session-report.json"
  python3 -B -u tools/run_window_session.py --clipboard --timeout 1800 --bios-rom /usr/share/seabios/bios-256k.bin --vga-rom /usr/share/seabios/vgabios-stdvga.bin > $S/baseline2/run$i.log 2>&1
  rc=$?
  echo "run$i exit $rc load_after $(cat /proc/loadavg)" >> $S/baseline2/meta.txt
  [ $rc = 0 ] || failed=1
  cp $NOS_BUILD_DIR/window-session-report.json $S/baseline2/report$i.json || failed=1
done
exit ${failed:-0}
