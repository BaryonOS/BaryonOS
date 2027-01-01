#!/usr/bin/env python3
"""Preventive privacy scan of the lines a change adds (owner decision of 2 December 2026).

Generic patterns only. Findings name the file, line and rule, never the matched value,
so the scan output itself cannot republish private data. Personal host names or other
literals are checked only through an optional LOCAL denylist (PRIVACY_SCAN_DENYLIST,
a file outside the repository); no public workflow sets it.
"""

import argparse
import ast
import collections
import difflib
import fnmatch
import ipaddress
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ALLOWLIST = ".github/privacy-allowlist.toml"
# Generic sandbox and runner homes, not personal accounts.
GENERIC_HOMES = {"agent", "claude", "runner"}
NAME = r"(\w[\w.-]*)"  # Unicode word characters: profile names may be non-ASCII
RULES = {
    "home-path": [
        # Any home segment followed by a name, also below a mount point or inside a repository path; a
        # relative one (tar listings, parent-relative paths) only in lower case, so key names in prose pass.
        re.compile(r"/+(?:home|HOME)/+" + NAME),
        re.compile(r"(?:^|(?<=[\s\"'=:(\[,;`]))/+home/+" + NAME, re.IGNORECASE),  # any case at a path root
        re.compile(r"(?<![\w.$/-])home/+" + NAME),
        re.compile(r"\\/home\\/" + NAME, re.IGNORECASE),            # JSON-escaped
        re.compile(r"%2Fhome%2F" + NAME, re.IGNORECASE),             # URL-encoded
    ],
    "windows-user-path": [
        re.compile(r"\b[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)([^\W_][^\\/\s\"'<>%$]*)", re.IGNORECASE),
        re.compile(r"(?<![\w.-])(?:/mnt)?/[A-Za-z]/Users/" + NAME, re.IGNORECASE),  # WSL and Git Bash
    ],
    "macos-user-path": [  # APFS is case-insensitive; a Users segment on another volume counts too
        re.compile(r"/Users/+" + NAME),
        re.compile(r"(?:^|(?<=[\s\"'=:(\[,;`]))/users/+" + NAME),          # lower case at a path root
        re.compile(r"\\/Users\\/" + NAME, re.IGNORECASE),           # JSON-escaped
        re.compile(r"%2FUsers%2F" + NAME, re.IGNORECASE),            # URL-encoded
    ],
    "mac-address": [
        # Not part of a longer hex run (IPv6), but a `mac:` prefix is fine.
        re.compile(r"(?<![0-9A-Fa-f])(?<![0-9A-Fa-f]{2}[:-])((?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2})"
                   r"(?![0-9A-Fa-f])(?![:-][0-9A-Fa-f])"),
        re.compile(r"(?<![0-9A-Fa-f.])([0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4})(?![0-9A-Fa-f.])"),  # dotted
        re.compile(r"(?i)\bmac\s*[:=]\s*((?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2})(?![0-9a-f])"),  # "ac" is hex
        # Bare 12 hex digits only with a MAC keyword (a bare run could be a short commit hash), and
        # systemd's MAC-derived interface names.
        re.compile(r"(?i)(?:mac|hw|ether|lladdr|hwaddr)[\w\"' ]{0,8}[:=]\s*[\"']?([0-9a-f]{12})(?![0-9a-f])"),
        re.compile(r"(?i)(?<![a-z0-9])(?:en|wl|ww|sl)x([0-9a-f]{12})(?![0-9a-f])"),
    ],
    "private-ip": [
        re.compile(r"(?<![\d.])(0*(?:10|127|100|169|172|192)(?:\.\d{1,3}){3})(?!\d|\.\d)"),
        re.compile(r"(?<![0-9A-Fa-f:])((?:f[cd][0-9A-Fa-f]{2}|fe[89abAB][0-9A-Fa-f]):[0-9A-Fa-f:]*:[0-9A-Fa-f]+)", re.IGNORECASE),
    ],
    "serial-field": [
        re.compile(
            r"(?i)(?<![A-Za-z0-9])(?:id_)?(?:serial(?:[_ -]?(?:number|no|short))?|product[_-]?uuid|system[_-]?uuid|"
            r"board[_-]?serial|chassis[_-]?serial)(?![A-Za-z0-9])[\"']?\s*[:=]\s*[\"']?"
            r"([A-Za-z0-9][\w.-]{5,}+)(?!\s*\()"),
        re.compile(r"\biSerial\s+\d+\s+([A-Za-z0-9][A-Za-z0-9-]{5,}+)"),  # lsusb -v
        re.compile(r"(?i)\b(?:ATTRS?|ENV)\{(?:serial|ID_SERIAL(?:_SHORT)?)\}\s*==\s*\"([A-Za-z0-9][\w.-]{5,}+)\""),  # udev
    ],
    # Artifact scanning maps NUL padding to consecutive LF characters. A start
    # after two LFs repeats the preceding empty line's search of the same suffix.
    # Keep the earliest full match. CRLF and space-only lines use the original search.
    "key-material": [re.compile(
        r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----|\bAGE-SECRET-KEY-1[0-9A-Z]{20,}|"
        r"PuTTY-User-Key-File-\d|(?m:^(?<!\n\n)\s*PrivateKey\s*=\s*[A-Za-z0-9+/]{42,43}=)")],
}
# Records name the computer a measurement ran on. Code and the tables of supported hardware need these
# names, so this rule reads the records only. The artifact scan does not use it.
RECORD_PATHS = ("docs/verification/", "docs/history/", "docs/progress/", "docs/handoffs/")
RECORD_RULES = {
    "computer-model": [re.compile(  # consumer processors and graphics cards
        r"(?i)\b(?:Ryzen(?:\(TM\)|™)?(?:[ -]?(?:Threadripper|AI|PRO|Max\+?|HX|[3579]))*[ -]?\d{3,4}[A-Z0-9]*|"
        r"Core(?:\(TM\)|™)? ?(?:i[3579][ -]|Ultra [3579] )\d{3,5}[A-Z0-9]*|i[3579]-\d{4,5}[A-Z0-9]*|"
        r"(?:GeForce|Radeon)(?:\(TM\)|™)?(?: RTX| GTX| RX| Pro)? ?(?:[A-Z]?\d{4}|\d{3}M?)(?: ?XTX?| Ti| Super)*|"
        r"GTX ?\d{3,4})\b")],
}
# Rules on a whole added file rather than a line; their findings are reported at line 0.
FILE_RULES = ("key-file", "generated-binary")
KEY_FILE = re.compile(r"(?i)\.(?:der|pem|key|p8|pk8|p12|pfx)$|(?:^|/)\.env(?:\.[^/]*)?$")
BUILD_SUFFIX = re.compile(r"\.(?:o|rlib|rmeta|a|so)$")
GENERIC_USERS = {"public", "default", "shared", "all users", "username", "user", "name", "me", "you", "example"}
# Rust code that reads a field with this name, up to the end of the expression: a value may follow a
# comparison. No digits, so a serial number in lower case is not taken for a field name.
RUST_SERIAL_FIELD = re.compile(r"(?:[a-z_]+\.)+serial(?:_number)?(?=\s*(?:[;,)}]|$))")
PLACEHOLDER = re.compile(r"^(?:[xX0]+|0+|[xX]+|(?i:redacted|example|placeholder|none|null|unknown|test|dummy|n/?a))$")


