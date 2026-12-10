#!/usr/bin/env python3
"""Map every FFS file in an exact OVMF image to edk2 .inf files by FILE_GUID.

Usage: map_sources.py <OVMF_CODE_4M.fd> <edk2_2024.02.orig.tar.xz>
                      <edk2_2024.02-2ubuntu0.10.debian.tar.xz> > j20-ovmf-source-map.json
Firmware layout: PI spec vol. 3 (FV header, FFS file and section headers).
All inputs are pinned to the hashes recorded in docs/legal/j10-f2-ovmf-source.md;
any other input exits 1 without output.
"""
import json, lzma, re, struct, sys, tarfile, uuid, hashlib
from pathlib import Path

FIRMWARE_SHA256 = "ad23261d43116abc3747d59a7837fbf578c9586a8993f4eeba064cd07eccb083"
SOURCE_TAR_SHA256 = "3986e42620845cf799ed2cc863fe97603a433e64842e335fe8f4746d9b3b5b21"
DEBIAN_TAR_SHA256 = "590bbf0244e81e689ce325304c45fe20ac2d5ad9682470e3bc84352e2b1970fd"
OPENSSL_VERSION = re.compile(rb"openssl-version\x00(\d+\.\d+\.\d+)\x00")
LZMA_GUID = uuid.UUID("EE4E5898-3914-4259-9D6E-DC7BD79403CF")
FFS_PAD = 0xF0


def guid(b):
    return str(uuid.UUID(bytes_le=bytes(b))).upper()


def sections(data, out, path):
    off = 0
    while off + 4 <= len(data):
        size = int.from_bytes(data[off:off + 3], "little")
        stype = data[off + 3]
        hdr = 4
        if size == 0xFFFFFF:
            size, hdr = struct.unpack_from("<I", data, off + 4)[0], 8
        if size < hdr or off + size > len(data):
            raise ValueError(f"bad section at {path}+{off:#x}")
        body = data[off + hdr:off + size]
        if stype == 0x15:  # USER_INTERFACE
            out["name"] = body.decode("utf-16-le").rstrip("\0")
        elif stype == 0x17:  # FIRMWARE_VOLUME_IMAGE
            volumes(body, out.setdefault("children", []), path + "/fv")
        elif stype == 0x02:  # GUID_DEFINED
            g = uuid.UUID(bytes_le=bytes(body[:16]))
            doff = struct.unpack_from("<H", body, 16)[0] - hdr
            if g != LZMA_GUID:
                raise ValueError(f"unhandled GUID-defined section {g} at {path}")
            sections(lzma.decompress(body[doff:], format=lzma.FORMAT_ALONE), out, path + "/lzma")
        elif stype in (0x10, 0x11, 0x12, 0x13, 0x14, 0x18, 0x19, 0x1B, 0x1C):
            out.setdefault("section_types", []).append(stype)
            if stype == 0x10:  # PE32: OpenSSL provider parameter "openssl-version"
                for v in OPENSSL_VERSION.findall(body):
                    out.setdefault("openssl_version", set()).add(v.decode())
        else:
            raise ValueError(f"unhandled section type {stype:#x} at {path}")
        off = (off + size + 3) & ~3


def files(fv, hlen, out, path):
    off = (hlen + 7) & ~7
    while off + 24 <= len(fv):
        if fv[off:off + 24] == b"\xff" * 24:
            break
        ftype, attr = fv[off + 18], fv[off + 19]
        size = int.from_bytes(fv[off + 20:off + 23], "little")
        hdr = 24
        if attr & 0x01:  # FFS_ATTRIB_LARGE_FILE
            size, hdr = struct.unpack_from("<Q", fv, off + 24)[0], 32
        if size < hdr or off + size > len(fv):
            raise ValueError(f"bad file at {path}+{off:#x}")
        if ftype != FFS_PAD:
            ent = {"guid": guid(fv[off:off + 16]), "type": ftype}
            if ftype not in (0x01, 0x02):  # RAW and FREEFORM carry no sections we need
                sections(fv[off + hdr:off + size], ent, path + "/" + ent["guid"])
            out.append(ent)
        off = (off + size + 7) & ~7


