#!/usr/bin/env python3
"""A-FMT-1 native table-editor smoke in the window-session app slot (FR-A14 step 1).

Boots the window-session probe built with NOS_FORMAT_APP=table-editor, compares
the app body with a host oracle of the built-in sample table, focuses the slot
with F6, types a fixed key script (one accepted number edit, one refused
non-number, Escape, Insert row), waits for the kernel's slot snapshot to show
exactly that outcome and compares the edited body. Then it types a formula with
the deepest nesting, which needs the most process stack, and compares its result, and cells that show
the signs of the grid: rounded, too wide, an error, cut off and quotes. Last it
inserts a row above a cell that a formula refers to and compares the moved formula, and undoes that insert.
Then it types a long text with accents, keeps it with a click on another cell, selects it
with a click, and inserts a row with the menu of the right mouse button.
F10 shuts down.
With --trees the app also gives the tree of its window (U04 slice S3) to the compositor, which
must hold exactly the tree that the host makes, and nothing of a window that is covered or not
active, or of an app that sends a part, a bad tree or a flood. TEST only: no reader gets it.
With --measure it reports times instead; docs/implementation/U04-S3-MEMORY.md says how to read them.
A pass needs real kernel markers and raw QEMU exit 33. The oracle is rendered
on the host by the same crate's view code, so the comparison proves native
execution, keyboard and mouse delivery and pixel transport, not an independent font or
layout check. Not a save/reopen, conflict, I/O-error, recovery or a11y gate.
"""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import time
import uuid

from evidence_paths import build_reference, report_error
from common import BUILD, ROOT, TARGET, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from build_users import inspect_user
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
from run_window_session import CALCULATOR_BODY, InputTimedQmp, crop, numbers, serial, snapshots
from run_image_viewer import readonly_bytes
import volume_disk

FEATURE = "native-window-session-probe"
ELF = BUILD / "users/format-app/table-editor-app.elf"
MANIFEST = ROOT / "sdk/examples/table-editor/Cargo.toml"
READONLY_BUDGET = 512 * 1024
# Must match SCRIPT in sdk/examples/table-editor/tests/native_fixture.rs.
SCRIPT = ("down", "down", "right", "1", "2", "ret", "right", "x", "ret", "esc", "insert")
# Must match formula() there: as deep as the formula engine goes.
FORMULA = "=" + "sum(" * 32 + "12" + ")" * 32
# Must match SIGNS there: cells that show ~, #, quotes, a cut text and a row of # with its reason.
SIGNS = [[["down"], "=1/3"], [["left"], "=1/0"], [["left"], "\"o'<>;*#123456"],
         [["right", "up"], "=9999999999+0,9"]]
# Must match MOVE there: a formula, and the row that is inserted above the cell it refers to.
MOVE = ["=b2*2", ["up", "up", "insert", "down", "down"]]
# Must match UNDO there: undoes that insert.
UNDO = ["ctrl", "z"]
# Must match TEXT there: longer than the line above the grid, with two accents.
TEXT = "a café with a naïve menu and a very long list of meals"
ACCENTS = {"é": [["alt_r", "apostrophe"], ["e"]], "ï": [["alt_r", "shift", "apostrophe"], ["i"]]}
# Must match CLICKS there, in the body: another cell, the cell with the text, the right button on a cell
# of the first data row, and a choice of its menu.
CLICKS = [[266, 172], [173, 124], [80, 148], [80, 306]]
CHORDS = {"=": ("equal",), "(": ("shift", "9"), ")": ("shift", "0"), "/": ("slash",), ",": ("comma",),
          "+": ("shift", "equal"), "\"": ("shift", "apostrophe"), "'": ("apostrophe",), "<": ("shift", "comma"),
          ">": ("shift", "dot"), ";": ("semicolon",), "*": ("shift", "8"), "#": ("shift", "3"),
          " ": ("spc",)}
# Kernel snapshot names are the calculator slot's; the table editor writes:
# EVALUATIONS=edits, FAILURES=refusals, CURRENT/CARET=cursor row/column,
# ACTIVE=draft open, ANSWER_LOW/ANSWER_HIGH=rows/columns.
EXPECTED = {"EVALUATIONS": 2, "FAILURES": 1, "CURRENT": 3, "CARET": 2, "ACTIVE": 0,
            "ANSWER_LOW": 5, "ANSWER_HIGH": 3}
