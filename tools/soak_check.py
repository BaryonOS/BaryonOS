#!/usr/bin/env python3
"""Soak restart check for R02 (#530): the stopped image after each restart.

Strict decode through volume_disk.analyse (canaries, both table copies, chunk
and content checksums), a monotonic table generation, every confirmed save
present with its exact length and content_sum, and no other object changed
since the previous check. Any failure raises ValueError; the soak stops.

`confirmed` lists the saves the guest confirmed since `previous`, as
{"object", "length", "content_sum"}; probe and session-route builds report
them as WINDOW:MATERIAL:OBJECT, :SAVED_BYTES and :SAVED_SUM after a
:SAVE_ACKS increase. The release profile prints no such counters.
"""
from __future__ import annotations
import json
from pathlib import Path
import sys

import volume_disk as volume


def soak_check(image: bytes, previous: dict | None, confirmed: list[dict],
               scope: int = volume.VOLUME_SECTORS) -> dict:
    # Saved text is real user content, not an app fixture: decode every object opaquely.
    # `scope` is the kernel's volume grant (volume.scope_for); v4 adds the domain-2 objects.
    decoded = volume.analyse(image, opaque=frozenset(range(volume.ALL_OBJECTS)), scope=scope)
    return check_commits(decoded, previous, confirmed)


def check_commits(decoded: dict, previous: dict | None, confirmed: list[dict]) -> dict:
    """Compare decoded objects against the previous stop and the acknowledged edits."""
    objects = [{k: o[k] for k in ("object", "present", "revision", "request_id", "created", "modified",
                                  "collection", "tags", "kind")} | {
                "versions": [{k: v[k] for k in ("revision", "length", "name", "content_hex")} for v in o["versions"]]}
               for o in decoded["objects"]]
    state = {"generation": decoded["generation"], "objects": objects}
    if previous is not None and decoded["generation"] < previous["generation"]:
        raise ValueError(f"table generation went back: {previous['generation']} -> {decoded['generation']}")
    latest = {}
    for save in confirmed:
        if not isinstance(save, dict) or set(save) != {"object", "length", "content_sum"} \
                or any(type(save[k]) is not int for k in save) or not 0 <= save["object"] < volume.OBJECTS:
            raise ValueError(f"malformed confirmed save: {save}")
        latest[save["object"]] = save  # a later save of the same object supersedes
    for index, save in latest.items():
        item = objects[index]
        current = item["versions"][0] if item["present"] and item["versions"] else None
        data = bytes.fromhex(current["content_hex"]) if current else None
        if data is None or len(data) != save["length"] or volume.fnv(data) != save["content_sum"]:
            raise ValueError(f"confirmed save of object {index} missing or changed")
    if previous is not None:
        changed = [i for i in range(volume.OBJECTS) if i not in latest and objects[i] != previous["objects"][i]]
        if changed:
            raise ValueError(f"objects changed without a confirmed save: {changed}")
    return state


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--previous", type=Path, help="state JSON of the previous check")
    parser.add_argument("--confirmed", type=Path, help="JSON list of confirmed saves")
    args = parser.parse_args()
    try:
        result = soak_check(args.image.read_bytes(),
                            json.loads(args.previous.read_text()) if args.previous else None,
                            json.loads(args.confirmed.read_text()) if args.confirmed else [])
    except ValueError as error:
        print(f"SOAK:FAIL: {error}", file=sys.stderr)
        raise SystemExit(1)
    print(json.dumps(result, indent=2))