def volumes(data, out, path, scan=False):
    off = 0
    while off + 0x40 <= len(data):
        if data[off + 0x28:off + 0x2C] != b"_FVH":
            if not scan:
                raise ValueError(f"no FV header at {path}+{off:#x}")
            off += 0x1000
            continue
        length = struct.unpack_from("<Q", data, off + 0x20)[0]
        hlen = struct.unpack_from("<H", data, off + 0x30)[0]
        ext = struct.unpack_from("<H", data, off + 0x34)[0]
        fv = data[off:off + length]
        if ext:  # skip the extended header before the first file
            hlen = ext + struct.unpack_from("<I", fv, ext + 16)[0]
        vol = {"offset": off, "length": length, "fs_guid": guid(fv[0x10:0x20]), "files": []}
        files(fv, hlen, vol["files"], f"{path}@{off:#x}")
        out.append(vol)
        off += length
        if not scan:
            break


def inf_index(tar_path):
    idx = {}
    rx = re.compile(rb"^\s*FILE_GUID\s*=\s*([0-9A-Fa-f-]{36})", re.M)
    bn = re.compile(rb"^\s*BASE_NAME\s*=\s*(\S+)", re.M)
    with tarfile.open(tar_path) as t:
        for m in t:
            if m.isfile() and m.name.endswith(".inf"):
                txt = t.extractfile(m).read()
                g = rx.search(txt)
                if g:
                    b = bn.search(txt)
                    idx.setdefault(g.group(1).decode().upper(), []).append(
                        {"inf": m.name.split("/", 1)[1], "base_name": b.group(1).decode() if b else None})
    return idx


APRIORI = {"1B45CC0A-156A-428A-AF62-49864DA0E6E6": "gPeiAprioriFileNameGuid (MdePkg.dec)",
           "FC510EE7-FFDC-11D4-BD41-0080C73C8881": "gAprioriGuid (MdePkg.dec)"}


def fdf_infs(tar_path, root="OvmfPkg/OvmfPkgX64"):
    """Return ({INF path: enclosing !if conditions}, FILE_GUID overrides) from the exact source tar.

    !include files are expanded; !if conditions are recorded, not evaluated.
    """
    with tarfile.open(tar_path) as t:
        top = t.next().name.split("/")[0]
        read = lambda n: t.extractfile(f"{top}/{n}").read().decode()
        dsc = read(root + ".dsc")
        defs = {k: v.upper() for k, v in re.findall(r"DEFINE\s+(\w+)\s*=\s*([0-9A-Fa-f-]{36})", dsc)}
        listed, overrides, conds = {}, {}, []

        def walk(name):
            for line in read(name).splitlines():
                line = line.split("#", 1)[0].strip()
                if line.startswith("!include"):
                    walk(line.split(None, 1)[1])
                elif line.startswith("!if"):
                    conds.append(line)
                elif line.startswith("!else"):
                    conds[-1] = "NOT(" + conds[-1] + ")"
                elif line.startswith("!endif"):
                    conds.pop()
                else:
                    m = re.match(r"INF\s+(.*?)(\S+\.inf)$", line)
                    if m:
                        listed.setdefault(m.group(2), []).append(list(conds))
                        o = re.search(r"FILE_GUID\s*=\s*\$\((\w+)\)", m.group(1))
                        if o:
                            overrides[defs[o.group(1)]] = m.group(2)
        walk(root + ".fdf")
    return listed, overrides


def debian_patches(tar_path):
    """Return [(patch, [touched paths])] in debian/patches/series order."""
    with tarfile.open(tar_path) as t:
        read = lambda n: t.extractfile(n).read().decode("utf-8", "replace")
        series = [l.split()[0] for l in read("debian/patches/series").splitlines()
                  if l.strip() and not l.startswith("#")]
        out = []
        for name in series:
            # strip "b/" or a versioned top directory such as "openssl-3.0.2/" or "edk2-2024.02/"
            paths = re.findall(r"^\+\+\+ (?:b/|[A-Za-z0-9]+-[0-9][^/]*/)?(\S+)",
                               read("debian/patches/" + name), re.M)
            out.append((name, sorted({x for x in paths if x != "/dev/null"})))
    return out


