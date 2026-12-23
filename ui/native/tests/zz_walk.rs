//! Throwaway: random walks whose every step is hashed, to compare two trees.
#[allow(dead_code)]
mod common;
use common::{projects::client, *};
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_materiaal::{
    controller::{Controller, InputEnvelope, Screen},
    render::{Frame, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport,
};
use std::{collections::BTreeMap, fmt::Write, sync::Mutex};
use ui_core::{
    KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey as K,
};

type Ui<'a> = Controller<'a, Port>;
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n as u64) as usize
    }
}
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
    }
    h
}
const START: u64 = 0xcbf2_9ce4_8422_2325;
const KEYS: [K; 47] = [
    K::Tab,
    K::Tab,
    K::Tab,
    K::Tab,
    K::Tab,
    K::Enter,
    K::Enter,
    K::Enter,
    K::Space,
    K::Escape,
    K::Up,
    K::Down,
    K::Left,
    K::Right,
    K::Home,
    K::End,
    K::PageUp,
    K::PageDown,
    K::Delete,
    K::Backspace,
    K::Insert,
    K::Menu,
    K::F1,
    K::F2,
    K::F5,
    K::F10,
    K::A,
    K::B,
    K::C,
    K::D,
    K::E,
    K::F,
    K::G,
    K::H,
    K::M,
    K::N,
    K::O,
    K::R,
    K::S,
    K::V,
    K::X,
    K::Y,
    K::Z,
    K::Digit1,
    K::Slash,
    K::Period,
    K::KeypadEnter,
];
const TEXTS: [&str; 9] = [
    "", "a", "Letter", "one\ntwo\nthree\n", "x y z", "Orchard", "naïve café",
    "a line that is long enough to wrap in every one of the viewports that this walk uses, twice over if needed",
    "bad/name\u{1}",
];
fn state(ui: &Ui) -> String {
    let v = ui.view();
    let mut s = String::new();
    write!(
        s,
        "{:?}",
        (
            v.draw_pointer,
            v.high_contrast,
            v.viewport,
            v.generation,
            v.dirty,
            v.screen,
            v.tool,
            v.focus,
            v.status
        )
    )
    .unwrap();
    write!(
        s,
        "{:?}",
        (
            v.objects,
            v.list_loaded,
            v.list_scroll,
            v.contents,
            v.proposed,
            v.title,
            v.protected
        )
    )
    .unwrap();
    write!(
        s,
        "{:?}",
        (
            v.revision,
            v.caret,
            v.caret_trailing,
            v.anchor,
            v.scroll,
            v.editable,
            v.can_save,
            v.conflicted
        )
    )
    .unwrap();
    write!(
        s,
        "{:?}",
        (
            v.can_inspect,
            v.saving,
            v.document_dirty,
            v.app_close_requested,
            v.cursor,
            v.document_menu
        )
    )
    .unwrap();
    let d = ui.document();
    write!(
        s,
        "{:?}",
        (
            d.draft(),
            d.is_dirty(),
            d.is_closed(),
            d.is_conflicted(),
            d.is_uncertain(),
            d.is_saving(),
            d.viewed_history(),
            d.stored_name()
        )
    )
    .unwrap();
    write!(
        s,
        "{:?}{:?}",
        ui.app_close_ready(),
        ui.clipboard_selection()
    )
    .unwrap();
    let p = ui.paint_damage();
    for y in (0..600).step_by(40) {
        for x in (0..800).step_by(80) {
            s.push(if p.intersects(x, y, 80, 40) { '1' } else { '0' });
        }
    }
    let mut controls = Vec::new();
    let mut rects: Vec<nieuw_os_materiaal::Rect> = Vec::new();
    ui.workspace_controls(|f, r, e| {
        for o in &rects {
            if r.x < o.x + o.width
                && o.x < r.x + r.width
                && r.y < o.y + o.height
                && o.y < r.y + r.height
            {
                eprintln!("OVERLAP {f:?}");
                OVERLAPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        rects.push(r);
        controls.push(format!("{f:?}{r:?}{e}"));
    });
    controls.sort();
    s.push_str(&controls.concat());
    s
}
fn pixels(ui: &Ui) -> u64 {
    let v = ui.view();
    let frame = Frame::new(v);
    let (w, h) = (v.viewport.width(), v.viewport.height());
    let mut tile = [0u32; 32 * 8];
    let mut hash = START;
    for y in (0..h).step_by(8) {
        for x in (0..w).step_by(32) {
            let r = frame.render_tile(x, y, &mut tile);
            hash = match r {
                Ok(r) => tile[..(r.width * r.height) as usize]
                    .iter()
                    .fold(hash, |h, p| {
                        (h ^ u64::from(*p)).wrapping_mul(0x100_0000_01b3)
                    }),
                Err(e) => fnv(hash, format!("{e:?}").as_bytes()),
            };
        }
    }
    hash
}
fn walk(seed: u64, steps: usize, seen: &Mutex<BTreeMap<String, usize>>) -> String {
    let mut log = String::new();
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let rng = &mut rng;
    let host = Host::new();
    {
        let mut h = host.borrow_mut();
        for i in 0..rng.below(9) as u64 {
            let name = format!(
                "File {i}{}",
                if i % 3 == 0 {
                    " with a longer name"
                } else {
                    ""
                }
            );
            for v in 0..1 + rng.below(4) {
                let text = format!(
                    "version {v}\n{}",
                    TEXTS[rng.below(8)].repeat(1 + rng.below(12))
                );
                h.seed_named(i, name.as_bytes(), text.as_bytes());
            }
            if rng.below(4) == 0 {
                h.delete(i);
            }
        }
        if seed % 2 == 0 {
            h.projects.add(24, "Orchard.byuf", b"secret");
            h.projects.add(25, "Broken.byuf", b"damaged");
        }
    }
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mode = if seed % 11 == 5 {
        EditMode::ReadOnly
    } else {
        EditMode::ReadWrite
    };
    let mut ui = controller(
        &host,
        mode,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    if seed % 2 == 0 {
        ui.attach_projects(client(Port(host.clone())));
    }
    let mut epoch = 1;
    let sizes = [
        (800, 600, Scale::Percent100),
        (800, 600, Scale::Percent200),
        (480, 360, Scale::Percent100),
        (640, 400, Scale::Percent100),
        (320, 240, Scale::Percent100),
        (1024, 768, Scale::Percent100),
        (360, 560, Scale::Percent100),
    ];
    let mut sequence = 0;
    let mut trouble = 0;
    if seed % 4 != 0 {
        let (w, h, scale) = sizes[rng.below(7)];
        epoch += 1;
        let r = ui.resize(Viewport::new(w, h, scale, epoch).unwrap());
        writeln!(log, "size {w} {h} {r:?}").unwrap();
    }
    let _ = ui.refresh();
    let mut last = 0;
    for step in 0..steps {
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap_or(0);
        let node = if count > 0 {
            Some(nodes[rng.below(count)])
        } else {
            None
        };
        let (id, bounds) = (node.map(|n| n.id), node.map(|n| n.bounds));
        let generation = ui.view().generation;
        let mut send = |ui: &mut Ui, event: Event| {
            sequence += 1;
            let generation = ui.view().generation;
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation,
                event,
            })
        };
        let action = rng.below(100);
        let text = TEXTS[rng.below(TEXTS.len())];
        let mut what = String::new();
        let result = match action {
            0..=33 => {
                let key = KEYS[rng.below(KEYS.len())];
                let mut modifiers = KeyboardModifiers::default();
                match rng.below(8) {
                    0 | 1 => modifiers.left_control = true,
                    2 | 3 => modifiers.left_shift = true,
                    4 => {
                        modifiers.left_control = true;
                        modifiers.left_shift = true
                    }
                    5 => modifiers.left_alt = rng.below(3) == 0,
                    _ => {}
                }
                let act = [
                    KeyAction::Press,
                    KeyAction::Press,
                    KeyAction::Press,
                    KeyAction::Press,
                    KeyAction::Repeat,
                    KeyAction::Release,
                ][rng.below(6)];
                write!(
                    what,
                    "{key:?} {act:?} c{} s{}",
                    modifiers.left_control, modifiers.left_shift
                )
                .unwrap();
                send(
                    &mut ui,
                    Event::Key(KeyboardEvent {
                        key,
                        action: act,
                        modifiers,
                    }),
                )
            }
            34..=55 => {
                let v = ui.view().viewport;
                let (x, y) = match bounds {
                    Some(b) if rng.below(6) > 0 && b.width > 0 && b.height > 0 => (
                        b.x + rng.below(b.width as usize) as u32,
                        b.y + rng.below(b.height as usize) as u32,
                    ),
                    _ => (
                        rng.below(v.width() as usize) as u32,
                        rng.below(v.height() as usize) as u32,
                    ),
                };
                let (x, y) = (x.min(v.width() - 1), y.min(v.height() - 1));
                let button = if rng.below(5) == 0 { 2 } else { 1 };
                write!(what, "click {x} {y} {button}").unwrap();
                let mouse = |buttons, changed, x, y| Event::Mouse {
                    input: MouseEvent {
                        dx: 0,
                        dy: 0,
                        buttons: MouseButtons::checked(buttons).unwrap(),
                        changed: MouseButtons::checked(changed).unwrap(),
                        x_overflow: false,
                        y_overflow: false,
                    },
                    x,
                    y,
                };
                let a = send(&mut ui, mouse(0, 0, x, y));
                let b = send(&mut ui, mouse(button, button, x, y));
                let (mut x2, mut y2) = (x, y);
                let mut c = Ok(());
                if rng.below(4) == 0 {
                    x2 = rng.below(v.width() as usize) as u32;
                    y2 = rng.below(v.height() as usize) as u32;
                    c = send(&mut ui, mouse(button, 0, x2, y2));
                }
                let e = send(&mut ui, mouse(0, button, x2, y2));
                write!(what, " {a:?} {b:?} {c:?}").unwrap();
                e
            }
            56..=72 => match id {
                Some(id) => {
                    write!(what, "act {id:?}").unwrap();
                    ui.activate_semantic(id, generation)
                }
                None => Ok(()),
            },
            73..=76 => match id {
                Some(id) => {
                    write!(what, "set {id:?} {text:?}").unwrap();
                    ui.set_semantic_value(id, generation, text)
                }
                None => Ok(()),
            },
            77 => ui.refresh(),
            78 => {
                let n = [0, 1, 2, 3, 4, 5, 6, 7, 8, 24, 25][rng.below(11)];
                write!(what, "open {n}").unwrap();
                ui.open(n)
            }
            79 | 80 => {
                what.push_str("insert");
                ui.insert(text)
            }
            81 => {
                what.push_str("paste");
                ui.paste_clipboard(text)
            }
            82 => {
                what.push_str("undo");
                ui.undo()
            }
            83 => {
                what.push_str("save");
                ui.save()
            }
            84 | 85 => {
                let open = ui.document().draft().map(|d| d.object);
                let object = match open {
                    Some(o) if o < 24 && rng.below(3) > 0 => o,
                    _ => rng.below(9) as u64,
                };
                let mut h = host.borrow_mut();
                write!(what, "other writer {object}").unwrap();
                let live = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if rng.below(5) == 0 {
                        h.delete(object)
                    } else {
                        h.seed_named(object, b"By another", text.as_bytes())
                    }
                }));
                write!(what, " {}", live.is_ok()).unwrap();
                Ok(())
            }
            86 => {
                what.push_str("history");
                ui.begin_history()
            }
            87 => {
                what.push_str("deleted");
                ui.open_deleted()
            }
            88 => {
                let n = rng.below(12);
                write!(what, "filter {n}").unwrap();
                ui.choose_filter(n)
            }
            89 => {
                let (w, h, scale) = sizes[rng.below(7)];
                epoch += 1;
                write!(what, "size {w} {h}").unwrap();
                ui.resize(Viewport::new(w, h, scale, epoch).unwrap())
            }
            90 => {
                let (a, b) = (rng.below(3) == 0, rng.below(2) == 0);
                ui.system_theme(a, b)
            }
            91 => ui.request_app_close(),
            92 => ui.request_back(),
            93 => {
                what.push_str("decide");
                match rng.below(3) {
                    0 => ui.keep_mine(),
                    1 => ui.use_stored(),
                    _ => ui.keep_both(),
                }
            }
            94 => {
                if let Some(q) = host.borrow_mut().projects.question.as_mut() {
                    q.1 = [
                        byuf_client::wire::outcome::ALLOWED,
                        byuf_client::wire::outcome::WAITING,
                    ][rng.below(2)];
                }
                ui.advance_question()
            }
            95 => {
                what.push_str("lost pointer");
                if rng.below(2) == 0 {
                    ui.cancel_pointer()
                } else {
                    send(&mut ui, Event::PointerLeave)
                }
            }
            96 => {
                what.push_str("cancel");
                send(&mut ui, Event::Cancel(CancelReason::Resync))
            }
            97 => {
                what.push_str("rename/organize");
                if rng.below(2) == 0 {
                    ui.begin_rename()
                } else {
                    ui.begin_organize()
                }
            }
            98 if seed % 3 == 0 && step > steps / 3 => {
                trouble = 1 + rng.below(8);
                let mut h = host.borrow_mut();
                write!(what, "trouble {trouble}").unwrap();
                match trouble {
                    1 => h.disk.fail = true,
                    2 => h.disk.fail_reads = true,
                    3 => h.deny_list = true,
                    4 => h.deny_domain_stat = true,
                    5 if step > steps / 2 => h.drop_commit = true,
                    6 if step > steps / 2 => h.wrong_reply = true,
                    7 => h.projects.refuse = Some(byuf_client::wire::Status::Stale),
                    8 => h.projects.delay = 3,
                    _ => {}
                }
                Ok(())
            }
            98 => ui.switch_tool(),
            _ => {
                let v = ui.view().viewport.epoch();
                write!(what, "presented {}", ui.presented(generation, v)).unwrap();
                Ok(())
            }
        };
        if trouble != 0 && rng.below(12) == 0 {
            trouble = 0;
            let mut h = host.borrow_mut();
            h.disk.fail = false;
            h.disk.fail_reads = false;
            h.deny_list = false;
            h.deny_domain_stat = false;
            h.projects.refuse = None;
            h.projects.delay = 0;
        }
        let mut progress = String::new();
        if ui.document().is_saving() {
            for _ in 0..rng.below(5) {
                write!(progress, "{:?}", ui.advance_save()).unwrap();
                if !ui.document().is_saving() {
                    break;
                }
            }
        }
        let v = ui.view();
        *seen
            .lock()
            .unwrap()
            .entry(format!("{:?}", v.screen))
            .or_default() += 1;
        *seen
            .lock()
            .unwrap()
            .entry(format!("status {:?}", v.status))
            .or_default() += 1;
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let tree = match Frame::new(v).semantics(&mut nodes) {
            Ok(n) => format!("{:?}", &nodes[..n]),
            Err(e) => format!("{e:?}"),
        };
        let paint = if v.generation == last {
            0
        } else {
            last = v.generation;
            pixels(&ui)
        };
        let h = host.borrow();
        let wire = format!(
            "{:?}{}{:?}{:?}",
            h.requests, h.sends, h.closed, h.projects.stored
        );
        writeln!(log, "{seed} {step} {action} {what} | {:?} {:?} {:?} {result:?} {progress} | view {:x} tree {:x} paint {paint:x} wire {:x}", v.screen, v.focus, v.status, fnv(START, state(&ui).as_bytes()), fnv(START, tree.as_bytes()), fnv(START, wire.as_bytes())).unwrap();
        drop(h);
        host.borrow_mut().requests.clear();
        let _ = Screen::Material;
    }
    drop(ui);
    writeln!(
        log,
        "{seed} buffers {:x} {:x} {:x}",
        fnv(START, &d),
        fnv(START, &o),
        fnv(START, &s)
    )
    .unwrap();
    log
}
#[test]
fn zz_walk() {
    let env = |n: &str, d: usize| {
        std::env::var(n)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (seeds, steps) = (env("WALKS", 240), env("STEPS", 250));
    let Ok(out) = std::env::var("WALK_OUT") else {
        return;
    };
    let seen = Mutex::new(BTreeMap::new());
    let next = Mutex::new(0);
    let logs = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..8 {
            std::thread::Builder::new()
                .stack_size(32 << 20)
                .spawn_scoped(s, || loop {
                    let seed = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    if seed >= seeds {
                        break;
                    }
                    let log = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        walk(seed as u64, steps, &seen)
                    }));
                    let log = log.unwrap_or_else(|e| {
                        format!(
                            "{seed} panic {:?}\n",
                            e.downcast_ref::<String>()
                                .cloned()
                                .or(e.downcast_ref::<&str>().map(|s| s.to_string()))
                        )
                    });
                    logs.lock().unwrap().insert(seed, log);
                })
                .unwrap();
        }
    });
    let all: String = logs.into_inner().unwrap().into_values().collect();
    std::fs::write(&out, all).unwrap();
    std::fs::write(
        format!("{out}.seen"),
        format!("overlaps {}\n{:#?}", overlaps(), seen.into_inner().unwrap()),
    )
    .unwrap();
}
static OVERLAPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[allow(dead_code)]
fn overlaps() -> usize {
    OVERLAPS.load(std::sync::atomic::Ordering::Relaxed)
}