def _ignored(rule: str, value: str) -> bool:
    """Built-in non-personal values; everything else needs a reviewed allowlist entry."""
    if rule == "home-path":
        return value in GENERIC_HOMES
    if rule in ("windows-user-path", "macos-user-path"):
        return value.lower() in GENERIC_USERS
    if rule == "mac-address":
        digits = re.sub("[^0-9a-f]", "", value.lower())
        octets = [digits[i:i + 2] for i in range(0, 12, 2)]
        # QEMU's OUI, locally administered addresses (bit 1 of the first octet) and all-zero/broadcast.
        local = int(octets[0], 16) & 0x02
        return octets[:3] == ["52", "54", "00"] or bool(local) or set(octets) <= {"00"} or set(octets) <= {"ff"}
    if rule == "private-ip":
        try:
            if ":" in value:
                address = ipaddress.ip_address(value)
            else:
                address = ipaddress.ip_address(".".join(str(int(octet)) for octet in value.split(".")))
        except ValueError:
            return True  # versions and other dotted numbers are not addresses
        cgnat = ipaddress.ip_network(".".join(("100", "64", "0", "0")) + "/10")  # assembled: the scan reads itself
        if not (address.is_private or address.is_link_local or address in cgnat) or address.is_loopback:
            return True
        if address.version == 4 and str(address).startswith("192.0.2."):
            return True  # documentation range
        # Loopback and QEMU's user-mode (slirp) virtual network.
        return address.is_loopback or address in ipaddress.ip_network("10.0.2.0/24")
    if rule == "serial-field":
        # Synthetic emulator serials (for example a QEMU test disk) are not hardware identities.
        return bool(PLACEHOLDER.match(value) or re.search(r"(?i)test|fixture|example|synthetic|qemu", value)
                    or value.startswith(("NOS-", "BOS-")))
    return False


