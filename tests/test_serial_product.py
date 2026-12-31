"""#1888: compile actual serial logic with host-only PIO/terminal adapters.

This establishes branching, bounded polling and latching, not native UART behavior.
"""
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
RUSTC = Path.home() / ".rustup/toolchains/1.101.0-x86_64-unknown-linux-gnu/bin/rustc"


def replace_body(source, signature, body):
    start = source.index(signature)
    opening = source.index("{", start)
    depth = 1
    end = opening + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[:opening + 1] + body + source[end - 1:]


HARNESS = r'''
extern crate self as boot_protocol;
use std::sync::atomic::{AtomicUsize, AtomicBool, Ordering::Relaxed};
static READS: AtomicUsize = AtomicUsize::new(0);
static WRITES: AtomicUsize = AtomicUsize::new(0);
static MODE: AtomicUsize = AtomicUsize::new(0);
static RESETTING: AtomicBool = AtomicBool::new(false);
pub mod session { pub enum State { Failed } }
pub mod m2 { pub mod session {
    pub fn resetting() -> bool { crate::RESETTING.load(crate::Relaxed) }
    pub fn end(_: crate::session::State, _: &[u8]) {}
} }
/// Whether HW-INV has a picture (issue 2286), which then replaces the port.
static PICTURE: AtomicBool = AtomicBool::new(PRODUCT);
mod screen {
    pub fn stopped(_: &[u8]) {}
    pub fn write(_: &[u8]) {}
    pub fn replaces_serial() -> bool { crate::PICTURE.load(crate::Relaxed) }
}
mod inventory_screen {
    pub fn stopped(_: &[u8]) {}
    pub fn handed_over() -> bool { crate::PICTURE.load(crate::Relaxed) }
}
fn read_port(port: u16) -> u8 {
    assert_eq!(port, 0x3fd);
    let n = READS.fetch_add(1, Relaxed);
    match MODE.load(Relaxed) { 1 if n >= 3 => 0x20, 2 if n == 0 => 0x20, _ => 0 }
}
fn write_port(port: u16, _: u8) {
    assert!((0x3f8..=0x3fc).contains(&port));
    WRITES.fetch_add(1, Relaxed);
}
fn terminal(f: impl FnOnce()) {
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("exit returned");
    let message = error.downcast_ref::<String>().map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied()).unwrap_or("");
    assert!(message.starts_with("host terminal "), "unexpected failure: {message}");
}
fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let mode: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    MODE.store(mode, Relaxed);
    if mode == 1 {
        serial::write(b"AB");
        assert_eq!(READS.load(Relaxed), 5);
        assert_eq!(WRITES.load(Relaxed), 2);
        serial::init();
        assert_eq!(WRITES.load(Relaxed), 9);
    } else if mode == 3 {
        RESETTING.store(true, Relaxed);
        serial::write(b"A");
        assert_eq!(READS.load(Relaxed), 1_000_000);
        RESETTING.store(false, Relaxed);
        terminal(|| serial::write(b"B"));
        assert_eq!(READS.load(Relaxed), 2_000_000);
    } else if mode == 4 {
        // The port died before it was known that there is no picture.
        serial::write(b"A");
        REQUIRE
        PICTURE.store(false, Relaxed);
        terminal(|| { REQUIRE });
    } else if PRODUCT {
        serial::write(b"AB");
        assert_eq!(READS.load(Relaxed), 1_000_000 + usize::from(mode == 2));
        assert_eq!(WRITES.load(Relaxed), usize::from(mode == 2));
        let reads = READS.load(Relaxed);
        let writes = WRITES.load(Relaxed);
        serial::init(); serial::write(b"later"); serial::decimal(42);
        CALL_HELPERS
        terminal(|| serial::fail(b"HOST"));
        terminal(|| serial::exit(0x11));
        assert_eq!(READS.load(Relaxed), reads);
        assert_eq!(WRITES.load(Relaxed), writes);
    } else {
        terminal(|| serial::write(b"AB"));
        assert_eq!(READS.load(Relaxed), 1_000_000 + usize::from(mode == 2));
        serial::init();
        assert_eq!(WRITES.load(Relaxed), 7 + usize::from(mode == 2));
        terminal(|| serial::write(b"B"));
        assert_eq!(READS.load(Relaxed), 2_000_000 + usize::from(mode == 2));
        terminal(|| serial::fail(b"HOST"));
        terminal(|| serial::exit(0x11));
    }
}
'''


