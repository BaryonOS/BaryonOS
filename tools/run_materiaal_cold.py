#!/usr/bin/env python3
"""Cold reopen of ordinary Materiaal, or opt-in packaged product UI persistence.

Settings profiles (676-sector volume grant, #1198 part D) turn reduced motion
off and select Light, then Contrast in the ordinary UI. Each theme must survive
a fresh VM, with service, visible panel and domain-2 disk evidence."""
from __future__ import annotations

import argparse
from collections import Counter
import contextlib
from datetime import datetime, timezone
import hashlib
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import time
import uuid

from capture_graphics import encode_png
import materiaal_cold as cold
from evidence_paths import build_reference, report_error
from hw_inventory_image import product_image
from product_serial import normalise_serial
import run_materiaal_preview as preview
import run_settings as settings_oracle
from soak_check import soak_check
import volume_disk


PRODUCT_FEATURES = ("native-window-session", "native-window-session-net", "native-window-session-release")
PRODUCT_TEXT = b"baryon 2026"
# SHA-256 of the trusted header at (300, 10), 160 x 22 RGB pixels. English
# "Text copied" and "Paste offered" on the default 1280 x 720 first boot.
CLIPBOARD_LABELS = {
    "copied": "e003ee6de4c14f4f1d491c5245db82e4b56b7984756ecdc99c4aaea0930f3af7",
    "offered": "eebc4ccdbd58ceadec25dbf06fbb22adbb0b67e88bf29244eff441211ce61e1c",
}
PRODUCT_QUERY = "baryon"  # Body-only: absent from the default "Nieuw document" name.
PRODUCT_NEGATIVE_QUERY = "quasar"  # Absent from both the saved title and body.
PRODUCT_BASE = (
    "esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI", "OVMF_CODE.fd",
    "OVMF_VARS.template.fd", "volume.empty.img",
)
# Two bundle formats, recognised only by their complete marker sets; anything else fails closed.
# The SeaBIOS format predates the OVMF-only package (docs/legal/j20-d2-distribution-repair.md). It is
# accepted here only to evaluate an existing candidate locally (FR-R02 C6), never to build or ship one.
OVMF_ONLY, LEGACY_SEABIOS = "ovmf-only", "legacy-seabios"
FIRMWARE_FILES = {
    OVMF_ONLY: ("licenses/OVMF-edk2-License.txt", "licenses/OVMF-OpenSSL-LICENSE.txt"),
    LEGACY_SEABIOS: ("bios-256k.bin", "VGA.rom"),
}
# The VGA device each bundle format's own launcher passes. The current launcher pins 4 MiB so
# the adaptive product loader keeps the packaged 1280x720 desktop (#1209 slice 1); legacy
# SeaBIOS-format bundles such as C6 carry 16 MiB and the desktop-mode loader.
VGA_DEVICE = {OVMF_ONLY: "VGA,vgamem_mb=4,romfile=", LEGACY_SEABIOS: "VGA,vgamem_mb=16,romfile=VGA.rom"}
# Bundles built before #1209 slice 1 carry desktop-mode for every product profile.
PRODUCT_LOADERS = {"native-window-session-net": ("desktop-mode", "desktop-product")}
PRODUCT_INPUTS = PRODUCT_BASE + FIRMWARE_FILES[OVMF_ONLY]
# Compositor report word printed as WINDOW:SETTINGS:SHOWN (window-session settings::REPORT):
# the SET1 value of the record its shell shows from a service reply, with these flags.
SETTINGS_SHOWN, SETTINGS_DEFAULTED = 1 << 56, 1 << 57
SETTINGS_OBJECTS = tuple(volume_disk.SYSTEM_DOMAIN * volume_disk.PER_DOMAIN + slot for slot in range(2))
# Service defaults (System theme, 100 %, reduced motion on) shown from a blank domain 2,
# and the record the Motion control then saves: the shell has no System theme, so Dark.
SETTINGS_DEFAULT = settings_oracle.settings_value(0, True, 100)
SETTINGS_MOTION_OFF = settings_oracle.settings_value(2, False, 100)
# Schema 3: byte 5 selects Large and byte 6 keeps the pointer visible.
LARGE_POINTER = 1 << 40
POINTER_PREFERENCES = LARGE_POINTER | 1 << 48
SETTINGS_LIGHT = settings_oracle.settings_value(1, False, 100) | POINTER_PREFERENCES
SETTINGS_CONTRAST = settings_oracle.settings_value(2, False, 100, 1) | POINTER_PREFERENCES
SETTINGS_BOOT_1 = tuple(word | SETTINGS_SHOWN for word in (
    SETTINGS_DEFAULT | SETTINGS_DEFAULTED, SETTINGS_MOTION_OFF, SETTINGS_MOTION_OFF | LARGE_POINTER,
    SETTINGS_MOTION_OFF | POINTER_PREFERENCES, SETTINGS_LIGHT))
SETTINGS_BOOT_2 = (SETTINGS_LIGHT | SETTINGS_SHOWN, SETTINGS_CONTRAST | SETTINGS_SHOWN)
SETTINGS_BOOT_3 = (SETTINGS_CONTRAST | SETTINGS_SHOWN,)
# Desktop search opens Settings. In Accessibility activate Motion, Pointer size and
# Keep pointer visible, then return to Theme and advance once per boot.
SETTINGS_OPEN = ("f3", "i", "n", "s", "ret")
SETTINGS_REOPEN_KEYS = (*SETTINGS_OPEN, *("tab",) * 9, "ret")
SETTINGS_KEYS = (*SETTINGS_OPEN, *"motion", "ret", *("tab",) * 5, "ret")
SETTINGS_CHANGE_KEYS = (("down", "ret"), ("down", "ret"), ("up", "up", "up", "ret"))
SETTINGS_CONTRAST_KEYS = (*("tab",) * 4, "ret")
# Shell::panel at 1280x720, scale 1. Settings uses the same Horizon background
# for panel and pane. Controls use HORIZON_PANEL and text uses HORIZON_INK.
# The stationary input cursor starts outside the panel. Check the entire pane.
SETTINGS_PANEL = (160, 44, 1120, 720)
# A pane column right of every control: a partial repaint leaves app pixels in it.
SETTINGS_PANE_COLUMN, SETTINGS_PANE_ROWS = 1110, (100, 710)
SETTINGS_PANE = {"contrast": b"\0\0\0", "dark": b"\x11\x14\x1d", "light": b"\xff\xfd\xf9"}
SETTINGS_INSET = {"dark": b"\x20\x24\x33", "light": b"\xff\xff\xff"}
SETTINGS_INK = {"dark": b"\xf7\xf8\xff", "light": b"\x15\x1d\x31"}
# Legacy surfaces remain negative evidence even after the Settings migration.
DARK_SURFACES = frozenset((b"\x0d\x10\x20", b"\x12\x16\x2a"))
LIGHT_SURFACES = frozenset((b"\xed\xf0\xf7", b"\xfb\xfc\xfe"))
SETTINGS_LINE = re.compile(r"WINDOW:SETTINGS:(SHOWN|SERVED):([0-9]{1,20})")
# Escape closes Settings back to the desktop with both app windows (shell Page::Settings).
SETTINGS_CLOSE_KEYS = ("esc",)
# Files uses the Horizon list palette and retains the editor's own surfaces.
APP_COLORS = {
    False: {"pane": b"\x11\x14\x1d", "row_surface": b"\x20\x24\x33", "row_line": b"\x39\x3d\x49",
            "editor_pane": b"\x0d\x10\x20", "surface": b"\x12\x16\x2a", "bar": b"\xee\xf1\xf8"},
    True: {"pane": b"\0\0\0", "row_surface": b"\0\0\0", "row_line": b"\xff\xff\xff",
           "editor_pane": b"\0\0\0", "surface": b"\0\0\0", "bar": b"\xff\xff\x00"},
}
SYSTEM_DARK_SURFACES = DARK_SURFACES | {APP_COLORS[False]["pane"], APP_COLORS[False]["row_surface"]}
# At 1280x720 Orbit spans the screen from y=682. Its status stays right-aligned
# with either app count. The 44 px contrast clock ends 8 px before the right
# edge of the status target. Neither date nor Power ink can stand in for the time.
CONTRAST_REGIONS = {
    "header": ((0, 0, 1280, 44), 0.9, 100), "desktop-top": ((916, 50, 1276, 84), 1.0, 0),
    "desktop-left": ((0, 640, 344, 682), 1.0, 0),
    "dock-date": ((1083, 685, 1184, 717), 0.8, 0), "dock-clock": ((1184, 685, 1236, 717), 0.8, 50),
    "dock-gap": ((1236, 685, 1239, 717), 0.8, 0), "dock-power": ((1239, 685, 1271, 717), 0.8, 24),
    "files-title": ((70, 78, 780, 112), 0.9, 30), "files-body": ((28, 114, 908, 624), 0.8, 500),
    "calculator-title": ((970, 104, 1120, 138), 0.9, 30), "calculator-body": ((932, 140, 1252, 626), 0.8, 500),
}