def load_allowlist(root: Path, rev: str | None = None) -> list[dict]:
    """The reviewed allowlist; with rev, the copy in that commit (CI: the base, so a change cannot
    widen the allowlist and use the new entry in the same diff)."""
    if rev is None:
        path = root / ALLOWLIST
        if not path.is_file():
            return []
        text = path.read_text(encoding="utf-8")
    else:
        shown = subprocess.run(["git", "cat-file", "blob", f"{rev}:{ALLOWLIST}"], cwd=root, capture_output=True)
        if shown.returncode != 0:
            # Only "the base has no allowlist" means empty; any other git failure stops the scan.
            subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{rev}^{{tree}}"], cwd=root, check=True,
                           capture_output=True)
            return []
        text = shown.stdout.decode("utf-8")
    data = tomllib.loads(text)
    if set(data) - {"allow"}:
        raise ValueError(f"{ALLOWLIST}: only [[allow]] entries are permitted")
    entries = data.get("allow", [])
    for entry in entries:
        if set(entry) - {"rule", "paths", "cidr", "reason"} or not entry.get("reason") or not entry.get("paths"):
            raise ValueError(f"{ALLOWLIST}: every entry needs rule, paths and reason, and nothing else")
        if entry["rule"] not in {*RULES, *RECORD_RULES, *FILE_RULES}:
            raise ValueError(f"{ALLOWLIST}: unknown rule {entry['rule']}")
        paths = entry["paths"]
        if not isinstance(paths, list) or not all(isinstance(glob, str) and glob for glob in paths):
            raise ValueError(f"{ALLOWLIST}: paths must be a list of path globs")
        if any(glob.startswith(("*", "/")) or "**" in glob or "/" not in glob and "*" in glob
               or set("?[]") & set(glob) for glob in paths):
            raise ValueError(f"{ALLOWLIST}: paths must name a directory or file, not a repository-wide wildcard")
        if (entry["rule"] == "private-ip") != ("cidr" in entry):
            raise ValueError(f"{ALLOWLIST}: private-ip entries, and only they, name a cidr")
        if "cidr" in entry:
            network = ipaddress.ip_network(entry["cidr"])  # raises on an invalid network
            if network.prefixlen < (24 if network.version == 4 else 64):
                raise ValueError(f"{ALLOWLIST}: a cidr may cover at most a /24 (IPv4) or /64 (IPv6)")
    return entries


def _glob_match(path: str, glob: str) -> bool:
    """Segment-wise: `*` never crosses a `/`."""
    parts, globs = path.split("/"), glob.split("/")
    return len(parts) == len(globs) and all(fnmatch.fnmatchcase(p, g) for p, g in zip(parts, globs))


def _allowed(entries: list[dict], rule: str, path: str, value: str) -> bool:
    for entry in entries:
        if entry["rule"] != rule or not any(_glob_match(path, glob) for glob in entry["paths"]):
            continue
        if "cidr" in entry:
            try:
                if ipaddress.ip_address(value) not in ipaddress.ip_network(entry["cidr"]):
                    continue
            except ValueError:
                continue
        return True
    return False


def load_denylist() -> list[str]:
    source = os.environ.get("PRIVACY_SCAN_DENYLIST")
    if not source:
        return []
    path = Path(source).resolve()
    if path.is_relative_to(ROOT):
        raise ValueError("the denylist must live outside the repository")
    return [line.strip().lower() for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip() and not line.strip().startswith("#")]


