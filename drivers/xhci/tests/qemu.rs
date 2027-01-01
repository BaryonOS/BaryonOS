//! The driver against the xHCI controller of QEMU, without a guest: the test reaches
//! ports, memory and registers through QEMU's qtest protocol, which also moves the clock,
//! and it presses keys and pulls devices through QMP.
//!
//! `cargo +1.101.0 test --locked --manifest-path drivers/xhci/Cargo.toml --test qemu --
//! --ignored`; the program is `qemu-system-x86_64` or the value of `XHCI_TEST_QEMU`.
#![cfg(unix)]
use nieuw_os_usb_core::boot_session::{Changes, Lifetime};
use nieuw_os_xhci_probe::controller::{
    pages_needed, Access, Controller, Event, Reason, PAGE_BYTES,
};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;

const REGISTERS: u32 = 0xe000_0000;
const PAGES: u64 = 0x10_0000;

#[derive(Debug)]
struct Qemu {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    monitor: BufReader<UnixStream>,
}
impl Qemu {
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.input, "{line}").unwrap();
        let mut answer = String::new();
        self.output.read_line(&mut answer).unwrap();
        let value = answer.trim_end().strip_prefix("OK");
        value
            .unwrap_or_else(|| panic!("{line}: {answer}"))
            .trim_start()
            .to_string()
    }
    fn number(&mut self, line: &str) -> u32 {
        let answer = self.ask(line);
        u64::from_str_radix(answer.trim_start_matches("0x"), 16).unwrap_or(0) as u32
    }
    fn config(&mut self, offset: u32) -> u32 {
        self.ask(&format!("outl 0xcf8 {:#x}", 1 << 31 | 4 << 11 | offset));
        self.number("inl 0xcfc")
    }
    fn set_config(&mut self, offset: u32, value: u32) {
        self.ask(&format!("outl 0xcf8 {:#x}", 1 << 31 | 4 << 11 | offset));
        self.ask(&format!("outl 0xcfc {value:#x}"));
    }
    fn monitor(&mut self, line: &str) {
        writeln!(self.monitor.get_mut(), "{line}").unwrap();
        loop {
            let mut answer = String::new();
            self.monitor.read_line(&mut answer).unwrap();
            assert!(!answer.contains("\"error\""), "{line}: {answer}");
            if answer.contains("\"return\"") {
                return;
            }
        }
    }
}
impl Drop for Qemu {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A machine without a guest, and what a kernel does before the driver starts: one BAR,
/// memory decoding and bus mastering.
#[derive(Clone, Debug)]
struct Machine {
    qemu: Rc<RefCell<Qemu>>,
    register_bytes: u64,
}
impl Machine {
    fn new(name: &str, controller: &str, devices: &[&str]) -> Self {
        let program = std::env::var("XHCI_TEST_QEMU").unwrap_or("qemu-system-x86_64".into());
        // A socket path is short, so it does not go into the target directory.
        let socket = std::env::temp_dir().join(format!("xhci-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let mut command = Command::new(program);
        command
            .args(["-nodefaults", "-display", "none", "-machine", "q35"])
            .args(["-accel", "qtest", "-m", "64"])
            .args(["-qtest", "stdio", "-qtest-log", "none", "-qmp"])
            .arg(format!("unix:{},server=on,wait=off", socket.display()))
            .args(["-device", &format!("{controller},id=x,addr=4")]);
        for device in devices {
            let drive = device.strip_prefix("drive:");
            command.args(drive.map_or(["-device", device], |drive| ["-drive", drive]));
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("QEMU does not start");
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        // The first answer shows that the socket exists.
        writeln!(input, "clock_step 1").unwrap();
        output.read_line(&mut String::new()).unwrap();
        let mut monitor = BufReader::new(UnixStream::connect(&socket).unwrap());
        std::fs::remove_file(&socket).unwrap();
        monitor.read_line(&mut String::new()).unwrap();
        let mut qemu = Qemu {
            child,
            input,
            output,
            monitor,
        };
        qemu.monitor("{\"execute\":\"qmp_capabilities\"}");
        assert_eq!(qemu.config(0x08) >> 8, 0x0c_0330, "class of xHCI");
        qemu.set_config(0x10, u32::MAX);
        let register_bytes = u64::from(!(qemu.config(0x10) & !0xf)) + 1;
        qemu.set_config(0x10, REGISTERS);
        qemu.set_config(0x14, 0);
        qemu.set_config(0x04, 0x406);
        Self {
            qemu: Rc::new(RefCell::new(qemu)),
            register_bytes,
        }
    }
    fn monitor(&self, line: &str) {
        self.qemu.borrow_mut().monitor(line);
    }
    fn send(&self, events: &str) {
        self.monitor(&format!(
            "{{\"execute\":\"input-send-event\",\"arguments\":{{\"events\":[{events}]}}}}"
        ));
    }
    fn key(&self, key: &str, down: bool) {
        self.send(&format!(
            "{{\"type\":\"key\",\"data\":{{\"down\":{down},\
             \"key\":{{\"type\":\"qcode\",\"data\":\"{key}\"}}}}}}"
        ));
    }
    fn add(&self, driver: &str, id: &str) {
        self.add_at(driver, "", id);
    }
    /// `place` is empty or `"port":"...",`.
    fn add_at(&self, driver: &str, place: &str, id: &str) {
        self.monitor(&format!(
            "{{\"execute\":\"device_add\",\"arguments\":{{\"driver\":\"{driver}\",\
             \"bus\":\"x.0\",{place}\"id\":\"{id}\"}}}}"
        ));
    }
    fn remove(&self, id: &str) {
        self.monitor(&format!(
            "{{\"execute\":\"device_del\",\"arguments\":{{\"id\":\"{id}\"}}}}"
        ));
    }
}
impl Access for Machine {
    fn register_bytes(&self) -> u64 {
        self.register_bytes
    }
    fn read32(&self, offset: u64) -> u32 {
        let line = format!("readl {:#x}", u64::from(REGISTERS) + offset);
        self.qemu.borrow_mut().number(&line)
    }
    fn write32(&mut self, offset: u64, value: u32) {
        let line = format!("writel {:#x} {value:#x}", u64::from(REGISTERS) + offset);
        self.qemu.borrow_mut().ask(&line);
    }
    fn pages(&self) -> usize {
        64
    }
    fn address(&self, page: usize) -> u64 {
        // The pages do not lie next to each other.
        PAGES + page as u64 * 2 * PAGE_BYTES as u64
    }
    fn load32(&self, page: usize, offset: usize) -> u32 {
        let line = format!("readl {:#x}", self.address(page) + offset as u64);
        self.qemu.borrow_mut().number(&line)
    }
    fn store32(&mut self, page: usize, offset: usize, value: u32) {
        let line = format!(
            "writel {:#x} {value:#x}",
            self.address(page) + offset as u64
        );
        self.qemu.borrow_mut().ask(&line);
    }
    fn barrier(&self) {}
}

struct Run {
    machine: Machine,
    controller: Controller<Machine>,
    now: u64,
}
impl Run {
    fn new(name: &str, controller: &str, devices: &[&str]) -> Self {
        let machine = Machine::new(name, controller, devices);
        assert!(pages_needed(&machine).unwrap() <= machine.pages());
        let controller = Controller::start(machine.clone(), 1, 0).unwrap();
        Self {
            machine,
            controller,
            now: 0,
        }
    }
    fn events(&mut self, milliseconds: u64) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..milliseconds {
            while let Some(event) = self.controller.poll(self.now).unwrap() {
                events.push(event);
            }
            self.machine.qemu.borrow_mut().ask("clock_step 1000000");
            self.now += 1;
        }
        events
    }
    fn keys(&mut self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let events = self.events(40);
        events
            .into_iter()
            .map(|event| match event {
                Event::Input {
                    changes: Changes::Keyboard(changes),
                    ..
                } => (changes.pressed().to_vec(), changes.released().to_vec()),
                other => panic!("{other:?}"),
            })
            .collect()
    }
    fn stop(mut self) {
        self.controller.begin_stop(self.now);
        while !self.controller.poll_stop(self.now).unwrap() {
            self.now += 1;
        }
    }
}
fn ready(events: &[Event]) -> Vec<Lifetime> {
    let device = |event: &Event| match event {
        Event::Ready(device) => Some(*device),
        _ => None,
    };
    events.iter().filter_map(device).collect()
}

#[test]
#[ignore = "needs QEMU"]
fn keyboards_of_both_speeds_type_long_after_their_ring_wraps() {
    for (name, version) in [("full", 1), ("high", 2)] {
        let device = format!("usb-kbd,bus=x.0,usb_version={version}");
        let mut run = Run::new(name, "qemu-xhci", &[&device]);
        assert_eq!(ready(&run.events(300)).len(), 1);
        for _ in 0..80 {
            run.machine.key("a", true);
            assert_eq!(run.keys(), [(vec![4], vec![])]);
            run.machine.key("a", false);
            assert_eq!(run.keys(), [(vec![], vec![4])]);
        }
        run.stop();
    }
}

#[test]
#[ignore = "needs QEMU"]
fn a_mouse_moves_and_clicks_beside_a_keyboard() {
    let mut run = Run::new(
        "mouse",
        "nec-usb-xhci",
        &["usb-kbd,bus=x.0", "usb-mouse,bus=x.0,usb_version=1"],
    );
    assert_eq!(ready(&run.events(600)).len(), 2);
    run.machine.send(
        "{\"type\":\"rel\",\"data\":{\"axis\":\"x\",\"value\":7}},\
         {\"type\":\"rel\",\"data\":{\"axis\":\"y\",\"value\":-3}},\
         {\"type\":\"btn\",\"data\":{\"down\":true,\"button\":\"left\"}}",
    );
    let events = run.events(40);
    let (mut x, mut y, mut pressed) = (0, 0, 0);
    for event in &events {
        let Event::Input {
            changes: Changes::Mouse(changes),
            ..
        } = event
        else {
            panic!("{event:?}");
        };
        x += i32::from(changes.dx);
        y += i32::from(changes.dy);
        pressed |= changes.buttons_pressed;
    }
    assert_eq!((x, y, pressed), (7, -3, 1));
    run.stop();
}

#[test]
#[ignore = "needs QEMU"]
fn a_pulled_keyboard_releases_its_keys_and_works_again_many_times() {
    let mut run = Run::new("pulled", "qemu-xhci", &["usb-kbd,bus=x.0,id=k0"]);
    let mut last = ready(&run.events(300))[0];
    // More devices than slots, and more commands than the ring has entries.
    for turn in 0..20 {
        run.machine.key("b", true);
        assert_eq!(run.keys(), [(vec![5], vec![])]);
        run.machine.remove(&format!("k{turn}"));
        let events = run.events(40);
        let [Event::Input {
            device, changes, ..
        }, Event::Removed(removed)] = events[..]
        else {
            panic!("{events:?}");
        };
        let Changes::Keyboard(changes) = changes else {
            panic!("{changes:?}");
        };
        assert_eq!(
            (changes.released(), device, removed),
            (&[5][..], last, last)
        );
        run.machine.key("b", false);
        run.machine.add("usb-kbd", &format!("k{}", turn + 1));
        let device = ready(&run.events(300))[0];
        assert!(device.generation > last.generation);
        last = device;
    }
    run.stop();
}

#[test]
#[ignore = "needs QEMU"]
fn other_devices_are_refused_once_and_do_not_disturb_a_keyboard() {
    let mut run = Run::new(
        "others",
        "qemu-xhci,p2=8,p3=8",
        &["usb-tablet,bus=x.0,port=2", "usb-kbd,bus=x.0,port=3"],
    );
    let events = run.events(1_500);
    assert_eq!(ready(&events).len(), 1);
    // The USB 2 ports of this controller come before or after its USB 3 ports.
    let refused = |event: &&Event| {
        let reason = Reason::NoInput;
        [2, 10]
            .map(|port| Event::Refused { port, reason })
            .contains(event)
    };
    assert_eq!(events.iter().filter(refused).count(), 1, "{events:?}");
    run.machine.key("c", true);
    assert_eq!(run.keys(), [(vec![6], vec![])]);
    run.stop();
}

#[test]
#[ignore = "needs QEMU"]
fn devices_behind_hubs_work_and_leave_with_their_hub() {
    let mut run = Run::new(
        "hubs",
        "qemu-xhci",
        &[
            "usb-hub,bus=x.0,port=1,id=h1",
            "usb-mouse,bus=x.0,port=1.3,usb_version=1",
            "usb-hub,bus=x.0,port=1.8,id=h2",
        ],
    );
    let events = run.events(2_000);
    let [Event::Ready(mouse)] = events[..] else {
        panic!("{events:?}");
    };
    for turn in 0..5 {
        // Behind both hubs, plugged in while they work.
        let id = format!("k{turn}");
        run.machine
            .add_at("usb-kbd", "\"usb_version\":1,\"port\":\"1.8.2\",", &id);
        let events = run.events(3_000);
        eprintln!("{turn} {events:?} {:?}", run.controller);
        let device = ready(&events)[0];
        run.machine.key("b", true);
        assert_eq!(run.keys(), [(vec![5], vec![])]);
        run.machine.remove(&id);
        let events = run.events(300);
        let [Event::Input { changes, .. }, Event::Removed(removed)] = events[..] else {
            panic!("{events:?}");
        };
        let Changes::Keyboard(changes) = changes else {
            panic!("{changes:?}");
        };
        assert_eq!((changes.released(), device), (&[5][..], removed));
        run.machine.key("b", false);
    }
    // The first hub leaves with all that is behind it.
    run.machine
        .add_at("usb-kbd", "\"usb_version\":1,\"port\":\"1.8.1\",", "last");
    let events = run.events(600);
    let [Event::Ready(old)] = events[..] else {
        panic!("{events:?}");
    };
    run.machine.key("c", true);
    assert_eq!(run.keys(), [(vec![6], vec![])]);
    run.machine.remove("h1");
    let events = run.events(300);
    let [Event::Input {
        device,
        changes: Changes::Keyboard(changes),
        ..
    }, Event::Removed(first), Event::Removed(second)] = events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!((device, changes.released()), (old, &[6][..]));
    assert_ne!(first, second);
    assert!([first, second].contains(&old));
    assert!([first, second].contains(&mouse));

    // No host key-up between the old and new keyboards on the same route.
    run.machine.add_at("usb-hub", "\"port\":\"1\",", "new-h1");
    run.machine.add_at("usb-hub", "\"port\":\"1.8\",", "new-h2");
    run.machine.add_at(
        "usb-kbd",
        "\"usb_version\":1,\"port\":\"1.8.1\",",
        "new-keyboard",
    );
    let events = run.events(3_000);
    assert!(
        matches!(events[..], [Event::Ready(new)] if new != old && new != mouse),
        "{events:?}"
    );
    run.machine.key("c", true);
    assert_eq!(run.keys(), [(vec![6], vec![])]);
    run.machine.key("c", false);
    assert_eq!(run.keys(), [(vec![], vec![6])]);
    run.stop();
}

/// The stick of QEMU, read-only, behind a port without USB 3, beside a keyboard.
#[cfg(feature = "usb-storage")]
#[test]
#[ignore = "needs QEMU"]
fn a_stick_is_read_beside_a_keyboard_and_leaves_during_a_read() {
    for block_bytes in [512, 4096] {
        let name = format!("stick-{block_bytes}");
        let path = std::env::temp_dir().join(format!("xhci-{}-{name}.img", std::process::id()));
        let image: Vec<u8> = (0..1u32 << 18)
            .flat_map(|word| (word.wrapping_mul(0x9e37_79b9) | 1).to_le_bytes())
            .collect();
        std::fs::write(&path, &image).unwrap();
        let drive = format!(
            "drive:file={},format=raw,if=none,id=d,read-only=on",
            path.display()
        );
        let stick = format!(
            "usb-storage,bus=x.0,port=5,drive=d,id=s,\
             logical_block_size={block_bytes},physical_block_size={block_bytes}"
        );
        let devices = [&*drive, &stick, "usb-kbd,bus=x.0,port=1"];
        let mut run = Run::new(&name, "qemu-xhci,p2=8,p3=1", &devices);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(ready(&run.events(1_500)).len(), 1);
        let (lifetime, size) = run.controller.stick().expect("a stick");
        assert_eq!(
            (
                size.blocks as usize * block_bytes,
                size.block_bytes as usize
            ),
            (image.len(), block_bytes)
        );
        let count = PAGE_BYTES / block_bytes;
        let mut bytes = [0; PAGE_BYTES];
        // More than one round of each ring, and the last blocks.
        for page in (0..70).chain([image.len() / PAGE_BYTES - 1]) {
            let first = (page * count) as u32;
            let asked = run.controller.stick_read(lifetime, first, count as u16);
            assert_eq!(asked, Ok(true));
            let mut length = None;
            for _ in 0..1_000 {
                length = run.controller.stick_take(lifetime, &mut bytes).unwrap();
                if length.is_some() {
                    break;
                }
                run.events(1);
            }
            assert_eq!(length, Some(PAGE_BYTES));
            assert!(
                bytes[..] == image[page * PAGE_BYTES..][..PAGE_BYTES],
                "{page}"
            );
        }
        assert_eq!(
            run.controller.stick_read(lifetime, size.blocks, 1),
            Ok(false)
        );
        run.machine.key("a", true);
        assert_eq!(run.keys(), [(vec![4], vec![])]);
        assert_eq!(run.controller.stick_read(lifetime, 0, 1), Ok(true));
        run.events(1);
        run.machine.remove("s");
        assert_eq!(run.events(300), []);
        assert_eq!(run.controller.stick(), None);
        run.machine.key("a", false);
        assert_eq!(run.keys(), [(vec![], vec![4])]);
        run.stop();
    }
}
