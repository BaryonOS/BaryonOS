#!/usr/bin/env python3
"""B03 PCR 13 revival probe, part 1 (open item O-1): PCR 4 prediction.

Feasibility probe, not acceptance evidence. Boots the repository-selected OVMF
(tools/common.firmware()) under QEMU/TCG with a disposable swtpm behind
tpm-crb, no network, -no-reboot, and one or two read-only virtio ESP disks
holding a loader image as EFI/BOOT/BOOTX64.EFI. No kernel is supplied, so the
loader stops after it starts; only the firmware's PCR 4 events up to and
including the boot application measurement are needed. swtpm runs with
--log level=20; the PCR_Extend commands are decoded from that log and compared
with a host-side prediction (Authenticode image digest per PE/COFF
specification plus the expected OVMF EV_EFI_ACTION and EV_SEPARATOR events).

Runs: A1 and A2 (loader A twice, determinism), B (A with one byte changed in
.rdata), BRA (B_RET on disk 1 then A on disk 2; B_RET is A with its entry
point patched to return EFI_NOT_FOUND, so the firmware falls through to A).

Usage: python3 -B pcr4_boot.py <workdir> <repo-root> <loader-A.efi>
Writes pcr4-events.json and transcript-pcr4.txt into the current directory
of the caller (the evidence directory). A failed run writes its partial output
to transcript-pcr4-failed.txt instead; raw logs stay in <workdir>.
"""
import hashlib
import json
import os
import pathlib
import re
import shutil
import socket
import struct
import subprocess
import sys
import time

ALGS = {0x0004: "sha1", 0x000B: "sha256", 0x000C: "sha384", 0x000D: "sha512"}
DLEN = {0x0004: 20, 0x000B: 32, 0x000C: 48, 0x000D: 64}
BANKS = ("sha1", "sha256", "sha384", "sha512")
CALLING = b"Calling EFI Application from Boot Option"
RETURNING = b"Returning from EFI Application from Boot Option"
SEPARATOR = bytes(4)
# movabs rax, EFI_NOT_FOUND (0x800000000000000E); ret
RET_NOT_FOUND = b"\x48\xb8" + struct.pack("<Q", 0x800000000000000E) + b"\xc3"
OUT = []


def log(line=""):
    print(line)
    OUT.append(line)


# ---------------------------------------------------------------- PE / Authenticode
def pe_layout(d):
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    assert d[pe:pe + 4] == b"PE\0\0", "not a PE image"
    coff = pe + 4
    nsec, = struct.unpack_from("<H", d, coff + 2)
    optsize, = struct.unpack_from("<H", d, coff + 16)
    opt = coff + 20
    magic, = struct.unpack_from("<H", d, opt)
    assert magic in (0x10B, 0x20B), "unknown optional header magic"
    dd = opt + (96 if magic == 0x10B else 112)  # DataDirectory
    sections = []
    for i in range(nsec):
        s = opt + optsize + 40 * i
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", d, s + 8)
        sections.append(dict(name=d[s:s + 8].rstrip(b"\0").decode(), vaddr=vaddr, vsize=vsize,
                             rptr=rptr, rsize=rsize))
    return dict(opt=opt, magic=magic, checksum=opt + 64, nrva=struct.unpack_from("<I", d, dd - 4)[0],
                cert_entry=dd + 4 * 8, headers=struct.unpack_from("<I", d, opt + 60)[0],
                entry=struct.unpack_from("<I", d, opt + 16)[0], sections=sections)


