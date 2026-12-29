"""Refuse a product image that contains a public test secret.

Test profiles seal their key state under a secret that everybody can read in this
repository. A product image with one of them would protect nothing. A finding names
the file and the secret, a missing or empty directory is refused too.

This catches a mistake in a profile, not a hidden secret. It misses a secret that is
compressed or encrypted in the file, and one that the compiler split in another way:
pieces that start 4 bytes later, 4-byte immediates, or single bytes. Compression is the
likely case, so scan the ELF files as well, before anything packs them.
"""

from collections.abc import Iterable
from pathlib import Path

# Where each secret is defined. tests/test_public_secret_scan.py fails when a source
# file defines one that is not listed here.
PUBLIC_SECRETS = {
    "sdk/examples/system/src/init.rs": b"synthetic-system-recovery-secret",
    "sdk/examples/window-session/src/project_keys.rs": b"synthetic-project-recovery-value",
}


def _contains(data: bytes, secret: bytes) -> bool:
    # The compiler may copy a constant with 8-byte immediates, so that the image never
    # holds the 32 bytes in one piece. Four pieces in one file are no coincidence.
    return all(secret[at:at + 8] in data for at in range(0, len(secret), 8))


def refuse_public_files(files: Iterable[tuple[str, Path]]) -> None:
    found = [f"{name} holds the test secret of {source}"
             for name, path in files for data in [path.read_bytes()]
             for source, secret in PUBLIC_SECRETS.items() if _contains(data, secret)]
    if found:
        raise ValueError("Public test secret in a product image: " + "; ".join(found))


def refuse_public_secrets(image: Path, elves: Path) -> None:
    """Raise ValueError when a file holds a public secret in a form that `_contains` finds.

    `image` is the directory of the image, `elves` the one of the ELF files in it, as
    the linker wrote them.
    """
    inputs = []
    for directory in (image, elves):
        files = [path for path in sorted(directory.rglob("*")) if path.is_file()]
        if not files:
            raise ValueError(f"No files to scan in {directory}")
        inputs.extend((str(path.relative_to(directory)), path) for path in files)
    refuse_public_files(inputs)