def _literal_console_buffer(value: ast.expr) -> bool:
    """Only fixed manifest-pass markers qualify, never opaque or unknown expressions."""
    if not isinstance(value, ast.Constant) or not isinstance(value.value, (str, bytes)):
        return False
    try:
        text = value.value.decode("ascii") if isinstance(value.value, bytes) else value.value
    except UnicodeError:
        return False
    return bool(text.endswith("\n")
                and all(re.fullmatch(r"[A-Z][A-Z_]*:MANIFEST:PASS", line) for line in text.splitlines())
                and not scan_line("", text, [], []))


def _rhs_data_literals(value: ast.expr) -> bool:
    """Nested literals remain data; only the fixed status-truncation bound is exempt."""
    literals = {node for node in ast.walk(value) if isinstance(node, (ast.Constant, ast.JoinedStr))}
    for node in ast.walk(value):
        if not (isinstance(node, ast.Subscript) and isinstance(node.slice, ast.Slice)
                and node.slice.lower is None and node.slice.step is None
                and isinstance(node.slice.upper, ast.UnaryOp) and isinstance(node.slice.upper.op, ast.USub)):
            continue
        bound = node.slice.upper.operand
        if not (isinstance(bound, ast.Call) and isinstance(bound.func, ast.Name) and bound.func.id == "len"
                and len(bound.args) == 1 and not bound.keywords):
            continue
        marker = bound.args[0]
        if isinstance(marker, ast.Constant) and marker.value == b"NET:STATUS:END\n":
            literals.discard(marker)  # Only this node, never an equal literal elsewhere in the RHS.
    return bool(literals)


# Visible namespace, execution and reflection access disables the optional syntax exemption.
# This is a conservative fallback, not an analysis of arbitrary Python runtime effects.
PYTHON_DYNAMIC_NAMES = {
    "globals", "locals", "vars", "exec", "eval", "compile", "getattr", "setattr", "delattr",
    "builtins", "__builtins__", "__import__", "import_module", "__dict__", "__globals__",
    "__getattr__", "__getattribute__", "__setattr__", "__delattr__", "attrgetter", "methodcaller",
    "modules", "f_globals", "f_locals", "f_builtins", "f_back", "tb_frame", "__traceback__",
    "gi_frame", "cr_frame", "ag_frame", "_getframe", "_current_frames", "currentframe",
    "getouterframes", "getinnerframes", "getframeinfo", "getmodule", "getclosurevars", "stack", "trace",
    "getattr_static", "getmembers", "getmembers_static",
}


def python_serial_names(path: str, data: bytes) -> dict[int, set[tuple[int, int]]]:
    """Exact name spans that satisfy the conservative Python syntax exception.

    Parse the whole blob so comments and multiline strings cannot impersonate code. Only a
    simple assignment to `serial` with an Add expression qualifies. Its first name must have
    one module-level literal marker buffer binding and no other syntactic binding of that
    name anywhere in the blob.
    Visible dynamic namespace access, including aliases and passed references, cancels it.
    Standalone opaque values and unsupported syntax/encoding retain the ordinary text scan.
    """
    if not path.endswith(".py"):
        return {}
    try:
        source = data.decode("utf-8")
        tree = ast.parse(source)
    except (UnicodeError, SyntaxError, ValueError, RecursionError):
        return {}
    # str.splitlines (the text scanner) recognises more separators than Python's parser.
    if any(char in source for char in "\v\f\x1c\x1d\x1e\x85\u2028\u2029"):
        return {}
    lines = source.splitlines()
    declarations = {node.targets[0].id: node for node in tree.body
                    if isinstance(node, ast.Assign) and len(node.targets) == 1
                    and isinstance(node.targets[0], ast.Name) and _literal_console_buffer(node.value)}
    for node in ast.walk(tree):
        names = ()
        if isinstance(node, ast.Name):
            names = (node.id,)
        elif isinstance(node, ast.Attribute):
            names = (node.attr,)
        elif isinstance(node, ast.alias):
            names = (*node.name.split("."), node.asname)
        elif isinstance(node, ast.ImportFrom):
            names = (node.module or "").split(".")
        if any(name in PYTHON_DYNAMIC_NAMES for name in names):
            return {}
        rebound = ()
        if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
            declaration = declarations.get(node.id)
            if declaration is not None and node is declaration.targets[0]:
                continue
            rebound = (node.id,)
        elif isinstance(node, ast.arg):
            rebound = (node.arg,)
        elif isinstance(node, ast.alias):
            if node.name == "*":
                return {}  # A star import can bind any name.
            rebound = (node.asname or node.name.split(".")[0],)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef,
                               ast.ExceptHandler, ast.MatchAs, ast.MatchStar)):
            rebound = (node.name,)
        elif isinstance(node, ast.MatchMapping):
            rebound = (node.rest,)
        elif isinstance(node, (ast.Global, ast.Nonlocal)):
            rebound = node.names
        elif type(node).__name__ in ("TypeVar", "ParamSpec", "TypeVarTuple"):
            rebound = (node.name,)
        for name in rebound:
            declarations.pop(name, None)
    spans = {}
    for node in ast.walk(tree):
        if not (isinstance(node, ast.Assign) and len(node.targets) == 1
                and isinstance(node.targets[0], ast.Name) and node.targets[0].id == "serial"
                and isinstance(node.value, ast.BinOp) and isinstance(node.value.op, ast.Add)):
            continue
        if _rhs_data_literals(node.value):
            continue
        first = node.value
        while isinstance(first, ast.BinOp) and isinstance(first.op, ast.Add):
            first = first.left
        declaration = declarations.get(first.id) if isinstance(first, ast.Name) else None
        if declaration is None or declaration.lineno >= node.lineno:
            continue
        # AST columns count UTF-8 bytes; regex spans count Unicode characters.
        line = lines[first.lineno - 1].encode("utf-8")
        start = len(line[:first.col_offset].decode("utf-8"))
        end = len(line[:first.end_col_offset].decode("utf-8"))
        spans.setdefault(first.lineno, set()).add((start, end))
    return spans


