"""Refuse a user process whose deepest call path comes near the end of its stack.

    python3 -B tools/check_stack_depth.py [ELF ...]

Without arguments it reads every ELF under build/users. A process of the product
has 64 KiB of stack above an unmapped page, so an overflow ends the process. The
check adds the frames along each path of direct calls and fails above 56 KiB.

It cannot see these; the 8 KiB that stay free are for them:

- calls through a register or memory, such as trait objects; their number is
  printed, with the few that have a fixed target. Jumps of that kind are not in it;
- recursion: functions that call themselves or each other count once each, and
  are named;
- whether a path is ever taken. A path that never runs has an entry in
  `UNREACHABLE`, with its reason. An entry that matches nothing is an error.

A change of the stack pointer that it does not know is an error.

This reads machine code. It is not a measurement of a running process.
"""
from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

STACK = 64 * 1024
LIMIT = 56 * 1024
# Process: {part of a demangled function name: why the product never calls it}.
UNREACHABLE = {
    "volume-service.elf": {
        "::check_admission::": "only for a volume that was not mounted; the service mounts first",
    },
}

HEAD = re.compile(r"^([0-9a-f]+) <(.*)>:$")
PROBE = re.compile(r"\bsub\s+\$0x([0-9a-f]+),%r11|\blea\s+-0x([0-9a-f]+)\(%rsp\),%r11")
LOOP = re.compile(r"\bcmp\s+%\w+,%rsp$")
FRAME = re.compile(r"\bsub\s+\$0x([0-9a-f]{1,8}),%rsp$")
# -128 fits in one byte and 128 does not, so 128 bytes are taken by adding -128. The
# space that aligns a call with arguments on the stack is also taken by an addition.
SMALL = re.compile(r"\badd\s+\$0xf{14}([89a-f][0-9a-f]),%rsp$")
ALIGN = re.compile(r"\band\s+\$0x(f{8}[0-9a-f]{8}),%rsp$")
WRITE = re.compile(r"^(?!cmp|test).*,%[er]?spl?$|^(?:pop\s+%rsp|enter)\b")
# These only give stack back.
BACK = re.compile(
    r"^(?:add\s+\$0x[0-9a-f]{1,8}|sub\s+\$0xf{8}[0-9a-f]{8}|mov\s+%rbp"
    r"|lea\s+(?:0x[0-9a-f]+\(%rsp\)|(?:-?0x[0-9a-f]+)?\(%rbp\))),%rsp$"
)
JUMP = re.compile(r"\b(?:call|jmp|j[a-z]+)\s+([0-9a-f]+)\s+<")
PAGE = 0x1000


def parse(listing: str) -> tuple[dict, dict, dict, int]:
    """Names, frame sizes and direct calls by address, and the indirect calls."""
    names, frames, calls = {}, {}, {}
    current, probing, copied, known, indirect = None, False, False, False, 0
    for line in listing.splitlines():
        if match := HEAD.match(line):
            current, probing, known = int(match[1], 16), False, False
            names[current], frames[current], calls[current] = match[2], 8, set()
            continue
        if current is None:
            continue
        line = line.partition("#")[0].rstrip()
        code = line.rsplit("\t", 1)[-1].strip()
        # Test literal requirements before searching every instruction. Unknown writes
        # still reach WRITE, including enter and writes to narrower stack registers.
        to_stack = line.endswith(",%rsp")
        # %r11 is a plain register too: only a copy of the stack pointer starts a loop.
        after = copied
        copied = line.endswith("%rsp,%r11") and bool(re.search(r"\bmov\s+%rsp,%r11$", line))
        if "%r11" in line and (match := PROBE.search(line)) and (after or match[2]):
            # The loop below it moves the stack pointer one page at a time.
            frames[current] += int(match[1] or match[2], 16)
            probing = known = True
        elif to_stack and LOOP.search(line):
            if not known:
                raise ValueError(
                    f"{names[current]}: a stack loop of unknown size; teach PROBE its form"
                )
            # A probe names the size of one loop.
            known = False
        elif to_stack and (match := FRAME.search(line)):
            if probing and int(match[1], 16) == PAGE:
                probing = False
            else:
                frames[current] += int(match[1], 16)
        elif to_stack and (match := SMALL.search(line)):
            frames[current] += 0x100 - int(match[1], 16)
        elif to_stack and (match := ALIGN.search(line)):
            # Up to one byte less than the alignment.
            frames[current] += (1 << 64) - int(match[1], 16) - 1
        elif WRITE.search(code) and not BACK.search(code):
            raise ValueError(f"{names[current]}: `{code}` changes the stack in an unknown way")
        elif code.startswith("push") and re.match(r"pushf?\b", code):
            frames[current] += 8
        elif "*" in line and re.search(r"\bcall\s+\*", line):
            indirect += 1
        elif "<" in line and (match := JUMP.search(line)):
            target = int(match[1], 16)
            # A jump to its own start is a loop, and a call to it is recursion.
            if target != current or code.startswith("call"):
                calls[current].add(target)
    for start, targets in calls.items():
        # A jump inside a function does not land on the start of another one.
        calls[start] = {target for target in targets if target in names}
    return names, frames, calls, indirect