# --trees: the counts of sdk/examples/window-session/src/app_tree.rs, as 64-bit words behind this mark.
TREE_MARK = b"SEM1TREE" + bytes(0xff ^ byte for byte in b"SEM1TREE")
TREE_COUNTS = ("whole", "length", "digest", "extra", "taken", "away", "soon", "refused", "begun", "took",
               "received", "late")
# --measure: as in sdk/examples/table-editor/src/full_tree.rs. A draft that begins with this word has that tree.
FULL, FULL_BYTES = "full", 37_969
MEASURED_KEYS = 40
# Where the app keeps what the kernel prints (kernel/src/m2/m3/window_session.rs, `snapshots`).
APP_WORDS = {"FRAMES": 408, "KEYS": 424, "INPUT_ACKS": 440, "GEN": 456, "EVALUATIONS": 464, "FAILURES": 472,
             "CURRENT": 488, "CARET": 504, "ACTIVE": 512, "ANSWER_LOW": 520, "ANSWER_HIGH": 528, "SCALE": 632}
TREE_STATES = ("edited", "typed", "menu", "chosen")
MEMORY = 256 << 20
END = b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"


def outcome(snapshot: dict) -> dict:
    return {field: snapshot.get(field) for field in EXPECTED}


def fnv1a(data: bytes) -> int:
    total = 0xcbf29ce484222325
    for byte in data:
        total = (total ^ byte) * 0x100000001b3 % 2**64
    return total


def app_page(image: bytes, known: dict) -> int:
    """Where the startup page of the app is in the memory of the guest: its words are those on the serial line."""
    words = [(at, struct.pack("<Q", known[name])) for name, at in APP_WORDS.items()]
    places = [page for page in range(0, len(image), 4096)
              if all(image.startswith(value, page + at) for at, value in words)]
    if len(places) != 1:
        raise ValueError(f"The words of the app are at {len(places)} places")
    return places[0]


def ran_ms(process: int, thread: int) -> float:
    """Time that the thread of the virtual processor ran, from the scheduler of the host."""
    return int(Path(f"/proc/{process}/task/{thread}/schedstat").read_text().split()[0]) / 1e6


