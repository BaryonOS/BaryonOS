"""Summarise one complete BYUF host measurement CSV on stdout.

Usage: python3 -B aggregate.py everyday small warm COMMIT CSV_SHA256 FILE

Use the full commit and SHA-256 from the retained run record. The CSV does
not identify its binary, inputs or cache state. Keep different runs separate.
"""
import argparse
import csv
import hashlib
import io
import json
import re
import statistics
from pathlib import Path


TRIALS = 15
LETTER = ("byuf", "byuf first block", "byuf middle block", "byuf last block")
BASE = ("plain", "folder", "archive", "byuf")
READERS = ("byuf", "byuf large reads")
BYTE_OPERATIONS = {"size", "growth per letter", "growth per small change"}
EVERYDAY = {
    "open": READERS,
    "read one part": BASE + READERS[1:],
    "read all": BASE + READERS[1:] + ("folder with checksum", "archive to files",
                                     "byuf large reads one key x1", "byuf large reads one key x2",
                                     "byuf large reads one key x4"),
    "search word": ("folder", "archive") + READERS,
    "copy": BASE,
    "change one part": BASE + READERS[1:],
    "change one letter in a long text": ("plain", "folder", *LETTER),
    "recover today": ("folder", "archive"),
    "size": BASE,
    "growth per letter": LETTER,
    "growth per small change": ("byuf",),
}
LIMITS = {
    "size": "Logical file bytes, excluding the key service and filesystem overhead. Compression and protection differ.",
    "open": "BYUF only. The host key adapter is already open. No equivalent ordinary open measurement.",
    "read one part": "Table only. Plain offset known, folder indexed by path, archive unpacked as needed, BYUF checks protected data.",
    "read all": "Streaming, hashing, extraction and protected reads perform different work. Folder hashes have no trusted comparison. Cached-key modes also change thread count.",
    "search word": "Single query in a prepared index. No full-text scan or index construction.",
    "copy": "Physical representations differ in size. No durable flush or key migration.",
    "change one part": "Plain rewrites all bytes. Folder replaces one table, archive repacks, BYUF appends. Input preparation and guarantees differ. Plain range verification outside timer can warm cache.",
    "change one letter in a long text": "One byte toggled, in the middle unless the form names another block. Plain rewrites project, folder rewrites report, BYUF replaces all report blocks, or with \"byuf ... block\" one block and those after it. Rewritten ranges verified outside timer. No archive result.",
    "growth per letter": "BYUF only. Integer average of logical growth over 16 saves including warm-up. No compaction.",
    "growth per small change": "BYUF only. Integer average of logical growth over 100 further table saves.",
    "recover today": "Folder and archive remove pending data and sync parent only. No committed-content check. Never rank against BYUF recovery.",
    "recover: read only": "Resume metadata with intact trusted head. No payload read or full check.",
    "recover: read the table": "Resume and read the committed table only. Remaining parts unchecked.",
    "recover: checked and ready to save": "Check committed data before writing again. Does not time a new save or repair of corrupted data.",
    "recover: head lost: proposal": "Find a candidate without trusted head. No acceptance, payload validation or proof of freshness.",
    "recover: head lost: full check": "Check candidate content. Neither head restoration nor proof of freshness."
}
SUITES = {
    "everyday": EVERYDAY,
    "recovery": {op: READERS for op in LIMITS if op.startswith("recover:")},
}


def number(field, bits):
    if not re.fullmatch(r"0|[1-9][0-9]{0,38}", field) or int(field) >= 1 << bits:
        raise ValueError("invalid unsigned measurement")
    return int(field)


def aggregate(raw, suite):
    """Match measure.rs output exactly, keeping byte counts separate from timings."""
    expected = SUITES[suite]
    groups = {(op, form): [] for op, forms in expected.items() for form in forms}
    for row in csv.reader(io.StringIO(raw.decode("ascii")), quoting=csv.QUOTE_NONE):
        if len(row) != 5:
            raise ValueError("expected five columns")
        op, form, trial, ns, count = row
        values = groups.get((op, form))
        if values is None:
            raise ValueError("unexpected operation or representation")
        if op in BYTE_OPERATIONS:
            if trial != "0" or ns or values:
                raise ValueError("invalid or duplicate byte row")
            values.append(number(count, 64))
        else:
            if trial != str(len(values) + 1) or count or len(values) >= TRIALS:
                raise ValueError("invalid trial sequence or units")
            duration = number(ns, 128)
            if not duration:
                raise ValueError("zero duration")
            values.append(duration)

    timings, sizes = [], []
    for (op, form), values in sorted(groups.items()):
        n = len(values)
        if n != (1 if op in BYTE_OPERATIONS else TRIALS):
            raise ValueError(f"incomplete series for {op}, {form}")
        if op in BYTE_OPERATIONS:
            sizes.append(dict(operation=op, form=form, bytes=values[0]))
        else:
            values.sort()
            timings.append(dict(operation=op, form=form, n=n, min=values[0], max=values[-1],
                                median=statistics.median(values), p95=values[(95 * n + 99) // 100 - 1]))

    forms = set(BASE).union(*expected.values())
    return dict(
        timings_ns=timings, byte_measures=sizes,
        unmeasured={op: sorted(forms.difference(names)) for op, names in expected.items()},
        limitations_by_operation={op: LIMITS[op] for op in expected},
    )


class Arguments(argparse.ArgumentParser):
    def error(self, message):
        # argparse may otherwise repeat a private path in a usage error.
        self.exit(2, "Invalid arguments. See aggregate.py --help.\n")


def main(argv=None):
    parser = Arguments(prog="aggregate.py", description=__doc__)
    parser.add_argument("suite", choices=SUITES)
    parser.add_argument("fixture", choices=("small", "mid", "large"))
    parser.add_argument("cache", choices=("warm", "cold"))
    parser.add_argument("commit")
    parser.add_argument("sha256")
    parser.add_argument("file", type=Path)
    args = parser.parse_args(argv)
    if not re.fullmatch("[0-9a-f]{40}", args.commit):
        parser.exit(2, "Expected a full source commit.\n")
    try:
        raw = args.file.read_bytes()
    except OSError:
        parser.exit(2, "Cannot read measurement CSV.\n")
    if hashlib.sha256(raw).hexdigest() != args.sha256:
        parser.exit(2, "CSV hash mismatch.\n")
    try:
        result = aggregate(raw, args.suite)
    except UnicodeError:
        parser.exit(2, "Expected ASCII measurements.\n")
    except (ValueError, csv.Error) as error:
        parser.exit(2, f"{error}\n")
    result.update(
        suite=args.suite, fixture=args.fixture, cache=args.cache,
        source_commit=args.commit, csv_sha256=args.sha256,
        scope="Synthetic host prototype only. No native, physical, energy or release evidence. "
              "Protection and durability differ. Only the CSV hash is checked against supplied metadata.",
        method="One excluded warm-up, then 15 timed trials. P95 uses nearest rank (maximum here). "
               "Preparation is excluded. Recovery starts with an interrupted save and an open file.",
    )
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
