"""Remove encryption and hashes from a copy of the reader (argument: its src).

Without this, almost every changed input stops at the first tag or hash.
"""
import sys
from pathlib import Path


def swap(path, pairs):
    text = path.read_text()
    for start, end, new in pairs:
        assert text.count(start) == 1, start
        i = text.index(start)
        j = text.index(end, i)
        text = text[:i] + new + text[j:]
    path.write_text(text)


src = Path(sys.argv[1])
swap(src / "lib.rs", [
    ("blake3::hash(data).into()", "\n", "{\n        let _ = data;\n        [0; 32]\n    }"),
    ("hasher.finalize().as_bytes() != &f[136..168]", " {", "{\n                let _ = hasher.finalize();\n                false\n            }"),
    ("    let nonce = Nonce::from(bytes::<12>(&d, 0));\n    let tag = Tag::from", "    Ok(Zeroizing::new(d[12..n - 16]", "    let _ = (key, aad);\n    d[0] = d[0];\n"),
    ("    let tag = ChaCha20Poly1305::new((&**key).into())\n        .encrypt", "    d[n - 16..n].copy_from_slice(&tag);", "    let _ = (nonce, key, aad);\n    let tag = [0u8; 16];\n"),
])
swap(src / "snapshot.rs", [
    ("        XChaCha20Poly1305::new((&*self.wrapping).into())\n            .decrypt", "        Ok(derive(&master, domain))", "        master[0] ^= id[0];\n"),
])