def scan_line(path: str, text: str, entries: list[dict], denylist: list[str],
              python_names: set[tuple[int, int]] | tuple = ()) -> list[str]:
    found = []
    for rule, patterns in (RULES | RECORD_RULES if path.startswith(RECORD_PATHS) else RULES).items():
        for match in (m for pattern in patterns for m in pattern.finditer(text)):
            value = match.group(1) if match.groups() else match.group(0)
            if rule == "serial-field" and match.span(1) in python_names:
                continue
            if rule == "serial-field" and path.endswith(".rs") and text[match.start(1) - 1] not in "\"'" \
                    and (read := RUST_SERIAL_FIELD.match(text, match.start(1))) and read.end() == match.end(1):
                continue
            # The allowlist names its reviewed CIDRs on cidr lines only; its other lines are scanned in full.
            if rule == "private-ip" and path == ALLOWLIST and re.fullmatch(r"\s*cidr\s*=\s*\"[^\"#]*\"\s*", text):
                continue
            if not _ignored(rule, value) and not _allowed(entries, rule, path, value):
                found.append(rule)
                break
    lowered = text.lower()
    if any(literal in lowered for literal in denylist):
        found.append("local-denylist")
    return found


def _tlv(data: bytes, at: int) -> tuple[int, int, int] | None:
    """(tag, content start, content end) of the DER element at `at`, or None if it is malformed."""
    if at + 2 > len(data):
        return None
    tag, first = data[at], data[at + 1]
    if first < 0x80:
        start, length = at + 2, first
    elif 0x81 <= first <= 0x83:
        count = first & 0x7F
        start = at + 2 + count
        if start > len(data):
            return None
        length = int.from_bytes(data[at + 2:start], "big")
        if length < 0x80 or data[at + 2] == 0:
            return None  # DER uses the shortest length form
    else:
        return None
    return (tag, start, start + length) if start + length <= len(data) else None