def deepest(frames: dict, calls: dict, skip: set) -> tuple[int, list[int], list[int]]:
    """The largest sum of frames, its path and the functions that recur.

    Tarjan's algorithm: a group of functions that call each other is complete
    only after every group below it, so its depth is known at once. Such a group
    counts as the sum of all its frames.
    """
    order, low, best, group = {}, {}, {}, []
    recursion = []
    for root in frames:
        if root in order or root in skip:
            continue
        order[root] = low[root] = len(order)
        group.append(root)
        work = [(root, iter(calls[root]))]
        while work:
            node, targets = work[-1]
            for target in targets:
                if target in skip:
                    continue
                if target not in order:
                    order[target] = low[target] = len(order)
                    group.append(target)
                    work.append((target, iter(calls[target])))
                    break
                if target not in best:
                    low[node] = min(low[node], order[target])
            else:
                work.pop()
                if work:
                    low[work[-1][0]] = min(low[work[-1][0]], low[node])
                if low[node] == order[node]:
                    members = group[group.index(node) :]
                    del group[-len(members) :]
                    if len(members) > 1 or node in calls[node]:
                        recursion += members
                    below = {t for m in members for t in calls[m] if t in best}
                    deep = max(below, key=lambda t: best[t][0], default=None)
                    depth = sum(frames[m] for m in members) + (best[deep][0] if below else 0)
                    path = members + (best[deep][1] if below else [])
                    best |= {m: (depth, path) for m in members}
    return *max(best.values(), key=lambda entry: entry[0]), recursion


def check(name: str, listing: str) -> tuple[bool, list[str]]:
    """Whether the process stays below the limit, and the lines to print."""
    try:
        names, frames, calls, indirect = parse(listing)
    except ValueError as error:
        return False, [f"{name}: {error}"]
    if not frames or any(label.startswith(".") for label in names.values()):
        return False, [f"{name}: no function names; the check needs an ELF with symbols"]
    if max(frames.values()) <= 8:
        return False, [f"{name}: no stack frame found; is this the listing of GNU objdump?"]
    skip = set()
    for part in UNREACHABLE.get(name, {}):
        found = {start for start, label in names.items() if part in label}
        if not found:
            return False, [f"{name}: UNREACHABLE names {part}, which is not there; remove the entry"]
        skip |= found
    depth, path, recursion = deepest(frames, calls, skip)
    note = f"; {len(recursion)} recursive functions counted once" if recursion else ""
    lines = [f"{name}: {depth} of {STACK} bytes; {indirect} indirect calls not counted{note}"]
    lines += [f"  recursive: {names[start][:110]}" for start in recursion]
    if depth > LIMIT:
        lines[0] += f"; the limit is {LIMIT}"
        lines += [f"  {frames[start]:6} {names[start][:110]}" for start in path]
    return depth <= LIMIT, lines


def main(arguments: list[str]) -> int:
    files = [Path(argument) for argument in arguments] or sorted(Path("build/users").rglob("*.elf"))
    if not files:
        print("no ELF under build/users; build an image first", file=sys.stderr)
        return 2
    good = True
    for file in files:
        command = ["objdump", "-d", "--no-show-raw-insn", "-C", str(file)]
        listing = subprocess.run(command, check=True, capture_output=True, text=True).stdout
        fine, lines = check(file.name, listing)
        good &= fine
        print("\n".join(lines))
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
