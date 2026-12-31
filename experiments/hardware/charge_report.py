"""Host analysis of reference-device charging, without writing to a device.

Pipe CSV into python3 -B experiments/hardware/charge_report.py. The last line
must be the literal complete. Supply one boot per file, with uptime in seconds
and the other units indicated by the column names below. Extra columns are
ignored. USB current and net battery current are measured at different points.
A positive counter delta alone cannot establish battery safety or capacity.
"""

import csv
import itertools
import json
import statistics
import sys

SOURCE = ("usb_online", "usb_type", "settled_uA", "pd_active", "orientation", "status")
REQUIRED = (
    *SOURCE,
    "uptime",
    "health",
    "temp_dC",
    "voltage_uV",
    "charge_uAh",
    "input_uA",
)


def interval(rows):
    seconds = rows[-1]["uptime"] - rows[0]["uptime"]
    temperatures = [row["temp_dC"] for row in rows]
    result = {
        "samples": len(rows),
        "seconds": seconds,
        "temp_dC": [min(temperatures), max(temperatures)],
    }
    if not seconds or rows[0]["usb_online"] != "1" or rows[0]["status"] != "Charging":
        return result

    energy = 0
    for before, after in itertools.pairwise(rows):
        delta = after["charge_uAh"] - before["charge_uAh"]
        if delta < 0:
            raise ValueError("counter decreased during charging")
        energy += delta * (before["voltage_uV"] + after["voltage_uV"]) / 2e9
    gain = rows[-1]["charge_uAh"] - rows[0]["charge_uAh"]
    result.update(
        settled_uA=rows[0]["settled_uA"],
        median_input_uA=statistics.median(r["input_uA"] for r in rows),
        gain_uAh=gain,
        mean_net_mA=round(gain * 3.6 / seconds, 2),
        estimated_gain_mWh=round(energy, 3),
    )
    return result


def summarize(lines):
    lines = list(lines)
    if not lines or lines.pop().strip() != "complete":
        raise ValueError("missing completion marker")
    reader = csv.DictReader(lines, strict=True)
    header = reader.fieldnames or []
    if len(set(header)) != len(header) or not set(REQUIRED).issubset(header):
        raise ValueError("missing or duplicate columns")

    rows = []
    for row in reader:
        if None in row or not all(row[name] for name in REQUIRED):
            raise ValueError("incomplete sample")
        for field in (
            "uptime",
            "charge_uAh",
            "voltage_uV",
            "temp_dC",
            "input_uA",
            "settled_uA",
        ):
            row[field] = int(row[field])
        if row["uptime"] < 0 or (rows and row["uptime"] <= rows[-1]["uptime"]):
            raise ValueError("non-monotonic uptime")
        if row["health"] != "Good" or row["charge_uAh"] <= 0 or row["voltage_uV"] <= 0:
            raise ValueError("invalid battery sample")
        if (
            row["usb_online"] not in ("0", "1")
            or min(row["input_uA"], row["settled_uA"]) < 0
        ):
            raise ValueError("invalid USB sample")
        rows.append(row)
    if len(rows) < 2:
        raise ValueError("insufficient samples")
    groups = itertools.groupby(rows, key=lambda row: tuple(row[k] for k in SOURCE))
    return [interval(list(group)) for _, group in groups]


if __name__ == "__main__":
    try:
        print(json.dumps(summarize(sys.stdin), indent=2))
    except (ValueError, OverflowError, csv.Error):
        sys.exit("Invalid or incomplete charge trace")