def der_private_key(data: bytes) -> bool:
    """True if the blob is exactly one DER PKCS#8, PKCS#1 RSA or SEC1 EC private key.

    Conservative: the outer SEQUENCE must span the whole blob, a version INTEGER 0 or 1 must follow its
    header, and the next elements must have the shape of one of the three structures.
    """
    outer = _tlv(data, 0)
    if not outer or outer[0] != 0x30 or outer[2] != len(data):
        return False
    version = _tlv(data, outer[1])
    if not version or version[0] != 0x02 or version[2] - version[1] != 1 or data[version[1]] not in (0, 1):
        return False
    elements, at = [], version[2]
    while at < len(data) and len(elements) < 9:
        element = _tlv(data, at)
        if not element:
            return False
        elements.append(element)
        at = element[2]
    if at != len(data) or not elements:
        return False
    tags = [tag for tag, _, _ in elements]
    if tags[0] == 0x30 and len(tags) >= 2 and tags[1] == 0x04:  # PKCS#8 PrivateKeyInfo / OneAsymmetricKey
        algorithm = _tlv(data, elements[0][1])
        return bool(algorithm and algorithm[0] == 0x06 and elements[1][2] > elements[1][1])
    if data[version[1]] == 0 and len(tags) == 8 and set(tags) == {0x02}:  # PKCS#1 RSAPrivateKey
        return True
    # SEC1 ECPrivateKey: version 1, the private key, then optional [0] parameters and [1] public key.
    return (data[version[1]] == 1 and tags[0] == 0x04 and elements[0][2] > elements[0][1]
            and all(tag in (0xA0, 0xA1) for tag in tags[1:]) and tags[1:] == sorted(tags[1:]) and len(tags) <= 3)


