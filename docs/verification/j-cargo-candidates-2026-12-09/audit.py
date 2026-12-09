#!/usr/bin/env python3
"""Attribute published bytes to the nine unresolved J-20 Cargo candidates.

Run with pyelftools 0.32, for example:
  uv run --no-project --with pyelftools==0.32 python -I audit.py --published DIR \
      --map-build DIR --debug-build DIR --registry DIR --write|--check
"""
import argparse, collections, hashlib, json, re, struct, subprocess, sys
from pathlib import Path
from elftools.elf.elffile import ELFFile

HERE = Path(__file__).resolve().parent
RESULT = HERE / "result.json"
PUBLISHED = {
    "keyring-service.elf": "4bccae8d4b8f195f96dc5c20ae78ce27a6a67e57449fce159d4bffef3d5a4288",
    "materiaal-app.elf": "f60aadf79ae48d4ccdea237ab2abdab6462a65f74fe4f795c2d683997d029476",
    "kernel.elf": "486a403b1da4310fadfb010393778ee60398e8e6b7238589bb12eaf6d06fcf9a",
    "BOOTX64.EFI": "7605019d8060e46a93c8aaed06f5644c7ec5852f315a4934189f17b2176934d2",
}
BUILT = {  # published name -> path below a build target root
    "keyring-service.elf": "materiaal-keyring/x86_64-unknown-none/release/keyring-service",
    "materiaal-app.elf": "materiaal-materiaal/x86_64-unknown-none/release/materiaal-app",
}
MAPS = {"keyring-service.elf": "keyring_service.map", "materiaal-app.elf": "materiaal_app.map"}
REGISTRY_CANDIDATES = ["block-buffer-0.12.1", "cfg-if-1.0.5", "cmov-0.5.4", "cpufeatures-0.3.1",
                       "ctutils-0.4.7", "hybrid-array-0.4.15", "inout-0.2.6", "r-efi-7.2.0"]
CRATE_SYMBOLS = {"block-buffer": "block_buffer", "cfg-if": "cfg_if", "cmov": "cmov",
                 "cpufeatures": "cpufeatures", "ctutils": "ctutils", "hybrid-array": "hybrid_array",
                 "inout": "inout", "nieuw-os-catalog-client": "nieuw_os_catalog_client"}
REG = re.compile(r"/registry/src/[^/]+/([A-Za-z0-9_.-]+?)-(\d+\.\d+\.\d+[^/]*)/")


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def crate_of(path):
    m = REG.search(path)
    if m:
        return f"{m.group(1)}-{m.group(2)}"
    if path.startswith("/rustc/") or "/library/" in path:
        return "toolchain"
    if path.startswith("/nieuw-os/"):
        return "project:" + path[len("/nieuw-os/"):].split("/src/")[0]
    return "other"


def alloc_sections(path):
    data = Path(path).read_bytes()
    with open(path, "rb") as f:
        return {s.name: (s["sh_addr"], hashlib.sha256(b"" if s["sh_type"] == "SHT_NOBITS" else
                         data[s["sh_offset"]:s["sh_offset"] + s["sh_size"]]).hexdigest())
                for s in ELFFile(f).iter_sections() if s["sh_flags"] & 2}


def text(path):
    with open(path, "rb") as f:
        s = ELFFile(f).get_section_by_name(".text")
        return s["sh_addr"], s.data()


def line_rows(path):
    """Line-table rows whose code range lies inside .text, as (start, end, crate, file)."""
    out = []
    with open(path, "rb") as f:
        elf = ELFFile(f)
        sec = elf.get_section_by_name(".text")
        lo, hi = sec["sh_addr"], sec["sh_addr"] + sec["sh_size"]
        dwarf = elf.get_dwarf_info()
        for cu in dwarf.iter_CUs():
            comp = cu.get_top_DIE().attributes.get("DW_AT_comp_dir")
            comp = comp.value.decode() if comp else ""
            prog = dwarf.line_program_for_CU(cu)
            head = prog.header
            v5 = head["version"] >= 5
            dirs = [d.decode() if isinstance(d, bytes) else d for d in head["include_directory"]]

            def name(i):
                ent = head["file_entry"][i if v5 else i - 1]
                base = dirs[ent.dir_index] if v5 else (comp if ent.dir_index == 0 else dirs[ent.dir_index - 1])
                n = ent.name.decode()
                p = n if n.startswith("/") else f"{base}/{n}"
                return p if p.startswith("/") else f"{comp}/{p}"

            prev = None
            for entry in prog.get_entries():
                st = entry.state
                if st is None:
                    continue
                if prev and lo <= prev[0] < hi and st.address > prev[0]:
                    out.append((prev[0], min(st.address, hi), crate_of(prev[1]), prev[1]))
                prev = None if st.end_sequence else (st.address, name(st.file))
    return out