def authenticode(d, alg):
    """PE/COFF Authenticode image digest (also edk2 Tcg2Dxe MeasurePeImageAndExtend)."""
    L = pe_layout(d)
    h = hashlib.new(alg)
    h.update(d[:L["checksum"]])                            # up to CheckSum
    if L["nrva"] > 4:                                      # Certificate Table entry exists
        ce = L["cert_entry"]
        h.update(d[L["checksum"] + 4:ce])                  # skip CheckSum
        h.update(d[ce + 8:L["headers"]])                   # skip Certificate Table entry
        cert_size = struct.unpack_from("<I", d, ce + 4)[0]
    else:
        h.update(d[L["checksum"] + 4:L["headers"]])
        cert_size = 0
    hashed = L["headers"]
    for s in sorted((s for s in L["sections"] if s["rsize"]), key=lambda s: s["rptr"]):
        h.update(d[s["rptr"]:s["rptr"] + s["rsize"]])
        hashed += s["rsize"]
    if len(d) > hashed:                                    # trailing data minus attribute certificates
        extra = len(d) - cert_size - hashed
        assert extra >= 0, "certificate table larger than trailing data"
        h.update(d[hashed:hashed + extra])
    return h.digest()


def section_of(L, off):
    for s in L["sections"]:
        if s["rptr"] <= off < s["rptr"] + s["rsize"]:
            return s["name"]
    return None


def make_b(a):
    """B: one byte changed inside .rdata (last letter of the panic marker string)."""
    off = a.find(b"LOADER_PANIC") + len("LOADER_PANI")
    sec = section_of(pe_layout(a), off)
    assert sec == ".rdata" and a[off:off + 1] == b"C"
    b = bytearray(a)
    b[off] = ord("X")
    return bytes(b), f"file offset 0x{off:X} in section {sec}: 0x43 'C' -> 0x58 'X' (string LOADER_PANIC)"


def make_b_ret(a):
    """B_RET: entry point overwritten with 'return EFI_NOT_FOUND', so firmware boots the next option."""
    L = pe_layout(a)
    s = next(s for s in L["sections"] if s["vaddr"] <= L["entry"] < s["vaddr"] + s["vsize"])
    off = s["rptr"] + L["entry"] - s["vaddr"]
    b = bytearray(a)
    b[off:off + len(RET_NOT_FOUND)] = RET_NOT_FOUND
    return bytes(b), (f"entry RVA 0x{L['entry']:X} = file offset 0x{off:X} in section {s['name']}: "
                      f"{len(RET_NOT_FOUND)} bytes -> {RET_NOT_FOUND.hex()} (movabs rax, EFI_NOT_FOUND; ret)")


# ---------------------------------------------------------------- swtpm log decoding
def frames(text):
    cur = None
    for line in text.splitlines():
        m = re.match(r"\s*SWTPM_IO_(Read|Write): length (\d+)", line)
        if m:
            if cur:
                yield cur
            cur = [m.group(1), b""]
            continue
        if cur is not None and re.fullmatch(r"\s*([0-9A-F]{2} )+\s*", line):
            cur[1] += bytes.fromhex(line)
        elif cur is not None:
            yield cur
            cur = None
    if cur:
        yield cur


def decode_log(path):
    """Returns (commands, extends): commands = [(cc, rc)], extends = [(pcr, {bank: hex}, rc)]."""
    pending, commands, extends = None, [], []
    with open(path, errors="replace") as f:
        text = f.read()
    for kind, data in frames(text):
        if len(data) < 10:
            continue
        if kind == "Read":
            pending = data
            continue
        if pending is None:
            continue
        cmd, rc = pending, struct.unpack(">I", data[6:10])[0]
        pending = None
        cc = struct.unpack(">I", cmd[6:10])[0]
        commands.append((cc, rc))
        if cc == 0x182:
            pcr = struct.unpack(">I", cmd[10:14])[0]
            off = 18 + struct.unpack(">I", cmd[14:18])[0]
            count = struct.unpack(">I", cmd[off:off + 4])[0]
            off += 4
            banks = {}
            for _ in range(count):
                alg = struct.unpack(">H", cmd[off:off + 2])[0]
                banks[ALGS.get(alg, hex(alg))] = cmd[off + 2:off + 2 + DLEN[alg]].hex()
                off += 2 + DLEN[alg]
            extends.append((pcr, banks, rc))
    return commands, extends


def require_successful_extends(extends):
    failed = [(pcr, rc) for pcr, _, rc in extends if rc != 0]
    if failed:
        raise RuntimeError(f"TPM PCR_Extend failed: {failed}")
    return extends