def _executable(data: bytes) -> bool:
    """ELF, Mach-O (not the fat magic, which Java class files share), PE or an ar archive."""
    if data[:4] == b"\x7fELF" or data[:8] == b"!<arch>\n":
        return True
    if data[:4] in (b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe"):
        return True
    if data[:2] == b"MZ" and len(data) >= 0x40:
        offset = int.from_bytes(data[0x3C:0x40], "little")
        return data[offset:offset + 4] == b"PE\0\0"
    return False


def file_findings(path: str, data: bytes, added: bool, entries: list[dict]) -> list[str]:
    """Rules on a whole file: key files and build output by name or magic, and binary DER private keys."""
    found = []
    parts = path.split("/")
    if added and KEY_FILE.search(path):
        found.append("key-file")
    if _executable(data) or BUILD_SUFFIX.search(path) or ("target" in parts[:-1] and path.endswith(".d")):
        found.append("generated-binary")
    if data[:1] == b"\x30" and der_private_key(data):
        found.append("key-material")
    return [rule for rule in found if not _allowed(entries, rule, path, "")]


def _text(data: bytes) -> list[str]:
    """Lines of a blob; NUL bytes (binary, UTF-16) are dropped so ASCII values are still seen."""
    return data.replace(b"\x00", b"").decode("utf-8", errors="replace").splitlines()


MAX_EQUAL_PAIRS = 100_000


def added_lines(base: str, head: str, root: Path = ROOT,
                files: list[tuple[str, bytes, bool]] | None = None) -> list[tuple[str, int, str]]:
    """(path, line, text) for every line head adds relative to base, plus each changed path (line 0).

    Files are compared blob by blob, so diff text can never be mistaken for a header, and renames,
    attributes and text conversion play no part: a moved file counts as added in full and binary or
    UTF-16 content is searched byte-wise. With files, (path, new blob, newly added) is appended per file.
    """
    raw = subprocess.run(
        ["git", "diff", "--raw", "-z", "--no-abbrev", "--no-renames", "--diff-filter=AMT", base, head, "--"],
        cwd=root, check=True, capture_output=True).stdout.decode("utf-8", errors="replace").split("\0")
    lines = []
    # -z --raw: ":<old mode> <new mode> <old> <new> <status>" NUL "<path>" NUL; T is a type change
    # (file <-> symlink), whose new content is scanned in full like an added file.
    for meta, path in zip(raw[0::2], raw[1::2]):
        old_mode, new_mode, status = meta[1:].split(" ")[0], meta.split(" ")[1], meta.split(" ")[-1]
        lines.append((path, 0, path))
        if new_mode == "160000":
            continue  # a submodule gitlink has no blob here; its path is scanned above
        if status == "T":
            old_mode = "missing"
        blob = subprocess.run(["git", "cat-file", "blob", f"{head}:{path}"], cwd=root,
                              check=True, capture_output=True).stdout
        if files is not None:
            files.append((path, blob, status == "A"))
        new = _text(blob)
        old_blob = subprocess.run(["git", "cat-file", "blob", f"{base}:{path}"], cwd=root, capture_output=True)
        old = _text(old_blob.stdout) if old_blob.returncode == 0 and old_mode not in ("missing", "160000") else []
        if not old:
            lines.extend((path, number, text) for number, text in enumerate(new, 1))
            continue
        start, end = 0, 0
        shortest = min(len(old), len(new))
        while start < shortest and old[start] == new[start]:
            start += 1
        while end < shortest - start and old[-1 - end] == new[-1 - end]:
            end += 1
        old, changed = old[start:len(old) - end], new[start:len(new) - end]
        rest = iter(old)
        if all(text in rest for text in changed):
            continue  # Lines were only taken away: all that is left stood in the old file, in this order.
        # The matcher visits the pairs of equal lines again for every block it finds. Past the limit
        # the whole changed part counts as added: every new text is still in it.
        seen = collections.Counter(old)
        if sum(seen[text] for text in changed) > MAX_EQUAL_PAIRS:
            lines.extend((path, number, text) for number, text in enumerate(changed, start + 1))
            continue
        matcher = difflib.SequenceMatcher(None, old, changed, autojunk=False)
        for tag, _, _, j1, j2 in matcher.get_opcodes():
            if tag in ("insert", "replace"):
                lines.extend((path, start + number + 1, changed[number]) for number in range(j1, j2))
    return lines


EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"


def _git_out(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def commits_in_range(base: str, head: str) -> list[str]:
    """Commits in head not in base (nor in origin/main when this clone has it), oldest first."""
    exclude = [] if base == EMPTY_TREE else [f"^{base}"]
    main = subprocess.run(["git", "rev-parse", "--verify", "--quiet", "refs/remotes/origin/main^{commit}"],
                          cwd=ROOT, capture_output=True, text=True).stdout.strip()
    if main:
        exclude.append(f"^{main}")
    return _git_out("rev-list", "--reverse", head, *exclude, "--").split()


def commit_parents(commit: str) -> list[str]:
    return _git_out("rev-list", "--parents", "-n", "1", commit).split()[1:]


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True, help="exact base commit (CI: the PR or merge-group base tip; locally: git merge-base origin/main HEAD)")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--each-commit", action="store_true",
                        help="scan every commit in base..head against its parent, so a value added and later "
                             "deleted inside the range is still found")
    args = parser.parse_args(argv)
    try:
        entries = load_allowlist(ROOT, args.base)
        load_allowlist(ROOT, args.head)  # a malformed proposed allowlist fails here, not after it lands
    except Exception:  # noqa: BLE001 - the error text may quote a value, so it is never printed
        print(f"privacy scan: {ALLOWLIST} is invalid at the base or head; check it locally with this script",
              file=sys.stderr)
        return 1
    denylist = load_denylist()

    def scan_pair(base: str, head: str) -> set[tuple[str, int, str]]:
        files = []
        lines = added_lines(base, head, ROOT, files)
        candidates = {path for path, line, text in lines if line > 0 and path.endswith(".py")
                      and any(pattern.search(text) for pattern in RULES["serial-field"])}
        # Select on added lines only, but parse the full commit blob for strings and rebinding.
        names = {path: python_serial_names(path, data) for path, data, _ in files if path in candidates}
        found = {(path, line, rule) for path, line, text in lines
                 for rule in scan_line(path, text, entries, denylist, names.get(path, {}).get(line, ()))}
        return found | {(path, 0, rule) for path, data, added in files
                        for rule in file_findings(path, data, added, entries)}

    if not args.each_commit:
        findings = sorted(scan_pair(args.base, args.head))
    else:
        findings = []
        for commit in commits_in_range(args.base, args.head):
            parents = commit_parents(commit) or [EMPTY_TREE]
            # A merge only adds what is new against every parent, so merging main in adds nothing here.
            found = set.intersection(*(scan_pair(parent, commit) for parent in parents))
            findings += [(f"{commit[:12]}:{path}", line, rule) for path, line, rule in sorted(found)]
    for path, line, rule in findings:
        # Never print the value: the location and rule are enough to fix it. A path that itself holds a
        # value is withheld too, so the log does not republish it.
        shown = "<path withheld: it contains a finding>" if scan_line(path, path, entries, denylist) else path
        print(f"{shown}:{line}: {rule}")
    if findings:
        print(f"privacy scan: {len(findings)} finding(s) in added lines; remove the value or add a reviewed "
              f"entry with a reason to {ALLOWLIST} when it is not personal. The serial number of a test "
              "disk passes when it starts with NOS-. Every commit is read, so repair the commit itself "
              "before the push", file=sys.stderr)
        return 1
    print("privacy scan: no findings in added lines")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
