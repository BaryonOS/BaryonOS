"""Independent evidence checks for the native Materiaal library walkthrough.

Only disposable, source-bound window-probe runs may supply a cold-reopen image.
This module decodes stopped disk bytes; app counters do not certify persistence.
"""
from __future__ import annotations

from pathlib import Path
import re

from common import BUILD, ROOT, sha256
from evidence_paths import report_location
import hashlib
from run_fpu import load_json, private_path
import volume_disk

TITLE = "Reisnotities"
# U03 writable rename: still matches the "reis" search of the cold and read-only legs.
RENAMED = "Reisverslag"
COPY = RENAMED + " (copy)"
COLLECTION = "Reis"
# FR-O07: occurs in ORIGINAL only, never in a document name.
BODY_WORD = "duinen"
ORIGINAL = b"een week aan de kust\n\nwe reizen met de trein en fietsen door de duinen\nhet huisje ligt vlak bij zee"
EDITED = b"een week aan de kust\n\nwe vertrekken op zaterdag en nemen de fiets mee\nhet huisje ligt vlak bij zee"
WRITE_PHASES = ("library-empty", "library-named-draft", "library-saved",
                "library-organized", "library-edited", "library-revision-saved",
                "library-history", "library-restored", "library-search", "library-opened",
                "library-renamed-saved", "library-duplicated")
# FR-O07: the last two search a body-only word after the cold reopen (SEARCH 24).
COLD_PHASES = ("library-cold-list", "library-cold-search", "library-cold-opened", "library-cold-history",
               "library-cold-content-search", "library-cold-content-opened")
PHASES = WRITE_PHASES + COLD_PHASES
# U03-T3 part 2: the read-only profile boots the library image and every write is
# refused by the volume service. Frames come from the host controller over the
# same service in read-only mode (ui/native/tests/library_native_fixture.rs).
READONLY_PHASES = ("readonly-list", "readonly-opened", "readonly-organize-denied",
                   "readonly-edited", "readonly-save-denied", "readonly-restored",
                   "readonly-renamed", "readonly-rename-save-denied", "readonly-rename-restored")
READONLY_FEATURE = "test-window-session-readonly"
# U03 client read-only mode (#889): the client refuses edits itself, so no write
# reaches the service. Since #915, F2 and Ctrl+G refusals each present a visible
# read-only explanation, so ERRORS 3 and 4 are frame-checked phases (#902 c7547179262).
READONLY_MODE_PHASES = ("readonly-mode-list", "readonly-mode-opened",
                        "readonly-mode-typing-refused", "readonly-mode-save-refused",
                        "readonly-mode-rename-refused", "readonly-mode-organize-refused")
READONLY_MODE_FEATURE = "test-window-session-readonly-mode"
WRITABLE_FEATURE = "native-window-session-probe"
# One refused organize, one refused content save and one refused rename-then-save,
# each one controller error and one service rejection (a rename alone is draft-only).
DENIED_ERRORS = 3