def flatten(vols, depth=0):
    for v in vols:
        for f in v["files"]:
            yield depth, f
            yield from flatten(f.get("children", []), depth + 1)


def main():
    fd, tar, deb = sys.argv[1], sys.argv[2], sys.argv[3]
    data = Path(fd).read_bytes()
    tar_sha = hashlib.sha256(Path(tar).read_bytes()).hexdigest()
    deb_sha = hashlib.sha256(Path(deb).read_bytes()).hexdigest()
    if (hashlib.sha256(data).hexdigest(), tar_sha, deb_sha) != (FIRMWARE_SHA256, SOURCE_TAR_SHA256, DEBIAN_TAR_SHA256):
        sys.exit("input hash differs from the F2 record")
    vols = []
    volumes(data, vols, "flash", scan=True)
    idx = inf_index(tar)
    listed, overrides = fdf_infs(tar)
    rows, scanned = [], sum(v["length"] for v in vols)
    for depth, f in flatten(vols):
        if "children" in f and "name" not in f:
            continue  # FV container file, its contents are listed
        cands = [c["inf"] for c in idx.get(f["guid"], [])]
        if f["guid"] in overrides:
            res, how = overrides[f["guid"]], "fdf-file-guid-override"
        elif len(cands) == 1:
            res, how = cands[0], "inf-file-guid"
        elif f["guid"] in APRIORI:
            res, how = None, "apriori-list: " + APRIORI[f["guid"]]
        else:
            hit = [c for c in cands if c in listed]
            res, how = (hit[0], "inf-file-guid+fdf") if len(hit) == 1 else (None, "unresolved")
        rows.append({"guid": f["guid"], "ffs_type": f["type"], "ui_name": f.get("name"), "depth": depth,
                     "inf": res, "resolution": how, "guid_candidates": cands,
                     "openssl_version_strings": sorted(f.get("openssl_version", ()))})
    mapped = {r["inf"] for r in rows if r["inf"]}
    dirs = {i.rsplit("/", 1)[0] + "/": i for i in mapped}
    patches = []
    for name, paths in debian_patches(deb):
        mods = sorted({dirs[d] for x in paths for d in dirs if x.startswith(d)})
        patches.append({"patch": name, "paths": paths, "mapped_module_dirs_touched": mods})
    print(json.dumps({
        "schema": "baryonos.j20-ovmf-source-map.v1",
        "firmware_sha256": FIRMWARE_SHA256,
        "firmware_source_package": "Ubuntu edk2/ovmf 2024.02-2ubuntu0.10",
        "source_tar": "edk2_2024.02.orig.tar.xz",
        "source_tar_sha256": SOURCE_TAR_SHA256,
        "debian_tar": "edk2_2024.02-2ubuntu0.10.debian.tar.xz",
        "debian_tar_sha256": DEBIAN_TAR_SHA256,
        "debian_patches": patches,
        "evidence_limit": "Maps FFS files to edk2 .inf files by FILE_GUID and the OvmfPkgX64 FDF. "
                          "Debian patches are matched by path, not applied; FDF/DSC build options are not evaluated, "
                          "statically linked library instances are not resolved and licence compliance is not established.",
        "flash_bytes": len(data), "fv_bytes_parsed": scanned,
        "flash_volumes": [{k: v[k] for k in ("offset", "length", "fs_guid")} for v in vols],
        "fdf": "OvmfPkg/OvmfPkgX64.fdf",
        "fdf_inf_lines_not_in_binary": {k: listed[k] for k in sorted(set(listed) - mapped)},
        "binary_infs_not_in_fdf": sorted(mapped - set(listed)),
        "unresolved": [r["guid"] for r in rows if r["resolution"] == "unresolved"],
        "files": rows}, indent=1))


if __name__ == "__main__":
    main()
