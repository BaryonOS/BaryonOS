"""Bind the immutable Sound 1.3.0 event table and its two resource hashes."""

import hashlib
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / "ui/sounds/1.3.0"
TABLE_SHA256 = "49e02ca7f857417cd5ad55aab8b25f0655d3b1b67755243590a99d59be53cc16"


def checked(path, expected):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"unrecognised sound resource: {path.name}")
    return data


def generate(root):
    events = json.loads(checked(root / "native/events.json", TABLE_SHA256))
    if len(events) != 59 or len({event["id"] for event in events}) != 59:
        raise ValueError("expected 59 unique sound IDs")
    variants, entries = [], []
    for event in events:
        key = event["id"]
        master, asset = f"masters/{key}.wav", f"native/pcm/{key}.s16le"
        if event["master"] != master or event["asset"] != asset:
            raise ValueError(f"resource mismatch for {key}")
        checked(root / master, event["master_sha256"])
        data = checked(root / asset, event["pcm_sha256"])
        frames, pad, periods = event["frames"], event["pad"], event["periods"]
        if not (
            0 < frames <= 183360
            and 0 <= pad < 480
            and frames + pad == periods * 480
            and len(data) == periods * 1920
            and not any(data[frames * 4 :])
        ):
            raise ValueError(f"invalid PCM geometry for {key}")

        variants.append(key.title().replace(".", ""))
        entries.append(f'''Entry {{
            name: "{key}", category: Category::{event["volume"]},
            default: DefaultSetting::{event["default"].title()},
            priority: {event["priority"]}, expiry_ms: {event["expiry_ms"]},
            repeat_ms: {round(event["repeat_s"] * 1000)},
            focus: {str(event["focus"] == "allow").lower()},
            reduced: {str(event["reduced"]).lower()},
            pcm: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/sounds/1.3.0/{asset}")),
        }}''')
    return f"""#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundId {{ {", ".join(variants)} }}
pub const ALL: [SoundId; 59] = [{", ".join("SoundId::" + name for name in variants)}];
static ENTRIES: [Entry; ALL.len()] = [{", ".join(entries)}];
"""


if __name__ == "__main__":
    (Path(os.environ["OUT_DIR"]) / "sounds.rs").write_text(
        generate(ROOT), encoding="utf-8"
    )
