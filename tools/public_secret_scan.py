"""Refuse a product image that contains a public test secret.

Test profiles seal their key state under a secret that everybody can read in this
repository. A product image with one of them would protect nothing. A finding names
the file and the secret, a missing or empty image directory is refused too.
"""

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


def refuse_public_secrets(image: Path) -> None:
    """Raise ValueError unless every file of `image` was read and holds no public secret."""
    files = [path for path in sorted(image.rglob("*")) if path.is_file()]
    if not files:
        raise ValueError(f"No image files to scan in {image}")
    found = [f"{path.relative_to(image)} holds the test secret of {source}"
             for path in files for data in [path.read_bytes()]
             for source, secret in PUBLIC_SECRETS.items() if _contains(data, secret)]
    if found:
        raise ValueError("Public test secret in a product image: " + "; ".join(found))