def map_entries(path):
    """Input sections of a lld map as (address, size, input) with paths reduced to file names."""
    rows = []
    for line in Path(path).read_text().splitlines():
        p = line.split(None, 4)
        if len(p) == 5 and re.fullmatch(r"[0-9a-f]+", p[0]) and ":(" in p[4]:
            rows.append((int(p[0], 16), int(p[2], 16), p[4].rsplit("/", 1)[-1]))
    return rows


def map_crate_bytes(rows):
    total = collections.Counter()
    for _, size, src in rows:
        m = re.match(r"lib([A-Za-z0-9_]+)-[0-9a-f]+\.rlib\(", src) or re.match(r"([A-Za-z0-9_]+)\.", src)
        if m:
            total[m.group(1)] += size
    return dict(sorted(total.items()))


def count_instructions(path, names):
    dis = subprocess.check_output(["objdump", "-d", str(path)], text=True)
    return {n: len(re.findall(rf"\t{n}\b", dis)) for n in names}


def audit(a):
    pub = Path(a.published)
    res = {"schema": "baryonos.j-cargo-candidates.v1", "source_commit": "7c42143e63d06b5487a0a48542f97f59f6082bb0",
           "published_sha256": {}, "map_build_identical": {}, "map_candidate_input_bytes": {},
           "keyring_debug": {}, "materiaal_debug": {}, "instructions": {}, "source_checks": {}, "r_efi_loader": {}}
    for n, h in PUBLISHED.items():
        got = sha(pub / n)
        assert got == h, f"published {n} hash {got}"
        res["published_sha256"][n] = got
    for n, rel in BUILT.items():
        same = sha(Path(a.map_build) / rel) == PUBLISHED[n]
        assert same, f"map build of {n} is not byte-identical"
        res["map_build_identical"][n] = same
        crates = map_crate_bytes(map_entries(Path(a.map_build) / "maps" / MAPS[n]))
        res["map_candidate_input_bytes"][n] = {c: crates.get(s, 0) for c, s in CRATE_SYMBOLS.items()}
        res.setdefault("map_linked_crates", {})[n] = sorted(crates)
        assert crates.get("core"), "map positive control missing"

    # keyring-service: debug build whose loaded sections equal the published file.
    kdbg = Path(a.debug_build) / BUILT["keyring-service.elf"]
    assert alloc_sections(kdbg) == alloc_sections(pub / "keyring-service.elf"), "keyring debug build differs"
    per = collections.defaultdict(lambda: [0, 0])
    for s, e, c, _ in line_rows(kdbg):
        per[c][0] += 1
        per[c][1] += e - s
    res["keyring_debug"] = {"loaded_sections_identical": True,
                            "rows_bytes": {c: {"rows": v[0], "bytes": v[1]} for c, v in sorted(per.items())
                                           if c != "other"}}
    assert per["sha2-0.11.1"][1] > 0, "line-table positive control missing"

    # materiaal-app: debug build differs in .text; bind the catalog-client rows to identical functions.
    mdbg = Path(a.debug_build) / BUILT["materiaal-app.elf"]
    (pa, pt), (da, dt) = text(pub / "materiaal-app.elf"), text(mdbg)
    assert pa == da and len(pt) == len(dt)
    diff = [i for i in range(len(pt)) if pt[i] != dt[i]]
    funcs = [(addr, size) for addr, size, src in map_entries(Path(a.map_build) / "maps" / MAPS["materiaal-app.elf"])
             if ":(.text" in src]
    rows = []
    for s, e, c, f in line_rows(mdbg):
        if c != "project:sdk/catalog-client":
            continue
        fn = next((x for x in funcs if x[0] <= s < x[0] + x[1]), None)
        same = fn is not None and pt[fn[0] - pa:fn[0] - pa + fn[1]] == dt[fn[0] - pa:fn[0] - pa + fn[1]]
        rows.append({"start": hex(s), "bytes": e - s, "file": "sdk/catalog-client/src/" + f.rsplit("/", 1)[-1],
                     "function": hex(fn[0]) if fn else None, "function_size": fn[1] if fn else None,
                     "function_bytes_identical": same})
    assert rows and all(r["function_bytes_identical"] for r in rows), "catalog-client rows not bound"
    res["materiaal_debug"] = {"text_differing_bytes": len(diff),
                              "text_differing_addresses": [hex(pa + i) for i in diff],
                              "catalog_client_rows": rows}

    for n in ("keyring-service.elf", "materiaal-app.elf"):
        res["instructions"][n] = count_instructions(pub / n, ["cpuid", "xgetbv"])
        assert not any(res["instructions"][n].values()), f"CPUID path present in {n}"

    reg = Path(a.registry)
    cfg_if = (reg / "cfg-if-1.0.5/src/lib.rs").read_text()
    x86 = (reg / "cpufeatures-0.3.1/src/x86.rs").read_text()
    # the only other top-level item is the #[cfg(test)] module
    top_items = [i for i in re.findall(r"^(?:pub )?(?:fn|struct|enum|static|const|impl|mod)\b.*", cfg_if, re.M)
                 if i != "mod tests {"]
    users = {c: [str(p.relative_to(reg)) for p in sorted((reg / c / "src").rglob("*.rs"))
                 if "cpufeatures::new!" in p.read_text()]
             for c in ("sha2-0.11.1", "chacha20-0.10.2", "poly1305-0.9.1")}
    res["source_checks"] = {
        "cfg_if_top_level_items_other_than_macro": len(top_items),
        "cpufeatures_none_target_returns_false": bool(re.search(
            r'#\[cfg\(any\(target_env = "sgx", target_os = "none", target_os = "uefi"\)\)\]\s*false\s', x86)),
        "cpufeatures_new_invocations": users,
        "source_sha256": {c: sha(reg / c / "src/lib.rs") for c in REGISTRY_CANDIDATES},
    }
    assert top_items == [] and res["source_checks"]["cpufeatures_none_target_returns_false"]

    efi = (pub / "BOOTX64.EFI").read_bytes()
    guid = {"loaded_image": (0x5B1B31A1, 0x9562, 0x11D2, "8e3f00a0c969723b"),
            "simple_file_system": (0x964E5B22, 0x6459, 0x11D2, "8e3900a0c969723b"),
            "acpi_20": (0x8868E871, 0xE4F1, 0x11D3, "bc220080c73c8881"),
            "acpi_10": (0xEB9D2D30, 0x2D88, 0x11D3, "9a160090273fc14d")}
    res["r_efi_loader"] = {
        "guid_halves_found": {k: {"first8": efi.count(struct.pack("<IHH", *v[:3])),
                                  "last8": efi.count(bytes.fromhex(v[3])),
                                  "data1": efi.count(struct.pack("<I", v[0]))} for k, v in guid.items()},
        "signatures_found": {k: efi.count(struct.pack("<Q", v)) for k, v in
                             {"SYSTEM_TABLE_SIGNATURE": 0x5453595320494249,
                              "RUNTIME_SERVICES_SIGNATURE": 0x56524553544E5552,
                              "BOOT_SERVICES_SIGNATURE": 0x56524553544F4F42}.items()},
    }
    assert res["r_efi_loader"]["guid_halves_found"]["loaded_image"]["first8"] == 1

    kb = res["keyring_debug"]["rows_bytes"]

    def inl(name):
        return kb.get(name, {}).get("bytes", 0) > 0
    res["classifications"] = {
        "block-buffer": "bundled-inlined" if inl("block-buffer-0.12.1") else "unexpected",
        "cmov": "bundled-inlined" if inl("cmov-0.5.4") else "unexpected",
        "ctutils": "bundled-inlined" if inl("ctutils-0.4.7") else "unexpected",
        "hybrid-array": "bundled-inlined" if inl("hybrid-array-0.4.15") else "unexpected",
        "inout": "bundled-inlined" if inl("inout-0.2.6") else "unexpected",
        "cfg-if": "build-only-macro" if not inl("cfg-if-1.0.5") else "unexpected",
        "cpufeatures": "macro-expansion-not-separable" if not inl("cpufeatures-0.3.1") else "unexpected",
        "nieuw-os-catalog-client": "bundled-inlined",
        "r-efi": "bundled-constants",
    }
    assert "unexpected" not in res["classifications"].values()
    return res


def main():
    p = argparse.ArgumentParser()
    for k in ("published", "map-build", "debug-build", "registry"):
        p.add_argument("--" + k, required=True)
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--write", action="store_true")
    g.add_argument("--check", action="store_true")
    a = p.parse_args()
    res = json.dumps(audit(a), indent=2, sort_keys=True) + "\n"
    for bad in ("/home/", "/tmp/", "scratch"):
        assert bad not in res, f"local path in result: {bad}"
    if a.write:
        RESULT.write_text(res)
    elif RESULT.read_text() != res:
        sys.exit("result.json differs from a fresh audit")
    print("ok")


if __name__ == "__main__":
    main()
