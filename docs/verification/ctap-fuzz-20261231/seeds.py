"""Seeds from the answers in the test, whole and cut into packets: seeds.py TEST_FILE DIRECTORY."""
import hashlib
import pathlib
import re
import sys

source, target = map(pathlib.Path, sys.argv[1:])
target.mkdir(parents=True, exist_ok=True)
for name, text in re.findall(r'const (\w+): &str =\s*"([0-9a-f]+)";', source.read_text()):
    message = bytes.fromhex(text)
    (target / name).write_bytes(b"\0" + message)
    channel = b"\1\1\1\1"
    packets = channel + b"\x90" + len(message).to_bytes(2, "big") + message[:57].ljust(57, b"\0")
    for index, start in enumerate(range(57, len(message), 59)):
        packets += channel + bytes([index]) + message[start:start + 59].ljust(59, b"\0")
    (target / f"{name}-packets").write_bytes(b"\1" + packets)
    # The authenticator data starts with the hash of the name and ends before the next field.
    if name in ("MADE", "ASSERTED"):
        start = message.index(hashlib.sha256(b"baryon-os:sign-in").digest())
        long = message[start - 3] == 0x59  # A length of two bytes.
        end = start + int.from_bytes(message[start - 1 - long:start], "big")
        (target / f"{name}-data").write_bytes(b"\3" + message[start:end])
opening = b"\xff\xff\xff\xff\x86\0\x11" + bytes(range(1, 9)) + b"\1\1\1\1\2\5\7\0\4"
(target / "length").write_bytes(b"\2\7\xff" + bytes(8))
(target / "opening").write_bytes(b"\4" + opening.ljust(64, b"\0"))
