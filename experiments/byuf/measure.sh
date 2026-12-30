#!/usr/bin/env bash
# Run after verify.sh, in its `work` directory: bash measure.sh [situation...]
# Every situation runs alone, in a new directory and with a new synthetic vault.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
mkdir -p results
for what in "${@:-recovery-large everyday small damage}"; do
    for one in $what; do
        (
            files=$(mktemp -d -p work)
            trap 'rm -r -- "$files"' EXIT
            vault=$(mktemp -d -p /dev/shm)
            trap 'rm -r -- "$files" "$vault"' EXIT
            pending=$(mktemp -p results)
            trap 'rm -f -- "$pending"; rm -r -- "$files" "$vault"' EXIT
            # The final content check can fail after every timing was printed.
            work/compare measure "$files" "$vault" "$one" > "$pending"
            mv -T -- "$pending" "results/$one.csv"
        )
    done
done
python3 -B - results/*.csv <<'P'
import csv, statistics, sys
for name in sys.argv[1:]:
    print(name)
    times = {}
    for what, form, trial, ns, size in csv.reader(open(name)):
        if ns:
            times.setdefault((what, form), []).append(int(ns) / 1e6)
        else:
            print(f'  {what:36}{form:22}{int(size):>12}')
    for (what, form), v in times.items():
        low, mid, high = statistics.quantiles(v, n=4)
        print(f'  {what:46}{form:22}{mid:10.3f} ms  [{low:.3f} to {high:.3f}]')
P