def spread(values: list) -> dict:
    ordered = sorted(values)
    return {"n": len(ordered), **{name: round(ordered[(percent * len(ordered) + 99) // 100 - 1], 2)
                                  for name, percent in (("p50", 50), ("p95", 95), ("max", 100))}}


def last_number(raw: bytes, name: str) -> int:
    values = numbers(raw, name)
    return values[-1] if values else 0


def remaining(deadline: float) -> float:
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise TimeoutError("Table editor smoke budget exhausted")
    return seconds


def generate_oracle(directory: Path, deadline: float) -> dict:
    """Host-render the initial and edited app bodies with the crate's view."""
    env = environment()
    env.update(CARGO_TARGET_DIR=str(private_path(TARGET / "table-editor-fixture")),
               OS_TABLE_FIXTURE_DIRECTORY=str(directory))
    command = ["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path", MANIFEST.relative_to(ROOT).as_posix(),
               "--test", "native_fixture"]
    with (directory / "oracle.log").open("xb") as log:
        result = subprocess.run(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT,
                                timeout=min(300, remaining(deadline)), check=False)
    if result.returncode:
        raise ValueError("Table-editor host oracle failed: " + str(directory))
    size = CALCULATOR_BODY[2] * CALCULATOR_BODY[3] * 3
    frames = {}
    for name in ("initial", "edited", "formula", "signs", "moved", "undone", "typed", "mouse", "menu", "chosen"):
        path = private_path(directory / f"{name}.rgb", regular=True)
        frames[name] = path.read_bytes()
        if len(frames[name]) != size:
            raise ValueError("Wrong table-editor oracle size")
    if len(set(frames.values())) != 10:
        raise ValueError("Oracle frames do not differ")
    trees = {name: private_path(directory / f"{name}.sem1", regular=True).read_bytes() for name in TREE_STATES}
    return dict(command=command, exit=result.returncode, frames=frames, trees=trees,
                sha256={name: sha256(directory / f"{name}.rgb") for name in frames})


def validate_build(frozen: str, trees: bool = False) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature"), manifest.get("loader_feature"), manifest.get("source_sha256"),
            manifest.get("source_fingerprint_version")) != (FEATURE, "desktop-mode", frozen, 3):
        raise ValueError(f"Build {'BARYON_OS_APP_TREES=1 ' * trees}NOS_FORMAT_APP=table-editor tools/build.py --kernel-feature "
                         f"{FEATURE} on this unchanged source first")
    path = private_path(ELF, regular=True)
    if manifest.get("format_app") != {"name": "table-editor-app", "slot": "calculator",
                                      "sha256": sha256(path), "elf": inspect_user(path),
                                      **({"test_features": ["app-trees"]} if trees else {})}:
        raise ValueError("Table editor identity differs from the build manifest")
    if any(app["name"] == "calculator-app" for app in manifest["materiaal"]["apps"]):
        raise ValueError("Calculator still listed in the format-app image")
    check_esp(BUILD / "esp", manifest)
    if path.read_bytes() not in private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes():
        raise ValueError("Table editor is not embedded in the kernel")
    if readonly_bytes(manifest["format_app"]["elf"]) > READONLY_BUDGET:
        raise ValueError("Table editor read-only segment exceeds 512 KiB")
    return manifest


def check_wait(process: subprocess.Popen, deadline: float, phase: str) -> None:
    status = process.poll()
    if status is not None:
        raise RuntimeError(f"QEMU exited with status {status} while waiting for {phase}")
    if time.monotonic() >= deadline:
        raise TimeoutError(f"Table editor timed out waiting for {phase}")


def run(*, timeout: int, bios_rom: Path, vga_rom: Path, trees: bool = False, measure: bool = False) -> dict:
    private_path(BUILD)
    directory = BUILD / "run" / ("table-editor-" + uuid.uuid4().hex)
    created = False
    report = dict(schema_version=1, passed=False, smoke=True, kernel_feature=FEATURE,
                  body=list(CALCULATOR_BODY), script=list(SCRIPT), formula=FORMULA, typed_signs=SIGNS, move=MOVE, undo=UNDO,
                  text=TEXT, clicks=CLICKS, expected=EXPECTED,
                  run_directory=build_reference(directory, BUILD),
                  scope="Built-in sample table drawn and edited by keyboard and mouse in the ring-3 table editor "
                        "in the calculator app slot; no save/reopen, conflict, I/O-error, recovery or "
                        "accessibility claim.")
    start = time.monotonic()
    deadline = start + timeout
    process = control = tree_at = None

    def wait_frame(name: str, ready) -> dict:
        """Poll until the slot snapshot satisfies `ready` and the screen body equals the oracle."""
        while True:
            raw = serial(directory / "serial.txt")
            views = snapshots(raw, "CALCULATOR")  # Kernel labels the slot, here the table editor.
            comp = snapshots(raw, "COMPOSITOR")
            if views and comp and ready(views[-1]) and comp[-1]["CALCULATOR"] == views[-1]["GEN"]:
                path = directory / f"{name}.ppm"
                control.command("screendump", {"filename": path.name})
                image = private_path(path, regular=True).read_bytes()
                if crop(image, CALCULATOR_BODY) == oracle["frames"][name]:
                    return dict(app_snapshot=views[-1], compositor_snapshot=comp[-1],
                                frame_sha256=sha256(path), seconds=time.monotonic() - start)
                path.unlink()
            check_wait(process, deadline, f"{name} frame to match the host oracle")
            time.sleep(0.2)

    def wait_serial(name: str, predicate) -> None:
        while not predicate(serial(directory / "serial.txt")):
            check_wait(process, deadline, name)
            time.sleep(0.05)

    def send(*codes: str) -> None:
        raw = serial(directory / "serial.txt")
        keys = last_number(raw, "WINDOW:CALCULATOR:KEYS") + 2 * len(codes)
        acks = last_number(raw, "WINDOW:CALCULATOR:INPUT_ACKS") + 2 * len(codes)
        control.command("send-key", {"keys": [{"type": "qcode", "data": code} for code in codes], "hold-time": 1})
        # Press and release both reach and are acknowledged by the app before the next key.
        wait_serial("+".join(codes), lambda raw: last_number(raw, "WINDOW:CALCULATOR:KEYS") >= keys
                    and last_number(raw, "WINDOW:CALCULATOR:INPUT_ACKS") >= acks)

    def write(text: str) -> None:
        for character in text:
            for codes in ACCENTS.get(character, [CHORDS.get(character, (character,))]):
                send(*codes)

    def enter(text: str) -> None:
        write(text)
        send("ret")

    def wait_compositor(name: str, **fields) -> None:
        wait_serial(name, lambda raw: fields.items() <= (snapshots(raw, "COMPOSITOR") or [{}])[-1].items())

    def move(x: int, y: int) -> None:
        """Relative steps, as a mouse gives them, to a place on the screen."""
        last = snapshots(serial(directory / "serial.txt"), "COMPOSITOR")[-1]
        at = [last["POINTER_X"], last["POINTER_Y"]]
        while at != [x, y]:
            step = [max(-96, min(96, target - now)) for target, now in zip((x, y), at)]
            control.command("input-send-event", {"events": [
                {"type": "rel", "data": {"axis": axis, "value": value}} for axis, value in zip("xy", step) if value]})
            at = [now + value for now, value in zip(at, step)]
            wait_compositor("the pointer", POINTER_X=at[0], POINTER_Y=at[1])

    def click(place: list, button: str = "left") -> None:
        move(CALCULATOR_BODY[0] + place[0], CALCULATOR_BODY[1] + place[1])
        for down in (True, False):
            control.command("input-send-event", {"events": [
                {"type": "btn", "data": {"down": down, "button": button}}]})
            wait_compositor("the mouse button", BUTTONS={"left": 1, "right": 2}[button] if down else 0)

    def wait_outcome(**fields) -> None:
        """A click acts only on what the app has drawn, so the last one must be done and drawn."""
        wait_serial(f"outcome {fields}", lambda raw: outcome(snapshots(raw, "CALCULATOR")[-1]) == {**EXPECTED, **fields})

    def park() -> None:
        """The pointer is drawn on the screen, so it leaves the body before a comparison."""
        move(CALCULATOR_BODY[0] - 40, CALCULATOR_BODY[1] + 200)

    def memory(start: int, size: int) -> bytes:
        path = directory / "memory.bin"
        control.command("pmemsave", {"val": start, "size": size, "filename": path.name})
        try:
            return private_path(path, regular=True).read_bytes()
        finally:
            path.unlink()

    def tree_counts() -> dict:
        nonlocal tree_at
        if tree_at is None:
            places = [found.start() for found in re.finditer(re.escape(TREE_MARK), memory(0, MEMORY))]
            if len(places) != 1:
                raise ValueError(f"The counts of the compositor are at {len(places)} places")
            tree_at = places[0] + len(TREE_MARK)
        return dict(zip(TREE_COUNTS, struct.unpack(f"<{len(TREE_COUNTS)}Q", memory(tree_at, 8 * len(TREE_COUNTS)))))

    def wait_counts(name: str, ready) -> dict:
        while not ready(counts := tree_counts()):
            check_wait(process, deadline, f"{name}: {counts}")
            time.sleep(0.1)
        # The place of two calls in the compositor: every message counts for what waited in the queue, and
        # no picture of another window comes before the tree is erased.
        if counts["late"] or counts["received"] < sum(counts[each] for each in ("extra", "taken", "away", "soon", "refused")):
            raise RuntimeError(f"{name}: a picture with an old tree, or a message that did not count: {counts}")
        report.setdefault("trees", []).append({"state": name, **counts})
        return counts

    def wait_tree(name: str, state: str | None = None) -> None:
        """Byte for byte the tree that the host makes of the same window."""
        if trees:
            tree = oracle["trees"][state or name]
            wait_counts(name, lambda now: (now["length"], now["digest"]) == (len(tree), fnv1a(tree)))

    def no_tree(name: str, ready=lambda now: True) -> dict:
        return wait_counts(name, lambda now: now["length"] == 0 and ready(now))

    def tap(code: str) -> None:
        control.command("send-key", {"keys": [{"type": "qcode", "data": code}], "hold-time": 1})

    def focus(slot: int) -> None:
        tap("f6")
        wait_compositor(f"focus {slot}", FOCUSED=slot)

    def play_trees() -> None:
        """What the compositor must not keep, and an app that does not keep to the rules."""
        before = tree_counts()
        write("half")
        # The trees of the letters before it come whole; then nothing may move any more.
        now, still = tree_counts(), 0
        while still < 10:
            check_wait(process, deadline, "the first piece only")
            time.sleep(0.2)
            last, now = now, tree_counts()
            # Other messages go on coming.
            still = still + 1 if now == {**last, "received": now["received"]} else 0
        if now["length"] or now["taken"] <= before["taken"]:
            raise ValueError(f"The compositor shows a part of a tree: {now}")
        report["trees"].append({"state": "the first piece only", **now})
        send("esc")
        wait_tree("after the first piece only", "chosen")
        before = tree_counts()
        write("bad")
        no_tree("a tree that breaks a rule", lambda now: now["refused"] > before["refused"])
        send("esc")
        wait_tree("after a tree that breaks a rule", "chosen")
        tap("f3")
        no_tree("the search over the windows")
        tap("esc")
        wait_tree("after the search", "chosen")
        focus(0)
        no_tree("another window")
        focus(1)
        wait_tree("back from the other window", "chosen")
        before = tree_counts()
        write("flood")
        wait_counts("a flood", lambda now: now["extra"] > before["extra"] + 1000)
        # Keys still move the keyboard to another window, and that window gets its own.
        started = time.monotonic()
        focus(0)
        no_tree("a flood from behind", lambda now: now["away"] > before["away"] + 10)
        raw = serial(directory / "serial.txt")
        acks = last_number(raw, "WINDOW:MATERIAL:INPUT_ACKS")
        tap("left")
        wait_serial("a key in the other window", lambda raw: last_number(raw, "WINDOW:MATERIAL:INPUT_ACKS") >= acks + 2)
        report["flood_s"] = time.monotonic() - started
        # It still goes on, so the key did not wait for its end.
        acknowledged = tree_counts()
        wait_counts("the flood after the key", lambda now: now["extra"] > acknowledged["extra"] + 100)
        focus(1)
        send("esc")
        wait_tree("after the flood", "chosen")

    def gaps():
        """About five keys a second, never in step with the clock of the guest or with a tree."""
        for index in range(MEASURED_KEYS):
            time.sleep(0.15 + index * 37 % 100 / 1000)
            yield

    def draft() -> None:
        write(FULL)
        if trees:
            wait_counts("the full tree", lambda now: now["length"] == FULL_BYTES)
        time.sleep(1)

    def play_measure() -> dict:
        """Host times of a window that is as full as it gets; see docs/implementation/U04-S3-MEMORY.md."""
        thread = control.command("query-cpus-fast")[0]["thread-id"]
        result = dict(accelerator=qemu_accel(), trees=trees, keys=MEASURED_KEYS)
        draft()
        raw = serial(directory / "serial.txt")
        known = {**snapshots(raw, "CALCULATOR")[-1],
                 **{name: last_number(raw, "WINDOW:CALCULATOR:" + name) for name in ("KEYS", "INPUT_ACKS")}}
        page = app_page(memory(0, MEMORY), known)

        def words() -> dict:
            """The counts of the app now. They go on while this reads, so they come as one piece of memory."""
            image = memory(page + 408, 56)
            return {name: struct.unpack_from("<Q", image, APP_WORDS[name] - 408)[0] for name in ("INPUT_ACKS", "GEN")}

        # A key often comes while the tree of the one before is on its way.
        answers, pictures = [], []
        for _ in gaps():
            before, started = words(), time.monotonic()
            tap("a")
            answered = None
            while True:
                now, at = words(), (time.monotonic() - started) * 1000
                if answered is None and now["INPUT_ACKS"] > before["INPUT_ACKS"]:
                    answered = at
                if answered is not None and now["GEN"] > before["GEN"]:
                    break
                check_wait(process, deadline, "the picture of a key")
                time.sleep(0.001)
            answers.append(answered)
            pictures.append(at)
        result.update(key_to_answer_ms=spread(answers), key_to_picture_ms=spread(pictures))
        send("esc")

        # Without reading the memory: only what the guest itself needs.
        draft()
        ran, started = ran_ms(process.pid, thread), time.monotonic()
        time.sleep(2)
        rest = (ran_ms(process.pid, thread) - ran) / (time.monotonic() - started)
        ran, started = ran_ms(process.pid, thread), time.monotonic()
        for _ in gaps():
            tap("a")
        time.sleep(1)
        ran, passed = ran_ms(process.pid, thread) - ran, time.monotonic() - started
        result.update(processor_percent=dict(rest=round(rest / 10, 2), typing=round(ran / passed / 10, 2)),
                      processor_ms_per_key=round((ran - rest * passed) / MEASURED_KEYS, 2))
        send("esc")

        if trees:
            draft()
            least, most, ticks = [], [], []
            for _ in gaps():
                time.sleep(0.3)
                before = tree_counts()
                if before["length"] != FULL_BYTES:
                    raise ValueError(f"The tree before is not whole: {before}")
                started = missing = time.monotonic()
                tap("a")
                while True:
                    asked, now, seen = time.monotonic(), tree_counts(), time.monotonic()
                    if now["whole"] > before["whole"] and now["length"] == FULL_BYTES:
                        break
                    missing = asked
                    check_wait(process, deadline, "the tree of a key")
                    time.sleep(0.001)
                least.append((missing - started) * 1000)
                most.append((seen - started) * 1000)
                ticks.append(now["took"])
            result.update(tree_bytes=FULL_BYTES, key_to_tree_at_least_ms=spread(least),
                          key_to_tree_at_most_ms=spread(most), first_to_last_piece_ticks=spread(ticks))
            send("esc")
        return result

    try:
        directory = private_path(directory)
        directory.mkdir(parents=True, exist_ok=False)
        created = True
        if not 30 <= timeout <= 1800:
            raise ValueError("Timeout must be bounded 30..1800 seconds")
        frozen = source_hash()
        report.update(source_sha256=frozen,
                      source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip())
        manifest = validate_build(frozen, trees)
        env = environment()
        executable = shutil.which("qemu-system-x86_64", path=env["PATH"])
        if executable is None:
            raise RuntimeError("Missing QEMU executable")
        qemu = Path(executable)
        code, variables = firmware()
        remaining(deadline)
        oracle = generate_oracle(directory, deadline)
        shutil.copytree(BUILD / "esp", directory / "esp")
        check_esp(directory / "esp", manifest)
        for original, name, limit in ((code, "OVMF_CODE.fd", 16 << 20), (variables, "OVMF_VARS.fd", 16 << 20),
                                      (bios_rom, "bios-256k.bin", 1 << 20), (vga_rom, "VGA.rom", 1 << 20)):
            info = original.lstat()
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= limit:
                raise ValueError("Invalid external firmware/ROM")
            publish(directory / name, original.read_bytes())
        volume_disk.create_image(directory / "volume.img", "empty")
        check_image(directory / "volume.img")
        # Same machine as the window-session gate, so the slot geometry is identical.
        command = [str(qemu), "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", "256M",
                   "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none", "-no-reboot",
                   "-device", "VGA,vgamem_mb=16,romfile=VGA.rom", "-qmp", "stdio",
                   "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                   "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                   "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
                   "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
                   "-object", "rng-random,id=rng0,filename=/dev/urandom", "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
                   "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
                   "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
        app = manifest["format_app"]
        report.update(app=app["name"], app_sha256=app["sha256"],
                      readonly_bytes=readonly_bytes(app["elf"]), readonly_budget=READONLY_BUDGET,
                      oracle=dict(kind="host-rendered by the crate's own view; not native execution",
                                  command=oracle["command"], exit=oracle["exit"], sha256=oracle["sha256"]),
                      command=[qemu.name, *command[1:]], qemu_sha256=sha256(qemu))
        # The oracle, firmware checks and guest share one monotonic budget.
        remaining(deadline)
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = InputTimedQmp(process, deadline)
            report["initial"] = wait_frame("initial", lambda s: s["FRAMES"] >= 1 and outcome(s) == {
                **EXPECTED, "EVALUATIONS": 0, "FAILURES": 0, "CURRENT": 0, "CARET": 0, "ANSWER_LOW": 4})
            control.command("send-key", {"keys": [{"type": "qcode", "data": "f6"}], "hold-time": 1})
            wait_serial("F6 focus", lambda raw: (snapshots(raw, "COMPOSITOR") or [{}])[-1].get("FOCUSED") == 1)
            for key in SCRIPT:
                send(key)
            report["edited"] = wait_frame("edited", lambda s: outcome(s) == EXPECTED)
            wait_tree("edited")
            enter(FORMULA)
            report["formula_frame"] = wait_frame("formula", lambda s: outcome(s) == {**EXPECTED, "EVALUATIONS": 3})
            for moves, text in SIGNS:
                for key in moves:
                    send(key)
                enter(text)
            report["signs"] = wait_frame("signs", lambda s: outcome(s) == {**EXPECTED, "EVALUATIONS": 7, "CARET": 1})
            send("up")
            enter(MOVE[0])
            for key in MOVE[1]:
                send(key)
            report["moved"] = wait_frame("moved", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 9, "CARET": 1, "ANSWER_LOW": 6})
            send(*UNDO)
            report["undone"] = wait_frame("undone", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 10, "CURRENT": 0, "CARET": 1})
            write(TEXT)
            report["typed"] = wait_frame("typed", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 10, "CURRENT": 0, "CARET": 1, "ACTIVE": 1})
            wait_tree("typed")
            click(CLICKS[0])
            wait_outcome(EVALUATIONS=11, CURRENT=2, CARET=2)
            click(CLICKS[1])
            park()
            report["mouse"] = wait_frame("mouse", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 11, "CURRENT": 0, "CARET": 1})
            click(CLICKS[2], "right")
            park()
            report["menu"] = wait_frame("menu", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 11, "CURRENT": 1, "CARET": 0})
            wait_tree("menu")
            click(CLICKS[3])
            park()
            report["chosen"] = wait_frame("chosen", lambda s: outcome(s) == {
                **EXPECTED, "EVALUATIONS": 12, "CURRENT": 2, "CARET": 0, "ANSWER_LOW": 6})
            wait_tree("chosen")
            if measure:
                report["measured"] = play_measure()
            elif trees:
                play_trees()
            control.command("send-key", {"keys": [{"type": "qcode", "data": "f10"}], "hold-time": 1})
            process.wait(timeout=remaining(deadline))
            raw = serial(directory / "serial.txt")
            report["raw_qemu_exit"] = process.returncode
            if process.returncode != 33 or not raw.endswith(END):
                raise ValueError("Missing actual cleanup/normal exit")
            if numbers(raw, "WINDOW:FAULT_SLOT") or numbers(raw, "WINDOW:RESTARTS") not in ([], [0]):
                raise ValueError("Unexpected fault or restart")
            if source_hash() != frozen or validate_build(frozen, trees) != manifest:
                raise ValueError("Source or build changed during the run")
            remaining(deadline)
            report.update(passed=True, markers=[m.decode() for m in END.split()],
                          serial_sha256=sha256(directory / "serial.txt"))
    except Exception as error:
        report["error"] = report_error(error, build=BUILD)
    finally:
        cleanup_errors = []
        if process is not None:
            try:
                if process.poll() is None:
                    try:
                        process.wait(timeout=0.25)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
            except Exception as error:
                cleanup_errors.append(f"process: {type(error).__name__}")
            report["raw_qemu_exit"] = process.returncode
        if control is not None:
            report["qmp_trace"] = control.trace
            try:
                control.close()
            except Exception as error:
                cleanup_errors.append(f"QMP: {type(error).__name__}")
        if cleanup_errors:
            report.update(passed=False, cleanup_errors=cleanup_errors)
        report["duration_s"] = time.monotonic() - start
        if created:
            publish_json(directory / "result.json", report)
        publish_json(BUILD / "table-editor-report.json", report)
    print(json.dumps({k: report.get(k) for k in ("passed", "raw_qemu_exit", "readonly_bytes", "error", "run_directory",
                                                 *["measured"] * measure)}), flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--smoke", action="store_true", required=True,
                        help="The only mode: draw, focus, type the script, compare, F10")
    parser.add_argument("--trees", action="store_true",
                        help="Also the tree of the window in the compositor; needs a build with BARYON_OS_APP_TREES=1")
    parser.add_argument("--measure", action="store_true",
                        help="Also times and processor use while typing in a full window; compare a run with --trees to one without")
    parser.add_argument("--timeout", type=int, default=900, help="Total setup and guest budget in seconds")
    parser.add_argument("--bios-rom", type=Path, default=Path("/usr/share/seabios/bios-256k.bin"))
    parser.add_argument("--vga-rom", type=Path, default=Path("/usr/share/seabios/vgabios-stdvga.bin"))
    args = parser.parse_args()
    raise SystemExit(0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom,
                          trees=args.trees, measure=args.measure)["passed"] else 1)