def walkthrough(*, key, wait, cold: bool, readonly: bool = False, readonly_mode: bool = False) -> None:
    """Real keys only. Every checkpoint requires its entire exact app image."""
    def checkpoint(name, *, contents=None, dirty=None, saves=None, errors=0, oracle=True):
        def ready(raw, state):
            if not all(state.values()):
                return False
            current = state["MATERIAL"][-1]
            if current["ERRORS"] > errors:
                raise ValueError(f"Native library error at {name}: ERRORS={current['ERRORS']}, expected {errors}")
            if current["PROBES"] != 3:
                raise ValueError(f"Native library isolation probes at {name}: PROBES={current['PROBES']}, expected 3")
            if current["ERRORS"] < errors:
                return False
            if contents is not None and (current["DRAFT_BYTES"], current["DRAFT_SUM"]) != (len(contents), volume_disk.fnv(contents)):
                return False
            return ((dirty is None or current["DIRTY"] == dirty)
                    and (saves is None or current["SAVE_ACKS"] == saves))
        return wait(name, ready, name if oracle else None)

    def text(value):
        for character in value:
            if character == " ":
                key("spc")
            elif character == "\n":
                key("ret")
            elif "A" <= character <= "Z":
                key("shift", character.lower())
            elif "a" <= character <= "z":
                key(character)
            else:
                raise ValueError("Unsupported synthetic test character")

    if readonly_mode:
        # Each refusal is local to the client: ERRORS rises, the draft stays clean.
        checkpoint("readonly-mode-list", dirty=0, saves=0)
        key("ctrl", "f"); text("reis"); key("ret")
        checkpoint("readonly-mode-opened", contents=ORIGINAL, dirty=0, saves=0)
        key("x")
        checkpoint("readonly-mode-typing-refused", contents=ORIGINAL, dirty=0, saves=0, errors=1)
        key("ctrl", "s")
        checkpoint("readonly-mode-save-refused", contents=ORIGINAL, dirty=0, saves=0, errors=2)
        key("f2")
        checkpoint("readonly-mode-rename-refused", contents=ORIGINAL, dirty=0, saves=0, errors=3)
        key("ctrl", "g")
        checkpoint("readonly-mode-organize-refused", contents=ORIGINAL, dirty=0, saves=0, errors=4)
        return
    if readonly:
        # Every write below is a real keystroke the volume service must refuse; the
        # document on disk stays the parent's restored revision (disk_oracle).
        checkpoint("readonly-list", dirty=0, saves=0)
        key("ctrl", "f"); text("reis"); key("ret")
        checkpoint("readonly-opened", contents=ORIGINAL, dirty=0, saves=0)
        key("ctrl", "g"); text("Werk"); key("ret")
        checkpoint("readonly-organize-denied", contents=ORIGINAL, dirty=0, saves=0, errors=1)
        key("esc"); key("ctrl", "a"); text("x")
        checkpoint("readonly-edited", contents=b"x", dirty=1, saves=0, errors=1)
        key("ctrl", "s")
        checkpoint("readonly-save-denied", contents=b"x", dirty=1, saves=0, errors=2)
        # The native app refuses to quit with a dirty draft, so abandon the edit.
        key("ctrl", "a"); text(ORIGINAL.decode("ascii"))
        checkpoint("readonly-restored", contents=ORIGINAL, dirty=0, saves=0, errors=2)
        # Rename then save: the new name stays in the draft until the save, which
        # the service refuses; renaming back makes the draft clean again.
        key("f2"); text("Vakantie"); key("ret")
        checkpoint("readonly-renamed", contents=ORIGINAL, dirty=1, saves=0, errors=2)
        key("ctrl", "s")
        checkpoint("readonly-rename-save-denied", contents=ORIGINAL, dirty=1, saves=0, errors=DENIED_ERRORS)
        key("f2"); text(RENAMED); key("ret")
        checkpoint("readonly-rename-restored", contents=ORIGINAL, dirty=0, saves=0, errors=DENIED_ERRORS)
        return
    if cold:
        checkpoint("library-cold-list", dirty=0, saves=0)
        key("ctrl", "f"); text("reis")
        checkpoint("library-cold-search", dirty=0, saves=0)
        key("ret")
        checkpoint("library-cold-opened", contents=ORIGINAL, dirty=0, saves=0)
        key("alt", "h")
        checkpoint("library-cold-history", contents=ORIGINAL, dirty=0, saves=0)
        # The search field keeps "reis"; clear it as a user would.
        key("esc"); key("esc"); key("ctrl", "f")
        for _ in "reis":
            key("backspace")
        text(BODY_WORD)
        checkpoint("library-cold-content-search", dirty=0, saves=0)
        key("ret")
        checkpoint("library-cold-content-opened", contents=ORIGINAL, dirty=0, saves=0)
        return
    checkpoint("library-empty", dirty=0, saves=0)
    key("ret"); key("f2"); text(TITLE); key("ret")
    text(ORIGINAL.decode("ascii"))
    checkpoint("library-named-draft", contents=ORIGINAL, dirty=1, saves=0)
    key("ctrl", "s")
    checkpoint("library-saved", contents=ORIGINAL, dirty=0, saves=1)
    key("ctrl", "g"); text(COLLECTION); key("ret")
    checkpoint("library-organized", contents=ORIGINAL, dirty=0, saves=1)
    key("ctrl", "a"); text(EDITED.decode("ascii"))
    checkpoint("library-edited", contents=EDITED, dirty=1, saves=1)
    key("ctrl", "s")
    checkpoint("library-revision-saved", contents=EDITED, dirty=0, saves=2)
    key("alt", "h")
    checkpoint("library-history", contents=EDITED, dirty=0, saves=2)
    # From the selected earlier version, focus Current, Cancel, then Restore.
    key("tab"); key("tab"); key("tab"); key("ret")
    checkpoint("library-restored", contents=ORIGINAL, dirty=0, saves=2)
    key("esc"); key("ctrl", "f"); text("reis")
    checkpoint("library-search", contents=ORIGINAL, dirty=0, saves=2)
    key("ret")
    checkpoint("library-opened", contents=ORIGINAL, dirty=0, saves=2)
    # Rename the saved document and save: a new revision under the new name.
    key("f2"); text(RENAMED); key("ret"); key("ctrl", "s")
    checkpoint("library-renamed-saved", contents=ORIGINAL, dirty=0, saves=3)
    # The document menu: Select all, Read, Save, Duplicate.
    key("shift", "f10"); key("down"); key("down"); key("down"); key("ret")
    checkpoint("library-duplicated", contents=ORIGINAL, dirty=0, saves=4)


