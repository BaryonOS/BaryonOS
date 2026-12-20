"""Regenerate the 128 revision takes and compare the selected 13 with the masters."""
import json
from collections import Counter

from compose import HOME, digest, render, write


def verify():
    sources = HOME / "src"
    selected = json.loads((sources / "selection.json").read_text())
    events = {e["id"]: e for e in json.loads((HOME / "native/events.json").read_text())}
    hashes = {}
    for row in (sources / "revision.sha256").read_text().splitlines():
        checksum, name = row.split("  ")
        hashes[name] = checksum
    assert len(hashes) == 128 and len(selected) == 13
    directory = HOME / "studies/revision"
    directory.mkdir()
    counts = Counter()
    matches = set()
    for line in (sources / "revision.txt").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        key, wet, notes = line.split("|")
        event = events[key]
        counts[key] += 1
        name = f"{key}-{counts[key]}.wav"
        expected = hashes.pop(name)
        signal, _ = render(key, event["target"], event["ms"], notes, float(wet))
        path = directory / name
        write(path, signal, "matter1/" + key)
        assert digest(path) == expected, name
        if selected[key] == counts[key]:
            assert expected == event["master_sha256"] == digest(HOME / event["master"]), key
            matches.add(key)
    assert not hashes and matches == selected.keys()
    print("Verified 128 revision takes and all 13 selected masters.")


if __name__ == "__main__":
    verify()
