//! Host-prepared descriptors in a virtual HBA, not a native guest driver.
//! CPU stopped, no network/host devices; only a newly created synthetic disk.
#![cfg(unix)]
use baryon_os_ahci::command::{self, Descriptor, Layout, Range};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
const BAR: u64 = 0xe000_0000;
const CLB: u64 = 0x100000;
const FIS: u64 = 0x101000;
const TABLE: u64 = 0x102000;
const DATA: u64 = 0x103000;
const DISK: usize = 8 << 20;
struct Qtest {
    child: Child,
    io: Option<BufReader<UnixStream>>,
}
impl Drop for Qtest {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Qtest {
    fn ask(&mut self, line: &str) -> String {
        let io = self.io.as_mut().unwrap();
        writeln!(io.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        assert_ne!(io.read_line(&mut answer).unwrap(), 0, "qtest EOF");
        answer
            .trim_end()
            .strip_prefix("OK")
            .unwrap_or_else(|| panic!("{line}: {answer}"))
            .trim()
            .to_owned()
    }
    fn number(&mut self, line: &str) -> u32 {
        u32::from_str_radix(self.ask(line).trim_start_matches("0x"), 16).unwrap()
    }
    fn config(&mut self, at: u32, v: Option<u32>) -> u32 {
        // Exclusive synthetic ICH9 AHCI 00:1f.2.
        self.ask(&format!("outl 0xcf8 {:#x}", 0x8000_fa00 | at));
        if let Some(v) = v {
            self.ask(&format!("outl 0xcfc {v:#x}"));
            0
        } else {
            self.number("inl 0xcfc")
        }
    }
    fn reg(&mut self, at: u64) -> u32 {
        self.number(&format!("readl {:#x}", BAR + at))
    }
    fn set(&mut self, at: u64, v: u32) {
        self.ask(&format!("writel {:#x} {v:#x}", BAR + at));
    }
    fn store(&mut self, at: u64, b: &[u8]) {
        let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
        self.ask(&format!("write {at:#x} {:#x} 0x{hex}", b.len()));
    }
    fn load(&mut self, at: u64, n: usize) -> Vec<u8> {
        if n == 0 {
            return vec![];
        }
        let answer = self.ask(&format!("read {at:#x} {n:#x}"));
        let hex = answer.strip_prefix("0x").unwrap();
        assert_eq!(hex.len(), n * 2);
        (0..n)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
    fn execute(&mut self, d: Descriptor, n: usize) -> Vec<u8> {
        assert_eq!(self.reg(0x138), 0);
        assert_eq!(self.reg(0x120) & 0x89, 0, "ready");
        self.ask(&format!("memset {DATA:#x} 0x1000 0xa5"));
        self.store(CLB, &d.header);
        self.store(TABLE, &d.table);
        self.set(0x110, u32::MAX);
        self.set(0x138, 1);
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.reg(0x138) & 1 != 0 {
            assert!(
                Instant::now() < deadline,
                "AHCI timeout TFD={:#x} IS={:#x}",
                self.reg(0x120),
                self.reg(0x110)
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            self.reg(0x110) & 0x7d00_0000,
            0,
            "no HBA/interface/taskfile error"
        );
        assert_eq!(self.reg(0x120) & 0x89, 0);
        assert_eq!(
            self.number(&format!("readl {:#x}", CLB + 4)),
            n as u32,
            "PRDBC"
        );
        let fis = self.load(FIS + 0x40, 20);
        assert_eq!(fis[0], 0x34);
        assert_eq!(fis[2] & 0x89, 0);
        assert_eq!(fis[3], 0);
        let bytes = self.load(DATA, n);
        assert!(
            self.load(DATA + n as u64, 4096 - n)
                .iter()
                .all(|b| *b == 0xa5),
            "no excess DMA"
        );
        bytes
    }
}
fn layout(bytes: u64) -> Layout {
    Layout {
        aperture: Range {
            start: TABLE,
            bytes: 0x2000,
        },
        table: Range {
            start: TABLE,
            bytes: 144,
        },
        data: Range { start: DATA, bytes },
        supports_64_bit: false,
    }
}
#[test]
#[ignore = "requires QEMU; executes read-only descriptors in synthetic HBA"]
fn identify_and_read_boundaries() {
    for sector in [512usize] {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/ahci-read");
        fs::create_dir_all(&base).unwrap();
        let dir = base.join(format!(
            "{}-{}-{sector}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("disk.raw");
        let expected: Vec<u8> = (0..DISK)
            .map(|i| ((i / sector) * 17 + i % sector) as u8)
            .collect();
        let mut disk = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        disk.write_all(&expected).unwrap();
        disk.sync_all().unwrap();
        drop(disk);
        // Socket path is relative to the fixture directory, within AF_UNIX's limit.
        let stderr = fs::File::create(dir.join("qemu.log")).unwrap();
        let program = std::env::var("AHCI_TEST_QEMU").unwrap_or("qemu-system-x86_64".into());
        let child=Command::new(program).current_dir(&dir).args(["-no-user-config","-nodefaults","-display","none","-machine","q35","-accel","tcg","-S","-m","64","-nic","none"])
   .args(["-qtest","unix:q,server=on,wait=off","-qtest-log","none"])
   .args(["-drive","file=disk.raw,format=raw,if=none,id=disk"])
   .args(["-device",&format!("ide-hd,drive=disk,bus=ide.0,logical_block_size={sector},physical_block_size={sector},discard_granularity={sector}")])
   .stdin(Stdio::null()).stdout(Stdio::null()).stderr(stderr).spawn().unwrap();
        let mut q = Qtest { child, io: None };
        let deadline = Instant::now() + Duration::from_secs(5);
        let directory = fs::File::open(&dir).unwrap();
        let socket = format!("/proc/self/fd/{}/q", directory.as_raw_fd());
        let stream = loop {
            if let Ok(s) = UnixStream::connect(&socket) {
                break s;
            }
            assert!(
                q.child.try_wait().unwrap().is_none(),
                "QEMU exited; inspect {}",
                dir.display()
            );
            assert!(Instant::now() < deadline, "qtest startup timeout");
            std::thread::sleep(Duration::from_millis(10));
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        q.io = Some(BufReader::new(stream));
        assert_eq!(q.config(0, None), 0x2922_8086);
        assert_eq!(q.config(8, None) >> 8, 0x010601);
        q.config(4, Some(0));
        q.config(0x24, Some(u32::MAX));
        assert_eq!(q.config(0x24, None) & !0xf, 0xffff_f000, "BAR5 length");
        q.config(0x24, Some(BAR as u32));
        q.config(4, Some(0x402));
        q.set(4, 1 << 31);
        assert_ne!(q.reg(0xc) & 1, 0);
        assert_eq!(q.reg(0x128) & 0xf, 3);
        assert_eq!(q.reg(0x118) & 0xc011, 0, "engine stopped");
        assert_eq!(q.reg(0x138), 0, "no issued commands");
        assert_eq!(q.reg(0x134), 0, "no active NCQ commands");
        q.ask(&format!("memset {CLB:#x} 0x4000 0x0"));
        q.set(0x100, CLB as u32);
        q.set(0x104, 0);
        q.set(0x108, FIS as u32);
        q.set(0x10c, 0);
        q.set(0x114, 0);
        q.set(0x130, u32::MAX);
        q.config(4, Some(0x406)); // BME only after the retained pool is initialized.
        q.set(0x118, 0x11);
        let id = q.execute(command::identify(layout(512)).unwrap(), 512);
        let g = command::parse_identify(id.as_slice().try_into().unwrap()).unwrap();
        assert_eq!(g.sector_bytes(), sector as u32);
        assert_eq!(g.sectors(), (DISK / sector) as u64);
        for (lba, count) in [
            (0, 1),
            ((DISK / sector - 1) as u64, 1),
            (0, (4096 / sector) as u16),
        ] {
            let n = sector * usize::from(count);
            let data = q.execute(command::read(layout(n as u64), g, lba, count).unwrap(), n);
            assert_eq!(
                data,
                expected[lba as usize * sector..lba as usize * sector + n]
            );
        }
        drop(q);
        assert_eq!(fs::read(path).unwrap(), expected, "whole disk unchanged");
        println!(
            "sector={sector} IDENTIFY+first+last+4096 bytes verified; {}",
            dir.display()
        );
    }
}
