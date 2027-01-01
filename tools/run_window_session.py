#!/usr/bin/env python3
"""Native two-app focus/drag/compositor recovery with disposable media only.

Serial snapshots are observations, not pixel or storage substitutes. This
runner independently checks screenshots, protected chrome and final disk bytes.
"""
from __future__ import annotations
import argparse
from array import array
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import time
import uuid

from common import BUILD, ROOT, TARGET, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash, tpm_args
from run import SESSION_XHCI_SLOT, session_av_devices
from build_users import inspect_user
from evidence_paths import report_location
from run_fpu import private_path, publish, publish_json, load_json
from run_graphics import QmpPipe, ppm
from run_system import check_esp, check_image
from run_materiaal_probe import disk_oracle, TEXT, TEXT_SUM
import volume_disk
import window_library

FEATURE = "native-window-session-probe"
KEYLOCK_FEATURE = "native-window-session-keylock"
AUTH_FEATURE = "native-window-session-auth"
AUTH_QUERY = b"WINDOW:AUTH:EPOCH_QUERY:PASS"
# TEST leaf: the AUTH process enrols and unlocks over syscall 0x94 and a disposable swtpm.
AUTH_TPM_FEATURE = "test-window-session-auth-tpm"
AUTH_TPM_CASES = tuple(f"WINDOW:AUTHTPM:{case}:PASS".encode()
                       for case in ("ENROL", "UNLOCK", "WRONG_SECRET", "WRONG_LENGTH", "UNKNOWN_OPERATION",
                                    "BUSY", "BAD_POINTER", "AFTER_LOCK", "FOREIGN_CALLER", "LOCK",
                                    "LAST_WRONG", "AUTH_ENDED"))
# Issue 2401: the memory for the derivation, used by AUTH and wiped by the kernel after its end. It lies
# above 256 MiB. The boots that end in a power cut do not reach the end of AUTH.
AUTH_BLOCK_CASES = (b"WINDOW:AUTHTPM:BLOCK:PASS", b"WINDOW:AUTHTPM:BLOCK_WIPED:PASS")
# Issue 1675: power cuts after a sign-in; the TPM may count none of them. The last boot
# enters a wrong secret, the right one and a wrong one, and ends in a power-off: without
# TPM2_Shutdown after the last wrong secret that stop counts too.
# maxTries, more than the gate reaches so that the count is exact, and two times that are too long to end during the gate.
AUTH_TPM_CUTS, AUTH_TPM_POLICY = 4, (8, 1_000_000, 1_000_000)
# U04 S3 (#1309) TEST leaf: the kernel judges the compositor's 0xD5 queries.
ASSIST_FEATURE = "test-window-session-assist"
ASSIST_CASES = tuple(f"WINDOW:ASSIST:{case}:PASS".encode()
                     for case in ("BROKER", "SELF", "APP", "ABSENT", "INVALID", "BAD_HANDLE",
                                  "FOREIGN_CALLER"))
# The broker is the last boot slot; boot slots get consecutive PIDs from init's.
# Compile-time asserted as ASSIST_SLOT in kernel/src/m2/m3/window_session.rs.
ASSIST_SLOT = 8
XHCI_SESSION_FEATURE = "session-xhci-hid"
PS2_LATE_FEATURE = "test-window-session-ps2-late"
PS2_LATE_MARKERS = tuple(b"PS2:TEST_LATE:" + stage for stage in
                         (b"BEGIN", b"ABSENT", b"RETRY", b"READY", b"KEY"))
READONLY_FEATURE = window_library.READONLY_FEATURE
READONLY_MODE_FEATURE = window_library.READONLY_MODE_FEATURE
HIDPI_FEATURE = "native-window-session-hidpi-probe"
ROUTE_FEATURE = "native-session-route"
NAMES = {"window-init", "window-compositor", "materiaal-app", "calculator-app",
         "keyring-service", "volume-service", "input-source", "input-policy"}
SERIAL_LIMIT = 4 * 1024 * 1024
BODY = (28, 114, 880, 510)
FIXTURE_PHASES = ("initial", "initial-focus-lost", "editor", "dirty", "saved", "list", "reopened",
                  "read-tool", "read-tool-blocked", "write-tool-restored",
                  "document-menu", "document-menu-next", "document-menu-read",
                  "document-menu-blocked", "document-menu-cancelled", "document-menu-write",
                  "document-menu-mouse", "document-menu-mouse-cancelled",
                  "document-menu-high-contrast", "document-menu-contrast-restored",
                  "reopened-window-restored",
                  "dirty-focus-lost", "dirty-rebound", "dirty-recovered")
CLIPBOARD_PHASES = ("clipboard-copied", "clipboard-numeric", "clipboard-back",
                    "clipboard-empty", "clipboard-recovered-empty")
CALCULATOR_CLIPBOARD_PHASES = ("clipboard-unsupported", "clipboard-pasted", "clipboard-calculator-copied",
                              "calculator-high-contrast", "calculator-contrast-restored")
CALCULATOR_BODY = (932, 140, 320, 484)
# Complete scene backing, including the inactive slots and frost tail.
# Must match scene::MAX_PIXELS; the Rust oracle rejects a different byte length.
SWITCHER_MAX_PIXELS = 1_750_000
WINDOW_MOVE_OFFSETS = {
    "move-open": (0, 0), "move-coarse": (16, 16), "move-fine": (17, 15),
    "move-committed": (17, 15), "move-cancel-open": (17, 15),
    "move-cancel-step": (1, 15), "move-cancelled": (17, 15), "move-arranged": (0, 0),
}
WORKSPACE_REGIONS = {
    # Exact shell regions only. Existing unmasked full-app oracles stay mandatory.
    # Header rows follow main's 44-pixel trusted shell header.
    "focus-material": ((0, 0, 1280, 44), (920, 90, 344, 550), (0, 650, 1280, 70)),
    "focus-calculator": ((0, 0, 1280, 44), (16, 64, 904, 576), (0, 650, 1280, 70)),
    "work": ((0, 0, 1280, 44), (0, 650, 1280, 70)),
    "search": ((382, 96, 516, 232),),
    "selected": ((0, 0, 1280, 114), (0, 114, 28, 510), (908, 114, 372, 26),
                 (908, 140, 24, 484), (1252, 140, 28, 484), (0, 624, 1280, 96)),
    # Orbital menu interior, inset by the 8 px corner radius on every side.
    "window-menu": ((774, 122, 284, 212),),
    "window-menu-next": ((774, 122, 284, 212),),
    "window-minimized": ((16, 64, 904, 576), (0, 650, 1280, 70)),
    "window-empty": ((0, 44, 1280, 676),),
    "window-restored": ((0, 650, 1280, 70),),
    "notice-copied": ((820, 64, 424, 216),),
    "notice-dismissed": ((820, 64, 424, 216),),
    "notice-empty-mouse": ((820, 64, 424, 216),),
    "notice-closed": ((0, 0, 1280, 44), (800, 44, 464, 256)),
}
HIDPI_WORKSPACE_REGIONS = {
    "focus-material": ((0, 0, 1920, 88), (1200, 180, 688, 740), (0, 940, 1920, 140)),
    "focus-calculator": ((0, 0, 1920, 88), (32, 128, 1168, 792), (0, 940, 1920, 140)),
    "work": ((0, 0, 1920, 88), (0, 940, 1920, 140)),
    "search": ((444, 192, 1032, 464),),
    "selected": ((0, 0, 1920, 228), (0, 228, 56, 660), (1176, 228, 744, 52),
                 (1176, 280, 48, 608), (1864, 280, 56, 608), (0, 888, 1920, 192)),
    "window-menu": ((908, 244, 568, 424),),
    "window-menu-next": ((908, 244, 568, 424),),
    "window-minimized": ((32, 128, 1168, 792), (0, 940, 1920, 140)),
    "window-empty": ((0, 88, 1920, 992),),
    "window-restored": ((0, 940, 1920, 140),),
    "notice-copied": ((1000, 128, 848, 432),),
    "notice-dismissed": ((1000, 128, 848, 432),),
    "notice-empty-mouse": ((1000, 128, 848, 432),),
    "notice-closed": ((0, 0, 1920, 88), (960, 88, 928, 512)),
}


def profile_geometry(scale: int) -> tuple:
    if scale == 1:
        return (1280, 720, BODY, CALCULATOR_BODY)
    if scale == 2:
        return (1920, 1080, (56, 228, 1120, 660), (1224, 280, 640, 608))
    raise ValueError("Only the native 100% and 200% profiles are supported")


def workspace_regions(scale: int) -> dict:
    profile_geometry(scale)
    return WORKSPACE_REGIONS if scale == 1 else HIDPI_WORKSPACE_REGIONS


def full_scale200_gate(scale: int, workspace: bool, diagnostic: bool, switcher: bool) -> bool:
    """Accept 200% only for the complete workspace gate, never a part gate."""
    return scale == 2 and workspace and not diagnostic and not switcher


def switcher_geometry(scale: int) -> tuple:
    """Return supported viewport and app rectangles for a scale."""
    if scale == 1:
        return (1280, 720, BODY, CALCULATOR_BODY, (330, 214, 620, 292))
    if scale == 2:
        return (1920, 1080, (56, 228, 1120, 660), (1224, 280, 640, 608), (340, 248, 1240, 584))
    raise ValueError("Only 100% and 200% switcher profiles are supported")


def switcher_matches(raw: bytes, expected: bytes, scale: int) -> bool:
    """Compare full native switcher overlay pixels with the host oracle."""
    width, height, _, _, bounds = switcher_geometry(scale)
    return (ppm(raw)[:2] == (width, height) and ppm(expected)[:2] == bounds[2:]
            and crop(raw, bounds) == ppm(expected)[2])


def consecutive_image_matcher():
    """Return a predicate that accepts two consecutive identical images."""
    previous = [None]

    def matches(image: bytes) -> bool:
        """Record one full image and compare it with the preceding capture."""
        stable = previous[0] is not None and image == previous[0]
        previous[0] = image
        return stable

    return matches


def input_kind(name: str, arguments) -> str | None:
    """Classify an injected QMP input command; None for non-input commands."""
    if name == "send-key":
        return "key"
    if name != "input-send-event":
        return None
    kinds = {{"key": "key", "rel": "pointer", "abs": "pointer", "btn": "button"}.get(event["type"], "other")
             for event in arguments["events"]}
    return kinds.pop() if len(kinds) == 1 else "mixed"


def ps2_late_progress(raw: bytes, *, complete: bool = False) -> bool:
    """Reject non-prefix TEST transcripts, including failures after recovery."""
    lines = raw.split(b"\n")[:-1]
    actual = tuple(line for line in lines if line.startswith(b"PS2:TEST_LATE:"))
    if actual != PS2_LATE_MARKERS[:len(actual)]:
        raise ValueError("Missing, repeated or out-of-order late PS/2 evidence")
    if (b"USB:READY" in lines or any(line.startswith((b"USB:UNAVAILABLE:", b"USB:STOPPED:"))
                                       for line in lines)):
        raise ValueError("Late PS/2 requires an accepted xHCI controller without USB input")
    ready = len(actual) >= 4 and b"USB:STARTED" in lines
    return ready and (not complete or actual == PS2_LATE_MARKERS)


def ps2_late_devices() -> list[str]:
    # Reuse the accepted IOMMU/controller pair, without any USB endpoint or audio device.
    return session_av_devices(".")[:4]


class InputLost(Exception):
    """The screen says that nothing can give input, and the session stays."""


NO_INPUT_REASONS = {"absent": (1, 9), "no-iommu": (9, 1), "invalid-ivrs": (9, 2), "stopped": (None, 0), "connect": (None, 12)}


def no_input_trace(raw: bytes, case: str) -> bool:
    """Whether the session says why nothing gives input, in the kernel and on the screen."""
    reason, code = NO_INPUT_REASONS[case]
    lines = [line for line in raw.split(b"\n")[:-1]
             if line.startswith((b"USB:SUPPORT:", b"USB:UNAVAILABLE:", b"USB:STARTED", b"INPUT:"))
             or line in (b"PS2:ABSENT", b"WINDOW:FAIL:INIT_EXIT")]
    # The older kind of keyboard is looked for again every 25 seconds.
    absent = [line for line in lines if line == b"PS2:ABSENT"]
    lines = [line for line in lines if line != b"PS2:ABSENT"]
    fact = f"{0x100 | code:016x}".encode()
    if case == "connect":
        expected = [b"USB:STARTED", b"INPUT:MISSING:" + fact, b"INPUT:SHOWN:" + fact]
    elif reason is None:
        expected = [b"USB:STARTED", b"USB:SUPPORT:U0", b"INPUT:MISSING:" + fact, b"INPUT:SHOWN:" + fact]
    else:
        expected = [f"USB:UNAVAILABLE:{reason:016X}".encode(), f"USB:SUPPORT:U{code}".encode(),
                    b"INPUT:MISSING:" + fact, b"INPUT:SHOWN:" + fact]
    if lines != expected[:len(lines)]:
        raise ValueError(f"The session without input said {lines}")
    return bool(absent) and lines == expected


def one_colour(picture: Path) -> float:
    """The part of a picture that has its most frequent colour."""
    pixels = picture.read_bytes().split(b"\n255\n", 1)[1]
    return Counter(pixels[at:at + 3] for at in range(0, len(pixels), 3)).most_common(1)[0][1] * 3 / len(pixels)


def check_lost_input(control, process, directory, case, deadline):
    """Without PS/2 and USB the session stays, and the screen says why nothing reacts."""
    path = directory / "serial.txt"

    def serial():
        return path.read_bytes().replace(b"\r", b"") if path.exists() else b""

    def wait(done, message):
        while not done():
            if process.poll() is not None or time.monotonic() > deadline:
                raise ValueError(message)
            time.sleep(0.05)

    if case == "stopped":
        wait(lambda: serial().count(b"USB:READY\n") == 2 and b"PS2:ABSENT\n" in serial(), "USB input did not start")
        # This image takes a controller without any device for one that failed.
        for device in ("hid-kbd", "hid-mouse"):
            control.command("device_del", {"id": device})
    wait(lambda: no_input_trace(serial(), case), "The screen did not say that nothing gives input")
    # It stays: nothing ends the session, and nothing covers the reason.
    end = time.monotonic() + 5
    while time.monotonic() < end:
        if process.poll() is not None or not no_input_trace(serial(), case):
            raise ValueError("The session without input did not stay")
        time.sleep(0.25)
    control.command("screendump", {"filename": "no-input.ppm"})
    # Text on one colour: no window, bar or wallpaper is left.
    share = one_colour(directory / "no-input.ppm")
    if not 0.8 < share < 0.995:
        raise ValueError(f"The screen without input is not the page with the reason: {share:.3f}")
    if case == "connect":
        # The page promises that it closes by itself.
        control.command("device_add", {"driver": "usb-kbd", "id": "hid-kbd-1", "bus": "xhci.0", "port": "1", "usb_version": 1})
        gone = f"USB:READY\nINPUT:MISSING:{0:016x}\nINPUT:SHOWN:{0:016x}\n".encode()
        wait(lambda: gone in b"".join(line + b"\n" for line in serial().split(b"\n")[:-1]
                                      if line.startswith((b"USB:READY", b"INPUT:"))),
             "The page stayed after a keyboard was connected")

        def closed():
            control.command("screendump", {"filename": "closed.ppm"})
            return one_colour(directory / "closed.ppm") <= 0.8
        wait(closed, "The page is still on the screen after a keyboard was connected")
    process.terminate()
    process.wait(timeout=10)


class InputTimedQmp(QmpPipe):
    """Stamp every injected input, so a phase never inherits an older action's start."""
    last_input = None

    def command(self, name, arguments=None):
        kind = input_kind(name, arguments)
        if kind is not None:
            self.last_input = (time.monotonic(), kind)
        return super().command(name, arguments)


