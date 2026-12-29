"""Trusted ARM RNG transport fixture: known bytes are never production entropy."""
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
MARKERS = (b"BOOT\nECAM\nDISCOVER\nPOOL_REJECTED\nINIT\nLENGTHS_REFUSED\n"
           b"TRANSFER_REUSE\nRESET\nREDISCOVER\nREINIT\nTRANSFER2\nRESET2\n")
def verify_map(get):
    for (node, key), expected in MAP.items():
        if get(node, key) != expected:
            raise ValueError(f"Unexpected {node} {key}")


def material():
    return bytes((i ^ (i >> 8)) & 255 for i in range(65536))
def verify(absent, uart, data):
    if uart != (b"BOOT\nABSENT\n" if absent else MARKERS):
        raise ValueError("Unexpected guest trace")
    if data != material():
        raise ValueError("Changed fixture material")
def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def source_files():
    paths = [ROOT / "drivers/virtio-rng", ROOT / "crates/virtio-core"]
    files = [p for base in paths for p in (base / "src").rglob("*.rs")]
    files += [base / "Cargo.toml" for base in paths]
    files += [paths[0] / "examples/arm64_rng.rs", ROOT / "Cargo.lock",
              ROOT / "rust-toolchain.toml", Path(__file__).resolve(),
              Path(__file__).with_name("guest.rs").resolve(), Path(__file__).with_name("start.ld").resolve()]
    return files
def run(binary, absent):
    root = BUILD / "run"
    root.mkdir(exist_ok=True, parents=True)
    directory = Path(tempfile.mkdtemp(prefix="arm64-rng-", dir=root)).resolve()
    print(directory, flush=True)
    provider = directory / "known.bin"
    provider.write_bytes(material())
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
        args += ["-object", "rng-random,id=source,filename=known.bin",
                 "-device", "virtio-rng-pci,rng=source,disable-legacy=on,bus=pcie.0,addr=06.0,max-bytes=1048576,period=1000"]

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
    verify(absent, (directory / "uart.log").read_bytes(), provider.read_bytes())
    with (directory / "artifacts.sha256").open("w") as hashes:
        for name in ("guest.bin", "known.bin", "map.dtb", "uart.log", "SHA256SUMS"):
            print(digest(directory / name), name, sep="  ", file=hashes)
    print(f"absent={absent} qemu_exit=0 known_bytes=verified")


if __name__ == "__main__":
    binary = Path(sys.argv[1])
    run(binary, True)
    run(binary, False)
