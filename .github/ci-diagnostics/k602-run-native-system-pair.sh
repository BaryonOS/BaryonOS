#!/usr/bin/env bash
# K602 registration 2 (route 2): run the fixed native-system step list for arms A and B on one runner.
# The list mirrors the native-system job of native-system.yml, identical at both arms (checked in #602).
set -euo pipefail
if [[ $# != 4 ]]; then
  printf 'usage: %s ORDER A_TREE B_TREE REPORT_DIR\n' "$0" >&2
  exit 2
fi
order=$1
case "$order" in AB|BA) ;; *) exit 2 ;; esac
a_tree=$(realpath "$2")
b_tree=$(realpath "$3")
[[ "$a_tree" != "$b_tree" && -z ${NOS_QEMU_ACCEL:-} ]]
declare -A trees=([A]="$a_tree" [B]="$b_tree")
declare -A sources=(
  [A]=e265fc6f2e204f5da1ebf4049fca0dabdd6395f6
  [B]=ab80087342485694c62fe8938ac8ed42aa2b1104
)
for arm in A B; do
  [[ $(git -C "${trees[$arm]}" rev-parse HEAD) == "${sources[$arm]}" ]]
  [[ -z $(git -C "${trees[$arm]}" status --porcelain) ]]
done
mkdir -p "$4"
artifacts=$(realpath "$4")
export NOS_QEMU_MACHINE=pc-q35-8.2 CARGO_NET_OFFLINE=true
qemu=$(command -v qemu-system-x86_64)
{
  date -u +%FT%TZ
  printf 'order=%s leg=native-system run=%s attempt=%s job=%s image=%s\n' \
    "$order" "${GITHUB_RUN_ID:-local}" "${GITHUB_RUN_ATTEMPT:-}" "${GITHUB_JOB:-}" "${ImageVersion:-}"
  lscpu
  rustc +1.100.0 -vV
  "$qemu" --version
  sha256sum "$qemu" "$OS_OVMF_CODE" "$OS_OVMF_VARS"
} > "$artifacts/runner.txt"

# One timed step: NAME then a command string run by bash in the arm tree with W = that tree.
step() {
  local name=$1 rc=0 started=$SECONDS
  shift
  bash -euo pipefail -c "$1" > "$output/$name.log" 2>&1 || rc=$?
  printf '%s exit=%d seconds=%d\n' "$name" "$rc" "$((SECONDS-started))" >> "$output/steps.txt"
  return "$rc"
}