def bundle_firmware(names) -> str:
    """The one firmware format whose markers are all present while no marker of the other format is."""
    names = set(names)
    markers = {fmt: names & set(files) for fmt, files in FIRMWARE_FILES.items()}
    if "licenses/SeaBIOS-COPYRIGHT" in names:
        markers[LEGACY_SEABIOS].add("licenses/SeaBIOS-COPYRIGHT")
    matches = [fmt for fmt, files in FIRMWARE_FILES.items()
               if markers[fmt] >= set(files) and not any(markers[other] for other in markers if other != fmt)]
    if len(matches) != 1:
        raise ValueError("Product bundle firmware format is unknown, incomplete or mixed")
    return matches[0]


def validate_product_bundle(directory: Path, *, expected_source: str, manifest_sha256: str,
                            kernel_sha256: str, loader_sha256: str) -> dict:
    """Verify external pins, every declared file and the exact loadable inventory."""
    directory = preview.private_path(directory).resolve(strict=True)
    for label, digest, width in (("source", expected_source, 40), ("manifest", manifest_sha256, 64),
                                ("kernel", kernel_sha256, 64), ("loader", loader_sha256, 64)):
        if not isinstance(digest, str) or re.fullmatch(r"[0-9a-f]{" + str(width) + "}", digest) is None:
            raise ValueError(f"Invalid expected product {label} pin")
    path = preview.private_path(directory / "manifest.json", regular=True)
    if path.stat().st_size > 1024 * 1024 or preview.sha256(path) != manifest_sha256:
        raise ValueError("Product manifest differs from its explicit pin")
    manifest = preview.load_json(path, "product manifest", 1024 * 1024)
    if (type(manifest.get("schema_version")) is not int or manifest["schema_version"] != 1
            or manifest.get("source_commit") != expected_source
            or type(manifest.get("source_fingerprint_version")) is not int
            or manifest["source_fingerprint_version"] != 3
            or not isinstance(manifest.get("source_sha256"), str)
            or re.fullmatch(r"[0-9a-f]{64}", manifest["source_sha256"]) is None
            or manifest.get("kernel_feature") not in PRODUCT_FEATURES
            or manifest.get("loader_feature") not in PRODUCT_LOADERS.get(manifest["kernel_feature"], ("desktop-mode",))):
        raise ValueError("Product source/profile contract differs (probe builds are forbidden)")
    session, qemu = manifest.get("session"), manifest.get("qemu")
    if (not isinstance(session, dict) or type(session.get("width")) is not int
            or type(session.get("height")) is not int or (session["width"], session["height"]) != (1280, 720)
            or type(session.get("initial_processes")) is not int or not 8 <= session["initial_processes"] <= 32
            or not isinstance(qemu, dict) or qemu.get("acceptance_acceleration") != "tcg,thread=single"
            or qemu.get("required_rng_backend") != "rng-builtin"
            or not isinstance(qemu.get("machine"), str)
            or not isinstance(qemu.get("minimum_version"), str)
            or re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", qemu["minimum_version"]) is None):
        raise ValueError("Product session/QEMU contract differs")
    # Bundles built before the product had five apps say two apps and nine processes.
    if manifest["kernel_feature"] == "native-window-session-net" and (
            type(session.get("app_count")) is not int
            or (session["app_count"], session["initial_processes"]) not in ((2, 9), (5, 12))):
        raise ValueError("Product app and process inventory differ")
    if five_apps(manifest) and (session.get("authentication_integrated") is not False
            or session.get("classification") != "public-workspace-research"):
        raise ValueError("Five-app session manifest differs")
    preview.qemu_machine(qemu.get("machine"))
    files = manifest.get("files")
    if not isinstance(files, dict):
        raise ValueError("Product manifest lacks a bounded file inventory")
    required = PRODUCT_BASE + FIRMWARE_FILES[bundle_firmware(files)]
    if not set(required) <= files.keys() or not len(required) <= len(files) <= 256:
        raise ValueError("Product manifest lacks a bounded file inventory")
    if five_apps(manifest) and "licenses/image-codec-NOTICE.md" not in files:
        raise ValueError("Photos requires the image-codec notice")
    if {name for name in files if name.startswith("esp/")} != set(PRODUCT_BASE[:2]):
        raise ValueError("Product ESP contains an unreviewed loadable path")
    names, total = set(), 0
    for relative, item in files.items():
        if (not isinstance(relative, str) or not re.fullmatch(r"[A-Za-z0-9._/-]+", relative)
                or PurePosixPath(relative).is_absolute() or PurePosixPath(relative).as_posix() != relative
                or any(part in (".", "..") for part in relative.split("/"))
                or relative.casefold() in names or relative.casefold() == "manifest.json"):
            raise ValueError("Noncanonical or duplicate product file path")
        names.add(relative.casefold())
        if (not isinstance(item, dict) or set(item) != {"sha256", "size_bytes"}
                or type(item["size_bytes"]) is not int or not 0 < item["size_bytes"] <= 128 * 1024 * 1024
                or not isinstance(item["sha256"], str) or not re.fullmatch(r"[0-9a-f]{64}", item["sha256"])):
            raise ValueError("Invalid product file size/hash record")
        total += item["size_bytes"]
        if total > 256 * 1024 * 1024:
            raise ValueError("Product bundle exceeds validation bound")
        source = preview.private_path(directory / relative, regular=True)
        if source.stat().st_size != item["size_bytes"] or preview.sha256(source) != item["sha256"]:
            raise ValueError("Product file differs from manifest: " + relative)
    actual = set()
    for entry in directory.rglob("*"):
        preview.private_path(entry)
        if entry.is_file():
            actual.add(entry.relative_to(directory).as_posix())
    if actual != set(files) | {"manifest.json"}:
        raise ValueError("Product bundle has undeclared or missing files")
    if (files["esp/kernel.elf"]["sha256"] != kernel_sha256
            or files["esp/EFI/BOOT/BOOTX64.EFI"]["sha256"] != loader_sha256):
        raise ValueError("Product executable differs from its explicit pin")
    if "boot.img" in files:
        # A self-consistent manifest alone cannot bind an opaque disk to the pinned binaries.
        kernel, loader = ((directory / name).read_bytes() for name in PRODUCT_BASE[:2])
        if (hashlib.sha256(kernel).hexdigest() != kernel_sha256
                or hashlib.sha256(loader).hexdigest() != loader_sha256
                or hashlib.sha256(product_image(kernel, loader)).hexdigest() != files["boot.img"]["sha256"]):
            raise ValueError("Product boot disk differs from the pinned ESP")
    if ((directory / "volume.empty.img").read_bytes()
            != volume_disk.empty_image_bytes(volume_disk.scope_for(manifest["kernel_feature"]))):
        raise ValueError("Product volume is not the canonical empty disposable image")
    return manifest


def _product_serial(raw: bytes) -> bytes:
    if not isinstance(raw, bytes) or len(raw) > preview.SERIAL_LIMIT:
        raise ValueError("Invalid product serial transcript")
    return normalise_serial(raw)


def product_acks(raw: bytes, *, final: bool = False) -> list[dict]:
    """Only complete, ordered production ACK triples count; content is verified off-VM."""
    text = _product_serial(raw).decode("utf-8", "strict")
    # An isolated ACK is not evidence that the console uses CR alone.
    # Require the preceding product manifest in that framing before
    # accepting a final CR without LF as a complete record.
    if final and raw.endswith(b"\r") and b"\n" not in raw:
        prefix = raw.partition(b"SAVE:ACK:")[0]
        if b"WINDOW:MANIFEST:PASS" not in prefix.split(b"\r")[:-1]:
            raise ValueError("Truncated final product transcript")
    # No app is deliberately closed during this workflow. The kernel can
    # continue after an app dies without clearing its startup bit.
    if any(marker in text for marker in ("FAIL", "PANIC", "WINDOW:EXIT_SLOT:",
                                         "WINDOW:FAULT_SLOT:", "WINDOW:INVALID_RETURN_SLOT:")):
        raise ValueError("Product guest reported a failure")
    if final and text and not text.endswith("\n"):
        raise ValueError("Truncated final product transcript")
    lines = text.splitlines() if text.endswith("\n") else text.splitlines()[:-1]
    records, pending = [], {}
    for line in lines:
        if not line.startswith("SAVE:ACK:"):
            if pending:
                raise ValueError("Interrupted product SAVE:ACK triple")
            continue
        field = ("COUNT", "OBJECT", "LENGTH")[len(pending)]
        match = re.fullmatch("SAVE:ACK:" + field + r":([0-9]{1,20})", line)
        if match is None:
            raise ValueError("Malformed or out-of-order product SAVE:ACK")
        pending[field.lower()] = int(match[1])
        if len(pending) == 3:
            if (pending["count"] != len(records) + 1 or not 0 <= pending["object"] < volume_disk.OBJECTS
                    or not 0 < pending["length"] <= volume_disk.MAX_LENGTH):
                raise ValueError("Skipped, repeated or invalid product SAVE:ACK")
            records.append(pending)
            pending = {}
    if final and pending:
        raise ValueError("Incomplete final product SAVE:ACK")
    return records


def five_apps(manifest: dict) -> bool:
    """Photos, Sheets and Diagnostics beside Files and Calculator."""
    return manifest.get("session", {}).get("app_count") == 5


def product_ready(raw: bytes, *, viewer: bool = False) -> bool:
    raw = _product_serial(raw)
    product_acks(raw)
    lines = raw.decode("utf-8", "strict").splitlines()
    markers = (*preview.BOOT, "WINDOW:MANIFEST:PASS")
    observed = [line for line in lines if line in markers]
    if observed != list(markers[:len(observed)]):
        raise ValueError("Product boot sequence is duplicated or out of order")
    # recovery::ready_mask counts the compositor and both input roles in
    # addition to the apps. The extended profile includes three extra apps.
    if observed != list(markers):
        return False
    # Ignore partial serial lines. Earlier snapshots can describe a different
    # set of live roles, including a full set before a service restart.
    complete = [line.removesuffix(b"\r") for line in raw.split(b"\n")[:-1]]
    begin, end = b"WINDOW:INIT:SNAPSHOT:BEGIN", b"WINDOW:INIT:SNAPSHOT:END"
    manifest = b"WINDOW:MANIFEST:PASS"
    if manifest not in complete or begin not in complete:
        return False
    start = len(complete) - 1 - complete[::-1].index(begin)
    current = complete[start + 1:]
    if start <= complete.index(manifest) or current.count(end) != 1:
        return False
    mask = 255 if viewer else 31
    # All roles can be present while INIT is still waiting to start the apps.
    snapshot = current[:current.index(end)]
    masks = [line for line in snapshot if line.startswith(b"WINDOW:INITMASK:")]
    started = [line for line in snapshot if line.startswith(b"WINDOW:INIT_STARTED:")]
    # Storage publication can still be pending (1) after all apps start.
    storage = [line for line in snapshot if line.startswith(b"WINDOW:STORAGE_STATE:")]
    return (masks == [f"WINDOW:INITMASK:{mask:020d}".encode()]
            and started == [b"WINDOW:INIT_STARTED:00000000000000000001"]
            and storage in ([b"WINDOW:STORAGE_STATE:00000000000000000000"],
                            [b"WINDOW:STORAGE_STATE:00000000000000000002"]))


def settings_markers(raw: bytes) -> tuple[list[int], int]:
    """(SHOWN words in order, last SERVED count) from complete serial lines."""
    text = _product_serial(raw).decode("utf-8", "strict")
    shown, served = [], 0
    for line in text.split("\n")[:-1]:
        match = SETTINGS_LINE.fullmatch(line.removesuffix("\r"))
        if match and match[1] == "SHOWN":
            shown.append(int(match[2]))
        elif match:
            served = int(match[2])
    return shown, served


def settings_progress(raw: bytes, expected: tuple[int, ...]) -> int:
    """How many `expected` records the shell has shown, in order. Zero (not yet answered,
    or a restarted compositor) and repeats are ignored; any other record fails."""
    seen = []
    for word in settings_markers(raw)[0]:
        if word and (not seen or seen[-1] != word):
            seen.append(word)
    if seen != list(expected[:len(seen)]):
        raise ValueError("Product shell showed an unexpected settings record (defaults are not a read-back)")
    return len(seen)


def verify_settings_disk(state: dict, expected: int, previous: dict | None = None) -> dict:
    """Domain 2 of a soak_check state: one settings-core record pair holding `expected`,
    no other domain-2 object, and (given the previous boot's state) no change at all."""
    objects = state["objects"]
    if len(objects) != volume_disk.ALL_OBJECTS:
        raise ValueError("Product disk has no v4 table with domain 2")
    system = objects[volume_disk.OBJECTS:]
    if any(item["present"] for item in system if item["object"] not in SETTINGS_OBJECTS):
        raise ValueError("Product domain 2 holds an object other than the settings slots")
    slots = [settings_oracle.slot_bytes(state, obj) for obj in SETTINGS_OBJECTS]
    generation, value, status = settings_oracle.expected_recovery(slots)
    if status or value != expected:
        raise ValueError("Product domain-2 settings record differs from the confirmed UI change")
    if previous is not None and system != previous["objects"][volume_disk.OBJECTS:]:
        raise ValueError("Product domain-2 settings changed without a settings change")
    return {"objects": list(SETTINGS_OBJECTS), "record_generation": generation, "value": value,
            "slots": [settings_oracle.decode_record(raw)[0] for raw in slots]}


def verify_product_disk(raw: bytes, previous: dict, ack: dict, expected: bytes,
                        scope: int = volume_disk.VOLUME_SECTORS) -> dict:
    if (not isinstance(ack, dict) or any(type(value) is not int for value in ack.values())
            or ack != {"count": 1, "object": 0, "length": len(expected)}):
        raise ValueError("Product ACK does not describe the ordinary UI save")
    state = soak_check(raw, previous, [{"object": 0, "length": len(expected),
                                       "content_sum": volume_disk.fnv(expected)}], scope)
    item = state["objects"][0]
    if (bytes.fromhex(item["versions"][0]["content_hex"]) != expected
            or item["revision"] <= previous["objects"][0]["revision"]
            or state["generation"] <= previous["generation"]):
        raise ValueError("Product stopped disk lacks the exact new UI content/revision")
    return state


def product_frame(raw: bytes, *, editor: bool = False, content: bool = False,
                  contrast: bool = False, light_shell: bool = False) -> dict:
    result = preview.verify_frame(raw, (1280, 720))
    width, _, pixels = preview.ppm(raw)
    # INITMASK is bootstrap readiness, not app paint. The default product layout
    # assigns Materiaal x=28..908/y=114..624. Observe its control area, excluding
    # shell chrome and pointer; a colorful shell around a blank app is insufficient.
    # Most rows repeat, so count each distinct row once and weigh it; the counts stay exact.
    colors = Counter()
    for row, repeats in Counter(pixels[(y * width + 52) * 3:(y * width + 884) * 3]
                                for y in range(138, 300)).items():
        for index in range(0, len(row), 3):
            colors[row[index:index + 3]] += repeats
    varied = sum(colors.values()) - max(colors.values())
    if len(colors) < 32 or varied < 4000:
        raise ValueError("Product Materiaal controls have not painted")

    def pixel(x: int, y: int) -> bytes:
        at = (y * width + x) * 3
        return pixels[at:at + 3]

    if light_shell:
        # Boot 2 must restore the trusted header, both title bars beyond the
        # focus gradient and Orbit before input. Keep the 64 x 8 strips clear
        # of title controls. Check the app tiles separately from their frames.
        for region, x0, y0, color in (
            ("header", 160, 12, b"\xed\xf0\xf7"),
            ("Files title", 680, 86, b"\xff\xfd\xf9"),
            ("Calculator title", 1152, 104, b"\xff\xfd\xf9"),
            ("Orbit", 700, 684, b"\xff\xff\xff"),
            ("Files content", 620, 550, b"\xff\xfd\xf9"),
            ("Calculator content", 984, 250, b"\xfb\xfc\xfe"),
        ):
            if any(pixel(x, y) != color for y in range(y0, y0 + 8) for x in range(x0, x0 + 64)):
                raise ValueError(f"Product {region} has not painted the restored light theme")
        # History occupies the former blank strip. Check both gutters and the control.
        if any(pixel(x, y) != b"\xfb\xfc\xfe" for y in range(604, 620)
               for start in (932, 1228) for x in range(start, start + 24)):
            raise ValueError("Product Calculator bottom has not painted the restored light theme")
        # Require text and its own background in the same region. A stale
        # dark tile or an unpainted area must not count as text.
        for region, x0, y0, x1, y1, ink, background in (
            ("Files heading", 58, 174, 108, 199, b"\x15\x1d\x31", b"\xff\xfd\xf9"),
            ("Calculator keys", 955, 380, 1215, 525, b"\x11\x17\x26", b"\xfb\xfc\xfe"),
            ("Calculator history", 956, 604, 1228, 620, b"\x11\x17\x26", b"\xff\xff\xff"),
        ):
            counts = Counter(pixel(x, y) for y in range(y0, y1) for x in range(x0, x1))
            if (counts[ink] < 40 or counts[background] * 10 < counts.total()
                    or counts.keys() & (SYSTEM_DARK_SURFACES | {b"\0\0\0", b"\x22\x26\x3a", b"\x08\x0a\x16"})):
                raise ValueError(f"Product {region} has not painted the restored light theme")
        result["light_shell_observed"] = True
        result["light_apps_observed"] = True

    # Orbitaal palette (or the app's high-contrast one) and Layout::new in ui/native/src/render.rs.
    # These are state/paint observations, not visual acceptance or ignored pixels.
    app = APP_COLORS[contrast]
    pane = b"\xff\xfd\xf9" if light_shell else app["editor_pane" if editor else "pane"]
    # The editor position line starts at x=52. Sample inside its empty left margin.
    if any(pixel(x, 615) != pane for x in (48 if editor else 60, 884)):
        raise ValueError("Product Materiaal pane is still partially painted")
    if editor and (any(pixel(x, 148) != app["bar"] for x in (780, 870))
                   or pixel(300, 350) != app["surface"]):
        raise ValueError("Product editor controls/body are not observable yet")
    ink = sum(sum(pixel(x, y)) > 450 for y in range(344, 376) for x in range(72, 232)) if editor else 0
    if content and ink < 100:
        raise ValueError("Product editor text has not painted")
    return {**result, "material_control_colors": len(colors), "material_control_varied_pixels": varied,
            "editor_observed": editor, "editor_text_ink_pixels": ink}


def product_settings_frame(raw: bytes, *, theme: str) -> dict:
    """Observe which palette the shell paints its Settings panel in. Black alone is not
    contrast (a blank frame is black too): contrast needs white ink and no dark surface,
    dark needs its token surfaces and no black. Palette state, not visual acceptance."""
    result = preview.verify_frame(raw, (1280, 720))
    width, _, pixels = preview.ppm(raw)
    left, top, right, bottom = SETTINGS_PANEL
    # Every pixel is still counted exactly; Counter over (r, g, b) runs in C, so each
    # of up to 80 screenshot attempts stays cheap.
    colors = Counter()
    for y in range(top, bottom):
        row = pixels[(y * width + left) * 3:(y * width + right) * 3]
        colors.update(zip(row[0::3], row[1::3], row[2::3]))
    counts = {"black": colors[(0, 0, 0)], "white": colors[(255, 255, 255)],
              "light": colors[tuple(SETTINGS_PANE["light"])],
              "dark": colors[tuple(SETTINGS_PANE["dark"])], "total": colors.total()}
    pane = SETTINGS_PANE[theme]
    at = SETTINGS_PANE_COLUMN * 3
    if any(pixels[y * width * 3 + at:y * width * 3 + at + 3] != pane for y in range(*SETTINGS_PANE_ROWS)):
        raise ValueError("Product Settings panel is not painted completely")
    stale = DARK_SURFACES | LIGHT_SURFACES | {b"\x08\x0a\x16"}
    if theme != "dark":
        stale |= {SETTINGS_INSET["dark"]}
    if theme != "light":
        stale |= {SETTINGS_PANE["light"]}
    if theme == "dark":  # White is valid ink in high contrast.
        stale |= {SETTINGS_INSET["light"]}
    if any(colors[tuple(color)] for color in stale):
        raise ValueError("Product Settings panel contains stale surfaces")
    if theme != "contrast" and (not colors[tuple(SETTINGS_INSET[theme])] or not colors[tuple(SETTINGS_INK[theme])]):
        raise ValueError("Product Settings panel lacks controls or text in the selected theme")
    if theme == "contrast":
        if counts["black"] * 10 < counts["total"] * 6 or counts["white"] < 300 or counts["dark"]:
            raise ValueError("Product Settings panel is not painted in the contrast theme")
    elif theme == "light":
        # Each row trades pane for white control: count both. The bare
        # pane was 59.9 % on 24 December 2026; the floor just below it shows stray white.
        painted = counts["light"] + counts["white"]
        if (counts["light"] * 100 < counts["total"] * 58 or painted * 10 < counts["total"] * 9
                or counts["dark"] or counts["black"]):
            raise ValueError("Product Settings panel is not painted in the light theme")
        # settings.rs Layout::bounds. Motion off uses Theme's gear, while
        # Keep pointer visible is checked. Ignore the focus border.
        def icon(row: int) -> list[bytes]:
            top = 201 + 56 * row
            return [pixels[(y * width + x) * 3:(y * width + x + 1) * 3]
                    for y in range(top, top + 18) for x in range(458, 476)]

        motion, checked = icon(1), icon(3)
        # At scale 1 both f stems in the English "Off" label rise above
        # the lowercase n in "On". The text token is light::HORIZON_INK.
        ink = SETTINGS_INK["light"]
        stems = all(pixels[(y * width + x) * 3:(y * width + x + 1) * 3] == ink
                    for x in (616, 621) for y in range(261, 271))
        label = sum(pixels[(y * width + 484) * 3:(y * width + 590) * 3].count(ink)
                    for y in range(244, 288))
        if (motion != icon(0) or motion == checked or min(len(set(motion)), len(set(checked))) < 2
                or not stems or label < 30):
            raise ValueError("Product Settings does not show the Motion off control")
        result.update(motion_off_observed=True, motion_label_pixels=label)
    elif counts["dark"] * 10 < counts["total"] * 6 or counts["black"] * 100 > counts["total"]:
        raise ValueError("Product Settings panel is not painted in the dark theme")
    return {**result, "settings_theme": theme, "settings_contrast": theme == "contrast",
            "settings_light_surface_pixels": counts["light"], "settings_panel_pixels": counts["total"],
            "settings_black_pixels": counts["black"], "settings_white_pixels": counts["white"],
            "settings_dark_surface_pixels": counts["dark"]}


def product_search_frame(raw: bytes, *, matched: bool, contrast: bool = False) -> dict:
    """Observe the actual product result area before any Enter/open action.

    At 880x510 the first Horizon row is (58,220,429,63) on the desktop.
    Empty results draw their title/body at (110,260)/(110,292).
    These fixed paint checks exclude the search field. They establish the two
    result states, not visual design acceptance or OCR of arbitrary user content.
    """
    result = product_frame(raw, contrast=contrast)
    width, _, pixels = preview.ppm(raw)
    app = APP_COLORS[contrast]

    def pixel(x: int, y: int) -> bytes:
        at = (y * width + x) * 3
        return pixels[at:at + 3]

    def ink(x: int, y: int, w: int, h: int) -> int:
        return sum(sum(pixel(col, row)) > 450 for row in range(y, y + h) for col in range(x, x + w))

    row_ink = ink(114, 226, 324, 24)
    empty_title_ink = ink(110, 260, 328, 28)
    empty_body_ink = ink(110, 292, 328, 24)
    if matched:
        if (any(pixel(x, y) != app["row_surface"] for x, y in ((76, 224), (468, 224), (468, 281)))
                or pixel(468, 282) != app["row_line"] or row_ink < 100):
            raise ValueError("Product search match row has not painted")
    else:
        clear = all(pixels[(y * width + 114) * 3:(y * width + 438) * 3] == app["pane"] * 324
                    for y in range(226, 250))
        if (not clear or any(pixel(x, y) != app["pane"] for x, y in ((76, 224), (468, 224), (468, 282)))
                or empty_title_ink < 100 or empty_body_ink < 100):
            raise ValueError("Product search empty-result banner has not painted or a result row remains")
    return {**result, "search_result_rows_observed": int(matched), "search_row_ink_pixels": row_ink,
            "search_empty_title_ink_pixels": empty_title_ink, "search_empty_body_ink_pixels": empty_body_ink}


def product_contrast_frame(raw: bytes) -> dict:
    """Observe that the shell, desktop, dock and both app windows paint the system contrast
    setting: every region mostly black, no Orbitaal dark surface, white ink where text lives.
    Palette state, not visual acceptance."""
    result = preview.verify_frame(raw, (1280, 720))
    width, _, pixels = preview.ppm(raw)
    observed = {}
    for name, ((left, top, right, bottom), share, ink) in CONTRAST_REGIONS.items():
        black = white = dark = icon_ink = 0
        # Large starts at (0, 0). Only ink clear of the pointer can prove
        # header text. Black coverage and stale colours still use the full row.
        ink_start = 64 * 3 if name == "header" else 0
        for y in range(top, bottom):
            row = pixels[(y * width + left) * 3:(y * width + right) * 3]
            for at in range(0, len(row), 3):
                color = row[at:at + 3]
                black += color == b"\0\0\0"
                white += color == b"\xff\xff\xff" and at >= ink_start
                dark += color in SYSTEM_DARK_SURFACES
                # The 18px antialiased Power mark has little solid white.
                # Count bright coverage only inside its centred glyph.
                if name == "dock-power" and 7 <= y - top < 25 and 7 * 3 <= at < 25 * 3:
                    icon_ink += min(color) >= 192
        total = (right - left) * (bottom - top)
        if black < total * share or (icon_ink if name == "dock-power" else white) < ink or dark:
            raise ValueError(f"Product {name} is not painted in the system contrast theme")
        observed[name] = {"pixels": total, "black": black, "white": white}
    return {**result, "system_contrast_regions": observed}


def run_product_cold(*, build_directory: Path, bundle: Path, expected_source: str,
                     manifest_sha256: str, kernel_sha256: str, loader_sha256: str,
                     timeout: int = 180) -> dict:
    """Create/save and cold search/reopen/append/save, with a Settings boot on v4."""
    build = preview.private_path(build_directory)
    build.mkdir(parents=True, exist_ok=True)
    latest = preview.private_path(build / "product-cold-result.json")
    if latest.exists():
        latest.unlink()
    if os.name != "posix" or type(timeout) is not int or not 30 <= timeout <= 900:
        raise ValueError("Product cold workflow requires Linux and a 30..900 second deadline")
    root = preview.private_path(build / "run")
    root.mkdir(exist_ok=True)
    directory = preview.private_path(root / ("product-cold-" + uuid.uuid4().hex))
    directory.mkdir(mode=0o700)
    start, process, control = time.monotonic(), None, None
    deadline = start + timeout
    report = {
        "schema_version": 1, "passed": False, "run_directory": build_reference(directory, build), "boots": [],
        "started_utc": datetime.now(timezone.utc).isoformat(), "timeout_s": timeout,
        "scope": "Packaged native product: ordinary UI create/save, full VM exit, content-search/reopen/append/save. "
                 "Exact independently decoded stopped-disk bytes and unchanged unrelated objects. "
                 "Functional boots only. No visual acceptance, 100-start, endurance, performance, "
                 "hardware, Windows launcher, encryption or full-release acceptance.",
        "stop_method": "host QMP quit, not guest clean shutdown or abrupt power loss",
        "guest_clean_shutdown": False, "guest_network": "no NIC or network backend",
        "qmp_transport": "stdio", "expected_source_commit": expected_source,
        "expected_manifest_sha256": manifest_sha256, "expected_kernel_sha256": kernel_sha256,
        "expected_loader_sha256": loader_sha256,
        "cold_search_query": PRODUCT_QUERY,
        "cold_negative_search_query": PRODUCT_NEGATIVE_QUERY,
        "cold_search_scope": "Visible empty result for a query absent from title/body, then a visible "
                             "body-only match before open; positive query absent from the default document name",
    }
    preview.publish_json(latest, report)
    pins = dict(expected_source=expected_source, manifest_sha256=manifest_sha256,
                kernel_sha256=kernel_sha256, loader_sha256=loader_sha256)
    try:
        manifest = validate_product_bundle(bundle, **pins)
        viewer = five_apps(manifest)
        scope = volume_disk.scope_for(manifest["kernel_feature"])
        settings = scope == volume_disk.VOLUME_SECTORS_V4
        report["settings_scope"] = ("Boot 1 disables reduced motion, selects Large, enables keep-visible and "
                                    "selects Light. Boot 2 restores Light before input, shows Motion off in Settings "
                                    "and changes to Contrast. Boot 3 restores Contrast before input. Both restarts "
                                    "use the same domain-2 settings slots." if settings
                                    else "No settings service")
        report["bundle_firmware"] = firmware = bundle_firmware(manifest["files"])
        # Historical, independently pinned bundles predate the raw boot disk.
        boot_source = "boot.img" if "boot.img" in manifest["files"] else "fat:esp"
        report["boot_source"] = boot_source
        frozen = {"manifest.json": manifest_sha256, **{name: value["sha256"]
                  for name, value in manifest["files"].items()}}
        for name, digest in frozen.items():
            target = preview.private_path(directory / name)
            target.parent.mkdir(parents=True, exist_ok=True)
            preview.publish(target, preview.private_path(bundle / name, regular=True).read_bytes())
            if preview.sha256(target) != digest:
                raise ValueError("Product input changed while copying: " + name)
        env = preview.environment()
        qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
        if qemu is None:
            raise RuntimeError("Missing QEMU")
        qemu_hash = preview.sha256(Path(qemu))
        version = subprocess.run([qemu, "--version"], env=env, capture_output=True,
                                 text=True, timeout=10, check=True).stdout.strip()
        match = re.search(r"version ([0-9]+\.[0-9]+\.[0-9]+)", version)
        if match is None:
            raise ValueError("Unrecognized QEMU version")
        minimum = manifest["qemu"]["minimum_version"]
        report.update(
            source_commit=manifest["source_commit"], source_sha256=manifest["source_sha256"],
            source_fingerprint_version=manifest["source_fingerprint_version"],
            kernel_feature=manifest["kernel_feature"], loader_feature=manifest["loader_feature"],
            session=manifest["session"], frozen_artifacts=frozen, qemu_version=version,
            qemu_entry_sha256=qemu_hash, bundle_qemu_minimum_version=minimum,
            qemu_meets_bundle_minimum=tuple(map(int, match[1].split("."))) >= tuple(map(int, minimum.split("."))),
            machine=manifest["qemu"]["machine"], memory_mib=256, acceleration="tcg,thread=single",
            runner_source_commit=subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=preview.ROOT, text=True, timeout=10).strip(),
            runner_files_sha256={name: preview.sha256(preview.ROOT / "tools" / name) for name in (
                "run_materiaal_cold.py", "product_serial.py", "run_materiaal_preview.py", "run_graphics.py", "run_fpu.py",
                "soak_check.py", "volume_disk.py", "common.py", "evidence_paths.py", "package_windows_qemu.py",
                "run_settings.py", "run_volume.py", "hw_inventory_image.py")},
        )
        empty = (directory / "volume.empty.img").read_bytes()
        preview.publish(directory / "volume.img", empty)
        previous = soak_check(empty, None, [], scope)
        implementation_hash = None
        boots = (SETTINGS_BOOT_1, SETTINGS_BOOT_2, SETTINGS_BOOT_3) if settings else ((), ())
        for boot_number, expected_shown in enumerate(boots, 1):
            final_boot = boot_number == len(boots)
            light_restart = settings and boot_number == 2
            expected = PRODUCT_TEXT + b"x" if final_boot else PRODUCT_TEXT
            boot = directory / f"boot-{boot_number}"
            boot.mkdir(mode=0o700)
            process = control = None
            entry = {"boot": boot_number, "passed": False, "stages": [], "started_s": time.monotonic() - start,
                     "disk_before_sha256": preview.sha256(directory / "volume.img")}
            report["boots"].append(entry)
            preview.publish(boot / "OVMF_VARS.fd", (directory / "OVMF_VARS.template.fd").read_bytes())
            entry["firmware_vars_before_sha256"] = preview.sha256(boot / "OVMF_VARS.fd")
            command = [
                qemu, "-L", ".", "-machine", report["machine"], "-accel", "tcg,thread=single",
                "-cpu", "qemu64", "-smp", "1", "-m", "256M", "-nodefaults", "-display", "none",
                "-monitor", "none", "-serial", f"file:boot-{boot_number}/serial.txt", "-nic", "none",
                "-no-reboot", "-device", VGA_DEVICE[firmware], "-qmp", "stdio",
                "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                "-drive", f"if=pflash,unit=1,format=raw,file=boot-{boot_number}/OVMF_VARS.fd",
                "-drive", f"if=virtio,index=0,format=raw,readonly=on,file={boot_source}",
                "-object", "rng-builtin,id=rng0",
                "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
                "-drive", "if=none,id=volume,format=raw,cache=writeback,readonly=off,file=volume.img",
                "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST",
            ]
            preview.publish_json(boot / "command.json", [Path(qemu).name, *command[1:]])

            def observe() -> bytes:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise TimeoutError("Product guest exited or shared deadline expired")
                raw = preview.read_serial(boot / "serial.txt")
                product_acks(raw)
                return raw

            def pause(seconds: float) -> None:
                end = time.monotonic() + seconds
                while time.monotonic() < end:
                    observe()
                    time.sleep(min(0.05, max(0, end - time.monotonic())))

            def keys(*codes: str) -> None:
                observe()
                control.command("send-key", {"keys": [{"type": "qcode", "data": code} for code in codes],
                                             "hold-time": 30})
                pause(0.2)

            def screenshot(stage: str, *, theme: str | None = None) -> str:
                # Every attempt has its own file: never overwrite an unready/failed frame.
                attempt = 0
                while True:
                    observe()
                    path = preview.private_path(boot / f"{stage}-{attempt:04d}.ppm")
                    control.command("screendump", {"filename": path.relative_to(directory).as_posix()})
                    raw = preview.private_path(path, regular=True).read_bytes()
                    digest = hashlib.sha256(raw).hexdigest()
                    record = {"stage": stage, "file": str(path.relative_to(directory)),
                              "sha256": digest, "qmp_index": len(control.trace), "elapsed_s": time.monotonic() - start}
                    entry["stages"].append(record)
                    # After the contrast change every frame must show it system-wide.
                    contrast = settings and (final_boot or stage == "desktop-contrast")
                    try:
                        if theme is not None:
                            record.update(product_settings_frame(raw, theme=theme))
                        elif stage in CLIPBOARD_LABELS:
                            width, height, pixels = preview.ppm(raw)
                            label = b"".join(pixels[(y * width + 300) * 3:(y * width + 460) * 3]
                                             for y in range(10, 32))
                            if (width, height) != (1280, 720) or hashlib.sha256(label).hexdigest() != CLIPBOARD_LABELS[stage]:
                                raise ValueError(f"Clipboard notice {stage} has not painted")
                        elif stage in ("search-empty", "search-match"):
                            record.update(product_search_frame(raw, matched=stage == "search-match", contrast=contrast))
                        else:
                            record.update(product_frame(raw, editor=stage not in ("ready", "desktop-contrast"),
                                                        content=stage in ("reopened", "saved"), contrast=contrast,
                                                        light_shell=light_restart and stage == "ready"))
                        if contrast and theme is None:
                            record.update(product_contrast_frame(raw))
                        return digest
                    except ValueError as error:
                        record["unready"] = str(error)
                    attempt += 1
                    if attempt >= 80:
                        raise ValueError("Product did not paint a visible desktop")
                    # A slow first paint can consume all 80 captures while the
                    # shared deadline still has room. Sample less often after 16.
                    pause(1.0 if stage == "ready" and attempt >= 16 else 0.5)

            try:
                with (boot / "stderr.txt").open("xb") as stderr:
                    process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                               stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
                    control = preview.QmpPipe(process, deadline)
                    implementation = Path(os.readlink(f"/proc/{process.pid}/exe"))
                    actual_hash = preview.sha256(implementation)
                    if implementation_hash is not None and actual_hash != implementation_hash:
                        raise ValueError("Product cold boot changed QEMU implementation")
                    implementation_hash = actual_hash
                    entry["qemu_implementation_sha256"] = actual_hash
                    while not product_ready(observe(), viewer=viewer):
                        pause(0.05)
                    if product_acks(observe()):
                        raise ValueError("Product reported a save before user input")
                    if settings and boot_number > 1:
                        # Read back from domain 2 before any input; defaults fail.
                        while True:
                            serial = observe()
                            served = settings_markers(serial)[1]
                            if settings_progress(serial, expected_shown[:1]) and served:
                                break
                            pause(0.05)
                        entry["settings_shown_s"] = time.monotonic() - start
                        entry["settings_served_before_input"] = served
                    screenshot("ready")
                    if boot_number == 1:
                        keys("ret")
                        pause(0.5)
                        screenshot("new-document")
                        transfer = manifest["kernel_feature"] == "native-window-session-net"
                        for char in ("baryon " if transfer else PRODUCT_TEXT.decode("ascii")):
                            keys("spc" if char == " " else char)
                        if transfer:
                            # Leave the draft open. Only Calculator supplies the saved suffix.
                            keys("alt", "tab")
                            for code in ("4", "0", "5", "2", "slash", "2", "ret"):
                                keys(code)
                            keys("ctrl", "r")
                            keys("ctrl", "c")
                            # Changing focus revokes an outstanding clipboard gesture.
                            screenshot("copied")
                            # Alt+Tab goes through the windows in a fixed order: past the others, back to Files.
                            for _ in range(manifest["session"]["app_count"] - 1):
                                keys("alt", "tab")
                            keys("ctrl", "v")
                            screenshot("offered")
                    elif final_boot:
                        keys("ctrl", "f")
                        for char in PRODUCT_NEGATIVE_QUERY:
                            keys(char)
                        # Search is live on each changed field. Observe its
                        # empty result before Enter could open an unfiltered row.
                        screenshot("search-empty")
                        for _ in PRODUCT_NEGATIVE_QUERY:
                            keys("backspace")
                        for char in PRODUCT_QUERY:
                            keys(char)
                        screenshot("search-match")
                        keys("ret")
                        pause(0.5)
                        screenshot("reopened")
                        keys("end")
                        keys("x")
                    if product_acks(observe()):
                        raise ValueError("Product reported a save before Ctrl+S")
                    acks = []
                    if not light_restart:
                        entry["save_input_s"] = time.monotonic() - start
                        keys("ctrl", "s")
                        while not product_acks(observe()):
                            pause(0.05)
                        acks = product_acks(observe())
                        if acks != [{"count": 1, "object": 0, "length": len(expected)}]:
                            raise ValueError("Product SAVE:ACK differs from the intended UI save")
                        entry["confirmed_s"] = time.monotonic() - start
                        pause(0.25)
                        screenshot("saved")
                    if settings and not final_boot:
                        # A change while the boot GET is in flight would be dropped.
                        while settings_progress(observe(), expected_shown) < 1:
                            pause(0.05)
                        changes = (SETTINGS_KEYS, *SETTINGS_CHANGE_KEYS)
                        if light_restart:
                            for code in SETTINGS_REOPEN_KEYS:
                                keys(code)
                            screenshot("settings-light-reopened", theme="light")
                            changes = (SETTINGS_CONTRAST_KEYS,)
                        served = settings_markers(observe())[1]
                        if settings_progress(observe(), expected_shown) != 1:
                            raise ValueError("Product settings changed before the settings input")
                        entry["settings_input_s"] = time.monotonic() - start
                        # Each Enter waits for its confirmed reply: a change while a SET is in
                        # flight would be dropped.
                        for step, codes in enumerate(changes, 2):
                            for code in codes:
                                keys(code)
                            while (settings_progress(observe(), expected_shown) < step
                                   or settings_markers(observe())[1] <= served):
                                pause(0.05)
                            served = settings_markers(observe())[1]
                            if step == 2 and not light_restart:
                                entry["settings_confirmed_s"] = time.monotonic() - start
                                screenshot("settings-dark", theme="dark")
                    if settings and boot_number == 1:
                        screenshot("settings-light", theme="light")
                    elif light_restart:
                        entry["settings_contrast_confirmed_s"] = time.monotonic() - start
                        screenshot("settings-contrast", theme="contrast")
                        # Leave Settings: the desktop, dock and both app windows follow at once.
                        for code in SETTINGS_CLOSE_KEYS:
                            keys(code)
                        screenshot("desktop-contrast")
                        if product_acks(observe()) != acks:
                            raise ValueError("Product saved again while leaving Settings")
                        pause(0.25)
                    elif settings and final_boot:
                        # The read-back record must also be applied: reopen it without a change.
                        for code in SETTINGS_REOPEN_KEYS:
                            keys(code)
                        screenshot("settings-reopened", theme="contrast")
                    control.command("quit")
                    entry["raw_qemu_exit"] = process.wait(timeout=max(0.1, deadline - time.monotonic()))
                if entry["raw_qemu_exit"] != 0 or time.monotonic() >= deadline:
                    raise ValueError("Product QMP quit did not exit raw0 within deadline")
                serial = preview.read_serial(boot / "serial.txt")
                if not product_ready(serial, viewer=viewer) or product_acks(serial, final=True) != acks:
                    raise ValueError("Product final serial changed readiness or confirmed saves")
                if settings and settings_progress(serial, expected_shown) != len(expected_shown):
                    raise ValueError("Product final serial lacks the shown settings record")
                disk_path = preview.private_path(directory / "volume.img", regular=True)
                if disk_path.stat().st_size != len(empty):
                    raise ValueError("Product writable disk size changed")
                disk = disk_path.read_bytes()  # Never read the mutable image while QEMU is running.
                preview.publish(boot / "volume.after.img", disk)
                before = previous
                previous = (soak_check(disk, before, [], scope) if light_restart
                            else verify_product_disk(disk, before, acks[0], expected, scope))
                preview.publish_json(boot / "disk-check.json", previous)
                if settings:
                    entry["settings_disk"] = verify_settings_disk(
                        previous, SETTINGS_LIGHT if boot_number == 1 else SETTINGS_CONTRAST,
                        before if final_boot else None)
                    entry["settings_shown"] = list(expected_shown)
                entry.update(passed=True, save_ack=acks[0] if acks else None, disk_after_sha256=hashlib.sha256(disk).hexdigest(),
                             content_sha256=hashlib.sha256(expected).hexdigest(), exact_content_hex=expected.hex(),
                             generation=previous["generation"], unrelated_objects_unchanged=True)
                if preview.sha256(implementation) != actual_hash:
                    raise ValueError("Product QEMU implementation changed during execution")
            except Exception as error:
                entry.update(passed=False, error=report_error(error, root=preview.ROOT, build=build))
                raise
            finally:
                if control is not None:
                    preview.publish_json(boot / "qmp.json", control.trace)
                    control.close()
                if process is not None and process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
                if process is not None:
                    entry["raw_qemu_exit"] = process.poll()
                entry["finished_s"] = time.monotonic() - start
                entry["evidence_sha256"] = {path.name: preview.sha256(preview.private_path(path, regular=True))
                                            for path in boot.iterdir() if path.is_file()}
                preview.publish_json(boot / "result.json", entry)
            for name, digest in frozen.items():
                if preview.sha256(preview.private_path(directory / name, regular=True)) != digest:
                    raise ValueError("Frozen product artifact changed: " + name)
        if (validate_product_bundle(bundle, **pins) != manifest or preview.sha256(Path(qemu)) != qemu_hash
                or any(preview.sha256(preview.ROOT / "tools" / name) != digest
                       for name, digest in report["runner_files_sha256"].items())
                or any(b["disk_before_sha256"] != a["disk_after_sha256"]
                       for a, b in zip(report["boots"], report["boots"][1:]))):
            raise ValueError("Product bundle, runner, emulator or cold disk binding changed")
        if time.monotonic() >= deadline:
            raise TimeoutError("Product final verification exceeded the shared deadline")
        report.update(passed=True, independent_disk_verification=True, ordinary_ui_reopen_verified=True,
                      settings_domain2_verified=settings)
    except Exception as error:
        report["error"] = report_error(error, root=preview.ROOT, build=build)
        with contextlib.suppress(Exception):  # a missing picture must not hide the failure itself
            last = directory / report["boots"][-1]["stages"][-1]["file"]
            (directory / "failed-screen.png").write_bytes(encode_png(last.read_bytes()))
        raise
    finally:
        report["duration_s"] = time.monotonic() - start
        preview.publish_json(directory / "result.json", report)
        preview.publish_json(latest, report)
    return report


