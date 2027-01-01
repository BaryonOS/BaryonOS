"""HOST_ONLY counterexamples for the oracles of tools/run_nvme.py; no native evidence."""
from pathlib import Path
import subprocess
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_nvme as gate


def serial(case: str) -> list[str]:
    boot = [gate.INTEL if line == gate.NO_INTEL and case.startswith("intel-") else line for line in gate.BOOT]
    ready = [gate.READY] * gate.works(case)
    end = gate.variant(case)
    ends = end in gate.SOUND_ENDS
    longest = [gate.LONGEST + f"{gate.LIMIT_US:016x}"] * (gate.plays(case) and not ends)
    final = [gate.FINAL[end]] if end in gate.FINAL else [] if ends else gate.END
    return ["BdsDxe: starting", *longest, *boot, *gate.expected_lines(case), *ready, *final]


class Nvme(unittest.TestCase):
    def test_reset_marker_is_not_a_sound_recording_marker(self):
        self.assertIn(20, gate.SOUND_MARKS["recorded"])
        source = (gate.ROOT / "kernel/src/m2/nvme_probe.rs").read_text(encoding="utf-8")
        expression = source.split("let held = ", 1)[1].split(";", 1)[0]
        self.assertEqual(expression.count("nvme::marked(20)"), 1)
        expression = expression.replace("nvme::marked(20)", "marked")
        code = f"fn held(marked: bool) -> bool {{ {expression} }}\n" + """
fn main() {
    assert!(!held(false));
    assert_eq!(held(true), !cfg!(feature = "native-hda-beside"));
}
"""
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder)
            (path / "marker.rs").write_text(code, encoding="utf-8")
            for sound in (False, True):
                with self.subTest(sound=sound):
                    command = ["rustc", "+1.101.0", "--edition=2024", str(path / "marker.rs"),
                               "-o", str(path / "marker")]
                    if sound:
                        command += ["--cfg", 'feature="native-hda-beside"']
                    subprocess.run(command, check=True, capture_output=True, text=True)
                    result = subprocess.run([str(path / "marker")], capture_output=True, text=True)
                    self.assertEqual(result.returncode, 0, result.stderr)

    def test_only_the_exact_lines_pass(self):
        for case in gate.CASES:
            good = serial(case)
            right = gate.SOUND_ENDS.get(gate.variant(case), 33)
            gate.check_serial(case, "\n".join(good), right, False)
            for exit_code, timed_out in ((34, False), (None, True), (right, True)):
                with self.assertRaises(ValueError):
                    gate.check_serial(case, "\n".join(good), exit_code, timed_out)
            for at in range(1, len(good)):
                for bad in (good[:at] + good[at + 1:], good[:at] + [good[at]] + good[at:]):
                    with self.assertRaises(ValueError):
                        gate.check_serial(case, "\n".join(bad), right, False)

    def test_a_slow_tick_and_a_line_after_the_end_fail(self):
        slow = "\n".join(serial("intel-bus-512-sound")).replace(f"{gate.LIMIT_US:016x}", f"{gate.LIMIT_US + 1:016x}")
        with self.assertRaises(ValueError):
            gate.check_serial("intel-bus-512-sound", slow, 33, False)
        off = "intel-bus-4096-sound-power-off"
        for wrong in ("NVME:TRANSFER:OK", "M2:FAIL:X"):
            with self.assertRaises(ValueError):
                gate.check_serial(off, "\n".join([*serial(off), wrong]), 0, False)

    def test_no_product_can_be_built_with_the_exception_of_the_trial(self):
        # Only this image counts the emulated USB controller as one of Intel.
        source = (gate.ROOT / "kernel/src/main.rs").read_text(encoding="utf-8")
        rule = source[:source.index('compile_error!("native-nvme-probe exclusively')].rsplit("#[cfg(", 1)[1]
        self.assertIn('all(\n    feature = "native-nvme-probe",\n    any(', rule)
        for product in ("milestone-m3", "framebuffer", "native-window-session", "native-window-session-net",
                        "native-window-session-installer"):
            self.assertIn(f'feature = "{product}",', rule)
        usb = (gate.ROOT / "kernel/src/m2/xhci.rs").read_text(encoding="utf-8")
        for at in ("struct Emulated;", "impl PciConfigAccess for Emulated", "let pci = &mut Emulated;"):
            self.assertRegex(usb, r'#\[cfg\(feature = "native-nvme-probe"\)\]\n\s*' + at)
        # Nor the registers that stand for the firmware, and the memory that it reserves.
        only = r'#\[cfg\(feature = "native-nvme-probe"\)\]\n\s*'
        for at in (r"pub\(super\) mod firmware \{", r"let \(asked, offset\)", r"let value = firmware::shown",
                   r"if firmware::write"):
            self.assertRegex(usb, only + at)
        self.assertEqual(usb.count("firmware::"), 3)
        tables = (gate.ROOT / "kernel/src/m2/acpi.rs").read_text(encoding="utf-8")
        self.assertRegex(tables, only + r"if [^{]+\{\n\s*result\.dmar_structures\.reserve_for")
        self.assertEqual(tables.count("reserve_for("), 1)
        self.assertRegex(tables, only + r"if let Some\(table\) = &mut result\.ivrs \{")
        self.assertEqual(tables.count("ask_memory_for("), 1)

    def test_a_disk_that_opens_beside_firmware_that_keeps_usb_fails(self):
        for case in (*gate.KEPT, *gate.ASKED):
            lines = serial(case)
            lines[lines.index("NVME:REFUSED:ISOLATION")] = "NVME:FOUND:RUNNING"
            with self.assertRaises(ValueError):
                gate.check_serial(case, "\n".join(lines), 33, False)
            before = gate.image(case)
            self.assertIs(gate.expected_image(case, before), before)

    def test_an_accepted_wrong_disk_fails(self):
        accepted = "\n".join(serial("port-512"))
        for case in (*gate.REFUSED, "flush-error", "two-disks"):
            with self.assertRaises(ValueError):
                gate.check_serial(case, accepted, 33, False)

    def test_only_counted_pauses_of_whole_periods_pass(self):
        sound, pause = bytes(range(1, 241)) * 32, bytes(1920)
        count = f"{gate.SILENT}{2:016x}"
        self.assertEqual(gate.without_pauses(pause[:400] + sound[:3840] + pause * 2 + sound[3840:] + pause * 3, count),
                         (pause[:400] + sound + pause * 3, 2))
        for bad, line in ((sound[:1920] + pause * 3 + sound[1920:], count), (sound[:1920] + pause + sound[1920:], "")):
            with self.assertRaises(ValueError):
                gate.without_pauses(bad, line)
        # Half a period of silence stays in the recording, where it is an error.
        self.assertNotEqual(gate.without_pauses(sound[:1920] + pause[:960] + sound[1920:], count)[0], sound)

    def test_the_image_changes_only_where_the_kernel_writes(self):
        for case, sector in (("bus-512", 512), ("bus-4096", 4096)):
            with self.subTest(case=case):
                before = gate.image(case)
                after = gate.expected_image(case, before)
                first, end = gate.FIRST * 512, (gate.FIRST + 17) * 512
                token = gate.TOKEN
                self.assertEqual(token % sector, 0)
                self.assertEqual(before[token:token + 16], b"BARYON-INSTALL-1")
                self.assertEqual(after[token:token + 512], bytes(512))
                for region in (slice(first), slice(end, token), slice(token + 512, None)):
                    self.assertEqual(before[region], after[region])
                written = [after[at:at + 512] for at in range(first, end, 512)]
                rounds = [1, 1, 1, 2, 1, 1, 3, 3, 3, 3, 1, 1, 1, 1, 1, 1, 4]
                self.assertEqual(written, [gate.pattern(gate.FIRST + at, round_) for at, round_ in enumerate(rounds)])
        for case in gate.REFUSED:
            before = gate.image(case)
            self.assertIs(gate.expected_image(case, before), before)

    def test_each_refused_image_differs_in_one_way(self):
        good = gate.image("port-512")
        header = struct.Struct("<8sIIIIQQQQ16sQIII")
        fields = header.unpack_from(good, 512)
        self.assertEqual((fields[0], fields[5], fields[9]), (b"EFI PART", 1, gate.GUID))
        self.assertEqual(header.unpack_from(gate.image("other-disk"), 512)[9], b"synthetic-disk-2")
        self.assertEqual(len(gate.image("other-size")), 2 * len(good))
        self.assertEqual(gate.image("other-sectors")[4096:4104], b"EFI PART")
        damaged = gate.image("damaged-table")
        self.assertEqual([at for at in (*range(1024), *range(len(good) - 512, len(good)))
                          if damaged[at] != good[at]], [552, len(good) - 512 + 40])
        self.assertNotIn(b"EFI PART", gate.image("no-table"))

    def test_only_the_controller_name_changes_on_an_identical_disk(self):
        self.assertEqual(gate.image("other-controller"), gate.image("port-512"))
        original, changed = (gate.qemu_arguments(case, "qemu", "build/run/x", "pc-q35-8.2")
                             for case in ("port-512", "other-controller"))
        self.assertNotEqual(original, changed)
        self.assertEqual([arg.replace("synthetic2", "synthetic") for arg in changed], original)

    def test_the_disk_is_an_image_of_the_run(self):
        for case in gate.CASES:
            args = gate.qemu_arguments(case, "qemu", "build/run/x", "pc-q35-8.2")
            files = [arg for arg in args if "filename" in arg or "file=" in arg]
            self.assertTrue(all("build/run/x/" in arg for arg in files))
            count = sum(arg.startswith("nvme,") for arg in args)
            self.assertEqual(count, {"no-device": 0, "two-disks": 2}.get(case, 1))
            direct = "-bus-" in f"-{case}" or case == "no-device"
            self.assertEqual(any("id=above" in arg for arg in args), not direct)
            self.assertEqual(sum("iommu" in arg for arg in args), case.startswith(("intel-", "amd-")))

    def test_a_disk_that_was_not_stopped_fails(self):
        for case in gate.IOMMU:
            for line in ("IOMMU:DISK:CONTAINED", "NVME:OUTSIDE:STOPPED", "NVME:WITHHELD:NO_ANSWER",
                         "NVME:WITHHELD:STOPPED", "NVME:STOPPED:NO_ACCESS"):
                lines = serial(case)
                if line not in lines:
                    continue
                lines[lines.index(line)] = "IOMMU:DISK:ABSENT"
                with self.assertRaises(ValueError):
                    gate.check_serial(case, "\n".join(lines), 33, False)

    def test_an_interrupt_that_passes_the_amd_unit_fails(self):
        refused = "".join(f"amdvi_ir_remap_msi_req addr 0xfee00000 {kind} devid 0x20\namdvi_ir_err no\n"
                          for kind in gate.KINDS)
        other = "amdvi_ir_remap_msi_req addr 0xfee00000 data 0x0 devid 0xa0\namdvi_ir_remap_msi (a) -> (a)\n"
        gate.check_refused(refused + other, 0x20)
        for wrong in ("", other, refused.replace("data 0x500", "data 0x0"),
                      refused.replace("amdvi_ir_err no", "amdvi_ir_remap_msi (a) -> (a)", 1),
                      refused.replace("amdvi_ir_err no\n", "", 1)):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                gate.check_refused(wrong, 0x20)