def extend_fold(seq, alg):
    v = bytes(hashlib.new(alg).digest_size)
    for digest in seq:
        v = hashlib.new(alg, v + digest).digest()
    return v


# ---------------------------------------------------------------- boot
def ctrl_shutdown(path):
    c = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    c.connect(path)
    c.sendall(struct.pack(">I", 3))
    c.recv(4)
    c.close()


def wait_for_socket(path, process, timeout=5):
    deadline = time.monotonic() + timeout
    while not os.path.exists(path):
        returncode = process.poll()
        if returncode is not None:
            raise RuntimeError(f"swtpm exited before creating {path}: {returncode}")
        if time.monotonic() >= deadline:
            raise TimeoutError(f"timed out waiting for swtpm socket {path}")
        time.sleep(0.05)


def boot(run_dir, disks, common, timeout=300):
    """disks: [(label, image bytes)] in boot order (bootindex 1, 2, ...)."""
    shutil.rmtree(run_dir, ignore_errors=True)
    os.makedirs(run_dir)
    os.chdir(run_dir)
    code, varst = common.firmware()
    shutil.copyfile(varst, "OVMF_VARS.fd")
    os.makedirs("state")
    sw = subprocess.Popen(["swtpm", "socket", "--tpm2", "--tpmstate", "dir=state",
                           "--ctrl", "type=unixio,path=ctl.sock", "--log", "file=swtpm.log,level=20"])
    try:
        wait_for_socket("ctl.sock", sw)
    except (RuntimeError, TimeoutError):
        if sw.poll() is None:
            sw.kill()
            sw.wait()
        raise
    qemu = ["qemu-system-x86_64", "-machine", common.qemu_machine(), "-accel", "tcg", "-cpu", "qemu64",
            "-m", "256M", "-nodefaults", "-display", "none", "-nic", "none", "-no-reboot",
            "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={code}",
            "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            "-chardev", "socket,id=chrtpm,path=ctl.sock",
            "-tpmdev", "emulator,id=tpm0,chardev=chrtpm", "-device", "tpm-crb,tpmdev=tpm0",
            "-serial", "file:serial.txt",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-monitor", "unix:mon.sock,server=on,wait=off"]
    for i, (label, image) in enumerate(disks):
        os.makedirs(f"esp{i}/EFI/BOOT")
        with open(f"esp{i}/EFI/BOOT/BOOTX64.EFI", "wb") as f:
            f.write(image)
        qemu += ["-drive", f"if=none,id=esp{i},format=raw,readonly=on,file=fat:esp{i}",
                 "-device", f"virtio-blk-pci,drive=esp{i},bootindex={i + 1}"]
    q = subprocess.Popen(qemu)
    timed_out = False
    try:
        q.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        timed_out = True
        m = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        m.connect("mon.sock")
        m.sendall(b"quit\n")
        q.wait(timeout=30)
    try:
        ctrl_shutdown("ctl.sock")
    except OSError:
        pass  # swtpm usually exits together with QEMU
    try:
        sw.wait(timeout=10)
    except subprocess.TimeoutExpired:
        sw.kill()
    return q.returncode, timed_out, qemu


def main(work, repo, loader_a):
    sys.path.insert(0, os.path.join(os.path.abspath(repo), "tools"))
    import common
    evidence = os.getcwd()
    work = os.path.abspath(work)
    a = pathlib.Path(loader_a).read_bytes()
    b, b_patch = make_b(a)
    bret, bret_patch = make_b_ret(a)
    images = {"A": a, "B": b, "B_RET": bret}
    auth = {n: {alg: authenticode(img, alg) for alg in BANKS} for n, img in images.items()}
    assert auth["A"]["sha256"] != auth["B"]["sha256"] != auth["B_RET"]["sha256"]
    known = {"EV_EFI_ACTION Calling": {alg: hashlib.new(alg, CALLING).digest() for alg in BANKS},
             "EV_EFI_ACTION Returning": {alg: hashlib.new(alg, RETURNING).digest() for alg in BANKS},
             "EV_SEPARATOR 00000000": {alg: hashlib.new(alg, SEPARATOR).digest() for alg in BANKS}}
    for n in images:
        known[f"EV_EFI_BOOT_SERVICES_APPLICATION {n}"] = auth[n]

    code, _ = common.firmware()
    log("# B03 PCR 13 revival probe, part 1 (O-1): PCR 4 prediction")
    log(f"# OVMF code image: {os.path.basename(str(code))} sha256 {hashlib.sha256(pathlib.Path(code).read_bytes()).hexdigest()}")
    log(f"# QEMU machine: {common.qemu_machine()}")
    pe = pe_layout(a)
    log(f"# loader A: {len(a)} bytes, file sha256 {hashlib.sha256(a).hexdigest()}, "
        f"PE32{'+' if pe['magic'] == 0x20B else ''}, NumberOfRvaAndSizes {pe['nrva']}, "
        f"Certificate Table entry {struct.unpack_from('<II', a, pe['cert_entry'])}")
    for s in pe["sections"]:
        log(f"#   section {s['name']:<9} PointerToRawData 0x{s['rptr']:05X} SizeOfRawData {s['rsize']}")
    log(f"# loader B: {b_patch}")
    log(f"# loader B_RET: {bret_patch}")
    for n in images:
        log(f"# {n}: file sha256 {hashlib.sha256(images[n]).hexdigest()}")
        for alg in BANKS:
            log(f"#   Authenticode {alg:<6} {auth[n][alg].hex()}")
    log("# predicted event digests (sha256): "
        + "; ".join(f"{k} = {v['sha256'].hex()}" for k, v in known.items() if not k.startswith("EV_EFI_BOOT")))

    plans = {"A1": ([("A", a)], ["EV_EFI_ACTION Calling", "EV_SEPARATOR 00000000", "EV_EFI_BOOT_SERVICES_APPLICATION A"]),
             "A2": ([("A", a)], ["EV_EFI_ACTION Calling", "EV_SEPARATOR 00000000", "EV_EFI_BOOT_SERVICES_APPLICATION A"]),
             "B": ([("B", b)], ["EV_EFI_ACTION Calling", "EV_SEPARATOR 00000000", "EV_EFI_BOOT_SERVICES_APPLICATION B"]),
             "BRA": ([("B_RET", bret), ("A", a)],
                     ["EV_EFI_ACTION Calling", "EV_SEPARATOR 00000000", "EV_EFI_BOOT_SERVICES_APPLICATION B_RET",
                      "EV_EFI_ACTION Returning", "EV_EFI_ACTION Calling", "EV_EFI_BOOT_SERVICES_APPLICATION A"])}
    result = {"images": {n: {"file_sha256": hashlib.sha256(images[n]).hexdigest(), "size": len(images[n]),
                             "authenticode": {alg: auth[n][alg].hex() for alg in BANKS}} for n in images},
              "patches": {"B": b_patch, "B_RET": bret_patch}, "runs": {}}
    checks = []
    for run, (disks, expected) in plans.items():
        log(f"\n### Run {run}: disks in boot order {[d[0] for d in disks]}")
        rc, timed_out, qemu = boot(os.path.join(work, run), disks, common)
        log(f"QEMU: {' '.join(qemu)}")
        log(f"QEMU exit status {rc}, timed out: {timed_out}")
        raw = pathlib.Path("swtpm.log").read_bytes()
        log(f"raw swtpm log (not committed): {len(raw)} bytes, sha256 {hashlib.sha256(raw).hexdigest()}")
        serial = re.sub(r"\x1b\[[0-9;=?]*[A-Za-z]", "", pathlib.Path("serial.txt").read_bytes().decode(errors="replace"))
        markers = [ln.strip() for ln in serial.splitlines() if "M1:" in ln]
        bds = [ln.strip() for ln in serial.splitlines() if ln.startswith("BdsDxe:")]
        for ln in bds:
            log(f"console | {ln}")
        log(f"loader serial markers: {markers}")
        commands, extends = decode_log("swtpm.log")
        require_successful_extends(extends)
        per = {}
        for pcr, _, _ in extends:
            per[pcr] = per.get(pcr, 0) + 1
        log(f"TPM commands decoded: {len(commands)}; PCR_Extend per PCR: {dict(sorted(per.items()))}; "
            f"PCR_Event/EventSequenceComplete used: {any(cc in (0x13C, 0x185) for cc, _ in commands)}")
        pcr4 = [(banks, rc_) for pcr, banks, rc_ in extends if pcr == 4]
        labels = []
        log("PCR 4 extends (observed, firmware order):")
        for i, (banks, rc_) in enumerate(pcr4):
            label = next((k for k, v in known.items()
                          if all(banks.get(alg) == v[alg].hex() for alg in BANKS)), "UNPREDICTED")
            labels.append(label)
            log(f"  [{i}] rc=0x{rc_:03X} banks={','.join(banks)} -> {label}")
            for alg in BANKS:
                log(f"      {alg:<6} {banks.get(alg)}")
        ok_seq = labels == expected
        checks.append((f"{run}: observed PCR 4 sequence == predicted {expected}", ok_seq, str(labels)))
        log(f"** CHECK {'PASS' if ok_seq else 'FAIL'}: PCR 4 sequence matches prediction")
        observed_final = {alg: extend_fold([bytes.fromhex(b_[alg]) for b_, _ in pcr4], alg).hex() for alg in BANKS
                          if all(alg in b_ for b_, _ in pcr4)}
        predicted_final = {alg: extend_fold([known[k][alg] for k in expected], alg).hex() for alg in BANKS}
        ok_final = observed_final == predicted_final
        checks.append((f"{run}: final PCR 4 (fold of observed extends) == predicted", ok_final,
                       predicted_final["sha256"]))
        for alg in BANKS:
            log(f"final PCR 4 {alg:<6} predicted {predicted_final[alg]}")
            log(f"                   observed  {observed_final.get(alg)}")
        log(f"** CHECK {'PASS' if ok_final else 'FAIL'}: final PCR 4 equals prediction (all banks)")
        result["runs"][run] = {"boot_order": [d[0] for d in disks], "qemu_exit": rc, "timed_out": timed_out,
                               "loader_markers": markers, "bds": bds, "extend_counts": per,
                               "pcr4": [{"label": l, "digests": b_} for l, (b_, _) in zip(labels, pcr4)],
                               "pcr4_final_observed": observed_final, "pcr4_final_predicted": predicted_final,
                               "all_extends_sha256": hashlib.sha256(json.dumps(extends).encode()).hexdigest()}
    same4 = result["runs"]["A1"]["pcr4"] == result["runs"]["A2"]["pcr4"]
    checks.append(("A1 and A2 PCR 4 sequences identical (determinism)", same4, ""))
    same_all = result["runs"]["A1"]["all_extends_sha256"] == result["runs"]["A2"]["all_extends_sha256"]
    checks.append(("A1 and A2 full PCR_Extend streams identical (all PCRs)", same_all, ""))
    os.chdir(evidence)
    log("\n# SUMMARY")
    for name, ok, detail in checks:
        log(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}")
    with open("pcr4-events.json", "w") as f:
        json.dump(result, f, indent=1, sort_keys=True)
        f.write("\n")
    return 0 if all(ok for _, ok, _ in checks) else 1


def run_probe(args):
    OUT.clear()
    evidence = os.getcwd()

    def write_failed():
        try:
            os.chdir(evidence)
            with open("transcript-pcr4-failed.txt", "w") as f:
                f.write("\n".join(OUT) + "\n")
        except OSError as error:
            print(f"failed to write probe failure transcript: {error}", file=sys.stderr)

    try:
        result = main(*args)
    except BaseException:
        write_failed()
        raise
    if result:
        write_failed()
        return result
    os.chdir(evidence)
    with open("transcript-pcr4.txt", "w") as f:
        f.write("\n".join(OUT) + "\n")
    return result


if __name__ == "__main__":
    sys.exit(run_probe(sys.argv[1:4]))