def disk_oracle(image: bytes) -> dict:
    # `opaque` requests exact content bytes from the existing strict decoder;
    # this does not exempt checksums, table structure, bounds or disk canaries.
    decoded = volume_disk.analyse(image, opaque=frozenset({0, 1}))
    present = [item for item in decoded["objects"] if item["present"]]
    if [item["object"] for item in present] != [0, 1]:
        raise ValueError("Library must contain exactly its actual document and the copy")
    document, copy = present
    if (copy["collection"] != 1 or copy["tags"] != 0 or copy["kind"] != 0 or copy["revision"] != 2
            or [(item["name"], bytes.fromhex(item["content_hex"])) for item in copy["versions"]] != [(COPY, ORIGINAL)]):
        raise ValueError("Wrong native duplicate")
    versions = document["versions"]
    if (document["collection"] != 1 or document["tags"] != 0 or document["kind"] != 0
            or len(versions) != 3 or document["revision"] != 5
            or [item["name"] for item in versions] != [RENAMED, TITLE, TITLE]
            or [bytes.fromhex(item["content_hex"]) for item in versions] != [ORIGINAL, ORIGINAL, EDITED]
            or [item["revision"] for item in versions] != [5, 4, 3]):
        # Current: the renamed save; history: the restore-as-new-revision, then the edit.
        raise ValueError("Wrong native rename, organization or restore-as-new-revision")
    collections = [item for item in decoded["collections"] if item["present"]]
    if (len(collections) != 1 or collections[0]["domain"] != 0
            or collections[0]["index"] != 1 or collections[0]["name"] != COLLECTION
            or collections[0]["revision"] != 1):
        raise ValueError("Wrong persisted collection")
    if (any(item["revision"] for item in decoded["objects"][2:])
            or any(item["revision"] for item in decoded["collections"][1:])
            or decoded["generation"] != 8 or decoded["clocks"] != [8, 0]):
        raise ValueError("Library touched another document or domain")
    return decoded