@unittest.skipUnless(RUSTC.is_file(), "Pinned Rust 1.101.0 host compiler unavailable")
class SerialProductTests(unittest.TestCase):
    def run_profile(self, relative, features, product, modes, virtual=True):
        source = (ROOT / relative).read_text()
        source = replace_body(source, "fn out8(", "crate::write_port(port, value);")
        source = replace_body(source, "fn in8(", "crate::read_port(port)")
        source = replace_body(source, "fn virtual_machine(", str(virtual).lower())
        source = replace_body(source, "pub fn exit(", 'panic!("host terminal {}", value);')
        with tempfile.TemporaryDirectory(prefix="baryon-uart-host-") as temporary:
            path = Path(temporary)
            src = path / "main.rs"
            helpers = ('serial::hex(b"HOST", 42); serial::write_terminal(b"HOST");'
                       if relative.startswith("kernel/") else 'serial::hex(42); serial::bytes_hex(b"HOST");')
            src.write_text(f"const PRODUCT: bool = {str(product).lower()};\n" + HARNESS.replace("CALL_HELPERS", helpers).replace(
                               "REQUIRE", "serial::require();" if "native-hw-inventory" in features else "")
                           + "\nmod serial {\n" + source + "\n}\n")
            args = [str(RUSTC), "--edition=2021", "-Awarnings", str(src), "-o", str(path / "probe")]
            # In Cargo.toml the inventory brings the text on the picture.
            for feature in [*features, *["firmware-screen"] * ("native-hw-inventory" in features)]:
                args += ["--cfg", f'feature="{feature}"']
            compiled = subprocess.run(args, capture_output=True, text=True, timeout=30)
            self.assertEqual(compiled.returncode, 0, compiled.stderr)
            for mode in modes:
                result = subprocess.run([str(path / "probe"), str(mode)], capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 0, (relative, features, mode, result.stderr))

    def test_kernel_product_survives_and_latches_stuck_or_midstream_uart(self):
        for features in [["native-window-session-product"], ["native-window-session-product", "automatic-reset"]]:
            self.run_profile("kernel/src/serial.rs", features, True, [0, 1, 2])

    def test_loader_product_survives_and_latches_stuck_or_midstream_uart(self):
        self.run_profile("boot/loader/src/serial.rs", ["desktop-product"], True, [0, 1, 2])

    def test_kernel_evidence_profiles_keep_terminal_timeout(self):
        for features in [[], ["native-window-session-product", "test-window-session-sign-in"],
                         ["native-hw-inventory", "test-hwinv-serial-timeout"]]:
            self.run_profile("kernel/src/serial.rs", features, False, [0, 1, 2])

    def test_loader_evidence_profiles_keep_terminal_timeout(self):
        for features in [[], ["desktop-product", "product-boot-test"],
                         ["desktop-product", "signed-boot-test"], ["hw-inventory"]]:
            self.run_profile("boot/loader/src/serial.rs", features, False, [0, 1, 2])

    def test_inventory_with_a_picture_survives_and_latches_a_stuck_uart(self):
        self.run_profile("kernel/src/serial.rs", ["native-hw-inventory"], True, [0, 1, 2, 4])
        self.run_profile("boot/loader/src/serial.rs", ["hw-inventory"], True, [0, 1, 2])

    def test_a_physical_computer_needs_no_uart_but_an_inventory_without_a_picture_does(self):
        for relative, inventory in (("kernel/src/serial.rs", "native-hw-inventory"), ("boot/loader/src/serial.rs", "hw-inventory")):
            self.run_profile(relative, [], True, [0, 1, 2], virtual=False)
            self.run_profile(relative, [inventory], False, [0, 1, 2], virtual=False)

    def test_automatic_reset_exception_still_returns_only_while_resetting(self):
        self.run_profile("kernel/src/serial.rs", ["automatic-reset"], False, [3])


if __name__ == "__main__":
    unittest.main()