def switcher_key_edge(control, move, current, physical: str, down: bool, scale: int):
    """Bind a key edge to an acknowledged marker and two pointer events."""
    width, _, _, _, _ = switcher_geometry(scale)
    y = 50 * scale
    start = current()
    if (start.get("POINTER_X"), start.get("POINTER_Y")) != (width - 20, y):
        move(width - 20, y)
        start = current()
    # This one-event pointer marker is ordered after earlier input. Its exact
    # counter delta prevents a delayed earlier increment from masking a lost key.
    move(width - 22, y)
    marker = current()
    if (marker.get("INPUT") != start.get("INPUT", -2) + 1
            or (marker.get("POINTER_X"), marker.get("POINTER_Y")) != (width - 22, y)):
        raise ValueError("Missing ordered switcher input marker")
    before = marker["INPUT"]
    control.command("input-send-event", {"events": [
        {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": physical}}}]})
    # Main's probe samples pointer changes, but does not publish every isolated
    # key edge. Two acknowledged header moves form an ordered input barrier.
    move(width - 21, y)
    move(width - 20, y)
    after = current()
    if (after["INPUT"] != before + 3
            or (after["POINTER_X"], after["POINTER_Y"]) != (width - 20, y)):
        raise ValueError("Missing ordered switcher input barrier")


def generate_switcher_fixture(directory: Path, image: bytes, scale: int) -> dict:
    """Generate a host oracle from complete native application backing."""
    width, height, body, calc, _ = switcher_geometry(scale)
    if ppm(image)[:2] != (width, height):
        raise ValueError("Wrong native backing capture dimensions")
    backing = array("I", [0]) * SWITCHER_MAX_PIXELS
    if backing.itemsize != 4:
        raise ValueError("Host cannot encode 32-bit backing")
    offset = 0
    for rectangle in (body, calc):
        pixels = crop(image, rectangle)
        for at in range(0, len(pixels), 3):
            backing[offset + at // 3] = int.from_bytes(pixels[at:at + 3], "big")
        offset += rectangle[2] * rectangle[3]
    if sys.byteorder != "little":
        backing.byteswap()
    publish(directory / "backing.bin", backing.tobytes())
    env = environment()
    env.update(CARGO_TARGET_DIR=str(private_path(TARGET / "window-switcher-fixture")),
               OS_SWITCHER_FIXTURE_DIRECTORY=str(directory), OS_SWITCHER_FIXTURE_SCALE=str(scale))
    command = ["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path",
               "sdk/examples/window-session/Cargo.toml", "--test", "switcher_native_fixture"]
    with (directory / "switcher-generator.log").open("xb") as log:
        result = subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT,
                                timeout=180, check=False)
    if result.returncode:
        raise ValueError("Native-backing host oracle failed: " + str(directory))
    paths = [directory / "backing.bin", directory / "switcher-generator.log",
             directory / "switcher-0.ppm", directory / "switcher-1.ppm"]
    return dict(directory=directory, frames={index: (directory / f"switcher-{index}.ppm").read_bytes()
                                            for index in (0, 1)},
                metadata=dict(kind="host shell reference using captured native app backing; not native execution",
                              source_sha256=source_hash(), generator_commands=[command], generator_exit=0,
                              native_backing_capture_sha256=hashlib.sha256(image).hexdigest(),
                              files_sha256={path.name: sha256(path) for path in paths}))
SNAPSHOT_FIELDS = {
    "MATERIAL": {"PID", "SERVICE_GENERATION", "SURFACE_EPOCH", "INPUT_EPOCH", "READY", "GEN", "FRAMES",
                 "SAVE_ACKS", "REVISION", "SAVED_BYTES", "SAVED_SUM", "SCREEN", "DIRTY", "DRAFT_BYTES", "DRAFT_SUM", "OBJECT", "SCALE", "ERRORS", "PROBES", "BATCH_TICKS"},
    "CALCULATOR": {"PID", "SERVICE_GENERATION", "SURFACE_EPOCH", "INPUT_EPOCH", "READY", "GEN", "FRAMES",
                   "EVALUATIONS", "FAILURES", "EXPRESSION_BYTES", "EXPRESSION_SUM", "CURRENT", "CARET", "ACTIVE", "SCALE", "ERRORS", "ANSWER_LOW", "ANSWER_HIGH", "HAS_ANSWER", "PROBES"},
    "COMPOSITOR": {"GENERATION", "PID", "COMMITS", "INPUT", "REJECTED", "FOCUSED", "MOVES", "SWITCHES", "MATERIAL", "CALCULATOR", "FATAL", "POINTER_X", "POINTER_Y", "BUTTONS", "SHELL", "SHELL_READY", "RETIRED", "POINTER_ROLE"},
}


def generate_fixture(*, clipboard: bool = False, workspace: bool = False, scale: int = 1, library: bool = False,
                     readonly: bool = False, readonly_mode: bool = False) -> dict:
    if readonly_mode and not readonly:
        raise ValueError("The client read-only mode oracle is part of the read-only gate")
    if readonly and (clipboard or workspace or scale != 1 or library):
        raise ValueError("The read-only oracle is a separate 100% library part gate")
    if library and (clipboard or workspace or scale != 1):
        raise ValueError("Library and clipboard have separate complete oracles")
    directory = private_path(BUILD / ("window-fixture-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    frozen = source_hash()
    env = environment()
    env["CARGO_TARGET_DIR"] = str(private_path(TARGET / "window-fixture"))
    env["OS_WINDOW_FIXTURE_DIRECTORY"] = str(directory)
    env["OS_WINDOW_SHELL_SCALE"] = str(scale)
    env["OS_WINDOW_SHELL_CLIPBOARD"] = "1" if clipboard else "0"
    width, height, body, calculator_body = profile_geometry(scale)
    command = ["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path",
               "ui/native/Cargo.toml", "--test",
               "library_native_fixture" if library or readonly else "window_native_fixture", "--",
               # One test per run: both library tests write into the same fixture directory.
               *(["native_readonly_mode_oracles"] if readonly_mode
                 else ["native_readonly_refusal_oracles"] if readonly
                 else ["native_library_walkthrough_and_cold_controller_oracles"] if library else []),
               "--nocapture"]
    commands = [command]
    if clipboard:
        commands.append(["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path",
                         "sdk/examples/calculator/Cargo.toml", "--test",
                         "clipboard_native_fixture", "--", "--nocapture"])
    if workspace:
        commands.append(["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path",
                         "sdk/examples/window-session/Cargo.toml", "--test",
                         "workspace_native_fixture", "--", "--nocapture"])
    with (directory / "generator.log").open("xb") as log:
        for generated in commands:
            result = subprocess.run(generated, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=180, check=False)
            if result.returncode:
                break
    if result.returncode or source_hash() != frozen:
        raise ValueError("Host fixture failed or source changed: " + str(directory))
    hashes, frames = {}, {}
    if readonly_mode:
        phases = window_library.READONLY_MODE_PHASES
    elif readonly:
        phases = window_library.READONLY_PHASES
    elif library:
        phases = window_library.PHASES
    else:
        phases = FIXTURE_PHASES
    phases = phases + (CLIPBOARD_PHASES if clipboard else ())
    for size in (("880x510",) if readonly else ("880x510", "1120x660")):
        for phase in phases:
            path = private_path(directory / f"{size}-{phase}.ppm", regular=True)
            if path.stat().st_size > 3 * 1120 * 660 + 128:
                raise ValueError("Oversized oracle")
            raw = path.read_bytes()
            if ppm(raw)[:2] != tuple(map(int, size.split("x"))):
                raise ValueError("Wrong host oracle dimensions")
            hashes[path.name] = sha256(path)
            if size == f"{body[2]}x{body[3]}":
                frames[phase] = raw
    if clipboard:
        for size in ("320x484", "640x608"):
            for phase in CALCULATOR_CLIPBOARD_PHASES:
                path = private_path(directory / f"calculator-{size}-{phase}.ppm", regular=True)
                if path.stat().st_size > 3 * 640 * 608 + 128:
                    raise ValueError("Oversized calculator oracle")
                raw = path.read_bytes()
                if ppm(raw)[:2] != tuple(map(int, size.split("x"))):
                    raise ValueError("Wrong calculator oracle dimensions")
                hashes[path.name] = sha256(path)
                if size == f"{calculator_body[2]}x{calculator_body[3]}":
                    frames[phase] = raw
    if workspace:
        for phase in (*workspace_regions(scale), *WINDOW_MOVE_OFFSETS):
            path = private_path(directory / f"workspace-{phase}.ppm", regular=True)
            raw = path.read_bytes()
            if ppm(raw)[:2] != (width, height):
                raise ValueError("Wrong shell oracle dimensions")
            hashes[path.name] = sha256(path)
            frames["workspace-" + phase] = raw
    metadata = dict(kind="host-rendered real Controller/Frame oracle; not native execution",
                    source_sha256=frozen, source_fingerprint_version=3, generator_command=command,
                    generator_commands=commands, clipboard_oracles=clipboard, library_oracles=library, readonly_oracles=readonly, readonly_mode_oracles=readonly_mode,
                    workspace_regions=workspace_regions(scale) if workspace else {},
                    window_move_offsets=WINDOW_MOVE_OFFSETS if workspace else {},
                    scale=scale, viewport=[width, height],
                    generator_exit=result.returncode, files_sha256=hashes)
    publish_json(directory / "fixture.json", metadata)
    return dict(directory=directory, metadata=metadata, frames=frames)


def crop(raw: bytes, rectangle: tuple) -> bytes:
    width, height, pixels = ppm(raw)
    x, y, w, h = rectangle
    if min(x, y) < 0 or min(w, h) <= 0 or x + w > width or y + h > height:
        raise ValueError("Crop exceeds actual framebuffer")
    return b"".join(pixels[((y + row) * width + x) * 3:((y + row) * width + x + w) * 3] for row in range(h))


def workspace_matches(raw: bytes, expected: bytes, phase: str, scale: int = 1) -> bool:
    size = profile_geometry(scale)[:2]
    if ppm(raw)[:2] != size or ppm(expected)[:2] != size:
        return False
    return all(crop(raw, r) == crop(expected, r) for r in workspace_regions(scale)[phase])

def restored_window_matches(raw: bytes, frames: dict, scale: int) -> bool:
    # The app and Orbit can finish before the surrounding tiles. The original
    # position after F8 also includes the current clipboard state in the header.
    body = profile_geometry(scale)[2]
    return (workspace_matches(raw, frames["workspace-window-restored"], "window-restored", scale)
            and not changed_outside(frames["workspace-move-arranged"], raw, body))


def notification_closed_matches(raw: bytes, shell: bytes, before: bytes, scale: int) -> bool:
    size = profile_geometry(scale)[:2]
    if any(ppm(image)[:2] != size for image in (raw, shell, before)):
        return False
    header, restored = workspace_regions(scale)["notice-closed"]
    # App pixels under this panel come from the verified real pre-open frame,
    # not from a shell fixture with zero-filled app backing.
    return crop(raw, header) == crop(shell, header) and crop(raw, restored) == crop(before, restored)

def notification_overlap_point(scale: int) -> tuple:
    width, _, _, calculator = profile_geometry(scale)
    point = (width - 180 * scale, 180 * scale)
    x, y, w, h = calculator
    if not (x <= point[0] < x + w and y <= point[1] < y + h):
        raise ValueError("Notification isolation probe does not overlap a real app")
    return point


def material_matches(raw: bytes, expected: bytes, body: tuple = BODY) -> bool:
    return ppm(expected)[:2] == body[2:] and crop(raw, body) == ppm(expected)[2]


def calculator_matches(raw: bytes, expected: bytes, body: tuple = CALCULATOR_BODY) -> bool:
    return ppm(expected)[:2] == body[2:] and crop(raw, body) == ppm(expected)[2]

def window_move_matches(raw: bytes, shell: bytes, app: bytes, phase: str, scale: int) -> bool:
    width, height, body, _ = profile_geometry(scale)
    dx, dy = WINDOW_MOVE_OFFSETS[phase]
    moved = (body[0] + dx * scale, body[1] + dy * scale, *body[2:])
    return (ppm(raw)[:2] == (width, height) and ppm(shell)[:2] == (width, height)
            and material_matches(raw, app, moved) and not changed_outside(shell, raw, moved))


def calculator_recall_matches(state: dict, baseline: dict, expression: bytes,
                              current: bool, evaluations: int, answer: int) -> bool:
    expected = {"EXPRESSION_BYTES": len(expression), "EXPRESSION_SUM": volume_disk.fnv(expression),
                "CARET": len(expression), "CURRENT": int(current), "EVALUATIONS": evaluations,
                "FAILURES": 0, "ERRORS": 0, "HAS_ANSWER": 1, "READY": 1, "ACTIVE": 1,
                "ANSWER_LOW": answer, "ANSWER_HIGH": 0}
    expected.update({name: baseline[name] for name in
                     ("PID", "SERVICE_GENERATION", "SURFACE_EPOCH", "INPUT_EPOCH", "PROBES", "SCALE")})
    return all(state.get(name) == value for name, value in expected.items())


def calculator_undo_matches(state: dict, baseline: dict, expression: bytes, current: bool,
                            evaluations: int) -> bool:
    expected = {"EXPRESSION_BYTES": len(expression), "EXPRESSION_SUM": volume_disk.fnv(expression),
                "CARET": len(expression), "CURRENT": int(current), "EVALUATIONS": evaluations,
                "FAILURES": 0, "ERRORS": 0, "HAS_ANSWER": 1,
                "ANSWER_LOW": 5_000_000_000, "ANSWER_HIGH": 0, "READY": 1, "ACTIVE": 1}
    expected.update({name: baseline[name] for name in
                     ("PID", "SERVICE_GENERATION", "SURFACE_EPOCH", "INPUT_EPOCH", "PROBES", "SCALE")})
    return all(state.get(name) == value for name, value in expected.items())


def calculator_result_matches(state: dict, baseline: dict, expression: bytes,
                               evaluations: int, answer: int) -> bool:
    expected = {"EXPRESSION_BYTES": len(expression), "EXPRESSION_SUM": volume_disk.fnv(expression),
                "CARET": len(expression), "CURRENT": 1, "EVALUATIONS": evaluations,
                "FAILURES": 0, "ERRORS": 0, "HAS_ANSWER": 1, "READY": 1, "ACTIVE": 1,
                "ANSWER_LOW": answer, "ANSWER_HIGH": 0}
    expected.update({name: baseline[name] for name in
                     ("PID", "SERVICE_GENERATION", "SURFACE_EPOCH", "INPUT_EPOCH", "PROBES", "SCALE")})
    return all(state.get(name) == value for name, value in expected.items())


def oracle_matches(raw: bytes, expected: bytes, name: str, scale: int = 1) -> bool:
    _, _, body, calculator_body = profile_geometry(scale)
    if name in CALCULATOR_CLIPBOARD_PHASES:
        return calculator_matches(raw, expected, calculator_body)
    return material_matches(raw, expected, body)


def changed_outside(before: bytes, after: bytes, rectangle: tuple) -> bool:
    width, height, old = ppm(before)
    w2, h2, new = ppm(after)
    if (width, height) != (w2, h2):
        raise ValueError("Framebuffer geometry changed")
    crop(before, rectangle)  # Validate bounds before indexing.
    x, y, w, h = rectangle
    for row in range(height):
        start, end = row * width * 3, (row + 1) * width * 3
        if y <= row < y + h:
            left, right = start + x * 3, start + (x + w) * 3
            if old[start:left] != new[start:left] or old[right:end] != new[right:end]:
                return True
        elif old[start:end] != new[start:end]:
            return True
    return False


def serial(path: Path) -> bytes:
    if not path.exists():
        return b""
    path = private_path(path, regular=True)
    if path.stat().st_size > SERIAL_LIMIT:
        raise ValueError("Oversized native serial")
    raw = path.read_bytes()
    raw.decode("utf-8", "strict")
    if b"WINDOW:FAIL:" in raw or b"PANIC" in raw or b"\0" in raw:
        raise ValueError("Native guest failed")
    return raw


def keyboard_only_inputs(trace: list) -> bool:
    """U04: every QMP input request was a key event, and there was at least one."""
    inputs = [entry["request"] for entry in trace
              if entry["request"].get("execute") in ("send-key", "input-send-event")]
    def keys_only(request):
        arguments = request.get("arguments", {})
        if request["execute"] == "send-key":
            return bool(arguments.get("keys")) and all(k.get("type") == "qcode" for k in arguments["keys"])
        return bool(arguments.get("events")) and all(e.get("type") == "key" for e in arguments["events"])
    return bool(inputs) and all(keys_only(r) for r in inputs)


def foreign_new_refused(before: dict, after: dict) -> bool:
    """One fresh error (the counter starts at the first input) without an editor, draft or save acknowledgement."""
    return (before["ERRORS"] == 0 and after["ERRORS"] == 1 and after["GEN"] > before["GEN"]
            and all(before[k] == after[k] for k in ("PID", "SERVICE_GENERATION", "SCREEN"))
            and all(s["SCREEN"] != 2 and s["DIRTY"] == s["DRAFT_BYTES"] == s["SAVE_ACKS"] == 0
                    for s in (before, after)))


def snapshots(raw: bytes, role: str) -> list[dict]:
    if role not in SNAPSHOT_FIELDS:
        raise ValueError("Unknown native role")
    prefix = f"WINDOW:{role}:"
    field_pattern = re.compile(re.escape(prefix) + r"([A-Z_]+):([0-9]{20})")
    result = []
    for match in re.finditer(re.escape(prefix + "SNAPSHOT:BEGIN\n") + r"(.*?)" +
                             re.escape(prefix + "SNAPSHOT:END\n"), raw.decode("utf-8", "strict"), re.S):
        current = {}
        for line in match[1].splitlines():
            field = field_pattern.fullmatch(line)
            if field is None or field[1] in current or int(field[2]) > (1 << 64) - 1:
                raise ValueError("Malformed/duplicate native app snapshot")
            current[field[1]] = int(field[2])
        valid = (current.get("GENERATION", 0) > 0 and current.get("PID", 0) > 0 and current.get("FATAL") == 0) if role == "COMPOSITOR" else (current.get("READY") == 1 and current.get("GEN", 0) > 0)
        if set(current) != SNAPSHOT_FIELDS[role] or not valid:
            raise ValueError("Unready native app snapshot")
        result.append(current)
    return result



def new_app_frame(before: dict, after: dict) -> bool:
    return (after["PID"] == before["PID"] and after["GEN"] > before["GEN"]
            and after["FRAMES"] > before["FRAMES"])


def capture_synced(raw: bytes, *, material_retired: bool = False) -> bool:
    """Match each live app's latest SUR1 frame to the compositor (#825).

    Only the post-fault captures in #589 expect a compositor-owned fallback.
    The retired surface has no completed frame after its reply is lost.
    """
    compositor = snapshots(raw, "COMPOSITOR")
    if not compositor:
        return False
    latest = compositor[-1]
    if material_retired and (latest["RETIRED"] != 1 or latest["SHELL_READY"] != 1):
        return False
    for role in ("MATERIAL", "CALCULATOR"):
        app = snapshots(raw, role)
        if not app or (material_retired and app[-1]["SERVICE_GENERATION"] != latest["GENERATION"]):
            return False
        expected = 0 if material_retired and role == "MATERIAL" else app[-1]["GEN"]
        if latest[role] != expected:
            return False
    return True

def numbers(raw: bytes, name: str) -> list[int]:
    # Prefix byte zero and leave the terminator available to the next record.
    return [int(m[1]) for m in re.finditer(b"\n" + re.escape(name.encode()) + rb":([0-9]{20})(?=\n)", b"\n" + raw)]


def observe_usb_restart(observe):
    """Identify the first missing acknowledgement under the original boot deadline."""
    observe("F12 fault", lambda raw: numbers(raw, "WINDOW:FAULT_SLOT") == [4]
            and numbers(raw, "WINDOW:FAULT_VECTOR") == [6])
    observe("presentation retirement", lambda raw: numbers(raw, "WINDOW:PRESENTATION_RETIRED") == [1])
    observe("restart generation", lambda raw: numbers(raw, "WINDOW:RESTART_GENERATION") == [2])

    def absent_in_both_generations(raw):
        if numbers(raw, "WINDOW:RESTART_GENERATION") != [2]:
            return False
        records = raw.split(b"\n")[:-1]
        restart = records.index(b"WINDOW:RESTART_GENERATION:00000000000000000002")
        # Quiet PS/2 retries may add valid absence records in either generation.
        return b"PS2:ABSENT" in records[:restart] and b"PS2:ABSENT" in records[restart + 1:]

    observe("second PS/2 absence", absent_in_both_generations)

    def restarted(raw):
        frames = snapshots(raw, "COMPOSITOR")
        return frames and frames[-1]["GENERATION"] == 2 and absent_in_both_generations(raw)

    observe("new compositor", restarted)


def app_input_progress(raw: bytes) -> dict:
    progress = {}
    for role in ("MATERIAL", "CALCULATOR"):
        progress[role] = {}
        for field in ("KEYS", "INPUT_ACKS"):
            values = numbers(raw, f"WINDOW:{role}:{field}")
            if not values:
                raise ValueError(f"Missing native input progress: {role}:{field}")
            progress[role][field] = values[-1]
    return progress


def notification_resync_matches(before: dict, after: dict, *, key_open: bool = False) -> bool:
    for role in ("MATERIAL", "CALCULATOR"):
        keys = after[role]["KEYS"] - before[role]["KEYS"]
        allowed_keys = (0, 1) if key_open and role == "MATERIAL" else (0,)
        # Opening cancels each queue once; the preceding Alt or Meta press may already
        # have been acknowledged or be superseded by that cancellation.
        if keys not in allowed_keys or after[role]["INPUT_ACKS"] - before[role]["INPUT_ACKS"] != keys + 1:
            return False
    return True


def check_keylock_shutdown(raw: bytes, status: int, *, apps: bool = False) -> None:
    """Verify a single F10 shutdown after LOCK. No account or unlock claim."""
    if status != 0 or any(marker in raw for marker in (b":FAIL", b"PANIC", b"WINDOW:FAULT_SLOT:", b"\0")):
        raise ValueError("Failed guest or unexpected exit during key erasure")
    # In a CRLF stream a trailing CR can still be half a delimiter.
    normalised = raw.replace(b"\r\n", b"\n") if b"\n" in raw else raw.replace(b"\r", b"\n")
    if not normalised.endswith(b"\n"):
        raise ValueError("Incomplete shutdown serial line")
    lines = normalised.split(b"\n")[:-1]
    mask = 255 if apps else 31
    expected = (b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS",
                b"SYSTEM:LOCK:LOCKED", b"WINDOW:LIVE_PROCESSES:00000000000000000000",
                b"WINDOW:LIVE_HANDLES:00000000000000000000", b"WINDOW:CLEANUP:PASS",
                b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE")
    if tuple(line for line in lines if line in expected) != expected:
        raise ValueError("Missing, repeated or out-of-order key erasure or shutdown evidence")
    # Ready publishes changing observations, including a final snapshot after LOCK.
    # Require the last complete local-UI state before LOCK; this is not evidence
    # that optional storage is usable or that a document was durably stored.
    fields = ("INIT_PID", "INITMASK", "INIT_STARTED", "STORAGE_STATE",
              "GENERATION", "RECOVERIES", "REBIND_ACKS")
    begin, end = b"WINDOW:INIT:SNAPSHOT:BEGIN", b"WINDOW:INIT:SNAPSHOT:END"
    field_pattern = re.compile(rb"WINDOW:([A-Z_]+):([0-9]{20})")
    manifest, locked = lines.index(expected[1]), lines.index(expected[2])
    current, ready = None, None
    for position, line in enumerate(lines):
        if line == begin:
            if current is not None or position <= manifest:
                raise ValueError("Nested or early init snapshot during shutdown")
            current = {}
        elif line == end:
            if current is None or tuple(current) != fields:
                raise ValueError("Incomplete init snapshot during shutdown")
            if (not current["INIT_PID"] or not current["GENERATION"]
                    or current["INIT_STARTED"] not in (0, 1)
                    or current["STORAGE_STATE"] not in (0, 1, 2)
                    or current["INITMASK"] & ~mask):
                raise ValueError("Invalid init state during shutdown")
            if position < locked:
                ready = current
            current = None
        elif current is not None:
            field = field_pattern.fullmatch(line)
            if field is None or field[1].decode() not in fields:
                raise ValueError("Malformed init snapshot during shutdown")
            name, value = field[1].decode(), int(field[2])
            if name in current or value >= 1 << 64:
                raise ValueError("Duplicate or overflowing init snapshot field")
            current[name] = value
        elif (line.startswith(b"WINDOW:INIT:SNAPSHOT:")
              or any(line.startswith(f"WINDOW:{name}:".encode()) for name in fields)):
            raise ValueError("Unframed init shutdown evidence")
    if current is not None or ready is None or ready["INITMASK"] != mask or ready["INIT_STARTED"] != 1:
        raise ValueError("Missing complete local UI before key erasure")


def check_auth_shutdown(raw: bytes, status: int) -> None:
    """Require the dedicated AUTH syscall before erasure. No sign-in claim."""
    check_keylock_shutdown(raw, status)
    expected = (b"WINDOW:MANIFEST:PASS", AUTH_QUERY, b"SYSTEM:LOCK:LOCKED")
    if tuple(line for line in raw.split(b"\n")[:-1] if line in expected) != expected:
        raise ValueError("Missing, repeated or out-of-order AUTH epoch query")


def check_auth_tpm(raw: bytes, *, cut: bool = False) -> None:
    """Every case once, over a TPM that the kernel found usable and never gave up.

    A `cut` ends the power while the session is signed in and rests. Otherwise the last use is a
    wrong secret: the power-off reports that it holds TPM2_Shutdown back and does not use the TPM."""
    lines = raw.split(b"\n")[:-1]
    cases = AUTH_TPM_CASES[:2] if cut else AUTH_TPM_CASES
    if cut and (b"SYSTEM:LOCK:LOCKED" in lines or AUTH_TPM_CASES[2] in lines):
        raise ValueError("The power cut came after the signed-in rest")
    for line in (b"TPMCRB:READY", *cases):
        if lines.count(line) != 1:
            raise ValueError(f"Missing or repeated AUTH_TPM case {line.decode()}")
    if not cut and [line for line in lines if line in (*AUTH_BLOCK_CASES, cases[-1])] != [
            AUTH_BLOCK_CASES[0], cases[-1], AUTH_BLOCK_CASES[1]]:
        raise ValueError("The memory for the derivation was not used once and wiped after the end of AUTH")
    # The LOCK of the test and the one of the power-off, each at its own place.
    locked, last, stop = b"SYSTEM:LOCK:LOCKED", cases[-1], b"TPMCRB:STOP:WITHHELD"
    order = [line for line in lines if line in (locked, b"WINDOW:AUTHTPM:LOCK:PASS", last, stop)]
    if not cut and order != [locked, b"WINDOW:AUTHTPM:LOCK:PASS", last, locked, stop]:
        raise ValueError("Missing, repeated or out-of-order key erasure or TPM stop")
    if b"TPMCRB:UNAVAILABLE:" in raw:
        raise ValueError("The kernel gave up the TPM")
    if not auth_tpm_rests(raw, cut):
        raise ValueError("The kernel did not send TPM2_Shutdown after the last right secret")
    # The rest after the last right secret, and one during the derivation of the wrong one, which
    # the TPM has not seen then. None after the wrong one, although a derivation follows it too.
    if not cut and b"TPMCRB:CLEAR" in lines[lines.index(cases[-2]):]:
        raise ValueError("The kernel sent TPM2_Shutdown after a wrong secret")
    stops = [line for line in lines if line.startswith((b"TPMCRB:STOP:", b"POWER:S5:WRITE"))]
    if stops != ([] if cut else [b"TPMCRB:STOP:WITHHELD", b"POWER:S5:WRITE"]):
        raise ValueError(f"Unexpected end of the TPM session: {stops}")
    if stops and any(line.startswith(b"TPMCRB:") for line in lines[lines.index(stops[0]) + 1:]):
        raise ValueError("The TPM was used after its stop")


def auth_tpm_rests(raw: bytes, cut: bool) -> bool:
    """All cases are there, and `TPM2_Shutdown` followed the last right secret."""
    lines = raw.split(b"\n")[:-1]
    cases, right = (AUTH_TPM_CASES[:2], 1) if cut else (AUTH_TPM_CASES, 7)
    return (all(case in lines for case in (cases if cut else (*cases, *AUTH_BLOCK_CASES)))
            and b"TPMCRB:CLEAR" in lines[lines.index(cases[right]):None if cut else lines.index(cases[-2])])


def check_assist_shutdown(raw: bytes, status: int) -> None:
    """Require every kernel-judged 0xD5 case before LOCK and the broker's end by
    session retirement before cleanup. Never the mask, key or broker PID (C5)."""
    check_keylock_shutdown(raw, status)
    lines = raw.split(b"\n")[:-1]
    expected = (b"WINDOW:MANIFEST:PASS", b"WINDOW:ASSIST:MANIFEST:PASS", *ASSIST_CASES,
                b"SYSTEM:LOCK:LOCKED", b"WINDOW:ASSIST:RETIRE:PASS", b"WINDOW:CLEANUP:PASS")
    if tuple(line for line in lines if line in expected) != expected:
        raise ValueError("Missing, repeated or out-of-order ASSIST evidence")
    init = set(numbers(raw, "WINDOW:INIT_PID"))
    if len(init) != 1:
        raise ValueError("The boot PID order cannot be derived")
    broker = init.pop() + ASSIST_SLOT
    after = lines[lines.index(b"WINDOW:MANIFEST:PASS") + 1:]
    for line in after:
        named = re.fullmatch(rb"[A-Z0-9_:]*PID:([0-9]{20})", line)
        resource = line.split(b":") if line.startswith(b"RES:") else []
        if (named and int(named[1]) == broker
                or len(resource) > 5 and (resource[4] == str(ASSIST_SLOT).encode()
                                          or resource[5] == str(broker).encode())):
            raise ValueError("The ASSIST broker PID reached the serial log")


def validate_build(frozen: str, feature: str = FEATURE, scale: int = 1) -> dict:
    switcher_geometry(scale)
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    expected_feature = FEATURE if scale == 1 else "native-window-session-hidpi-probe"
    if feature in (READONLY_FEATURE, READONLY_MODE_FEATURE):
        if scale != 1:
            raise ValueError("The read-only profile requires the 100% profile")
        loader = "desktop-mode"
    elif feature in ("native-session-route", XHCI_SESSION_FEATURE, KEYLOCK_FEATURE, AUTH_FEATURE, AUTH_TPM_FEATURE,
                     ASSIST_FEATURE, PS2_LATE_FEATURE):
        if scale != 1:
            raise ValueError("This session profile requires 100% scale")
        loader = "desktop-phase-test" if feature == AUTH_TPM_FEATURE else "desktop-mode"
    else:
        if feature != expected_feature:
            raise ValueError("Window feature does not match the requested scale")
        loader = "desktop-mode" if scale == 1 else "desktop-hidpi"
    mismatched = [name for name, expected in (
        ("kernel_feature", feature), ("loader_feature", loader), ("source_sha256", frozen),
        ("source_fingerprint_version", 3)) if manifest.get(name) != expected]
    if mismatched:
        raise ValueError(f"Build the unchanged native window probe ({feature}) first; "
                         f"manifest fields that differ: {', '.join(mismatched)}")
    check_esp(BUILD / "esp", manifest)
    apps = manifest.get("materiaal", {}).get("apps", [])
    expected_apps = (NAMES | {"window-auth"} if feature in (AUTH_FEATURE, AUTH_TPM_FEATURE) else
                     NAMES | {"window-assist"} if feature == ASSIST_FEATURE else NAMES)
    if len(apps) != len(expected_apps) or {a["name"] for a in apps} != expected_apps:
        raise ValueError("Wrong native app set")
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    for app in apps:
        path = private_path(BUILD / "users/materiaal" / (app["name"] + ".elf"), regular=True)
        if app != {"name": app["name"], "sha256": sha256(path), "elf": inspect_user(path)} or path.read_bytes() not in kernel:
            raise ValueError("Native app identity/embedding differs")
    return manifest


# Harness deadlines, not latency budgets. 1800 s is the preregistered bound of
# the 1280x720 route (docs/implementation/NATIVE-CLIPBOARD.md). The 200% route
# renders four times the pixels and needs about 1480 s on fast and about 2150 s
# on slower standard hosted runners (ADR-WINDOW-SCALE2-DEADLINE-20261112).
# Only that complete scale-2 clipboard/workspace gate may use the wider bound;
# every other mode, including scale-2 switcher part gates and the library
# walkthroughs, keeps 1800 s. The runner enforces this itself, so a manual
# invocation cannot widen a part gate that the workflow keeps at 1800 s.
MAX_TIMEOUT_BY_SCALE = {1: 1800, 2: 2700}


def max_harness_timeout(scale: int, clipboard: bool, workspace: bool) -> int:
    """Return the harness deadline bound for one run mode."""
    if scale == 2 and clipboard and workspace:
        return MAX_TIMEOUT_BY_SCALE[2]
    return MAX_TIMEOUT_BY_SCALE[1]


def run(*, timeout: int, bios_rom: Path, vga_rom: Path, smoke: bool = False,
        recovery_handshake: bool = False, clipboard: bool = False, workspace: bool = False,
        switcher: bool = False, scale: int = 1, session_route: bool = False,
        library: bool = False, library_parent: Path | None = None,
        calculator_recall: bool = False, calculator_undo: bool = False,
        calculator_result: bool = False, readonly: bool = False,
        readonly_parent: Path | None = None, readonly_mode: bool = False, av: bool = False,
        xhci_session: bool = False, ps2_late: bool = False, no_input: str | None = None, leaf_loss: bool = False, keylock_shutdown: bool = False,
        auth_shutdown: bool = False, assist_shutdown: bool = False, foreign_disk: str | None = None,
        foreign_marked: bool = False, tpm: Path | None = None, tpm_cut: bool = False) -> dict:
    if ps2_late and (smoke or recovery_handshake or clipboard or workspace or switcher or scale != 1
                     or session_route or library or library_parent is not None or calculator_recall
                     or calculator_undo or calculator_result or readonly or readonly_parent is not None
                     or readonly_mode or av or xhci_session or no_input or leaf_loss or keylock_shutdown
                     or auth_shutdown or assist_shutdown or foreign_disk or foreign_marked or tpm or tpm_cut):
        raise ValueError("--ps2-late is a separate 100% TEST interaction gate")
    if tpm is not None and (not smoke or foreign_disk or keylock_shutdown or auth_shutdown or assist_shutdown):
        raise ValueError("The AUTH_TPM cases are a plain smoke leg")
    if foreign_disk is not None and (not smoke or foreign_disk not in volume_disk.FOREIGN_SIGNATURES
                                     or xhci_session or readonly or library
                                     or keylock_shutdown or auth_shutdown or assist_shutdown):
        raise ValueError("--foreign-disk is a plain smoke leg with a known foreign signature")
    if foreign_marked and foreign_disk is None:
        raise ValueError("--foreign-marked needs --foreign-disk")
    if keylock_shutdown + auth_shutdown + assist_shutdown > 1:
        raise ValueError("Choose exactly one shutdown profile")
    keylock_shutdown = keylock_shutdown or auth_shutdown or assist_shutdown
    limit = max_harness_timeout(scale, clipboard, workspace)
    if not 30 <= timeout <= limit:
        raise ValueError(f"Timeout must be bounded 30..{limit} seconds at scale {scale} for this mode")
    if smoke and recovery_handshake or (clipboard or workspace) and (smoke or recovery_handshake):
        raise ValueError("Clipboard/workspace require the full native gate; choose one diagnostic mode")
    if switcher and (smoke or recovery_handshake or clipboard or workspace) or scale != 1 and not (switcher or workspace):
        raise ValueError("Scale 2 requires the separate switcher or workspace native part gate")
    if session_route and (smoke or recovery_handshake or clipboard or workspace or switcher or library
                          or calculator_recall or calculator_undo or calculator_result):
        raise ValueError("The public session route is separate from the fault/clipboard gate")
    if library and (smoke or recovery_handshake or clipboard or workspace or session_route or switcher
                    or calculator_recall or calculator_undo or calculator_result) or library_parent is not None and not library:
        raise ValueError("Library requires its separate complete walkthrough")
    if calculator_recall and (smoke or recovery_handshake or clipboard or workspace or session_route or library or switcher
                              or calculator_undo or calculator_result):
        raise ValueError("Calculator recall is a separate interaction gate")
    if calculator_undo and (smoke or recovery_handshake or clipboard or workspace or session_route or library or switcher or calculator_recall or calculator_result):
        raise ValueError("Calculator undo is a separate interaction gate")
    if calculator_result and (smoke or recovery_handshake or clipboard or workspace or session_route or library or switcher
                              or calculator_recall or calculator_undo):
        raise ValueError("Calculator result transfer is a separate interaction gate")
    if readonly_mode and not readonly:
        raise ValueError("The client read-only mode runs inside the read-only gate (--readonly)")
    if readonly != (readonly_parent is not None):
        raise ValueError("The read-only gate needs exactly one writable library parent run")
    if readonly and (smoke or recovery_handshake or clipboard or workspace or session_route or switcher or library
                     or calculator_recall or calculator_undo or calculator_result or library_parent is not None or scale != 1):
        raise ValueError("The read-only gate is a separate 100% part gate")
    if keylock_shutdown and (not smoke or xhci_session or leaf_loss or av or scale != 1):
        raise ValueError("Key erasure requires its own 100% smoke profile")
    if xhci_session and (not smoke or scale != 1):
        raise ValueError("The xHCI session boot is a separate 100% smoke part gate (--smoke-only)")
    if no_input and (not xhci_session or av != (no_input == "stopped")):
        raise ValueError("The loss of all input is a case of the xHCI session")
    calculator = calculator_recall or calculator_undo or calculator_result
    width, height, body, calculator_body = profile_geometry(scale)
    switcher_bounds = switcher_geometry(scale)[4]
    feature = (PS2_LATE_FEATURE if ps2_late else AUTH_TPM_FEATURE if tpm else AUTH_FEATURE if auth_shutdown else ASSIST_FEATURE if assist_shutdown else KEYLOCK_FEATURE if keylock_shutdown else XHCI_SESSION_FEATURE if xhci_session else "native-session-route" if session_route else READONLY_MODE_FEATURE if readonly_mode else
               READONLY_FEATURE if readonly else
               "native-window-session-hidpi-probe" if scale == 2 else FEATURE)
    diagnostic = smoke or recovery_handshake or session_route or library or readonly or ps2_late
    private_path(BUILD)
    frozen = source_hash()
    manifest = validate_build(frozen, feature, scale)
    fixture = (generate_fixture(readonly=True, readonly_mode=readonly_mode) if readonly else generate_fixture(library=True) if library else
               None if diagnostic or switcher or calculator else
               generate_fixture(clipboard=clipboard, workspace=workspace, scale=scale))
    parent = (window_library.cold_parent(readonly_parent, source=frozen) if readonly else
              window_library.cold_parent(library_parent, source=frozen, manifest=manifest) if library_parent is not None else None)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    qemu_hash = sha256(qemu)
    code, variables = firmware()
    directory = private_path(BUILD / "run" / ("window-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", directory / "esp")
    check_esp(directory / "esp", manifest)
    for original, name, limit in ((code, "OVMF_CODE.fd", 16 << 20), (variables, "OVMF_VARS.template.fd", 16 << 20),
                                  (variables, "OVMF_VARS.fd", 16 << 20), (bios_rom, "bios-256k.bin", 1 << 20), (vga_rom, "VGA.rom", 1 << 20)):
        info = original.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= limit:
            raise ValueError("Invalid external firmware/ROM")
        publish(directory / name, original.read_bytes())
    if parent is None:
        volume_disk.create_image(directory / "volume.img", foreign_disk or "empty")
        if foreign_marked:
            # A Baryon volume that a foreign tool later stamped: refused like any other (#1623).
            with (directory / "volume.img").open("r+b") as image:
                image.seek(volume_disk.FIRST * volume_disk.SECTOR)
                image.write(volume_disk.format_marker())
    else:
        publish(directory / "volume.img", parent["image"])
    check_image(directory / "volume.img")
    volume_drive = "if=none,id=volume,format=raw,cache=writeback,file=volume.img"
    if foreign_disk in volume_disk.READ_ERROR_SECTORS:
        # #1209 Unreadable: QEMU blkdebug fails every read of this sector with EIO.
        (directory / "read-error.conf").write_text(
            '[inject-error]\nevent = "none"\niotype = "read"\nerrno = "5"\n'
            f'sector = "{volume_disk.READ_ERROR_SECTORS[foreign_disk]}"\n', encoding="ascii")
        volume_drive = ("if=none,id=volume,format=raw,cache=writeback,file.driver=blkdebug,"
                        "file.config=read-error.conf,file.image.driver=file,file.image.filename=volume.img")
    if no_input == "invalid-ivrs":
        # The root names an AMD table, but its body is too short to describe a unit.
        (directory / "ivrs.bin").write_bytes(bytes(1))
    immutable = {p.relative_to(directory).as_posix(): sha256(p) for p in directory.rglob("*")
                 if p.is_file() and p.name not in {"OVMF_VARS.fd", "volume.img"}}
    originals = {str(p): sha256(p) for p in (code, variables, bios_rom, vga_rom)}
    memory = 512 if tpm else 256
    command = [str(qemu), "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", f"{memory}M",
               "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none", "-no-reboot",
               "-device", "VGA,vgamem_mb=16,romfile=VGA.rom", "-qmp", "stdio",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
               "-object", "rng-random,id=rng0,filename=/dev/urandom", "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               "-drive", volume_drive,
               "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
    if ps2_late or no_input == "connect":
        command += ps2_late_devices()
    if av:
        # Opt-in FR-H01/FR-H02 devices at fixed slots 00:09/00:08; the default line is unchanged.
        command += session_av_devices(".")
    if no_input in ("no-iommu", "invalid-ivrs"):
        command += ["-device", f"qemu-xhci,id=xhci,bus=pcie.0,addr={SESSION_XHCI_SLOT:#x}"]
        if no_input == "invalid-ivrs":
            command += ["-acpitable", "sig=IVRS,data=ivrs.bin"]
    if xhci_session and (av or no_input):
        # Like many computers: every key and click must come through USB.
        command[command.index("-machine") + 1] += ",i8042=off"
    if any("intremap=on" in item for item in command) and qemu_accel() == "kvm":
        command[command.index("-machine") + 1] += ",kernel-irqchip=split"
    if tpm is not None:
        command += tpm_args(tpm, directory)
    if parent is not None and (parent["qemu_sha256"] != qemu_hash or parent["command"] != command):
        raise ValueError("Cold library emulator or configuration differs from parent")
    start = time.monotonic()
    deadline = start + timeout
    report = dict(schema_version=1, av_devices=av, passed=False, native_gate=False, smoke_only=diagnostic and not library and not readonly,
                  recovery_handshake_only=recovery_handshake, clipboard_requested=clipboard, clipboard_gate=False, source_sha256=frozen,
                  workspace_requested=workspace, workspace_gate=False,
                  leaf_loss_requested=leaf_loss, leaf_loss_gate=False,
                  document_tools_gate=False, document_menu_gate=False, pointer_leave_gate=False,
                  app_high_contrast_gate=False,
                  keyboard_window_move_gate=False, keyboard_only_task_gate=False,
                  notification_panel_gate=False,
                  window_states_gate=False,
                  source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  source_fingerprint_version=3, kernel_feature=manifest["kernel_feature"], manifest=manifest, command=command,
                  switcher_requested=switcher, switcher_gate=False, scale=scale, viewport=[width, height],
                  session_route_requested=session_route, session_route_gate=False,
                  library_requested=library, library_gate=False, library_cold=parent is not None and not readonly,
                  readonly_requested=readonly, readonly_gate=False, readonly_mode_requested=readonly_mode,
                  library_parent=None if parent is None or readonly else {k: v for k, v in parent.items() if k != "image"},
                  readonly_parent=None if not readonly else {k: v for k, v in parent.items() if k != "image"},
                  native_scale200_gate=False, trusted_lock_gate=False, locked_f7_gate=False,
                  run_directory=report_location(directory), qemu_sha256=qemu_hash, immutable=immutable, phases={})
    if ps2_late:
        report.update(ps2_late_requested=True, ps2_late_gate=False,
                      interaction_scope="TEST late PS/2 recovery with xHCI but no USB endpoints; real keyboard delivery to Calculator and clean exit, no hardware or complete session acceptance.")
    if calculator_recall:
        report.update(calculator_recall_requested=True, calculator_recall_gate=False,
                      interaction_scope="Native calculator recall, unfinished draft restoration, app-body pixel roundtrips and clean exit; not recovery/storage/full window-session acceptance.")
    if calculator_undo:
        report.update(calculator_undo_requested=True, calculator_undo_gate=False,
                      interaction_scope="Native calculator undo/redo, app-body pixel roundtrips and clean exit; not recovery/storage/full window-session acceptance.")
    if calculator_result:
        report.update(calculator_result_requested=True, calculator_result_gate=False,
                      interaction_scope="Native current-result selection by keyboard/mouse and actual clipboard transfer into Material; save ACK and clean exit, not complete recovery/storage/window-session acceptance.")
    publish_json(directory / "result.json", report)
    report["boot_milestone_observations"] = {}
    def observed_serial():
        raw = serial(directory / "serial.txt")
        if ps2_late:
            ps2_late_progress(raw)
        # First-observed host bounds, never invented guest phase durations.
        for label, marker in (
            ("firmware_exit", b"BOOT:EBS_OK\n"),
            ("kernel_entry", b"KERNEL:ENTRY\n"),
            ("kernel_memory_ready", b"KS-03:PASS\n"),
            ("process_manifest_ready", b"WINDOW:MANIFEST:PASS\n"),
            ("required_services_ready", b"WINDOW:INITMASK:00000000000000000031\n"),
            ("material_complete_frame", b"WINDOW:MATERIAL:READY:00000000000000000001\n"),
            ("calculator_complete_frame", b"WINDOW:CALCULATOR:READY:00000000000000000001\n"),
        ):
            if marker in raw and label not in report["boot_milestone_observations"]:
                report["boot_milestone_observations"][label] = {
                    "first_observed_seconds": time.monotonic() - start,
                    "scope": "host monotonic polling bound; not exact guest duration"}
        return raw
    process = control = None
    cpu_before = None
    try:
        with (directory / "stderr.txt").open("xb") as stderr:
            cpu_before = os.times() if os.name == "posix" else None
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = InputTimedQmp(process, deadline)

            implementation = Path(os.readlink(f"/proc/{process.pid}/exe"))
            implementation_hash = sha256(implementation)
            if parent is not None and parent["qemu_implementation_sha256"] != implementation_hash:
                raise ValueError("Cold library QEMU implementation differs from parent")
            report["qemu_implementation"] = {"path": implementation.name, "sha256": implementation_hash}
            if no_input:
                check_lost_input(control, process, directory, no_input, deadline)
                raise InputLost
            captured = {}
            group_generation = [1]

            def comp(raw):
                values = snapshots(raw, "COMPOSITOR")
                return values[-1] if values else {}

            def observe(label, predicate, *, timeout_s=None):
                observation_deadline = deadline if timeout_s is None else min(deadline, time.monotonic() + timeout_s)
                while True:
                    raw = observed_serial()
                    if predicate(raw):
                        return raw
                    if process.poll() is not None or time.monotonic() >= observation_deadline:
                        raise TimeoutError("Native input acknowledgement missing: " + label)
                    time.sleep(0.02)

            def wait(name, predicate, oracle=None, image_check=None, *, material_retired=False):
                while True:
                    raw = observed_serial()
                    state = {role: snapshots(raw, role) for role in ("MATERIAL", "CALCULATOR")}
                    if predicate(raw, state) and not capture_synced(raw, material_retired=material_retired):
                        # A1: a pure, phase-deadline-bounded wait; a timeout fails the phase.
                        if process.poll() is not None or time.monotonic() >= deadline:
                            raise TimeoutError("Native capture sync missing: " + name)
                        time.sleep(0.05)
                        continue
                    if predicate(raw, state):
                        path = private_path(directory / "candidate.ppm", regular=(directory / "candidate.ppm").exists())
                        control.command("screendump", {"filename": path.name})
                        image = private_path(path, regular=True).read_bytes()
                        if ppm(image)[:2] != (width, height):
                            raise ValueError("Wrong actual GOP size")
                        if (oracle is not None and not oracle_matches(image, fixture["frames"][oracle], oracle, scale)) or (image_check is not None and not image_check(image)):
                            if time.monotonic() >= deadline:
                                raise TimeoutError("Native pixels differ from complete host oracle: " + name)
                            time.sleep(0.2)
                            continue
                        final_path = private_path(directory / (name + ".ppm"))
                        publish(final_path, image)
                        captured[name] = image
                        report["phases"][name] = {"seconds": time.monotonic() - start, "state": {r: s[-1] for r, s in state.items() if s}, "frame_sha256": sha256(final_path), "oracle": oracle}
                        if oracle is not None and control.last_input is not None:
                            report["phases"][name]["last_input_to_verified_app_image_s"] = time.monotonic() - control.last_input[0]
                            report["phases"][name]["last_input_kind"] = control.last_input[1]
                            report["phases"][name]["latency_scope"] = "Host/QMP/observation/capture interval from the start of the last injected QMP input (key, pointer or button, including pointer parking) to exact full app-body oracle; not whole-screen/guest/scanout latency or U02 budget acceptance."
                        print("WINDOW phase " + name + " " + str(round(time.monotonic() - start, 2)), flush=True)
                        return state
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("Native phase did not complete: " + name)
                    time.sleep(0.05)

            def key(*keys):
                raw = observed_serial()
                current = comp(raw)
                if current.get("GENERATION") != group_generation[0]:
                    raise ValueError("Keyboard injection lacks a current compositor observation")
                role = "CALCULATOR" if current["FOCUSED"] == 1 else "MATERIAL"
                old_keys = numbers(raw, f"WINDOW:{role}:KEYS")[-1]
                old_acks = numbers(raw, f"WINDOW:{role}:INPUT_ACKS")[-1]
                control.command("send-key", {"keys": [{"type": "qcode", "data": k} for k in keys], "hold-time": 1})
                if keys == ("f6",):
                    # SHELL_READY means the compositor presented all damage, including the
                    # taskbar focus change, so later captures cannot show the old taskbar.
                    observe("F6 focus", lambda raw: comp(raw).get("GENERATION") == group_generation[0] and comp(raw).get("FOCUSED") == 1-current["FOCUSED"] and comp(raw).get("SHELL_READY") == 1)
                elif keys not in (("f10",), ("f12",)):
                    # The compositor consumes Delete itself; the four genuine
                    # modifier edges still reach the focused application.
                    count = 4 if keys == ("ctrl", "shift", "delete") else 2*len(keys)
                    observe("/".join(keys), lambda raw: numbers(raw, f"WINDOW:{role}:KEYS")[-1] >= old_keys+count and numbers(raw, f"WINDOW:{role}:INPUT_ACKS")[-1] >= old_acks+count)

            def shell_key(*keys):
                before = comp(serial(directory / "serial.txt"))
                # Observe the real press before releasing; never retry toggles.
                control.command("input-send-event", {"events": [
                    {"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": k}}}
                    for k in keys]})
                observe("shell press " + "/".join(keys), lambda raw:
                        comp(raw).get("GENERATION") == group_generation[0] and
                        comp(raw).get("INPUT", 0) >= before["INPUT"] + len(keys), timeout_s=30)
                control.command("input-send-event", {"events": [
                    {"type": "key", "data": {"down": False, "key": {"type": "qcode", "data": k}}}
                    for k in reversed(keys)]})
                observe("shell release " + "/".join(keys), lambda raw:
                        comp(raw).get("GENERATION") == group_generation[0] and
                        comp(raw).get("INPUT", 0) >= before["INPUT"] + 2 * len(keys), timeout_s=30)

            def workspace_wait(phase):
                return wait("workspace-" + phase, lambda raw, s: all(s.values()),
                            image_check=lambda image: workspace_matches(
                                image, fixture["frames"]["workspace-" + phase], phase, scale))

            pointer = [0, 0]
            def move(x, y):
                while pointer != [x, y]:
                    changes = [max(-96, min(96, target - current)) for target, current in zip((x, y), pointer)]
                    events = [{"type": "rel", "data": {"axis": axis, "value": delta}} for axis, delta in zip(("x", "y"), changes) if delta]
                    control.command("input-send-event", {"events": events})
                    pointer[:] = [current + delta for current, delta in zip(pointer, changes)]
                    observe("pointer", lambda raw: comp(raw).get("GENERATION") == group_generation[0] and (comp(raw).get("POINTER_X"), comp(raw).get("POINTER_Y")) == tuple(pointer))

            def button(down):
                control.command("input-send-event", {"events": [{"type": "btn", "data": {"down": down, "button": "left"}}]})
                observe("mouse button", lambda raw: comp(raw).get("GENERATION") == group_generation[0] and comp(raw).get("BUTTONS") == int(down))

            def select_title(x, y, index):
                move(x, y); button(True); button(False)
                observe("mouse focus", lambda raw: comp(raw).get("GENERATION") == group_generation[0] and comp(raw).get("FOCUSED") == index)

            initial = None if recovery_handshake or session_route or library or readonly or keylock_shutdown or tpm else wait("boot", lambda raw, s: all(s.values()) and 31 in numbers(raw, "WINDOW:INITMASK"))
            if ps2_late:
                observe("late PS/2 recovered with xHCI", ps2_late_progress)
                key("f6")
                wait("ps2-late-focused", lambda raw, s: all(s.values())
                     and comp(raw).get("FOCUSED") == 1)
                baseline = snapshots(observed_serial(), "CALCULATOR")[-1]
                for chord in (("1",), ("shift", "equal"), ("1",), ("ret",)):
                    key(*chord)
                wait("ps2-late-calculated", lambda raw, s: bool(s["CALCULATOR"])
                     and ps2_late_progress(raw, complete=True)
                     and calculator_recall_matches(s["CALCULATOR"][-1], baseline,
                                                  b"1+1", True, baseline["EVALUATIONS"] + 1,
                                                  2_000_000_000)
                     and comp(raw).get("GENERATION") == 1
                     and comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                key("f10")
            elif library or readonly:
                observe("library app frames", lambda raw:
                    all(snapshots(raw, role) for role in ("MATERIAL", "CALCULATOR"))
                    and comp(raw).get("GENERATION") == 1)
                move(1260, 50)
                window_library.walkthrough(key=key, wait=wait, cold=parent is not None and not readonly, readonly=readonly, readonly_mode=readonly_mode)
                key("f10")
            elif session_route:
                # These are real compositor/input states plus unmasked captured
                # frames. They do not certify a credential/keyring boundary or
                # the existing crash/storage/clipboard gate.
                def shell_page(name, page):
                    return wait(name, lambda raw, state: comp(raw).get("SHELL") == page
                                and comp(raw).get("SHELL_READY") == 1)

                def shell_key(*codes):
                    before = comp(observed_serial())["INPUT"]
                    control.command("send-key", {"keys": [{"type": "qcode", "data": k} for k in codes], "hold-time": 1})
                    observe("shell input ACK", lambda raw: comp(raw).get("INPUT", 0) > before)

                shell_page("lock", 0)
                observe("bounded app input counters", lambda raw: all(numbers(raw, f"WINDOW:{r}:KEYS") for r in ("MATERIAL", "CALCULATOR")))
                before = {r: numbers(observed_serial(), f"WINDOW:{r}:KEYS")[-1]
                          for r in ("MATERIAL", "CALCULATOR")}
                locked = comp(observed_serial())
                shell_key("f7")
                shell_page("lock-after-f7", 0)
                locked_after = observed_serial()
                if any(numbers(locked_after, f"WINDOW:{role}:KEYS")[-1] != count
                       for role, count in before.items()):
                    raise ValueError("Locked F7 leaked to an application")
                if any(comp(locked_after).get(field) != locked.get(field)
                       for field in ("FOCUSED", "MODE")):
                    raise ValueError("Locked F7 changed the covered workspace")
                report["locked_f7_gate"] = True
                shell_key("ret"); shell_page("users", 1)
                shell_key("tab"); shell_key("ret"); shell_page("personal-auth", 2)
                shell_key("ret"); shell_key("tab"); shell_key("ret")
                shell_key("tab"); shell_key("ret")
                shell_page("hardware-unavailable", 2)
                raw = observed_serial()
                after = {r: numbers(raw, f"WINDOW:{r}:KEYS")[-1] for r in before}
                if before != after:
                    raise ValueError("Trusted shell leaked authentication input into an app")
                shell_key("esc"); shell_page("lock-again", 0)
                shell_key("ret"); shell_page("users-again", 1)
                shell_key("ret"); shell_page("guest-auth", 2)
                unlock_started = time.monotonic()
                shell_key("ret"); shell_page("desktop", 4)
                report["guest_to_desktop_observed_s"] = time.monotonic() - unlock_started
                shell_key("f3"); shell_page("search", 5)
                for code in ("r", "e", "k"): shell_key(code)
                shell_key("ret"); shell_page("calculator", 4)
                if comp(observed_serial()).get("FOCUSED") != 1:
                    raise ValueError("Search did not activate the correct native app")
                # U04 keyboard-only task: compute in the app that search launched.
                computed = (snapshots(observed_serial(), "CALCULATOR") or [{}])[-1].get("EVALUATIONS", 0) + 1
                for code in ("7", "slash", "2", "ret"):
                    shell_key(code)
                observe("keyboard-only calculation", lambda raw: (snapshots(raw, "CALCULATOR") or [{}])[-1].get(
                    "EVALUATIONS") == computed and snapshots(raw, "CALCULATOR")[-1].get("ANSWER_LOW") == 3_500_000_000)
                shell_key("compose"); shell_page("session-menu", 7)
                shell_key("tab"); shell_key("tab"); shell_key("ret"); shell_page("settings", 6)
                shell_key("esc"); shell_page("desktop-again", 4)
                shell_key("meta_l", "l"); shell_page("covered", 0)
                shell_key("ret"); shell_page("users-return", 1)
                shell_key("ret"); shell_page("guest-return", 2)
                shell_key("ret"); shell_page("desktop-return", 4)
                shell_key("f3"); shell_page("search-before-attention", 5)
                shell_key("ctrl", "alt", "delete")
                # Well before the idle lock of five minutes, which would hide a chord that does nothing.
                observe("lock by the attention key", lambda raw: comp(raw).get("SHELL") == 0, timeout_s=60)
                shell_page("attention", 0)
                shell_key("ret"); shell_page("users-attention", 1)
                shell_key("ret"); shell_page("guest-attention", 2)
                shell_key("ret"); shell_page("desktop-attention", 4)
                # An app as large as an app can get may draw a sign-in screen. The attention key still
                # locks. Control and Alt can reach the app before Delete makes the chord; nothing after it does.
                def typed(raw): return {r: numbers(raw, f"WINDOW:{r}:KEYS")[-1] for r in before}
                def typed_more(count):
                    return lambda raw: typed(raw) == covered | {"CALCULATOR": covered["CALCULATOR"] + count}
                covered = typed(observed_serial())
                window = captured["desktop-attention"]
                shell_key("meta_l", "f11")
                wait("largest-window", lambda raw, state: comp(raw).get("FOCUSED") == 1, image_check=lambda image: all(
                    crop(image, edge) != crop(window, edge) for edge in ((8, 400, 16, 100), (1256, 400, 16, 100))))
                # Two events for each key: first Super, which the app also gets, and then the digit.
                observe("the app received Super", typed_more(2))
                shell_key("7")
                observe("the largest window has the keyboard", typed_more(4))
                shell_key("ctrl", "alt", "delete")
                observe("lock over the largest window", lambda raw: comp(raw).get("SHELL") == 0, timeout_s=60)
                shell_page("attention-large", 0)
                at_lock = typed(observed_serial())
                if not any(typed_more(4 + chord)(observed_serial()) for chord in range(3)):
                    raise ValueError("The largest window received more of the attention key than Control and Alt")
                shell_key("ret"); shell_page("users-large", 1)
                shell_key("tab"); shell_key("ret"); shell_page("personal-auth-large", 2)
                for code in ("7", "slash", "2"): shell_key(code)
                shell_page("personal-auth-typed", 2)
                if typed(observed_serial()) != at_lock:
                    raise ValueError("The largest window received keys of the sign-in page")
                report["attention_over_largest_window"] = True
                shell_key("esc"); shell_page("lock-large", 0)
                shell_key("ret"); shell_page("users-guest-large", 1)
                shell_key("ret"); shell_page("guest-large", 2)
                shell_key("ret"); shell_page("desktop-large", 4)
                shell_key("compose"); shell_page("shutdown-menu", 7)
                # Its first row locks. The lock page stops the computer without a sign-in.
                shell_key("ret"); shell_page("lock-shutdown", 0)
                for _ in range(2): shell_key("tab")
                control.command("send-key", {"keys": [{"type": "qcode", "data": "ret"}], "hold-time": 1})
                report["blocked_app_keys_before"] = before
                report["blocked_app_keys_after"] = after
            elif recovery_handshake:
                # Exercise the actual busy-RPC cancellation/retire/rebind path
                # before waiting for full app paints. This never certifies
                # pixels, preserved work, persistence or the complete U01 gate.
                before = comp(observe("initial group", lambda raw:
                    31 in numbers(raw, "WINDOW:INITMASK") and
                    comp(raw).get("GENERATION") == 1 and comp(raw).get("COMMITS", 0) > 0))
                control.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
                raw = observe("actual fresh-group rebind", lambda raw:
                    1 in numbers(raw, "WINDOW:RECOVERIES") and
                    numbers(raw, "WINDOW:PRESENTATION_RETIRED") == [1] and
                    numbers(raw, "WINDOW:RESTART_GENERATION") == [2] and
                    comp(raw).get("GENERATION") == 2 and
                    comp(raw).get("PID") != before["PID"])
                if numbers(raw, "WINDOW:FAULT_SLOT") != [4] or numbers(raw, "WINDOW:FAULT_VECTOR") != [6]:
                    raise ValueError("Wrong actual handshake fault")
                report["handshake"] = {"before": before, "after": comp(raw),
                                       "seconds": time.monotonic() - start,
                                       "scope": "actual group rebind only; no full-frame, work, disk or cleanup acceptance"}
                control.command("quit")
            elif tpm is not None:
                observe("AUTH_TPM cases and a TPM at rest", lambda raw:
                        auth_tpm_rests(raw, tpm_cut))
                if tpm_cut:
                    control.command("quit")
                else:
                    # The desktop refuses to stop while the volume is busy; the regular resource
                    # line after the volume's report comes seconds after its mount.
                    observe("a volume at rest", lambda raw:
                            -1 < raw.find(b"WINDOW:VOLUME:FOREIGN:") < raw.rfind(b"\nRES:"))
                    control.command("send-key", {"keys": [{"type": "qcode", "data": "f10"}], "hold-time": 1})
            elif keylock_shutdown:
                raw = observe("window init readiness", lambda raw: 31 in numbers(raw, "WINDOW:INITMASK")
                              and (not auth_shutdown or AUTH_QUERY + b"\n" in raw)
                              and (not assist_shutdown or all(case + b"\n" in raw for case in ASSIST_CASES)))
                if b"SYSTEM:LOCK:LOCKED" in raw or b"POWER:S5:WRITE" in raw:
                    raise ValueError("Key erasure or S5 preceded the shutdown request")
                control.command("send-key", {"keys": [{"type": "qcode", "data": "f10"}], "hold-time": 1})
            elif smoke:
                if foreign_disk:
                    # #1209: the volume serves, saw the signature, and its mount
                    # submitted no write or flush. The kernel keeps requiring that
                    # on every poll, so three more polls must pass before quit;
                    # the image is compared after exit.
                    pass_line = b"WINDOW:FOREIGN:REFUSED:PASS\n"
                    scope_codes = [volume_disk.SCOPE_CODES[foreign_disk]] if foreign_disk in volume_disk.SCOPE_CODES else []
                    raw = observe("foreign refusal", lambda raw: pass_line in raw)
                    if (numbers(raw, "WINDOW:VOLUME:FOREIGN") != [1]
                            or numbers(raw, "WINDOW:VOLUME:HEAD") != [volume_disk.HEAD_CODES[foreign_disk]]
                            or numbers(raw, "WINDOW:VOLUME:SCOPE") != scope_codes
                            or numbers(raw, "WINDOW:BLOCK:WRITES") != [0]
                            or numbers(raw, "WINDOW:BLOCK:FLUSHES") != [0]):
                        raise ValueError("Foreign device report is not a single zero-write refusal")
                    # Snapshots only follow compositor activity and the startup commits
                    # end on their own, so three acknowledged pointer steps force three
                    # more polls (each re-checks zero writes) instead of racing that burst.
                    for _ in range(3):
                        before = comp(raw).get("INPUT", 0)
                        control.command("input-send-event", {"events": [
                            {"type": "rel", "data": {"axis": "x", "value": 1}}]})
                        raw = observe("foreign refusal held",
                                      lambda raw, n=before + 1: comp(raw).get("INPUT", 0) >= n,
                                      timeout_s=30)
                    before_new = snapshots(raw, "MATERIAL")[-1]
                    key("ret")
                    observe("foreign new document refused",
                            lambda raw: snapshots(raw, "MATERIAL")[-1]["ERRORS"] > before_new["ERRORS"],
                            timeout_s=30)
                    report["foreign_disk"] = {"variant": foreign_disk, "marked": foreign_marked, "writes": 0, "flushes": 0,
                                              "head": volume_disk.HEAD_CODES[foreign_disk], "scope": scope_codes}
                if xhci_session:
                    lines = lambda raw: [line for line in raw.split(b"\n")[:-1] if line.startswith((b"USB:", b"PS2:"))]
                    if av:
                        raw = observe("USB keyboard and mouse", lambda raw: raw.count(b"USB:READY\n") == 2)
                        if not {b"USB:STARTED", b"PS2:ABSENT"} <= set(lines(raw)):
                            raise ValueError("USB is not the only input of this session")
                        time.sleep(0.5)  # QEMU gives a device input only after its first poll.
                        def hold(code, down):
                            control.command("input-send-event", {"events": [
                                {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": code}}}]})

                        def app_keys(expected):
                            observe(f"{expected} keys", lambda raw: app_input_progress(raw)["MATERIAL"]["KEYS"] == expected)

                        def settled():
                            """The key counts, when the applications have shown the last one."""
                            before = None
                            while (now := app_input_progress(observed_serial())) != before:
                                before = now
                                time.sleep(0.5)
                            return now

                        def page(expected):
                            observe(f"shell page {expected}", lambda raw: comp(raw).get("SHELL") == expected
                                    and comp(raw).get("SHELL_READY") == 1)

                        keyboards = [0]

                        def new_keyboard():
                            """Pulls the keyboard out, puts a new one in its place and lets it be polled."""
                            removed, ready = (observed_serial().count(line) for line in (b"USB:REMOVED\n", b"USB:READY\n"))
                            control.command("device_del", {"id": f"hid-kbd{'-%d' % keyboards[0] if keyboards[0] else ''}"})
                            observe("unplug", lambda raw: raw.count(b"USB:REMOVED\n") == removed + 1)
                            keyboards[0] += 1
                            control.command("device_add", {"driver": "usb-kbd", "id": f"hid-kbd-{keyboards[0]}",
                                                           "bus": "xhci.0", "port": "1", "usb_version": 1})
                            observe("new keyboard", lambda raw: raw.count(b"USB:READY\n") == ready + 1)
                            time.sleep(0.5)

                        page(4)
                        key("a")
                        # The USB mouse gives the focus to the calculator and back. Only the window in
                        # front gets the keys.
                        for title, index, front, behind in (
                                ((calculator_body[0] + 128, calculator_body[1] - 22), 1, "CALCULATOR", "MATERIAL"),
                                ((body[0] + 272, body[1] - 24), 0, "MATERIAL", "CALCULATOR")):
                            select_title(*title, index)
                            before = settled()
                            key("a")
                            observe("key in front", lambda raw: app_input_progress(raw)[front]["KEYS"] == before[front]["KEYS"] + 2)
                            if settled()[behind]["KEYS"] != before[behind]["KEYS"]:
                                raise ValueError("A window behind got a USB key")
                        keys = settled()["MATERIAL"]["KEYS"]
                        # The application gets the release of a key whose keyboard goes away.
                        hold("b", True); app_keys(keys + 1)
                        new_keyboard(); app_keys(keys + 2)
                        # A key held during the lock ends there, and so does one held at the lock page.
                        hold("shift", True); hold("b", True); app_keys(keys + 4)
                        control.command("send-key", {"keys": [{"type": "qcode", "data": k} for k in ("meta_l", "l")], "hold-time": 1})
                        page(0)
                        # The app may have had the Super key just before the lock, and nothing after it.
                        locked = settled()["MATERIAL"]["KEYS"]
                        if locked - keys not in (4, 5):
                            raise ValueError("The lock did not end the held keys")
                        hold("b", False); hold("shift", False); hold("x", True)
                        new_keyboard()
                        for shown in (1, 2, 4):
                            control.command("send-key", {"keys": [{"type": "qcode", "data": "ret"}], "hold-time": 1})
                            page(shown)
                        if settled()["MATERIAL"]["KEYS"] != locked:
                            raise ValueError("The app got a key of the lock page")
                        keys = locked - 4
                        behind = app_input_progress(observed_serial())["CALCULATOR"]["KEYS"]
                        for code in ("b", "x"):
                            key(code)
                        app_keys(keys + 8)
                        if app_input_progress(observed_serial())["CALCULATOR"]["KEYS"] != behind:
                            raise ValueError("A window behind got a key after the lock")
                        # The input service starts again while a key is down. The new one has no PS/2
                        # either, and gets nothing of the old key.
                        hold("b", True); app_keys(keys + 9)
                        control.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
                        observe_usb_restart(observe)
                        group_generation[0] = 2
                        now = settled()["MATERIAL"]["KEYS"]
                        hold("b", False)
                        key("a")
                        app_keys(now + 2)
                        if any(line.startswith((b"USB:STOPPED", b"USB:REFUSED")) for line in lines(observed_serial())):
                            raise ValueError("USB failed during the session")
                    else:
                        raw = observe("no USB controller", lambda raw: b"USB:UNAVAILABLE:0000000000000001\n" in raw)
                        if b"PS2:ABSENT" in lines(raw):
                            raise ValueError("The session has no input at all")
                    report["xhci_session"] = {"av": av, "scope": (
                        "Keys from a USB keyboard reach an application in a machine without a PS/2 controller"
                        if av else "The session starts without a USB controller")}
                if xhci_session:
                    key("f10")
                else:
                    control.command("quit")
            elif switcher:
                def complete(raw, state):
                    """Require synchronized compositor and app generations."""
                    return (all(state.values()) and all(
                        comp(raw).get(role) == state[role][-1]["GEN"]
                        for role in ("MATERIAL", "CALCULATOR")))

                def progress(raw):
                    """Read app key and input acknowledgement counters."""
                    return {role: {field: numbers(raw, f"WINDOW:{role}:{field}")[-1]
                                   for field in ("KEYS", "INPUT_ACKS")}
                            for role in ("MATERIAL", "CALCULATOR")}

                def edge(physical, down):
                    """Inject an ordered physical key edge."""
                    switcher_key_edge(control, move, lambda: comp(serial(directory / "serial.txt")),
                                      physical, down, scale)

                def shell(physical):
                    """Inject the press and release of a shell-owned key."""
                    edge(physical, True)
                    edge(physical, False)

                def focus_cycle():
                    """Cycle focused apps and observe their input cancellations."""
                    raw = serial(directory / "serial.txt")
                    role = "CALCULATOR" if comp(raw)["FOCUSED"] else "MATERIAL"
                    before = progress(raw)[role]
                    key("f6")
                    observe("previous focus cancellation acknowledged", lambda raw:
                            progress(raw)[role]["KEYS"] == before["KEYS"]
                            and progress(raw)[role]["INPUT_ACKS"] == before["INPUT_ACKS"] + 1,
                            timeout_s=90)

                def open_switcher():
                    """Open Alt-Tab and await stable shell input ownership."""
                    raw = serial(directory / "serial.txt")
                    role = "CALCULATOR" if comp(raw)["FOCUSED"] else "MATERIAL"
                    before = progress(raw)[role]
                    edge("alt", True)
                    observe("Alt delivered before shell ownership", lambda raw:
                            all(progress(raw)[role][field] == count + 1 for field, count in before.items()),
                            timeout_s=90)
                    before = progress(serial(directory / "serial.txt"))
                    shell("tab")
                    observe("switcher opening cancellations", lambda raw:
                            all(progress(raw)[role]["KEYS"] == old["KEYS"]
                                and progress(raw)[role]["INPUT_ACKS"] == old["INPUT_ACKS"] + 1
                                for role, old in before.items()), timeout_s=90)
                    return progress(serial(directory / "serial.txt"))

                def same_models(state, baseline):
                    """Reject modifications to either app model during switching."""
                    fields = {"MATERIAL": ("PID", "DRAFT_BYTES", "DRAFT_SUM", "DIRTY", "SAVE_ACKS"),
                              "CALCULATOR": ("PID", "EXPRESSION_BYTES", "EXPRESSION_SUM",
                                             "EVALUATIONS", "FAILURES", "CARET", "CURRENT",
                                             "HAS_ANSWER", "ANSWER_LOW", "ANSWER_HIGH")}
                    return all(state[role][-1][field] == baseline[role][-1][field]
                               for role, names in fields.items() for field in names)

                move(width - 20, 50 * scale)
                wait("switcher-initial", complete)
                key("ret")
                wait("switcher-editor", lambda raw, s: complete(raw, s) and s["MATERIAL"][-1]["SCREEN"] == 2)
                for char in TEXT.decode():
                    key("spc" if char == " " else char)
                focus_cycle()
                for chord in (("2",), ("shift", "equal"), ("3",), ("ret",)):
                    key(*chord)
                focus_cycle()
                baseline = wait("switcher-work", lambda raw, s: complete(raw, s)
                                and comp(raw).get("SHELL_READY") == 1
                                and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                                and s["MATERIAL"][-1]["DIRTY"] == 1
                                and s["CALCULATOR"][-1]["EVALUATIONS"] == 1
                                and s["CALCULATOR"][-1]["EXPRESSION_SUM"] == volume_disk.fnv(b"2+3")
                                and s["CALCULATOR"][-1]["ANSWER_LOW"] == 5_000_000_000,
                                image_check=consecutive_image_matcher())
                open_switcher()
                shell("esc")
                edge("alt", False)
                wait("switcher-ready", lambda raw, s: complete(raw, s) and same_models(s, baseline),
                     image_check=lambda image: image == captured["switcher-work"])
                fixture = generate_switcher_fixture(directory, captured["switcher-ready"], scale)

                def switcher_wait(name, selected, focused, ledger):
                    """Check model, focus, input counters and full overlay pixels."""
                    return wait(name, lambda raw, s: complete(raw, s)
                                and same_models(s, baseline) and comp(raw).get("FOCUSED") == focused
                                and progress(raw) == ledger,
                                image_check=lambda image: switcher_matches(image, fixture["frames"][selected], scale))

                ledger = open_switcher()
                switcher_wait("switcher-preview", 1, 0, ledger)
                for physical in ("x", "f6", "delete"):
                    shell(physical)
                switcher_wait("switcher-key-isolated", 1, 0, ledger)
                shell("tab")
                switcher_wait("switcher-cycle", 0, 0, ledger)
                shell("left")
                switcher_wait("switcher-reverse", 1, 0, ledger)
                shell("esc")
                edge("alt", False)
                wait("switcher-cancelled", lambda raw, s: same_models(s, baseline) and progress(raw) == ledger,
                     image_check=lambda image: image == captured["switcher-ready"])
                ledger = open_switcher()
                switcher_wait("switcher-commit-preview", 1, 0, ledger)
                edge("alt", False)
                ledger["MATERIAL"]["INPUT_ACKS"] += 1
                wait("switcher-committed", lambda raw, s: complete(raw, s) and same_models(s, baseline)
                     and comp(raw).get("FOCUSED") == 1 and progress(raw) == ledger)
                ledger = open_switcher()
                switcher_wait("switcher-mouse-preview", 0, 1, ledger)
                x, y, _, _ = switcher_bounds
                move(x + 32 * scale, y + 64 * scale)
                button(True)
                move(body[0] + 8 * scale, body[1] + 8 * scale)
                button(False)
                move(width - 20, 50 * scale)
                edge("alt", False)
                ledger["CALCULATOR"]["INPUT_ACKS"] += 1
                wait("switcher-mouse-committed", lambda raw, s: complete(raw, s) and same_models(s, baseline)
                     and comp(raw).get("FOCUSED") == 0 and progress(raw) == ledger,
                     image_check=lambda image: image == captured["switcher-ready"])
                ledger = open_switcher()
                switcher_wait("switcher-outside-preview", 1, 0, ledger)
                move(calculator_body[0] + calculator_body[2] - 4,
                     calculator_body[1] + calculator_body[3] - 4)
                button(True)
                button(False)
                move(width - 20, 50 * scale)
                edge("alt", False)
                wait("switcher-outside-cancelled", lambda raw, s: complete(raw, s)
                     and same_models(s, baseline) and comp(raw).get("FOCUSED") == 0 and progress(raw) == ledger,
                     image_check=lambda image: image == captured["switcher-ready"])
                key("z")
                ledger["MATERIAL"]["KEYS"] += 2
                ledger["MATERIAL"]["INPUT_ACKS"] += 2
                wait("switcher-real-input-restored", lambda raw, s: complete(raw, s) and progress(raw) == ledger
                     and s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(TEXT + b"z")
                     and s["MATERIAL"][-1]["DRAFT_BYTES"] == len(TEXT) + 1
                     and s["CALCULATOR"][-1]["EXPRESSION_SUM"] == volume_disk.fnv(b"2+3"))
                report["switcher_scope"] = "Live app previews, deferred focus, key/mouse isolation, cancel/commit and resumed real input; not the complete window-session/recovery/storage gate."
                key("ctrl", "s")
                wait("switcher-saved-for-cleanup", lambda raw, s: complete(raw, s)
                     and s["MATERIAL"][-1]["DIRTY"] == 0
                     and s["MATERIAL"][-1]["SAVE_ACKS"] == baseline["MATERIAL"][-1]["SAVE_ACKS"] + 1
                     and s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(TEXT + b"z"))
                key("f10")
            elif calculator_recall:
                move(1260, 50)
                key("f6")
                wait("recall-focused", lambda raw, s: s["CALCULATOR"] and
                     s["MATERIAL"] and s["MATERIAL"][-1]["GEN"] > initial["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("FOCUSED") == 1 and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                baseline = snapshots(serial(directory / "serial.txt"), "CALCULATOR")[-1]

                def recall_wait(name, expression, current, evaluations, answer, same_as=None):
                    state = wait(name, lambda raw, s: s["CALCULATOR"] and
                                 calculator_recall_matches(s["CALCULATOR"][-1], baseline,
                                                           expression, current, evaluations, answer) and
                                 comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                    if name != "recall-first" and changed_outside(captured["recall-first"], captured[name], CALCULATOR_BODY):
                        raise ValueError("Recall paint escaped the calculator body")
                    if same_as is not None and crop(captured[name], CALCULATOR_BODY) != crop(captured[same_as], CALCULATOR_BODY):
                        raise ValueError("Complete recall/draft app pixels differ on roundtrip")
                    return state

                for chord in (("2",), ("shift", "equal"), ("3",), ("ret",)):
                    key(*chord)
                recall_wait("recall-first", b"2+3", True, 1, 5_000_000_000)
                for chord in (("esc",), ("4",), ("shift", "8"), ("5",), ("ret",)):
                    key(*chord)
                recall_wait("recall-second", b"4*5", True, 2, 20_000_000_000)
                for chord in (("esc",), ("9",), ("slash",), ("2",)):
                    key(*chord)
                recall_wait("recall-draft", b"9/2", False, 2, 20_000_000_000)
                for name, chord, expression, same_as in (
                    ("recall-latest", ("up",), b"4*5", None),
                    ("recall-oldest", ("up",), b"2+3", None),
                    ("recall-next", ("down",), b"4*5", "recall-latest"),
                    ("recall-own-draft", ("down",), b"9/2", "recall-draft"),
                ):
                    key(*chord)
                    recall_wait(name, expression, False, 2, 20_000_000_000, same_as)
                    if crop(captured[name], CALCULATOR_BODY) == crop(captured["recall-second"], CALCULATOR_BODY):
                        raise ValueError("Recall did not repaint formula/stale result")
                key("up")
                recall_wait("recall-edit-source", b"4*5", False, 2, 20_000_000_000, "recall-latest")
                key("backspace"); key("6")
                recall_wait("recall-edited", b"4*6", False, 2, 20_000_000_000)
                key("up")
                recall_wait("recall-after-edit", b"4*5", False, 2, 20_000_000_000, "recall-latest")
                key("down")
                recall_wait("recall-edited-draft", b"4*6", False, 2, 20_000_000_000, "recall-edited")
                key("ret")
                recall_wait("recall-explicit-evaluation", b"4*6", True, 3, 24_000_000_000)
                key("f10")
            elif calculator_undo:
                move(1260, 50)
                key("f6")
                # Like the recall gate: wait for Material's late focus-lost frame,
                # or later changed_outside checks may see that repaint.
                wait("undo-focused", lambda raw, s: s["CALCULATOR"] and
                     s["MATERIAL"] and s["MATERIAL"][-1]["GEN"] > initial["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("FOCUSED") == 1 and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                for chord in (("2",), ("shift", "equal"), ("3",), ("ret",)):
                    key(*chord)
                calculated = wait("undo-calculated", lambda raw, s: s["CALCULATOR"] and
                                  s["CALCULATOR"][-1]["CURRENT"] == 1 and
                                  s["CALCULATOR"][-1]["EVALUATIONS"] == 1 and
                                  comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                baseline = calculated["CALCULATOR"][-1]
                if not calculator_undo_matches(baseline, baseline, b"2+3", True, 1):
                    raise ValueError("Calculator baseline differs from actual typed 2+3")
                for name, chord, expression, same_as in (
                    ("undo-deleted", ("backspace",), b"2+", None),
                    ("undo-restored", ("ctrl", "z"), b"2+3", None),
                    ("undo-redone", ("ctrl", "y"), b"2+", "undo-deleted"),
                    ("undo-restored-again", ("ctrl", "z"), b"2+3", "undo-restored"),
                    ("undo-shift-redone", ("ctrl", "shift", "z"), b"2+", "undo-deleted"),
                    ("undo-final-restored", ("ctrl", "z"), b"2+3", "undo-restored"),
                ):
                    key(*chord)
                    wait(name, lambda raw, s: s["CALCULATOR"] and
                         calculator_undo_matches(s["CALCULATOR"][-1], baseline, expression, False, 1) and
                         comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                    image = captured[name]
                    if changed_outside(captured["undo-calculated"], image, CALCULATOR_BODY):
                        raise ValueError("Undo paint escaped the calculator body")
                    if crop(image, CALCULATOR_BODY) == crop(captured["undo-calculated"], CALCULATOR_BODY):
                        raise ValueError("Undo did not repaint formula/stale result")
                    if same_as is not None and crop(image, CALCULATOR_BODY) != crop(captured[same_as], CALCULATOR_BODY):
                        raise ValueError("Complete undo/redo app pixels differ on roundtrip")
                key("ret")
                wait("undo-explicit-evaluation", lambda raw, s: s["CALCULATOR"] and
                     calculator_undo_matches(s["CALCULATOR"][-1], baseline, b"2+3", True, 2) and
                     comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                # The memory: 5 is stored, the panel opens, and the value comes back at the caret.
                for name, chord, expression, current in (
                    ("memory-stored", ("ctrl", "m"), b"2+3", True),
                    ("memory-open", ("m",), b"2+3", True),
                    ("memory-recalled", ("ret",), b"2+35", False),
                ):
                    before = captured[next(reversed(captured))]
                    shown = snapshots(serial(directory / "serial.txt"), "CALCULATOR")[-1]["GEN"]
                    key(*chord)
                    wait(name, lambda raw, s: s["CALCULATOR"] and s["CALCULATOR"][-1]["GEN"] > shown and
                         calculator_undo_matches(s["CALCULATOR"][-1], baseline, expression, current, 2) and
                         comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"],
                         image_check=lambda image: crop(image, CALCULATOR_BODY) != crop(before, CALCULATOR_BODY))
                    if changed_outside(before, captured[name], CALCULATOR_BODY):
                        raise ValueError("Calculator memory painted outside the calculator body")
                key("f10")
            elif calculator_result:
                move(1260, 50)
                key("f6")
                wait("result-focused", lambda raw, s: all(s.values()) and
                     s["MATERIAL"][-1]["GEN"] > initial["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("FOCUSED") == 1 and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"] and
                     comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                baseline = snapshots(serial(directory / "serial.txt"), "CALCULATOR")[-1]

                def result_wait(name, expression, evaluations, answer, after=None):
                    return wait(name, lambda raw, s: s["CALCULATOR"] and
                                calculator_result_matches(s["CALCULATOR"][-1], baseline,
                                                          expression, evaluations, answer) and
                                (after is None or s["CALCULATOR"][-1]["GEN"] > after) and
                                comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])

                for chord in (("7",), ("slash",), ("2",), ("ret",)):
                    key(*chord)
                calculated = result_wait("result-calculated", b"7/2", 1, 3_500_000_000)
                key("ctrl", "r")
                selected = result_wait("result-key-selected", b"7/2", 1, 3_500_000_000,
                                       calculated["CALCULATOR"][-1]["GEN"])
                if crop(captured["result-key-selected"], CALCULATOR_BODY) == crop(captured["result-calculated"], CALCULATOR_BODY):
                    raise ValueError("Result selection has no native visual feedback")
                key("ctrl", "c")
                result_wait("result-key-copied", b"7/2", 1, 3_500_000_000,
                            selected["CALCULATOR"][-1]["GEN"])
                key("f6"); key("ret")
                wait("result-editor", lambda raw, s: s["MATERIAL"] and
                     s["MATERIAL"][-1]["SCREEN"] == 2 and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"])
                key("ctrl", "v")
                wait("result-pasted", lambda raw, s: s["MATERIAL"] and
                     s["MATERIAL"][-1]["DRAFT_BYTES"] == 3 and
                     s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"3,5") and
                     s["MATERIAL"][-1]["DIRTY"] == 1 and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"])
                key("f6"); key("ctrl", "a")
                for chord in (("1",), ("slash",), ("3",), ("ret",)):
                    key(*chord)
                rounded = result_wait("result-rounded", b"1/3", 2, 333_333_333)
                move(1100, 230); button(True); button(False); move(1260, 50)
                clicked = result_wait("result-mouse-selected", b"1/3", 2, 333_333_333,
                                      rounded["CALCULATOR"][-1]["GEN"])
                if crop(captured["result-mouse-selected"], CALCULATOR_BODY) == crop(captured["result-rounded"], CALCULATOR_BODY):
                    raise ValueError("Mouse result selection has no native visual feedback")
                key("ctrl", "c")
                result_wait("result-mouse-copied", b"1/3", 2, 333_333_333,
                            clicked["CALCULATOR"][-1]["GEN"])
                key("f6"); key("ctrl", "a"); key("ctrl", "v")
                pasted = wait("result-rounded-pasted", lambda raw, s: s["MATERIAL"] and
                              s["MATERIAL"][-1]["DRAFT_BYTES"] == 11 and
                              s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"0,333333333") and
                              s["MATERIAL"][-1]["DIRTY"] == 1 and
                              comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"])
                key("ctrl", "s")
                wait("result-saved-for-cleanup", lambda raw, s: s["MATERIAL"] and
                     s["MATERIAL"][-1]["SAVE_ACKS"] == pasted["MATERIAL"][-1]["SAVE_ACKS"] + 1 and
                     s["MATERIAL"][-1]["DIRTY"] == 0 and
                     s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"0,333333333") and
                     # The acknowledged save must carry the transferred bytes too.
                     s["MATERIAL"][-1]["SAVED_BYTES"] == 11 and
                     s["MATERIAL"][-1]["SAVED_SUM"] == volume_disk.fnv(b"0,333333333") and
                     comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"])
                key("f10")
            else:
                move(width - 20, 50 * scale)
                initial = wait("initial", lambda raw, s: all(s.values()), "initial")
                initial_comp = comp(observed_serial())
                if any(initial[r][-1]["PROBES"] != 3 for r in initial):
                    raise ValueError("Missing initial real CPL3 isolation refusals")
                if workspace:
                    before_keys = {r: numbers(serial(directory / "serial.txt"), f"WINDOW:{r}:KEYS")[-1] for r in initial}
                    shell_key("f7")
                    workspace_wait("focus-material")
                    after = serial(directory / "serial.txt")
                    if any(numbers(after, f"WINDOW:{r}:KEYS")[-1] != before_keys[r] for r in initial):
                        raise ValueError("Shell F7 leaked to an application")
                    key("f6")
                    workspace_wait("focus-calculator")
                    shell_key("f7")
                    workspace_wait("work")
                    shell_key("ctrl", "k")
                    for char in "finder":
                        shell_key(char)
                    workspace_wait("search")
                    shell_key("ret")
                    # F6 moved focus away; since #541 Material keeps its normal status
                    # (no input-lost banner) once its latest generation is presented.
                    wait("workspace-selected", lambda raw, s: comp(raw).get("FOCUSED") == 0 and
                         s["MATERIAL"] and comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"],
                         image_check=lambda image: material_matches(image, fixture["frames"]["initial-focus-lost"], body)
                         and workspace_matches(image, fixture["frames"]["workspace-selected"], "selected", scale))
                # Extra shell tasks deliberately change calculator focus/caret.
                # Start the unmodified whole-exterior app-isolation comparison
                # only after those tasks and their complete chrome repaint.
                paint_baseline = "workspace-selected" if workspace else "initial"
                report["paint_isolation_baseline"] = paint_baseline
                key("ret")
                wait("editor", lambda raw, s: s["MATERIAL"] and s["MATERIAL"][-1]["SCREEN"] == 2, "editor")
                for char in TEXT.decode():
                    key("spc" if char == " " else char)
                dirty = wait("dirty", lambda raw, s: s["MATERIAL"] and s["MATERIAL"][-1]["DIRTY"] == 1 and s["MATERIAL"][-1]["DRAFT_BYTES"] == len(TEXT) and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM, "dirty")
                # Exact app bounds, without pixel masks: typing may only change
                # Material's assigned body, never the other app or system chrome.
                for phase in ("editor", "dirty"):
                    if changed_outside(captured[paint_baseline], captured[phase], body):
                        raise ValueError("App paint escaped its assigned body")
                key("f4")
                wait("read-tool", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                     and s["MATERIAL"][-1]["DIRTY"] == 1, "read-tool")
                for physical in ("x", "delete", "backspace"):
                    key(physical)
                wait("read-tool-blocked", lambda raw, s: s["MATERIAL"][-1]["DRAFT_BYTES"] == len(TEXT)
                     and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                     and s["MATERIAL"][-1]["SAVE_ACKS"] == dirty["MATERIAL"][-1]["SAVE_ACKS"], "read-tool-blocked")
                key("f4")
                wait("write-tool-restored", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "write-tool-restored")
                for phase in ("read-tool", "read-tool-blocked", "write-tool-restored"):
                    if changed_outside(captured["dirty"], captured[phase], body):
                        raise ValueError("Document tool changed pixels outside its assigned body")
                key("shift", "f10"); key("x")
                wait("document-menu", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "document-menu")
                key("down")
                wait("document-menu-next", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "document-menu-next")
                key("ret")
                wait("document-menu-read", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "document-menu-read")
                for physical in ("x", "delete", "backspace"):
                    key(physical)
                wait("document-menu-blocked", lambda raw, s: s["MATERIAL"][-1]["DRAFT_BYTES"] == len(TEXT)
                     and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                     and s["MATERIAL"][-1]["SAVE_ACKS"] == dirty["MATERIAL"][-1]["SAVE_ACKS"],
                     "document-menu-blocked")
                key("shift", "f10"); key("esc")
                wait("document-menu-cancelled", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "document-menu-cancelled")
                key("f4")
                wait("document-menu-write", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                     "document-menu-write")
                for phase in ("document-menu", "document-menu-next", "document-menu-read",
                              "document-menu-blocked", "document-menu-cancelled", "document-menu-write"):
                    if changed_outside(captured["dirty"], captured[phase], body):
                        raise ValueError("Document menu changed pixels outside its assigned body")
                if clipboard:
                    key("ctrl", "a"); key("ctrl", "c")
                    wait("clipboard-copied", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM, "clipboard-copied")
                    key("f6"); key("ctrl", "v")
                    wait("clipboard-rejected", lambda raw, s: s["CALCULATOR"][-1]["EXPRESSION_BYTES"] == 0 and s["CALCULATOR"][-1]["EVALUATIONS"] == 0, "clipboard-unsupported")
                    key("f6"); key("3"); key("ctrl", "a"); key("ctrl", "c")
                    wait("clipboard-numeric", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"3"), "clipboard-numeric")
                    if workspace:
                        before_panel_input = app_input_progress(serial(directory / "serial.txt"))
                        shell_key("alt", "n")
                        observe("notification Resync acknowledgements", lambda raw:
                                notification_resync_matches(before_panel_input, app_input_progress(raw), key_open=True)
                                and snapshots(raw, "CALCULATOR")[-1]["ACTIVE"] == 0)
                        workspace_wait("notice-copied")
                        panel_raw = serial(directory / "serial.txt")
                        panel_input = app_input_progress(panel_raw)
                        panel_state = {role: {field: snapshots(panel_raw, role)[-1][field]
                                              for field in fields} for role, fields in (
                            ("MATERIAL", ("DRAFT_BYTES", "DRAFT_SUM", "DIRTY", "SAVE_ACKS")),
                            ("CALCULATOR", ("EXPRESSION_BYTES", "EXPRESSION_SUM", "EVALUATIONS",
                                            "FAILURES", "CARET", "ACTIVE")))}
                        move(*notification_overlap_point(scale))
                        button(True); button(False); move(width - 20, 50 * scale)
                        wait("workspace-notice-mouse-isolated", lambda raw, s: comp(raw).get("FOCUSED") == 0
                             and app_input_progress(raw) == panel_input
                             and all(s[role][-1][field] == value for role, fields in panel_state.items()
                                     for field, value in fields.items()),
                             image_check=lambda image: workspace_matches(
                                 image, fixture["frames"]["workspace-notice-copied"], "notice-copied", scale))
                        panel_keys = {role: numbers(serial(directory / "serial.txt"), f"WINDOW:{role}:KEYS")[-1]
                                      for role in ("MATERIAL", "CALCULATOR")}
                        shell_key("x"); shell_key("f6"); shell_key("ctrl", "shift", "delete")
                        shell_key("delete")
                        workspace_wait("notice-dismissed")
                        shell_key("ret")
                        if any(numbers(serial(directory / "serial.txt"), f"WINDOW:{role}:KEYS")[-1] != count
                               for role, count in panel_keys.items()):
                            raise ValueError("Notification panel leaked a key gesture into an app")
                        if app_input_progress(serial(directory / "serial.txt")) != panel_input:
                            raise ValueError("Notification panel forwarded input to an underlying app")
                        move(302 * scale, 2 * scale)
                        button(True); button(False); move(width - 20, 50 * scale)
                        observe("empty notification Resync acknowledgements", lambda raw:
                                notification_resync_matches(panel_input, app_input_progress(raw)))
                        panel_input = app_input_progress(serial(directory / "serial.txt"))
                        workspace_wait("notice-empty-mouse")
                        close_x = width - 72 * scale + 2 * scale
                        move(close_x, 70 * scale)
                        button(True); button(False); move(width - 20, 50 * scale)
                        wait("workspace-notice-closed", lambda raw, s: comp(raw).get("FOCUSED") == 0,
                             image_check=lambda image: notification_closed_matches(
                                 image, fixture["frames"]["workspace-notice-closed"],
                                 captured["clipboard-numeric"], scale))
                    # The menu covers the desktop and starts the other app: copied
                    # text must outlast it (#1687).
                    shell_key("meta_l", "a")
                    observe("menu", lambda raw: comp(raw).get("SHELL") == 15)
                    if workspace:
                        observe("menu Resync acknowledgements", lambda raw:
                                notification_resync_matches(panel_input, app_input_progress(raw), key_open=True))
                        panel_input = app_input_progress(serial(directory / "serial.txt"))
                    shell_key("down"); shell_key("ret")
                    observe("calculator from the menu", lambda raw: comp(raw).get("SHELL") == 4
                            and comp(raw).get("FOCUSED") == 1 and comp(raw).get("SHELL_READY") == 1)
                    key("ctrl", "v")
                    wait("clipboard-pasted", lambda raw, s: s["CALCULATOR"][-1]["EXPRESSION_BYTES"] == 1 and s["CALCULATOR"][-1]["EXPRESSION_SUM"] == volume_disk.fnv(b"3") and s["CALCULATOR"][-1]["EVALUATIONS"] == 0, "clipboard-pasted")
                    if workspace:
                        expected_input = {role: dict(progress) for role, progress in panel_input.items()}
                        expected_input["MATERIAL"]["INPUT_ACKS"] += 1  # FocusLost.
                        expected_input["CALCULATOR"]["KEYS"] += 4
                        # Ctrl+V edges, and one more without a key when the menu closes.
                        expected_input["CALCULATOR"]["INPUT_ACKS"] += 5
                        observe("post-panel focus cancellation", lambda raw: all(
                            count["INPUT_ACKS"] >= expected_input[role]["INPUT_ACKS"]
                            for role, count in app_input_progress(raw).items()))
                        if app_input_progress(serial(directory / "serial.txt")) != expected_input:
                            raise ValueError("Notification panel forwarded unexpected input to an app")
                    key("shift", "equal"); key("4"); key("ctrl", "a"); key("ctrl", "c")
                    wait("clipboard-calculator-copied", lambda raw, s: s["CALCULATOR"][-1]["EXPRESSION_SUM"] == volume_disk.fnv(b"3+4"), "clipboard-calculator-copied")
                    key("ctrl", "a"); key("backspace")
                    key("f6"); key("ctrl", "v")
                    wait("clipboard-back", lambda raw, s: s["MATERIAL"][-1]["DRAFT_BYTES"] == 3 and s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"3+4"), "clipboard-back")
                    key("ctrl", "shift", "delete"); key("ctrl", "v")
                    wait("clipboard-empty", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == volume_disk.fnv(b"3+4"), "clipboard-empty")
                    # Populate again before the genuine fault, then restore the
                    # original workload; recovery must clear even this text.
                    key("ctrl", "a"); key("ctrl", "c"); key("ctrl", "a")
                    for char in TEXT.decode():
                        key("spc" if char == " " else char)
                    wait("clipboard-reset", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM, "dirty")
                key("f6")
                for keys in (("2",), ("shift", "equal"), ("3",), ("ret",)):
                    key(*keys)
                calculated = wait("calculated", lambda raw, s: s["CALCULATOR"] and s["CALCULATOR"][-1].get("HAS_ANSWER") == 1 and s["CALCULATOR"][-1].get("ANSWER_LOW") == 5_000_000_000 and s["CALCULATOR"][-1].get("ANSWER_HIGH") == 0)
                calc = calculated["CALCULATOR"][-1]
                if any(calc[field] != value for field,value in {"EXPRESSION_BYTES":3,"EXPRESSION_SUM":volume_disk.fnv(b"2+3"),"EVALUATIONS":1,"CURRENT":1,"CARET":3,"FAILURES":0}.items()):
                    raise ValueError("Actual calculator model differs from typed 2+3")
                # Cursor slice 6: the focused calculator asks for `text` (1) over
                # its expression field (32x24 logical in from its body); the
                # compositor draws it there and `default` (0) once the pointer leaves.
                move(calculator_body[0] + 40 * scale, calculator_body[1] + 30 * scale)
                observe("text pointer over the expression", lambda raw: comp(raw).get("POINTER_ROLE") == 1)
                move(width - 20, 50 * scale)
                observe("default pointer outside the calculator", lambda raw: comp(raw).get("POINTER_ROLE") == 0)
                grab = (calculator_body[0] + 128 * scale, calculator_body[1] - 22 * scale)
                move(*grab); button(True); move(grab[0] - 160 * scale, grab[1] - 18 * scale)
                observe("closed hand while the window moves", lambda raw: comp(raw).get("POINTER_ROLE") == 20)
                button(False)
                moved_body = (calculator_body[0] - 160 * scale, calculator_body[1] - 18 * scale,
                              calculator_body[2], calculator_body[3])
                wait("moved", lambda raw, s: comp(raw).get("MOVES", 0) > 0,
                     image_check=lambda raw: crop(captured["calculated"], calculator_body) == crop(raw, moved_body))
                if workspace:
                    shell_key("f8")
                    wait("workspace-arranged", lambda raw, s: comp(raw).get("FOCUSED") == 1,
                         image_check=lambda raw: crop(captured["calculated"], calculator_body) == crop(raw, calculator_body))
                key("f6")
                key("f12")
                recovered = wait("recovered", lambda raw, s: 1 in numbers(raw, "WINDOW:RECOVERIES") and all(s.values()) and all(s[r][-1]["SERVICE_GENERATION"] == 2 and s[r][-1]["PROBES"] == 10 for r in s) and comp(raw).get("GENERATION") == 2 and comp(raw).get("MATERIAL") == s["MATERIAL"][-1]["GEN"] and comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"])
                recovered_comp = comp(observed_serial())
                if recovered_comp["PID"] == initial_comp["PID"]:
                    raise ValueError("Recovery reused the compositor process")
                for field in ("PID", "DRAFT_BYTES", "DRAFT_SUM", "DIRTY", "SAVE_ACKS", "OBJECT"):
                    if recovered["MATERIAL"][-1][field] != dirty["MATERIAL"][-1][field]:
                        raise ValueError("Recovery changed actual unsaved work: " + field)
                for field in ("PID", "EXPRESSION_BYTES", "EXPRESSION_SUM", "ANSWER_LOW", "ANSWER_HIGH", "HAS_ANSWER", "EVALUATIONS", "CARET", "CURRENT", "FAILURES"):
                    if recovered["CALCULATOR"][-1][field] != calculated["CALCULATOR"][-1][field]:
                        raise ValueError("Recovery changed actual calculation: " + field)
                for role in recovered:
                    if any(recovered[role][-1][f] <= initial[role][-1][f] for f in ("SURFACE_EPOCH", "INPUT_EPOCH")):
                        raise ValueError("Recovery reused presentation epoch")
                    previous = dirty if role == "MATERIAL" else calculated
                    if recovered[role][-1]["FRAMES"] <= previous[role][-1]["FRAMES"]:
                        raise ValueError("Recovery did not complete a new app frame")
                group_generation[0] = 2
                pointer[:] = [0, 0]
                move(width - 20, 50 * scale)
                wait("rebound-editor", lambda raw, s: s["MATERIAL"][-1]["SERVICE_GENERATION"] == 2, "dirty-rebound")
                select_title(*grab, 1)
                move(width - 20, 50 * scale)
                key("ret")
                wait("calculator-restored", lambda raw, s: s["CALCULATOR"][-1]["EVALUATIONS"] == calculated["CALCULATOR"][-1]["EVALUATIONS"]+1 and s["CALCULATOR"][-1]["ANSWER_LOW"] == 5_000_000_000 and comp(raw).get("CALCULATOR") == s["CALCULATOR"][-1]["GEN"],
                     image_check=lambda raw: crop(captured["calculated"], calculator_body) == crop(raw, calculator_body))
                select_title(body[0] + 272 * scale, body[1] - 24 * scale, 0)
                move(width - 20, 50 * scale)
                key("right")
                wait("restored-editor", lambda raw, s: s["MATERIAL"][-1]["SERVICE_GENERATION"] == 2, "dirty-recovered")
                if clipboard:
                    key("ctrl", "v")
                    wait("clipboard-recovered-empty", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM, "clipboard-recovered-empty")
                key("ctrl", "s")
                wait("saved", lambda raw, s: s["MATERIAL"] and s["MATERIAL"][-1]["SAVE_ACKS"] == 1 and s["MATERIAL"][-1]["DIRTY"] == 0, "saved")
                key("esc")
                wait("list", lambda raw, s: s["MATERIAL"] and s["MATERIAL"][-1]["SCREEN"] == 1, "list")
                key("ctrl", "f"); key("ret")
                wait("reopened", lambda raw, s: s["MATERIAL"] and s["MATERIAL"][-1]["SCREEN"] == 2 and s["MATERIAL"][-1]["DIRTY"] == 0 and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM, "reopened")
                if workspace:
                    shell_key("alt", "spc")
                    workspace_wait("window-menu")
                    shell_key("down")
                    workspace_wait("window-menu-next")
                    shell_key("esc")
                    # The trusted title affordance hides the window, not its
                    # process, document owner, surface geometry or revision.
                    move(body[0] + body[2] - 104 * scale, body[1] - 26 * scale)
                    button(True); button(False); move(width - 20, 50 * scale)
                    workspace_wait("window-minimized")
                    shell_key("alt", "f9")
                    workspace_wait("window-empty")
                    hidden_keys = {role: numbers(serial(directory / "serial.txt"), f"WINDOW:{role}:KEYS")[-1]
                                   for role in ("MATERIAL", "CALCULATOR")}
                    shell_key("x")
                    after = serial(directory / "serial.txt")
                    if any(numbers(after, f"WINDOW:{role}:KEYS")[-1] != count
                           for role, count in hidden_keys.items()):
                        raise ValueError("A minimized app received keyboard input")
                    # Horizon Orbit places Files immediately after Desktop at either scale.
                    move(316 * scale, height - 19 * scale)
                    button(True); button(False); move(width - 20, 50 * scale)
                    wait("window-restored", lambda raw, s: comp(raw).get("FOCUSED") == 0
                         and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                         and s["MATERIAL"][-1]["SAVE_ACKS"] == 1
                         and s["MATERIAL"][-1]["DIRTY"] == 0,
                         "reopened-window-restored",
                         image_check=lambda image: restored_window_matches(image, fixture["frames"], scale))
                    def move_wait(phase):
                        return wait("workspace-" + phase, lambda raw, s:
                                    comp(raw).get("FOCUSED") == 0
                                    and s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                                    and s["MATERIAL"][-1]["SAVE_ACKS"] == 1
                                    and s["MATERIAL"][-1]["DIRTY"] == 0,
                                    image_check=lambda image: window_move_matches(
                                        image, fixture["frames"]["workspace-" + phase],
                                        fixture["frames"]["reopened-window-restored"], phase, scale))
                    before_move = comp(serial(directory / "serial.txt"))["MOVES"]
                    before_move_input = app_input_progress(serial(directory / "serial.txt"))
                    shell_key("alt", "f7")
                    # The app may read the Alt press only after the move has opened. Pointer
                    # events can still wait too, so only the keys are compared.
                    observe("Alt press before the window move", lambda raw:
                            app_input_progress(raw)["MATERIAL"]["KEYS"] == before_move_input["MATERIAL"]["KEYS"] + 1)
                    move_wait("move-open")
                    modal_keys = {role: numbers(serial(directory / "serial.txt"), f"WINDOW:{role}:KEYS")[-1]
                                  for role in ("MATERIAL", "CALCULATOR")}
                    shell_key("x"); shell_key("ctrl", "c"); shell_key("f6")
                    shell_key("right"); shell_key("down")
                    move_wait("move-coarse")
                    shell_key("shift", "right"); shell_key("shift", "up")
                    move_wait("move-fine")
                    if any(numbers(serial(directory / "serial.txt"), f"WINDOW:{role}:KEYS")[-1] != count
                           for role, count in modal_keys.items()):
                        raise ValueError("Keyboard window movement leaked input to an app")
                    shell_key("ret")
                    move_wait("move-committed")
                    shell_key("alt", "f7")
                    move_wait("move-cancel-open")
                    shell_key("left")
                    move_wait("move-cancel-step")
                    shell_key("esc")
                    move_wait("move-cancelled")
                    if captured["workspace-move-committed"] != captured["workspace-move-cancelled"]:
                        raise ValueError("Cancelled keyboard move did not restore the entire framebuffer")
                    if comp(serial(directory / "serial.txt"))["MOVES"] != before_move + 5:
                        raise ValueError("Keyboard movement did not use the real bounded window position")
                    shell_key("f8")
                    move_wait("move-arranged")
                    if captured["window-restored"] != captured["workspace-move-arranged"]:
                        raise ValueError("Arranging after keyboard movement changed the original framebuffer")
                    menu_button = (834, 90) if scale == 1 else (1028, 180)
                    move(body[0] + menu_button[0], body[1] + menu_button[1])
                    button(True); button(False); move(width - 20, 50 * scale)
                    wait("document-menu-mouse", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                         and s["MATERIAL"][-1]["SAVE_ACKS"] == 1, "document-menu-mouse")
                    key("ctrl", "alt", "h")
                    wait("document-menu-high-contrast", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                         and s["MATERIAL"][-1]["SAVE_ACKS"] == 1, "document-menu-high-contrast")
                    key("ctrl", "alt", "h")
                    wait("document-menu-contrast-restored", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM,
                         "document-menu-contrast-restored")
                    if captured["document-menu-mouse"] != captured["document-menu-contrast-restored"]:
                        raise ValueError("High contrast roundtrip changed the real menu or document")
                    key("esc")
                    wait("document-menu-mouse-cancelled", lambda raw, s: s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM
                         and s["MATERIAL"][-1]["DIRTY"] == 0, "document-menu-mouse-cancelled")
                    for phase in ("document-menu-mouse", "document-menu-mouse-cancelled",
                                  "document-menu-high-contrast", "document-menu-contrast-restored"):
                        if changed_outside(captured["window-restored"], captured[phase], body):
                            raise ValueError("Mouse document menu changed pixels outside its assigned body")
                    if clipboard:
                        key("f6")
                        key("ctrl", "alt", "h")
                        wait("calculator-high-contrast", lambda raw, s: s["CALCULATOR"][-1]["ANSWER_LOW"] == 5_000_000_000
                             and s["CALCULATOR"][-1]["EVALUATIONS"] == 2, "calculator-high-contrast")
                        key("ctrl", "alt", "h")
                        wait("calculator-contrast-restored", lambda raw, s: s["CALCULATOR"][-1]["EVALUATIONS"] == 2,
                             "calculator-contrast-restored")
                        if crop(captured["calculated"], calculator_body) != crop(captured["calculator-contrast-restored"], calculator_body):
                            raise ValueError("Calculator contrast roundtrip changed the real calculation")
                        if changed_outside(captured["calculator-high-contrast"],
                                           captured["calculator-contrast-restored"], calculator_body):
                            raise ValueError("Calculator high contrast painted outside its assigned body")
                if workspace:
                    # Trusted lock above Veld: with a Veld overlay open, Super+L
                    # must win, and afterwards no Veld shortcut, app key or
                    # pointer may reach a window, an app or a Veld overlay.
                    before_panel = captured[next(reversed(captured))]
                    panel_title = (width - 444 * scale, 74 * scale, 210 * scale, 24 * scale)
                    panel_close = (width - 64 * scale, 76 * scale, 16 * scale, 16 * scale)
                    overlay_reference = fixture["frames"]["workspace-notice-copied"]
                    shell_key("alt", "n")
                    wait("lock-veld-overlay-open", lambda raw, s: all(s.values()),
                         image_check=lambda image: all(
                             crop(image, region) == crop(overlay_reference, region)
                             for region in (panel_title, panel_close))
                         and any(crop(image, region) != crop(before_panel, region)
                                 for region in (panel_title, panel_close)))
                    shell_key("meta_l", "l")
                    lock_shell = lambda raw: comp(raw).get("SHELL") == 0 and comp(raw).get("SHELL_READY") == 1
                    wait("lock-over-veld", lambda raw, s: lock_shell(raw))
                    locked_raw = observed_serial()
                    locked = comp(locked_raw)
                    locked_input = app_input_progress(locked_raw)

                    # F7 owns a Veld focus transition while uncovered. Prove it
                    # separately under lock so a later shortcut cannot mask it.
                    shell_key("f7")
                    wait("lock-f7-isolated", lambda raw, s: lock_shell(raw),
                         image_check=lambda image: image == captured["lock-over-veld"])
                    f7_raw = observed_serial()
                    f7_state = comp(f7_raw)
                    if (app_input_progress(f7_raw) != locked_input
                            or any(f7_state[field] != locked[field]
                                   for field in ("FOCUSED", "MOVES", "SWITCHES", "SHELL"))):
                        raise ValueError("F7 acted above the trusted shell")

                    # Alt+Space is probed separately below: Space also activates
                    # the trusted shell's own focused control.
                    for chord in (("alt", "n"), ("alt", "f7"), ("alt", "f9"),
                                  ("f8",), ("ctrl", "k"), ("shift", "f10"), ("x",)):
                        shell_key(*chord)
                    for target in ((302 * scale, 2 * scale),
                                   (body[0] + body[2] - 22 * scale, body[1] - 21 * scale),
                                   (calculator_body[0] + calculator_body[2] - 20 * scale,
                                    calculator_body[1] + 20 * scale)):
                        move(*target); button(True); button(False)
                    move(width - 20, 50 * scale)
                    wait("lock-veld-isolated", lambda raw, s: lock_shell(raw),
                         image_check=lambda image: image == captured["lock-over-veld"])
                    after_raw = observed_serial()
                    after = comp(after_raw)
                    if (app_input_progress(after_raw) != locked_input
                            or any(after[field] != locked[field]
                                   for field in ("FOCUSED", "MOVES", "SWITCHES", "SHELL"))):
                        raise ValueError("Workspace shortcut acted above the trusted shell")
                    shell_key("alt", "spc")
                    observe("lock Alt+Space stays with the shell", lambda raw: comp(raw).get("SHELL") == 1)
                    spaced_raw = observed_serial()
                    spaced = comp(spaced_raw)
                    if (app_input_progress(spaced_raw) != locked_input
                            or any(spaced[field] != locked[field]
                                   for field in ("FOCUSED", "MOVES", "SWITCHES"))):
                        raise ValueError("Workspace window menu acted above the trusted shell")
                    shell_key("ret")
                    observe("lock guest auth", lambda raw: comp(raw).get("SHELL") == 2)
                    shell_key("ret")
                    wait("lock-unlocked", lambda raw, s:
                         comp(raw).get("SHELL") == 4 and comp(raw).get("SHELL_READY") == 1)
                    report["trusted_lock_observation"] = {
                        "locked": locked,
                        "after_f7": f7_state,
                        "after_probes": after,
                        "after_alt_space": spaced,
                        "app_input": locked_input,
                    }
                    report["locked_f7_gate"] = True
                    # Each app draws another size under a later epoch on its own endpoints,
                    # and exactly its old picture again after the way back. At 200 percent
                    # the image store has no room for a second size.
                    for slot, side, app in ((1, "right", "CALCULATOR"), (0, "left", "MATERIAL")) if scale == 1 else ():
                        if comp(observed_serial()).get("FOCUSED") != slot:
                            key("f6")
                        # Keep the resize cursor off the boundary of the trusted header.
                        move(width - 20, 20)
                        # A key shows the focus ring, as the keys below do.
                        key("shift")
                        def resized(raw, state):
                            return comp(raw).get("FOCUSED") == slot and new_app_frame(prior, state[app][-1])

                        prior = wait(app.lower() + "-size-before",
                                     lambda raw, s: comp(raw).get("FOCUSED") == slot)[app][-1]
                        before_size = captured[app.lower() + "-size-before"]
                        shell_key("meta_l", side)
                        # A scanout can still contain the lower part of the old frame.
                        edge = (650, 400, 200, 100) if slot else (8, 400, 16, 100)
                        previous = None

                        def stable_half(image):
                            nonlocal previous
                            stable = image == previous
                            previous = image
                            return stable and crop(image, edge) != crop(before_size, edge)

                        prior = wait(app.lower() + "-half", resized, image_check=stable_half)[app][-1]
                        half = captured[app.lower() + "-half"]
                        opposite = (8 if slot else width - 24, 400, 16, 100)
                        shell_key("meta_l", "f11")
                        prior = wait(app.lower() + "-full", resized,
                             image_check=lambda image: crop(image, opposite) != crop(half, opposite)
                             and crop(image, (0, 0, width, 40)) == crop(half, (0, 0, width, 40)))[app][-1]
                        shell_key("meta_l", "f11")
                        wait(app.lower() + "-tile-restored", resized,
                             image_check=lambda image: image == half)
                        # A quarter, and then the size from before.
                        shell_key("meta_l", "down"); shell_key("meta_l", "down")
                        wait(app.lower() + "-size-after", lambda raw, s: comp(raw).get("FOCUSED") == slot,
                             image_check=lambda image: image == before_size)
                        seen = numbers(observed_serial(), f"WINDOW:{app}:KEYS")[-1]
                        key("shift")
                        observe("input after another size", lambda raw: numbers(raw, f"WINDOW:{app}:KEYS")[-1] > seen,
                                timeout_s=20)
                    # The window menu puts both apps side by side, and each finds its old picture again.
                    if scale == 1:
                        shell_key("alt", "spc"); shell_key("down"); shell_key("down"); shell_key("ret")
                        wait("side-by-side", lambda raw, s: comp(raw).get("FOCUSED") == 0,
                             image_check=lambda image: all(crop(image, part) != crop(before_size, part)
                                                           for part in ((8, 400, 16, 100), (1180, 400, 90, 100))))
                        for slot in (1, 0):
                            key("f6")
                            observe("the other half in front", lambda raw: comp(raw).get("FOCUSED") == slot)
                            shell_key("meta_l", "down"); shell_key("meta_l", "down")
                        key("shift")
                        wait("side-by-side-after", lambda raw, s: comp(raw).get("FOCUSED") == 0,
                             image_check=lambda image: image == before_size)
                    report["window_size_gate"] = scale == 1
                    # The on-screen keyboard types into the app in front by pointer alone, and
                    # the log tells neither where the pointer is nor whether it is pressed.
                    if scale == 1:
                        def quiet(events):
                            before = comp(observed_serial())["INPUT"]
                            control.command("input-send-event", {"events": events})
                            observe("quiet pointer", lambda raw: comp(raw).get("INPUT", 0) > before)

                        def tap(x, y):
                            while pointer != [x, y]:
                                step = [max(-96, min(96, target - at)) for target, at in zip((x, y), pointer)]
                                pointer[:] = [at + delta for at, delta in zip(pointer, step)]
                                quiet([{"type": "rel", "data": {"axis": axis, "value": delta}}
                                       for axis, delta in zip(("x", "y"), step) if delta])
                            for down in (True, False):
                                quiet([{"type": "btn", "data": {"down": down, "button": "left"}}])

                        if comp(observed_serial()).get("FOCUSED") != 1:
                            key("f6")
                        key("shift")
                        wait("board-before", lambda raw, s: comp(raw).get("FOCUSED") == 1)
                        parked, app_keys = tuple(pointer), {
                            role: numbers(observed_serial(), f"WINDOW:{role}:KEYS")[-1]
                            for role in ("MATERIAL", "CALCULATOR")}
                        tap(1029, 701)
                        wait("board-open", lambda raw, s: comp(raw).get("SHELL_READY") == 1,
                             image_check=lambda image: crop(image, (0, 480, 1280, 240))
                             != crop(captured["board-before"], (0, 480, 1280, 240)))
                        for index, (x, y) in enumerate(((767, 503), (980, 641), (962, 688)), 1):  # 7, Backspace, Enter
                            tap(x, y)
                            observe("key from the board", lambda raw: numbers(raw, "WINDOW:CALCULATOR:KEYS")[-1]
                                    == app_keys["CALCULATOR"] + 2 * index)
                            if any(comp(observed_serial()).get(field) for field in ("POINTER_X", "POINTER_Y", "BUTTONS")):
                                raise ValueError("The log tells which key of the board was pressed")
                        if numbers(observed_serial(), "WINDOW:MATERIAL:KEYS")[-1] != app_keys["MATERIAL"]:
                            raise ValueError("Another app got a key of the board")
                        tap(268, 503)  # Hide
                        move(*parked)
                        key("shift")
                        wait("board-closed", lambda raw, s: comp(raw).get("FOCUSED") == 1,
                             image_check=lambda image: image == captured["board-before"])
                    report["app_board_gate"] = scale == 1
                    if leaf_loss:
                        # #589 option B, TEST injection (fault-injection build only):
                        # F11 makes Materiaal's next surface reply expire, so the
                        # compositor retires leaf 0 on the real lost-reply path.
                        # This proves fallback, peer input and lock/unlock; no recovery claim.
                        if comp(observed_serial()).get("FOCUSED") != 0:
                            key("f6")
                        shell_key("f11")
                        armed = comp(observed_serial())
                        if armed.get("FOCUSED") != 0 or armed.get("RETIRED") != 0:
                            raise ValueError("Materiaal unavailable before the surface redraw")
                        # Opening the document menu repaints even on a single-line document.
                        shell_key("shift", "f10")
                        wait("leaf-retired", lambda raw, s:
                             comp(raw).get("SHELL") == 4 and s["MATERIAL"] and
                             s["MATERIAL"][-1]["DIRTY"] == 0 and
                             s["MATERIAL"][-1]["DRAFT_SUM"] == TEXT_SUM and
                             s["MATERIAL"][-1]["SAVE_ACKS"] == 1, material_retired=True)
                        # Retirement already focuses a visible peer. F6 restores a hidden one.
                        if comp(observed_serial()).get("FOCUSED") == 0:
                            key("f6")
                        observe("live calculator after leaf loss", lambda raw:
                                comp(raw).get("GENERATION") == group_generation[0] and
                                comp(raw).get("FOCUSED") == 1 and comp(raw).get("SHELL_READY") == 1 and
                                capture_synced(raw, material_retired=True))
                        key("1")
                        shell_key("meta_l", "l")
                        wait("leaf-loss-locked", lambda raw, s:
                             comp(raw).get("SHELL") == 0, material_retired=True)
                        # Enter on Lock opens Users (1); the guest is the
                        # focused first control there, a second Enter opens Auth.
                        shell_key("ret")
                        observe("leaf-loss users", lambda raw: comp(raw).get("SHELL") == 1)
                        shell_key("ret")
                        observe("leaf-loss guest auth", lambda raw: comp(raw).get("SHELL") == 2)
                        shell_key("ret")
                        wait("leaf-loss-unlocked", lambda raw, s:
                             comp(raw).get("SHELL") == 4, material_retired=True)
                        # The stopped app left a message above the one of the clipboard, so the
                        # panel is a row higher until it is dismissed. Look below the lower shadow.
                        before = captured["leaf-loss-unlocked"]
                        right = profile_geometry(scale)[0]
                        header = (300 * scale, 0, 240 * scale, 44 * scale)
                        panel, second_row = ((right - 460 * scale, y * scale, 424 * scale, height * scale)
                                             for y, height in ((64, 216), (306, 40)))
                        shell_key("alt", "n")
                        wait("leaf-notice", lambda raw, s: comp(raw).get("SHELL") == 4,
                             image_check=lambda image: crop(image, second_row) != crop(before, second_row),
                             material_retired=True)
                        shell_key("delete")
                        wait("leaf-notice-dismissed", lambda raw, s: comp(raw).get("SHELL") == 4,
                             image_check=lambda image: crop(image, second_row) == crop(before, second_row)
                             and crop(image, panel) != crop(before, panel), material_retired=True)
                        shell_key("esc")
                        wait("leaf-notice-gone", lambda raw, s: comp(raw).get("SHELL") == 4,
                             image_check=lambda image: crop(image, panel) == crop(before, panel) and
                             crop(image, header) != crop(before, header),
                             material_retired=True)
                        report["leaf_loss_gate"] = True
                key("f10")
            process.wait(timeout=max(0.1, deadline - time.monotonic()))
            raw = observed_serial()
            report["raw_qemu_exit"] = process.returncode
            if ps2_late:
                if (process.returncode != 0
                        or b"\nWINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\nPOWER:S5:" not in raw
                        or not raw.endswith(b"POWER:S5:WRITE\n")
                        or not ps2_late_progress(raw, complete=True)
                        or not keyboard_only_inputs(control.trace)
                        or numbers(raw, "WINDOW:RESTARTS") not in ([], [0])
                        or numbers(raw, "WINDOW:FAULT_SLOT")):
                    raise ValueError("Late PS/2 recovery did not finish in the same clean session")
                report["ps2_late_gate"] = True
            elif readonly:
                if process.returncode != 33 or not raw.endswith(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"):
                    raise ValueError("Read-only profile did not shut down with verified cleanup")
                if b"WINDOW:FAIL:" in raw or b"PANIC" in raw or b"READONLY_" in raw:
                    raise ValueError("Read-only profile reported a failure marker")
                disk_path = private_path(directory / "volume.img", regular=True)
                report["volume_sha256"] = sha256(disk_path)
                report["readonly_oracle"] = window_library.readonly_oracle(raw, parent, disk_path.read_bytes(),
                                                                           mode=readonly_mode)
                current_parent = window_library.cold_parent(readonly_parent, source=frozen)
                if current_parent != parent:
                    raise ValueError("The writable parent evidence changed during the read-only run")
                report["readonly_gate"] = True
            elif library:
                if process.returncode != 33 or not raw.endswith(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"):
                    raise ValueError("Library did not shut down with verified cleanup")
                disk_path = private_path(directory / "volume.img", regular=True)
                report["disk_oracle"] = window_library.disk_oracle(disk_path.read_bytes())
                report["volume_sha256"] = sha256(disk_path)
                if parent is not None:
                    current_parent = window_library.cold_parent(library_parent, source=frozen, manifest=manifest)
                    if current_parent != parent or disk_path.read_bytes() != parent["image"]:
                        raise ValueError("Cold reopen changed the image or its parent evidence")
                report["library_gate"] = True
            elif session_route:
                if process.returncode != 33 or not raw.endswith(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"):
                    raise ValueError("Public session route did not shut down with verified cleanup")
                if not keyboard_only_inputs(control.trace):
                    raise ValueError("The keyboard-only route sent a pointer event")
                report["session_route_gate"] = report["keyboard_only_task_gate"] = True
            elif keylock_shutdown:
                if auth_shutdown:
                    check_auth_shutdown(raw, process.returncode)
                    report["auth_epoch_query"] = True
                elif assist_shutdown:
                    check_assist_shutdown(raw, process.returncode)
                    report["assist_query"] = True
                else:
                    check_keylock_shutdown(raw, process.returncode)
                report["keylock_shutdown"] = True
            elif xhci_session:
                if (process.returncode != 0 or b"\nWINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\nPOWER:S5:" not in raw
                        or not raw.endswith(b"POWER:S5:WRITE\n")):
                    raise ValueError("The xHCI session did not end cleanly")
            elif diagnostic:
                if process.returncode != 0:
                    raise ValueError("Smoke QEMU quit failed")
                if tpm is not None:
                    check_auth_tpm(raw, cut=tpm_cut)
                    report["auth_tpm_cases"] = [case.decode() for case in AUTH_TPM_CASES]
            else:
                if process.returncode != 33 or not raw.endswith(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"):
                    raise ValueError("Missing actual cleanup/normal exit")
                if switcher:
                    if numbers(raw, "WINDOW:FAULT_SLOT") or numbers(raw, "WINDOW:RESTARTS") != [0]:
                        raise ValueError("Unexpected fault/restart in switcher part gate")
                elif calculator:
                    if numbers(raw, "WINDOW:RESTARTS") not in ([], [0]) or numbers(raw, "WINDOW:FAULT_SLOT"):
                        raise ValueError("Unexpected fault during calculator interaction")
                else:
                    if numbers(raw, "WINDOW:FAULT_SLOT") != [4] or numbers(raw, "WINDOW:FAULT_VECTOR") != [6] or numbers(raw, "WINDOW:RESTARTS") != [1]:
                        raise ValueError("Wrong actual fault/restart")
                    report["disk_oracle"] = disk_oracle(private_path(directory / "volume.img", regular=True).read_bytes())
            if foreign_disk:
                expected = bytearray(volume_disk.empty_image_bytes())
                if foreign_marked:
                    marker, at = volume_disk.format_marker(), volume_disk.FIRST * volume_disk.SECTOR
                    expected[at:at + len(marker)] = marker
                for sector, offset, magic in volume_disk.FOREIGN_SIGNATURES[foreign_disk]:
                    expected[sector * volume_disk.SECTOR + offset:sector * volume_disk.SECTOR + offset + len(magic)] = magic
                if private_path(directory / "volume.img", regular=True).read_bytes() != bytes(expected):
                    raise ValueError("Foreign disk image changed")
                if not foreign_new_refused(before_new, snapshots(raw, "MATERIAL")[-1]):
                    raise ValueError("Missing refusal of a new document on a foreign disk")
                report["foreign_disk"]["new_refused"] = True
                report["foreign_disk"]["image_unchanged"] = True
            else:
                # The zero head of the disposable image must read as blank; a leg
                # whose volume never served reports no head.
                heads = numbers(serial(directory / "serial.txt"), "WINDOW:VOLUME:HEAD")
                if not set(heads) <= {volume_disk.BLANK_HEAD}:
                    raise ValueError("Blank test image head was not classified blank")
                if numbers(serial(directory / "serial.txt"), "WINDOW:VOLUME:SCOPE"):
                    raise ValueError("Blank test image reported an unclaimed scope")
                report["volume_head"] = heads
            current_manifest = validate_build(frozen, feature, scale)
            if source_hash() != frozen or current_manifest != manifest or sha256(qemu) != qemu_hash:
                raise ValueError("Source/build/QEMU changed during run")
            if {name: sha256(private_path(directory / name, regular=True)) for name in immutable} != immutable or {name: sha256(Path(name)) for name in originals} != originals:
                raise ValueError("Immutable inputs changed during run")
            if sha256(implementation) != implementation_hash:
                raise ValueError("QEMU implementation changed")
            for name, image in captured.items():
                if private_path(directory / (name + ".ppm"), regular=True).read_bytes() != image:
                    raise ValueError("Stored frame changed: " + name)
            if fixture is not None:
                for name, digest in fixture["metadata"]["files_sha256"].items():
                    if sha256(private_path(fixture["directory"] / name, regular=True)) != digest:
                        raise ValueError("Host oracle changed")
                report["oracle"] = fixture["metadata"]
            report.update(passed=True, native_gate=not diagnostic and not calculator and not switcher,
                          switcher_gate=switcher, clipboard_gate=clipboard and not diagnostic,
                          workspace_gate=workspace and not diagnostic,
                          document_tools_gate=workspace and not diagnostic,
                          document_menu_gate=workspace and not diagnostic,
                          pointer_leave_gate=workspace and not diagnostic,
                          app_high_contrast_gate=workspace and clipboard and not diagnostic,
                          keyboard_window_move_gate=workspace and not diagnostic,
                          notification_panel_gate=workspace and clipboard and not diagnostic,
                          window_states_gate=workspace and not diagnostic,
                          native_scale200_gate=full_scale200_gate(scale, workspace, diagnostic, switcher),
                          trusted_lock_gate=workspace and not diagnostic,
                          duration_s=time.monotonic() - start, serial_sha256=sha256(directory / "serial.txt"),
                          qmp_trace=control.trace,
                          # R02 L1 B3: longest batched commit in monotonic ticks (PIT, nominal 100 Hz).
                          material_max_batch_ticks=max(numbers(serial(directory / "serial.txt"),
                                                               "WINDOW:MATERIAL:BATCH_TICKS"), default=None))
            if calculator_recall:
                report["calculator_recall_gate"] = True
            if calculator_undo:
                report["calculator_undo_gate"] = True
            if calculator_result:
                report["calculator_result_gate"] = True
    except InputLost:
        report.update(passed=True, xhci_session={"no_input": no_input, "scope": "A session without any input source says why on the screen"})
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    finally:
        if process is not None and process.poll() is None:
            # A guest FAIL marker can reach the serial file just before QEMU
            # completes its debug exit. Preserve that exit when available.
            try:
                process.wait(timeout=0.25)
            except subprocess.TimeoutExpired:
                report["harness_terminated_process"] = True
                process.kill(); process.wait(timeout=5)
        if process is not None:
            report["raw_qemu_exit"] = process.returncode
            if cpu_before is not None:
                cpu_after = os.times()
                report["qemu_host_cpu"] = {
                    "user_seconds": cpu_after.children_user - cpu_before.children_user,
                    "system_seconds": cpu_after.children_system - cpu_before.children_system,
                    "scope": "POSIX reaped child CPU during this QEMU invocation; excludes host fixture generation, not guest CPU cycles or scanout latency"}
        report["duration_s"] = time.monotonic() - start
        if control is not None:
            report["qmp_trace"] = control.trace
            control.close()
        serial_path = directory / "serial.txt"
        if serial_path.exists() and serial_path.stat().st_size <= SERIAL_LIMIT:
            report["serial_sha256"] = sha256(private_path(serial_path, regular=True))
        if fixture is not None:
            report["oracle"] = fixture["metadata"]
        publish_json(directory / "result.json", report)
        publish_json(BUILD / "window-session-report.json", report)
    print(json.dumps({k: report.get(k) for k in ("passed", "native_gate", "error", "run_directory", "duration_s")}), flush=True)
    return report


def run_auth_tpm(**options) -> dict:
    import tpm_seed  # only this path needs swtpm
    from run_tpm import backend, exposed, fresh_state, swtpm
    directory, record, counts = fresh_state(), {}, []
    with tpm_seed.server(*swtpm(), directory) as tpm:
        tpm_seed.set_test_policy(tpm, AUTH_TPM_POLICY)
    for boot in range(AUTH_TPM_CUTS + 1):
        with backend(record, directory, traffic=True) as control:
            report = run(smoke=True, tpm=control, tpm_cut=boot < AUTH_TPM_CUTS, **options)
        counts.append(tpm_seed.snapshot(*swtpm(), directory)["lockout_counter"])
        if not report["passed"]:
            break
    report["tpm"], report["tpm_failed_attempts"] = record["backend"], counts
    if report["passed"] and counts != [0] * AUTH_TPM_CUTS + [3]:
        report.update(passed=False, error=f"Two wrong secrets and a stop in the last boot, but the TPM counted {counts}")
    faults = exposed((directory / "traffic.log").read_text())
    if report["passed"] and faults:
        report.update(passed=False, error=f"The connection with the TPM shows {faults[:3]}")
    # `run` wrote both before the counter was read.
    publish_json(BUILD / "run" / Path(report["run_directory"]).name / "result.json", report)
    publish_json(BUILD / "window-session-report.json", report)
    print("\n".join(report.get("auth_tpm_cases", [])), flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--smoke-only", action="store_true")
    parser.add_argument("--foreign-disk", choices=sorted(volume_disk.FOREIGN_SIGNATURES),
                        help="With --smoke-only: a disk with this signature in sectors 0-2; the volume must not write it (#1209)")
    parser.add_argument("--foreign-marked", action="store_true",
                        help="With --foreign-disk: the scope also has our format marker, which must not help (#1623)")
    parser.add_argument("--auth-shutdown", action="store_true",
                        help="With --smoke-only, require a native AUTH epoch query and LOCK before S5")
    parser.add_argument("--auth-tpm", action="store_true",
                        help="TEST enrolment, unlock and refusals over syscall 0x94 with a disposable swtpm, after power cuts of a signed-in session that the TPM may not count")
    parser.add_argument("--assist-shutdown", action="store_true",
                        help="With --smoke-only, require the kernel-judged 0xD5 ASSIST cases and LOCK before S5")
    parser.add_argument("--keylock-shutdown", action="store_true",
                        help="With --smoke-only, require LOCK and F10 guest shutdown in native-window-session-keylock")
    parser.add_argument("--recovery-handshake-only", action="store_true")
    parser.add_argument("--clipboard", action="store_true", help="Include genuine bounded clipboard exchange, clear and post-fault empty checks")
    parser.add_argument("--workspace", action="store_true", help="Include actual work/focus, search, window and notification interactions with exact shell regions")
    parser.add_argument("--switcher", action="store_true", help="Separate window-switcher interaction/pixel part gate, not full session acceptance")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1, help="Native profile: 1=100%%, 2=200%% for workspace or switcher part gates")
    parser.add_argument("--session-route", action="store_true", help="Check the separate public VM compositor session route; no authentication/security-gate claim")
    parser.add_argument("--library", action="store_true", help="Native naming, collections and history; separate from the full compositor/clipboard gate")
    parser.add_argument("--library-cold-parent", type=Path, help="Copy only a validated successful library run's disposable image for cold reopening")
    parser.add_argument("--readonly", action="store_true", help="Native read-only refusal (U03-T3 part 2): writes are refused by the volume service and the disk is unchanged; needs --readonly-parent")
    parser.add_argument("--readonly-parent", type=Path, help="A successful writable --library run directory of this source (other build directory allowed) whose disposable image is booted read-only")
    parser.add_argument("--readonly-mode", action="store_true", help="With --readonly: the client read-only mode leaf (U03), where the client refuses edits and the service rejects nothing")
    parser.add_argument("--calculator-recall", action="store_true", help="Only recall/draft restoration, native pixel roundtrips and normal cleanup")
    parser.add_argument("--calculator-undo", action="store_true", help="Only the calculator undo/redo interaction, pixel roundtrips and normal cleanup")
    parser.add_argument("--av", action="store_true", help="Add the USB keyboard/mouse (xHCI 00:09.0) and virtio-snd (00:08.0, out.wav) devices; no audio or USB claim by itself")
    parser.add_argument("--xhci-session", action="store_true", help="With --smoke-only: boot the session-xhci-hid build; with --av all input comes from USB, without it there is no USB")
    parser.add_argument("--ps2-late", action="store_true", help="Separate TEST gate: late PS/2 recovery with xHCI present and no USB endpoints")
    parser.add_argument("--no-input", choices=("absent", "no-iommu", "invalid-ivrs", "stopped", "connect"),
                        help="--xhci-session without PS/2: USB is absent, refused, stops (with --av), or gets a keyboard later")
    parser.add_argument("--calculator-result", action="store_true", help="Only explicit current-result selection and clipboard transfer to Material")
    parser.add_argument("--leaf-loss", action="store_true", help="#589 TEST fixture: after the trusted lock checks, retire Materiaal's leaf by an injected lost reply; needs --workspace")
    args = parser.parse_args()
    if args.leaf_loss and not args.workspace:
        parser.error("--leaf-loss needs --workspace")
    if args.foreign_marked and args.foreign_disk is None:
        parser.error("--foreign-marked needs --foreign-disk")
    if args.ps2_late and args.auth_tpm:
        parser.error("--ps2-late cannot be combined with --auth-tpm")
    if args.auth_tpm:
        raise SystemExit(0 if run_auth_tpm(timeout=args.timeout, bios_rom=args.bios_rom,
                                           vga_rom=args.vga_rom)["passed"] else 1)
    raise SystemExit(0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom,
                            smoke=args.smoke_only, recovery_handshake=args.recovery_handshake_only,
                            clipboard=args.clipboard, workspace=args.workspace,
                            switcher=args.switcher, scale=args.scale,
                            session_route=args.session_route,
                            library=args.library, library_parent=args.library_cold_parent,
                            calculator_recall=args.calculator_recall, calculator_undo=args.calculator_undo,
                            calculator_result=args.calculator_result,
                            leaf_loss=args.leaf_loss,
                            readonly=args.readonly, readonly_parent=args.readonly_parent,
                            readonly_mode=args.readonly_mode, av=args.av,
                            xhci_session=args.xhci_session, ps2_late=args.ps2_late, no_input=args.no_input, keylock_shutdown=args.keylock_shutdown,
                            auth_shutdown=args.auth_shutdown,
                            assist_shutdown=args.assist_shutdown,
                            foreign_disk=args.foreign_disk, foreign_marked=args.foreign_marked)["passed"] else 1)