def run_cold(*, build_directory: Path, parent_run: Path, reference_run: Path,
             bios_rom: Path, vga_rom: Path, machine: str, timeout: int = 180) -> dict:
    report_path = preview.private_path(build_directory / "cold-result.json")
    if report_path.exists():
        report_path.unlink()
    if os.name != "posix" or type(timeout) is not int or not 5 <= timeout <= 240:
        raise ValueError("Cold proof requires Linux and a 5..240 second deadline")
    machine = preview.qemu_machine(machine)
    build, manifest = preview.validate_build(build_directory)
    frozen = preview.source_hash()
    if manifest["source_sha256"] != frozen:
        raise ValueError("Cold build is not current source")
    env = preview.environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    qemu_hash = preview.sha256(Path(qemu))
    code, variables = preview.firmware()
    root = preview.private_path(build / "cold-run")
    root.mkdir(exist_ok=True)
    directory = preview.private_path(root / ("materiaal-" + uuid.uuid4().hex[:10]))
    directory.mkdir(mode=0o700)
    report = {
        "schema_version": 1, "passed": False,
        "scope": "Ordinary seven-process cold reopen and unchanged disk; no write-denial, "
                 "cleanup, controller, manual UX, production encryption or release acceptance.",
        "stop_method": "host QMP quit, not guest clean shutdown or abrupt power loss",
        "guest_clean_shutdown": False,
        "source_sha256": frozen, "source_fingerprint_version": 3,
        "run_directory": build_reference(directory, build), "machine": machine,
        "source_commit": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=preview.ROOT, text=True, timeout=10
        ).strip(),
        "kernel_sha256": manifest["kernel"]["sha256"],
        "loader_sha256": manifest["loader"]["sha256"],
    }
    preview.publish_json(report_path, report)
    process = control = None
    start = time.monotonic()
    deadline = start + timeout
    try:
        shutil.copytree(build / "esp", directory / "esp")
        for path, digest in (
            ("esp/kernel.elf", manifest["kernel"]["sha256"]),
            ("esp/EFI/BOOT/BOOTX64.EFI", manifest["loader"]["sha256"]),
        ):
            if preview.sha256(directory / path) != digest:
                raise ValueError("Cold executable changed while copying")
        for source, name in (
            (code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.template.fd"),
            (variables, "OVMF_VARS.fd"), (bios_rom, "bios-256k.bin"), (vga_rom, "VGA.rom"),
        ):
            # Host firmware lives outside the checkout (as in the preview runner); bind it by type, links and size.
            source = Path(source)
            details = source.lstat()
            maximum = 32 * 1024 * 1024 if name.startswith("OVMF_") else 1024 * 1024
            if not stat.S_ISREG(details.st_mode) or details.st_nlink != 1 or not 0 < details.st_size <= maximum:
                raise ValueError("Oversized, empty or non-regular cold firmware input")
            preview.publish(directory / name, source.read_bytes())
        firmware = {
            "ovmf_code_sha256": preview.sha256(directory / "OVMF_CODE.fd"),
            "ovmf_vars_template_sha256": preview.sha256(directory / "OVMF_VARS.template.fd"),
            "seabios_bios_sha256": preview.sha256(directory / "bios-256k.bin"),
            "seabios_vga_sha256": preview.sha256(directory / "VGA.rom"),
        }
        reference = preview.load_reference(
            reference_run, manifest, frozen, machine, firmware, qemu_hash
        )
        parent = cold.replay_parent(
            parent_run, manifest, reference, frozen, machine, firmware, qemu_hash
        )
        expected = {
            "list": cold.cold_list_frame(reference["frames"]),
            "reopened": reference["frames"]["reopened"],
        }
        preview.publish(directory / "volume.img", parent["disk"])
        preview.publish(directory / "volume.before.img", parent["disk"])
        command = [
            qemu, "-L", ".", "-machine", machine, "-accel", "tcg,thread=single",
            "-cpu", "qemu64", "-smp", "1", "-m", "256M", "-nodefaults",
            "-display", "none", "-monitor", "none", "-serial", "file:serial.txt",
            "-nic", "none", "-no-reboot", "-device", "VGA,vgamem_mb=16,romfile=VGA.rom",
            "-qmp", "stdio",
            "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
            "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
            "-object", "rng-random,id=rng0,filename=/dev/urandom",
            "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
            "-drive", "if=none,id=volume,format=raw,cache=writeback,readonly=off,file=volume.img",
            "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST",
        ]
        report.update(
            command=[Path(qemu).name, *command[1:]], firmware=firmware, qemu_entry_sha256=qemu_hash,
            parent_report_sha256=parent["report_sha256"],
            parent_run=parent["directory"].relative_to(preview.ROOT).as_posix(),
            reference_report_sha256=reference["report_sha256"],
            apps=reference["apps"],
            pixel_masks=[], stages=[],
            initial_list_oracle="Layout::status Ready pixels composed with populated native list",
        )
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(
                command, cwd=directory, env=env, stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=stderr, bufsize=0,
            )
            control = preview.QmpPipe(process, deadline)
            implementation = Path(os.readlink(f"/proc/{process.pid}/exe"))
            implementation_hash = preview.sha256(implementation)
            if implementation_hash != reference["qemu_implementation_sha256"]:
                raise ValueError("Cold QEMU implementation differs")
            report["qemu_implementation_sha256"] = implementation_hash
            while True:
                raw = preview.read_serial(directory / "serial.txt")
                lines = raw.decode("utf-8", "strict").splitlines()
                if any("FAIL" in line or "PANIC" in line for line in lines):
                    raise ValueError("Cold guest failure")
                if all(marker in lines for marker in (*preview.BOOT, *preview.READY)):
                    preview.verify_ready_transcript(raw)
                    break
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise TimeoutError("Cold guest readiness")
                time.sleep(0.02)
            # QEMU writes in its working directory. Replay the exact same relative requests.
            for phase, group in cold.cold_groups(Path(".")):
                for request in group:
                    if request["execute"] != "screendump":
                        if process.poll() is not None or time.monotonic() >= deadline:
                            raise TimeoutError("Cold input after guest exit/deadline")
                        control.command(request["execute"], request["arguments"])
                        time.sleep(min(0.08, max(0, deadline - time.monotonic())))
                        continue
                    while True:
                        if process.poll() is not None or time.monotonic() >= deadline:
                            raise TimeoutError("Cold exact frame " + phase)
                        preview.verify_ready_transcript(preview.read_serial(directory / "serial.txt"))
                        control.command(request["execute"], request["arguments"])
                        frame = preview.probe.frame_bytes(directory, phase)
                        if preview.matching_reference_frame(frame, expected[phase]):
                            report["stages"].append({
                                "phase": phase, "sha256": hashlib.sha256(frame).hexdigest(),
                                "screenshot_sha256": hashlib.sha256(frame).hexdigest(),
                                "qmp_index": len(control.trace),
                            })
                            break
                        time.sleep(min(0.08, max(0, deadline - time.monotonic())))
            control.command("quit")
            raw_exit = process.wait(timeout=max(1, deadline - time.monotonic()))
        if raw_exit != 0 or time.monotonic() >= deadline:
            raise ValueError("Cold QEMU did not exit raw0 within deadline")
        preview.verify_ready_transcript(preview.read_serial(directory / "serial.txt"))
        disk = preview.inspect_stopped_disk(process, directory)
        if (directory / "volume.after.img").read_bytes() != parent["disk"]:
            raise ValueError("Cold interaction changed writable image")
        confirmed = cold.replay_parent(
            parent_run, manifest, reference, frozen, machine, firmware, qemu_hash
        )
        checked_reference = preview.load_reference(
            reference_run, manifest, frozen, machine, firmware, qemu_hash
        )
        if (confirmed != parent or checked_reference != reference
                or preview.source_hash() != frozen or preview.sha256(Path(qemu)) != qemu_hash
                or preview.sha256(implementation) != implementation_hash):
            raise ValueError("Cold source, parent, reference or emulator changed")
        for relative, digest in (
            ("esp/kernel.elf", manifest["kernel"]["sha256"]),
            ("esp/EFI/BOOT/BOOTX64.EFI", manifest["loader"]["sha256"]),
            ("OVMF_CODE.fd", firmware["ovmf_code_sha256"]),
            ("OVMF_VARS.template.fd", firmware["ovmf_vars_template_sha256"]),
            ("bios-256k.bin", firmware["seabios_bios_sha256"]),
            ("VGA.rom", firmware["seabios_vga_sha256"]),
        ):
            if preview.sha256(preview.private_path(directory / relative, regular=True)) != digest:
                raise ValueError("Cold frozen executable or firmware changed")
            cold.replay_input_trace(control.trace, report["stages"], Path("."), cold=True)
        if time.monotonic() >= deadline:
            raise TimeoutError("Cold proof exceeded shared deadline during final validation")
        report.update(passed=True, raw_qemu_exit=raw_exit, volume_unchanged=True, **disk)
    except Exception as error:
        report["error"] = report_error(error, root=preview.ROOT, build=build)
        raise
    finally:
        report.update(duration_s=time.monotonic() - start, qmp_trace=control.trace if control else [])
        if control is not None:
            control.close()
        if process is not None and process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
        if process is not None:
            report["raw_qemu_exit"] = process.poll()
        if (directory / "serial.txt").is_file():
            report["serial_sha256"] = preview.sha256(directory / "serial.txt")
        preview.publish_json(directory / "result.json", report)
        preview.publish_json(report_path, report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-dir", type=Path, required=True)
    for name in ("parent-run", "reference-run", "bios-rom", "vga-rom"):
        parser.add_argument("--" + name, type=Path)
    parser.add_argument("--machine")
    parser.add_argument("--product-bundle", type=Path, help="Opt in to fresh packaged-product UI boots")
    for name in ("expected-source", "manifest-sha256", "kernel-sha256", "loader-sha256"):
        parser.add_argument("--" + name, help="Required explicit pin for --product-bundle")
    parser.add_argument("--timeout", type=int, default=180)
    args = parser.parse_args()
    if args.product_bundle is not None:
        if any(value is not None for value in (args.parent_run, args.reference_run, args.bios_rom,
                                               args.vga_rom, args.machine)):
            parser.error("--product-bundle uses bundled firmware/machine; legacy cold options cannot be combined")
        if not all((args.expected_source, args.manifest_sha256, args.kernel_sha256, args.loader_sha256)):
            parser.error("--product-bundle requires --expected-source and manifest/kernel/loader --*-sha256 pins")
        result = run_product_cold(
            build_directory=args.build_dir, bundle=args.product_bundle, expected_source=args.expected_source,
            manifest_sha256=args.manifest_sha256, kernel_sha256=args.kernel_sha256,
            loader_sha256=args.loader_sha256, timeout=args.timeout,
        )
        print(f"Packaged product cold UI workflow: passed={result['passed']}; {result['run_directory']}")
    else:
        if not all((args.parent_run, args.reference_run, args.bios_rom, args.vga_rom, args.machine)):
            parser.error("Legacy cold proof requires --parent-run --reference-run --bios-rom --vga-rom --machine")
        if any((args.expected_source, args.manifest_sha256, args.kernel_sha256, args.loader_sha256)):
            parser.error("Product pins require --product-bundle")
        result = run_cold(
            build_directory=args.build_dir, parent_run=args.parent_run,
            reference_run=args.reference_run, bios_rom=args.bios_rom, vga_rom=args.vga_rom,
            machine=args.machine, timeout=args.timeout,
        )
        print(f"Ordinary cold reopen: passed={result['passed']}; {result['run_directory']}")