run_arm() (
  local arm=$1
  output="$artifacts/$arm"
  mkdir "$output"
  cd "${trees[$arm]}"
  export W=$PWD
  export NOS_BUILD_DIR="$W/build/system-ci" NOS_TARGET_DIR="$W/target/system-ci" CARGO_TARGET_DIR="$W/target/system-ci"
  [[ ! -e "$W/build" ]] || exit 2
  git rev-parse HEAD > "$output/source.txt"
  local started=$SECONDS
  step preflight 'python3 -B tools/preflight.py --strict'
  step ipc-wait 'export NOS_BUILD_DIR=$W/build/ipc-wait-ci NOS_TARGET_DIR=$W/target/ipc-wait-ci-native CARGO_TARGET_DIR=$W/target/ipc-wait-ci-host
    python3 -B -m unittest tools.tests.test_ipc_wait
    cargo +1.100.0 test --offline --locked -p capability-core
    cargo +1.100.0 test --offline --locked --manifest-path sdk/examples/input-service/Cargo.toml
    python3 -B -u tools/run_ipc_wait.py'
  step joint-service 'python3 -B -u tools/test_system.py'
  step tpm 'export NOS_BUILD_DIR=$W/build/tpm-ci NOS_TARGET_DIR=$W/target/tpm-ci CARGO_TARGET_DIR=$W/target/tpm-ci-host
    python3 -B -m unittest tools.tests.test_tpm
    cargo +1.100.0 test --offline --locked --manifest-path drivers/tpm-crb/Cargo.toml
    python3 -B -u tools/run_tpm.py --case normal
    python3 -B -u tools/run_tpm.py --case absent'
  step capture-system 'python3 -B tools/capture_system.py --destination docs/verification/full-release-system-ci'
  step clock 'python3 -B -m unittest tools.tests.test_system_clock
    python3 -B -u tools/run_system_clock.py'
  step net-system 'export NOS_BUILD_DIR=$W/build/system-net-ci NOS_TARGET_DIR=$W/target/system-net-ci CARGO_TARGET_DIR=$W/target/system-net-ci
    python3 -B -u tools/test_net_system.py'
  step capture-network 'export NOS_BUILD_DIR=$W/build/system-net-ci
    python3 -B tools/capture_system.py --network --destination docs/verification/full-release-network-ci'
  step net-link 'export NOS_TARGET_DIR=$W/target/system-net-ci CARGO_TARGET_DIR=$W/target/system-net-ci
    python3 -B -m unittest tools.tests.test_net_link
    export NOS_BUILD_DIR=$W/build/net-link-ci
    python3 -B tools/build.py --kernel-feature test-system-net-link
    python3 -B -u tools/run_net_link.py --case normal
    python3 -B -u tools/run_net_link.py --case nostatus
    export NOS_BUILD_DIR=$W/build/net-link-storm-ci
    python3 -B tools/build.py --kernel-feature test-system-net-link-storm
    python3 -B -u tools/run_net_link.py --case storm'
  step fpu 'export NOS_BUILD_DIR=$W/build/fpu-ci NOS_TARGET_DIR=$W/target/fpu-ci CARGO_TARGET_DIR=$W/target/fpu-ci
    python3 -B tools/test_fpu.py
    python3 -B tools/build.py --kernel-feature native-fpu
    python3 -B tools/run_fpu.py
    NOS_BUILD_DIR=$NOS_BUILD_DIR/wait python3 -B tools/build.py --kernel-feature test-fpu-wait
    NOS_BUILD_DIR=$NOS_BUILD_DIR/wait python3 -B tools/run_fpu.py'
  step tcp 'export NOS_BUILD_DIR=$W/build/tcp-ci NOS_TARGET_DIR=$W/target/tcp-ci CARGO_TARGET_DIR=$W/target/tcp-ci
    python3 -B -u tools/test_tcp_system.py'
  step capture-tcp 'export NOS_BUILD_DIR=$W/build/tcp-ci
    python3 -B tools/capture_system.py --tcp --destination docs/verification/full-release-tcp-ci'
  step tcp-loss 'export NOS_BUILD_DIR=$W/build/tcp-loss-ci NOS_TARGET_DIR=$W/target/tcp-loss-ci CARGO_TARGET_DIR=$W/target/tcp-loss-ci
    python3 -B -u tools/test_tcp_system.py --scenario loss-backpressure'
  step memory 'export NOS_BUILD_DIR=$W/build/memory-ci NOS_TARGET_DIR=$W/target/memory-ci CARGO_TARGET_DIR=$W/target/memory-ci-host
    python3 -B -u tools/test_memory_system.py'
  step ai-job 'export NOS_BUILD_DIR=$W/build/ci-ai-job NOS_TARGET_DIR=$W/target/ci-ai-job CARGO_TARGET_DIR=$W/target/ci-ai-job
    python3 -B tools/build.py --kernel-feature native-ai-job
    python3 -B tools/run_ai_job.py'
  printf 'total_seconds=%d\n' "$((SECONDS-started))" >> "$output/steps.txt"
  # The capture steps rewrite docs/verification/full-release-*-ci, as in the native-system job; record, do not judge.
  git status --porcelain > "$output/porcelain.txt"
  cp "$W/build/tcp-ci/tcp-system-gate.json" "$output/tcp-system-gate.json"
  cp "$W/build/tcp-loss-ci/tcp-system-gate.json" "$output/tcp-loss-system-gate.json"
)
pair_rc=0
for ((n=0; n<2; n++)); do
  run_arm "${order:n:1}" || pair_rc=1
done
exit "$pair_rc"