def cold_parent(directory: Path, *, source: str, manifest: dict | None = None) -> dict:
    """Revalidate a stopped successful parent; never use a user disk as input.

    With `manifest=None` the parent is *foreign*: it ran from another build
    directory inside the same checkout with the writable probe build (the read-only
    profile is a different kernel feature, so the manifests cannot be equal).
    The parent must then carry the current source hash and the writable feature.
    """
    directory = private_path(directory)
    if manifest is None:
        # NOS_BUILD_DIR may be any directory inside the checkout, so the boundary is
        # the checkout; the run/window-<hex> layout and the evidence checks below
        # still have to hold.
        checkout = private_path(ROOT)
        try:
            relative = directory.relative_to(checkout)
        except ValueError as error:
            raise ValueError("Read-only parent escaped the checkout") from error
        if len(relative.parts) < 2 or relative.parts[-2] != "run":
            raise ValueError("Read-only parent is not a runner directory")
        relative = Path(relative.parts[-1])
    else:
        try:
            relative = directory.relative_to(private_path(BUILD / "run"))
        except ValueError as error:
            raise ValueError("Cold library input escaped its disposable run directory") from error
    if len(relative.parts) != 1 or re.fullmatch(r"window-[0-9a-f]{32}", relative.name) is None:
        raise ValueError("Cold library input is not a window runner directory")
    report_path = private_path(directory / "result.json", regular=True)
    report = load_json(report_path)
    required = {
        "passed": True, "library_gate": True, "library_requested": True,
        "library_cold": False, "native_gate": False, "raw_qemu_exit": 33,
        "smoke_only": False,
        "kernel_feature": WRITABLE_FEATURE, "source_fingerprint_version": 3,
        "source_sha256": source,
        "run_directory": report_location(directory),
    }
    if manifest is not None:
        required["manifest"] = manifest
    else:
        parent_manifest = report.get("manifest")
        if (not isinstance(parent_manifest, dict) or parent_manifest.get("source_sha256") != source
                or parent_manifest.get("kernel_feature") != WRITABLE_FEATURE):
            raise ValueError("Read-only parent was not built from this source with the writable probe")
    if any(type(report.get(key)) is not type(value) or report.get(key) != value
           for key, value in required.items()):
        raise ValueError("Cold library parent is not a current accepted writable run")
    if report.get("harness_terminated_process") or report.get("error"):
        raise ValueError("Cold library parent did not finish normally")
    phases = report.get("phases", {})
    if list(phases) != list(WRITE_PHASES):
        raise ValueError("Cold library parent lacks its complete ordered workload")
    for name in WRITE_PHASES:
        frame = private_path(directory / (name + ".ppm"), regular=True)
        if (phases[name].get("oracle") != name or frame.stat().st_size > 3 * 1920 * 1080 + 128
                or phases[name].get("frame_sha256") != sha256(frame)):
            raise ValueError("Cold library parent screenshot changed")
    qemu = report.get("qemu_sha256")
    implementation = report.get("qemu_implementation", {}).get("sha256")
    command = report.get("command")
    if (not isinstance(qemu, str) or re.fullmatch(r"[0-9a-f]{64}", qemu) is None
            or not isinstance(implementation, str) or re.fullmatch(r"[0-9a-f]{64}", implementation) is None
            or not isinstance(command, list) or not command or not all(isinstance(item, str) for item in command)):
        raise ValueError("Cold library parent lacks a bound emulator profile")
    disk = private_path(directory / "volume.img", regular=True)
    transcript = private_path(directory / "serial.txt", regular=True)
    if (disk.stat().st_size != volume_disk.IMAGE_SECTORS * volume_disk.SECTOR
            or transcript.stat().st_size > 4 * 1024 * 1024
            or report.get("volume_sha256") != sha256(disk)
            or report.get("serial_sha256") != sha256(transcript)):
        raise ValueError("Cold library parent disk or transcript changed")
    raw = transcript.read_bytes()
    if (not raw.endswith(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n")
            or b"WINDOW:FAIL:" in raw or b"PANIC" in raw or b"\0" in raw):
        raise ValueError("Cold library parent lacks real verified cleanup")
    image = disk.read_bytes()
    decoded = disk_oracle(image)
    if report.get("disk_oracle") != decoded:
        raise ValueError("Cold library parent oracle does not match actual bytes")
    return {"image": image, "volume_sha256": sha256(disk),
            "report_sha256": sha256(report_path), "directory": report_location(directory),
            "qemu_sha256": qemu, "qemu_implementation_sha256": implementation, "command": command}


def sha256_bytes(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


SERIAL_NUMBER = re.compile(rb"^(WINDOW:[A-Z_]+:[A-Z_]+):([0-9]{20})$", re.MULTILINE)


def readonly_counters(raw: bytes) -> dict:
    """Last value of each kernel-printed read-only evidence word."""
    found = {}
    for name, value in SERIAL_NUMBER.findall(raw):
        if int(value) > (1 << 64) - 1:  # 20 digits can exceed the kernel's u64 words
            raise ValueError(f"Read-only evidence word {name.decode('ascii')} exceeds u64")
        found[name.decode("ascii")] = int(value)
    return found


def readonly_oracle(raw: bytes, parent: dict, image: bytes, *, mode: bool = False) -> dict:
    """Kernel counters read back from the live volume service and the stopped disk.

    The disk comparison is independent of the guest: it hashes the stopped image
    against the parent's bytes. The counters come from the live service words and
    the block broker, and show that refusals happened at the service rather than
    nothing having been attempted.
    """
    counters = readonly_counters(raw)
    expected = {"WINDOW:VOLUME:READ_ONLY": 1, "WINDOW:VOLUME:COMMITS": 0,
                "WINDOW:VOLUME:UNKNOWN": 0, "WINDOW:VOLUME:UNCERTAIN": 0,
                "WINDOW:BLOCK:WRITES": 0, "WINDOW:BLOCK:FLUSHES": 0}
    # Client mode: nothing may reach the service, so it rejects nothing.
    rejected = 0 if mode else DENIED_ERRORS
    if mode:
        expected.update({"WINDOW:CLIENT_MODE:MATERIAL_READ_ONLY": 1, "WINDOW:CLIENT_MODE:SERVICE_READ_ONLY": 1})
        for marker in (b"WINDOW:CLIENT_MODE:BOOTSTRAP:PASS\n", b"WINDOW:CLIENT_MODE:READ_ONLY:PASS\n"):
            if marker not in raw:
                raise ValueError("Missing client read-only marker " + marker.decode("ascii").strip())
        if not counters.get("WINDOW:BLOCK:READS"):
            raise ValueError("The client read-only run never read the volume")
    wrong = {name: {"expected": value, "actual": counters.get(name)}
             for name, value in expected.items() if counters.get(name) != value}
    if wrong:
        raise ValueError("Read-only kernel counters differ from the refusal oracle: " + repr(wrong))
    if counters.get("WINDOW:VOLUME:REJECTED") != rejected:
        raise ValueError("The volume service did not refuse exactly the attempted writes: "
                         f"REJECTED={counters.get('WINDOW:VOLUME:REJECTED')}, expected {rejected}")
    if image != parent["image"] or sha256_bytes(image) != parent["volume_sha256"]:
        raise ValueError("A refused write changed the disk image")
    disk_oracle(image)
    return {"counters": {name: counters[name] for name in sorted(counters)
                         if name.startswith(("WINDOW:VOLUME:", "WINDOW:BLOCK:", "WINDOW:CLIENT_MODE:"))},
            "disk_sha256": parent["volume_sha256"], "denied_errors": rejected}
