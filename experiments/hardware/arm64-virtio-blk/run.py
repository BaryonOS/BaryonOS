"""Execute only the trusted bare AArch64 guest on a new synthetic image."""
import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from common import BUILD

PCI = "/pcie@10000000"
MAP = {
    ("/memory@40000000", "reg"): "0 40000000 0 8000000",
    (PCI, "reg"): "40 10000000 0 10000000",
    (PCI, "bus-range"): "0 ff",
    (PCI, "linux,pci-domain"): "0",
    (PCI, "ranges"): ("1000000 0 0 0 3eff0000 0 10000 2000000 0 10000000 0 10000000 0 2eff0000 "
                      "3000000 80 0 80 0 80 0"),
}
MARKERS = (b"BOOT\nECAM\nDISCOVER\nPOOL_REJECTED\nINIT\nPAIR_DEFAULT_REFUSED\nREAD\nWRITE\nFLUSH\nREADBACK\n"
           b"REUSE\nRESET\nREDISCOVER\nREINIT\nREAD2\nRESET2\n"
           b"PAIR_INIT\nPAIR_READ\nPAIR_CANARIES\nPAIR_RESET\nPAIR_REINIT\nPAIR_READ2\nPAIR_RESET2\n")
READONLY_MARKERS = (b"BOOT\nECAM\nDISCOVER\nPOOL_REJECTED\nWRITABLE_REJECTED\n"
                    b"READONLY_INIT\nREADONLY_READ\nREADONLY_REFUSED\nREADONLY_RESET\n")


def verify_map(get):
    for (node, key), expected in MAP.items():
        if get(node, key) != expected:
            raise ValueError(f"Unexpected {node} {key}")


def pair_bytes():
    return bytes((i * 17 + (i // 512) * 29 + 0x3b) & 255 for i in range(8192))


def image(written):
    data = bytearray(8 << 20)
    data[3584:4096] = b"\x6d" * 512
    data[32 * 512:48 * 512] = pair_bytes()
    if written:
        data[4096:4608] = b"\xa6" * 512
    return data


def verify(absent, uart, disk, readonly=False):
    expected = b"BOOT\nABSENT\n" if absent else READONLY_MARKERS if readonly else MARKERS
    if uart != expected:
        raise ValueError("Unexpected guest trace")
    if disk != image(not absent and not readonly):
        raise ValueError("Unexpected disk contents")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def source_files():
    paths = [ROOT / "drivers/virtio-blk", ROOT / "crates/virtio-core"]
    files = [p for base in paths for p in (base / "src").rglob("*.rs")]
    files += [base / "Cargo.toml" for base in paths]
    files += [paths[0] / "examples/arm64_blk.rs", Path(__file__).resolve(),
              Path(__file__).with_name("guest.rs").resolve(), Path(__file__).with_name("start.ld").resolve()]
    return files
def run(binary, absent, readonly=False):
    root = BUILD / "run"
    root.mkdir(exist_ok=True, parents=True)
    directory = Path(tempfile.mkdtemp(prefix="arm64-blk-", dir=root)).resolve()
    print(directory, flush=True)
    disk = directory / "synthetic.raw"
    disk.write_bytes(image(False))
    files = source_files()
    guest = directory / "guest.bin"
    guest.write_bytes(binary.read_bytes())
    with (directory / "SHA256SUMS").open("w") as hashes:
        for path in sorted(files):
            print(digest(path), path.relative_to(ROOT), sep="  ", file=hashes)
    args = ["qemu-system-aarch64", "-no-user-config", "-nodefaults", "-accel", "tcg",
            "-cpu", "cortex-a57", "-m", "128M", "-smp", "1", "-nic", "none",
            "-display", "none", "-monitor", "none", "-serial", "stdio", "-kernel", "guest.bin"]
    if not absent:
        mode = "on" if readonly else "off"
        args += ["-drive", f"if=none,id=vd,file=synthetic.raw,format=raw,readonly={mode},cache=writeback",
                 "-device", "virtio-blk-pci,drive=vd,disable-legacy=on,bus=pcie.0,addr=05.0"]

    def get(node, prop):
        return subprocess.check_output(["fdtget", "-tx", "map.dtb", node, prop], cwd=directory,
                                       timeout=5, text=True).strip()

    for boot in (False, True):
        machine = "virt-10.2" if boot else "virt-10.2,dumpdtb=map.dtb"
        output = directory / ("uart.log" if boot else "dump.log")
        with output.open("wb") as out, (directory / "stderr.log").open("ab") as err:
            subprocess.run([*args, "-machine", machine], cwd=directory, stdin=subprocess.DEVNULL,
                           stdout=out, stderr=err, timeout=15, check=True)
        if not boot:
            verify_map(get)
    verify(absent, (directory / "uart.log").read_bytes(), disk.read_bytes(), readonly)
    with (directory / "artifacts.sha256").open("w") as hashes:
        for name in ("guest.bin", "synthetic.raw", "map.dtb", "uart.log", "SHA256SUMS"):
            print(digest(directory / name), name, sep="  ", file=hashes)
    print(f"absent={absent} readonly={readonly} qemu_exit=0 disk=verified")


if __name__ == "__main__":
    binary = Path(sys.argv[1])
    run(binary, True)
    run(binary, False, readonly=True)
    run(binary, False)
