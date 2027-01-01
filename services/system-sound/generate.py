"""Bind the immutable Sound 2.0.0 event table and the hash of each resource."""

import hashlib
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / "ui/sounds/2.0.0"
TABLE_SHA256 = "33ff25e8b41fab5960f29b3da4fcd80c29079c9024e47082c8ada88925158c2c"


def checked(path, expected):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"unrecognised sound resource: {path.name}")
    return data


def generate(root):
    events = json.loads(checked(root / "events.json", TABLE_SHA256))
    if len(events) != 96 or len({event["id"] for event in events}) != 96:
        raise ValueError("expected 96 unique sound IDs")
    variants, entries, sounds = [], [], {}
    for event in events:
        key = event["id"]
        asset = f"pcm/{event['sound']}.s16le"
        if event["asset"] != asset:
            raise ValueError(f"resource mismatch for {key}")
        data = checked(root / asset, event["pcm_sha256"])
        frames, pad, periods = event["frames"], event["pad"], event["periods"]
        if not (
            0 < frames <= 245760
            and 0 <= pad < 480
            and frames + pad == periods * 480
            and len(data) == periods * 1920
            and not any(data[frames * 4 :])
            and not ("loop_ms" in event and pad)
            and ("loop_ms" in event) == ("unattended_s" in event)
        ):
            raise ValueError(f"invalid PCM geometry for {key}")

        name = "PCM_" + event["sound"].upper().replace(".", "_")
        kept = (
            "CARGO_FEATURE_EVERY_SOUND" in os.environ or event["sound"] in PRODUCT
        )
        if kept:
            sounds[name] = f'include_bytes!(concat!(env!("OUT_DIR"), "/{event["sound"]}.s16le"))'
        variants.append(key.title().replace(".", ""))
        entries.append(f'''Entry {{
            name: "{key}", category: Category::{event["volume"]},
            default: DefaultSetting::{event["default"].title()},
            priority: {event["priority"]}, expiry_ms: {event["expiry_ms"]},
            repeat_ms: {round(event["repeat_s"] * 1000)},
            focus: {str(event["focus"] == "allow").lower()},
            locked: {str(event["locked"] == "allow").lower()},
            reduced: {str(event["reduced"]).lower()},
            repeats: {str("loop_ms" in event).lower()},
            unattended_ms: {event.get("unattended_s", 0) * 1000},
            packed: &{name if kept else "[]"},
        }}''')
    files = "\n".join(
        f"static {name}: [u8; {packed}.len()] = *{packed};"
        for name, packed in sounds.items()
    )
    product = ["PCM_" + sound.upper().replace(".", "_") for sound in PRODUCT]
    if not set(product) <= set(sounds):
        raise ValueError("unknown sound in the product list")
    return f"""{files}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundId {{ {", ".join(variants)} }}
pub const ALL: [SoundId; 96] = [{", ".join("SoundId::" + name for name in variants)}];
static ENTRIES: [Entry; ALL.len()] = [{", ".join(entries)}];
const _: () = assert!({" + ".join(name + ".len()" for name in product)} <= 2_000_000);
"""


# Without the feature `every-sound` only these are built in: what the product can
# report today. An event whose sound is left out does not start.
PRODUCT = (
    "startup",
    "shutdown",
    "lock",
    "unlock",
    "message",
    "question",
    "done",
    "refused",
    "file.failed",
    "connected",
    "disconnected",
    "security",
)


if __name__ == "__main__":
    (Path(os.environ["OUT_DIR"]) / "sounds.rs").write_text(
        generate(ROOT), encoding="utf-8"
    )