class KernelCapacity(unittest.TestCase):
    """HOST_ONLY execution of both production admission predicates, without PCI I/O."""

    def test_actual_kernel_capacity_and_recorded_identity(self):
        import subprocess
        import tempfile
        root = Path(__file__).resolve().parents[2]

        def braced(text, start):
            end = text.index("{", start) + 1
            depth = 1
            while depth:
                depth += (text[end] == "{") - (text[end] == "}")
                end += 1
            return text[start:end]

        port = (root / "kernel/src/m2/nvme.rs").read_text()
        expected = braced(port, port.index("fn expected("))
        volume = (root / "kernel/src/m2/m3/volume_nvme.rs").read_text()
        selected = braced(volume, volume.index("match crate::m2::disk()"))
        reason = braced(volume, volume.index("fn start_code("))
        errors = (root / "crates/virtio-core/src/lib.rs").read_text()
        errors = braced(errors, errors.index("pub enum Error {"))
        harness = r'''
use boot_protocol::boot_disk::{Drive,Guid,Identity,Kind,Path};
use boot_protocol::disk::Range;
#[derive(Clone,Copy)] enum BootDisk {
 Captured {drive:Drive,data:Range,last_bus:u8}, Installer {last_bus:u8}, Rejected
}
mod m2 {
 use super::*;
 thread_local! {pub static DISK: std::cell::Cell<BootDisk> = const {std::cell::Cell::new(BootDisk::Rejected)};}
 pub fn disk()->BootDisk {DISK.with(|v|v.get())}
}
mod nvme {
 use super::*;
 pub fn find(_:u8,_:Drive)->Result<(),()> {Ok(())}
 pub fn target(_:u8,_:&())->Result<(),()> {Ok(())}
 pub fn stop(_: &[u8])->! {panic!("fixture refused")}
}
struct Disk {sector_bytes:u32,capacity:u64,write_protected:bool}
struct Port {drive:Option<Drive>}
fn drive(capacity:u64)->Drive {
 Drive {path:Path::new(&[5<<3]).unwrap(),kind:Kind::Nvme{namespace:1},
 identity:Identity{sector_bytes:512,sectors:capacity,guid:Guid::new([1;16]).unwrap()}}
}
fn live(capacity:u64)->Disk {Disk{sector_bytes:512,capacity,write_protected:false}}
fn captured(drive:Drive,count:u64,bus:u8)->bool {
 m2::DISK.with(|v|v.set(BootDisk::Captured{drive,data:Range{first:100,count},last_bus:bus}));
 match std::panic::catch_unwind(selected) {
  Ok(_)=>true,
  // Only the refusal counts as one.
  Err(why)=>{assert_eq!(why.downcast_ref::<&str>(),Some(&"fixture refused"));false}
 }
}
// A synthetic valid GPT header for the actual boot-protocol Identity::matches_disk.
fn header(capacity:u64,guid:[u8;16])->[u8;512] {
 let mut b=[0u8;512]; b[..8].copy_from_slice(b"EFI PART");
 for (at,value) in [(8,0x10000u32),(12,92),(80,128),(84,128)] {b[at..at+4].copy_from_slice(&value.to_le_bytes());}
 for (at,value) in [(24,1),(32,capacity-1),(40,34),(48,capacity-34),(72,2)] {b[at..at+8].copy_from_slice(&value.to_le_bytes());}
 b[56..72].copy_from_slice(&guid);
 let mut crc=!0u32;
 for byte in &b[..92] {crc^=u32::from(*byte); for _ in 0..8 {crc=(crc>>1)^if crc&1!=0 {0xedb88320}else{0};}}
 b[16..20].copy_from_slice(&(!crc).to_le_bytes()); b
}
// The installer refuses a disk that is too small, with a reason on the screen.
#[test] fn unselected_accepts_every_size() {
 let mut p=Port{drive:None};
 for cap in [1,131_072,614_408,67_108_864,1_000_215_216,7_814_037_168] {assert!(p.expected(&live(cap),1,&[]),"{cap}");}
}
#[test] fn unselected_keeps_namespace_sector_and_write_protection_checks() {
 let mut p=Port{drive:None};
 for cap in [131_072,614_408] {
  for ns in [0,2,u32::MAX] {assert!(!p.expected(&live(cap),ns,&[]));}
  for size in [0,1024,4096] {let mut d=live(cap);d.sector_bytes=size;assert!(!p.expected(&d,1,&[]));}
  let mut d=live(cap);d.write_protected=true;assert!(!p.expected(&d,1,&[]));
 }
}
#[test] fn captured_keeps_kind_sector_nonempty_data_and_route_checks() {
 for cap in [524_288,1_000_215_216] {
  let mut d=drive(cap);d.kind=Kind::Nvme{namespace:2};assert!(!captured(d,1,0));
  d.kind=Kind::Virtio;assert!(!captured(d,1,0));
  d=drive(cap);d.identity.sector_bytes=4096;assert!(!captured(d,1,0));
  assert!(!captured(drive(cap),0,0));assert!(captured(drive(cap),1,255));
 }
}
#[test] fn recorded_drive_still_checks_actual_gpt_identity_and_geometry() {
 for cap in [524_288,1_000_215_216] {
  let mut p=Port{drive:Some(drive(cap))};let good=header(cap,[1;16]);
  assert!(p.expected(&live(cap),1,&good));
  assert!(!p.expected(&live(cap),2,&good));
  assert!(!p.expected(&live(cap+1),1,&header(cap+1,[1;16])));
  assert!(!p.expected(&live(cap),1,&header(cap,[2;16])));
  let mut broken=good;broken[16]^=1;assert!(!p.expected(&live(cap),1,&broken));
  assert!(!p.expected(&live(cap),1,&good[..511]));
  let mut d=live(cap);d.sector_bytes=4096;assert!(!p.expected(&d,1,&good));
 }
}
#[test] fn installer_selection_remains_without_a_recorded_drive() {
 m2::DISK.with(|v|v.set(BootDisk::Installer{last_bus:0}));assert!(selected().is_none());
}
#[test] fn a_kind_that_is_not_supported_is_no_fault_and_no_other_disk() {
 for (error,recorded,code) in [
  (Error::Timeout,true,"NVME_START_TIME"),(Error::Invalid,true,"NVME_START_OTHER"),
  (Error::Invalid,false,"NVME_START_KIND"),(Error::Unsupported,true,"NVME_START_KIND"),
  (Error::Unsupported,false,"NVME_START_KIND"),(Error::Io,true,"NVME_START"),(Error::Offline,false,"NVME_START"),
 ] {assert_eq!(start_code(error,recorded),code.as_bytes());}
}
''' + errors + reason + "impl Port {" + expected + "}\nfn selected()->Option<Drive> { let path = &(); let (_found, drive) = " + selected + "; drive }\n"
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            tool = ["rustup", "run", "1.101.0", "rustc", "--edition=2021"]
            commands = [
                [*tool, "--crate-name", "boot_protocol", "--crate-type=rlib",
                 str(root / "crates/boot-protocol/src/lib.rs"), "-o", str(folder / "libboot_protocol.rlib")],
                [*tool, "--test", "--cfg", 'feature="native-window-session-net"',
                 "--extern", "boot_protocol=" + str(folder / "libboot_protocol.rlib"),
                 str(folder / "test.rs"), "-o", str(folder / "test")],
                [str(folder / "test")],
            ]
            (folder / "test.rs").write_text(harness)
            for command in commands:
                run = subprocess.run(command, capture_output=True, text=True)
                self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
                if run.stdout:
                    print(run.stdout, end="")


if __name__ == "__main__":
    unittest.main()
