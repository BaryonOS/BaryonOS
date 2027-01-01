"""Compare actual paging walkers and core output plans over synthetic table reads.

The host backend supplies integer PTEs and counts reads. It does not map physical
memory, execute invlpg, schedule, or model the kernel's exclusion mechanism.
"""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


def function(source, signature):
    start = source.index(signature)
    end = source.index('{', start) + 1
    depth = 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]


HARNESS = r'''
extern crate kernel_core;
mod paging {
use kernel_core::{user, Frames, Kind, Owner, Range, PAGE};
use std::{cell::RefCell, collections::BTreeMap};
const FRAME_COUNT: usize = 128;
const PRESENT: u64 = 1;
const WRITE: u64 = 2;
const USER: u64 = 4;
const LARGE: u64 = 1 << 7;
const NX: u64 = 1 << 63;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
const FLAGS: u64 = PRESENT | WRITE | USER;
struct Paging { root: u64 }
struct Process { pid: u64, paging: Option<Paging> }
struct State { processes: [Process; 1], frames: Frames<FRAME_COUNT> }
#[derive(Default)]
struct Tables { entries: BTreeMap<(u64, usize), u64>, reads: usize, next: u64 }
thread_local! { static TABLES: RefCell<Tables> = RefCell::new(Tables::default()); }
fn read(table: u64, index: usize) -> u64 {
    assert_eq!(table % PAGE, 0);
    assert!(index < 512);
    TABLES.with(|t| { let mut t = t.borrow_mut(); t.reads += 1;
        t.entries.get(&(table, index)).copied().unwrap_or(0) })
}
fn count() -> usize { TABLES.with(|t| std::mem::take(&mut t.borrow_mut().reads)) }
fn alter(key: (u64, usize), change: impl FnOnce(u64) -> u64) {
    TABLES.with(|t| { let mut t = t.borrow_mut();
        let value = t.entries.get_mut(&key).unwrap(); *value = change(*value); });
}
fn map(va: u64, pa: u64) -> [(u64, usize); 4] {
    TABLES.with(|t| { let mut t = t.borrow_mut(); let mut table = 0x100000;
        let mut path = [(0, 0); 4];
        for (level, shift) in [39, 30, 21, 12].into_iter().enumerate() {
            let key = (table, ((va >> shift) & 511) as usize); path[level] = key;
            if level == 3 { t.entries.insert(key, pa | FLAGS); }
            else if !t.entries.contains_key(&key) {
                t.next += PAGE; let next = t.next; t.entries.insert(key, next | FLAGS);
            }
            table = t.entries[&key] & ADDRESS;
        }
        path
    })
}
fn setup(start: u64) -> (State, [[(u64, usize); 4]; 3]) {
    TABLES.with(|t| *t.borrow_mut() = Tables { next: 0x100000, ..Tables::default() });
    let mut frames = Frames::new();
    frames.admit(Range { start: PAGE, end: PAGE * FRAME_COUNT as u64 }, 7, 8, &[]);
    let mut paths = [[(0, 0); 4]; 3];
    for (i, path) in paths.iter_mut().enumerate() {
        let pa = frames.allocate(Owner::User(7, Kind::Data), |_| {}).unwrap();
        *path = map((start & !(PAGE - 1)) + i as u64 * PAGE, pa);
        frames.allocate(Owner::Kernel, |_| {}).unwrap();
    }
    (State { processes: [Process { pid: 7, paging: Some(Paging { root: 0x100000 }) }], frames }, paths)
}
impl Paging {
__METHODS__
}
__OLD_WRAPPER__
__NEW_WRAPPER__
fn compare(s: &State, start: u64, length: u64)
    -> (Result<user::ChunkPlan<3>, i64>, usize, usize) {
    count(); let old = reference_plan(s, 0, start, length); let before = count();
    let new = current_plan(s, 0, start, length); let after = count();
    assert_eq!(old, new, "start={start:x} length={length}");
    (new, before, after)
}
#[test]
fn actual_plans_offsets_tails_noncontiguous_and_counts() {
    for offset in [0, 1, 7, 511, 512, 4095] {
        for length in [512, 1024, 3584, 4096, 8192] {
            let start = 0x4001_0000 + offset;
            let (s, _) = setup(start);
            let (plan, before, after) = compare(&s, start, length);
            let plan = plan.unwrap(); let n = plan.count;
            assert_eq!(before, 4 * n); assert_eq!(after, 3 + n);
            assert_eq!(plan.chunks[..n].iter().map(|c| c.length).sum::<usize>(), length as usize);
            for pair in plan.chunks[..n].windows(2) {
                assert_ne!(pair[0].physical + PAGE, pair[1].physical);
            }
            if length == 8192 && offset <= 1 {
                println!("READS offset={offset} pages={n} old={before} new={after}");
            }
        }
    }
}
#[test]
fn actual_translator_hierarchy_transitions_and_nx() {
    for (boundary, expected) in [(1 << 21, 7), (1 << 30, 8), (1 << 39, 9)] {
        let start = boundary - PAGE + 13;
        let (s, _) = setup(start); let p = s.processes[0].paging.as_ref().unwrap();
        let addresses = [start, start + PAGE, start + 2 * PAGE];
        count(); let old = addresses.map(|va| p.permissions(va)); let before = count();
        let mut upper = [None; 3];
        let new = addresses.map(|va| p.block_permissions(va, &mut upper)); let after = count();
        assert_eq!(old, new); assert_eq!(before, 12); assert_eq!(after, expected);
        println!("TRANSITION boundary={boundary:x} old={before} new={after}");
    }
    for level in 0..4 {
        let (s, paths) = setup(0x4001_0001);
        alter(paths[0][level], |v| v | NX);
        let p = s.processes[0].paging.as_ref().unwrap();
        let mut upper = [None; 3];
        assert_eq!(p.permissions(0x4001_0001), p.block_permissions(0x4001_0001, &mut upper));
        assert!(!p.permissions(0x4001_0001).unwrap().2);
        assert!(compare(&s, 0x4001_0001, 8192).0.is_ok());
    }
}
#[test]
fn missing_restricted_and_huge_entries_at_every_level() {
    for level in 0..4 {
        for fault in 0..5 {
            let (s, paths) = setup(0x4001_0001);
            alter(paths[0][level], |v| match fault {
                0 => v & !PRESENT, 1 => v & !WRITE, 2 => v & !USER,
                3 => v | NX, _ => v | 128,
            });
            let p = s.processes[0].paging.as_ref().unwrap();
            let old = std::panic::catch_unwind(|| p.permissions(0x4001_0001));
            let new = std::panic::catch_unwind(|| p.block_permissions(0x4001_0001, &mut [None; 3]));
            assert_eq!(old.is_err(), fault == 4); assert_eq!(old.is_err(), new.is_err());
            if let (Ok(old), Ok(new)) = (old, new) { assert_eq!(old, new); }
            let old = std::panic::catch_unwind(|| reference_plan(&s, 0, 0x4001_0001, 8192));
            let new = std::panic::catch_unwind(|| current_plan(&s, 0, 0x4001_0001, 8192));
            assert_eq!(old.is_err(), new.is_err());
            if let (Ok(old), Ok(new)) = (old, new) {
                assert_eq!(old, new); assert_eq!(new.is_ok(), fault == 3);
            }
        }
    }
}
#[test]
fn fresh_calls_observe_ancestor_leaf_owner_and_missing_third_page() {
    let start = 0x4001_0001;
    for fault in 0..6 {
        let (mut s, paths) = setup(start);
        assert!(compare(&s, start, 8192).0.is_ok());
        match fault {
            0 => alter(paths[2][3], |v| v & !PRESENT),
            1 => alter(paths[2][3], |v| v & !WRITE),
            2 => alter(paths[2][3], |v| v & !USER),
            3 => { let pa = s.frames.allocate(Owner::User(8, Kind::Data), |_| {}).unwrap();
                   alter(paths[2][3], |_| pa | FLAGS); }
            4 => alter(paths[2][3], |_| (FRAME_COUNT as u64 * PAGE) | FLAGS),
            _ => alter(paths[0][1], |v| v & !USER),
        }
        assert_eq!(compare(&s, start, 8192).0, Err(-3));
    }
    let (mut s, paths) = setup(start);
    assert!(compare(&s, start, 8192).0.is_ok());
    let other = s.frames.allocate(Owner::User(7, Kind::Data), |_| {}).unwrap();
    alter(paths[2][3], |_| other | FLAGS);
    assert_eq!(compare(&s, start, 8192).0.unwrap().chunks[2].physical, other);
    s.processes[0].paging = None;
    assert_eq!(compare(&s, start, 8192).0, Err(-3));
}
#[test]
fn actual_core_range_refusals_do_not_read_tables() {
    let (s, _) = setup(0x4001_0000);
    for (start, length) in [(0x4001_0000, 0), (0x4001_0000, 4608),
        (0x4001_0000, 8704), (0x4001_0000, 513), (u64::MAX - 4095, 8192),
        (0x7fff_f001, 8192), (0x3fff_ffff, 512)] {
        let (result, before, after) = compare(&s, start, length);
        assert_eq!(result, Err(-3)); assert_eq!((before, after), (0, 0));
    }
}
}
'''


class PagingPermissionsTests(unittest.TestCase):
    def test_actual_walkers_and_core_plans(self):
        rustc = shutil.which('rustc')
        if rustc is None:
            self.skipTest('existing Rust toolchain unavailable')
        paging = (ROOT / 'kernel/src/m2/paging.rs').read_text()
        current = (ROOT / 'kernel/src/m2/m3/volume.rs').read_text()
        methods = '\n'.join(function(paging, signature) for signature in (
            'fn large(', 'pub fn permissions(', 'pub(super) fn block_read_plan(', 'fn block_permissions('))
        # Same actual plan adapter and validator, using the unchanged old walker.
        # No historical Git object or duplicate validation implementation needed.
        reference = function(paging, 'pub(super) fn block_read_plan(').replace(
            'fn block_read_plan(', 'fn reference_read_plan(', 1).replace(
            'let mut upper = [None; 3];', '').replace(
            'self.block_permissions(va, &mut upper)', 'self.permissions(va)')
        methods += '\n' + reference
        wrapper = function(current, 'fn block_read_plan(')
        source = HARNESS.replace('__METHODS__', methods).replace(
            '__OLD_WRAPPER__', wrapper.replace('fn block_read_plan(', 'fn reference_plan(', 1)
            .replace('.block_read_plan(', '.reference_read_plan(')).replace(
            '__NEW_WRAPPER__', wrapper.replace('fn block_read_plan(', 'fn current_plan(', 1))
        logs = ROOT / 'build/pte/host'
        logs.mkdir(parents=True, exist_ok=True)
        harness = logs / 'actual-paging.rs'
        harness.write_text(source)
        with tempfile.TemporaryDirectory(prefix='baryon-paging-') as directory:
            directory = Path(directory)
            library = directory / 'libkernel_core.rlib'
            binary = directory / 'paging'
            commands = [
                [rustc, '+1.101.0', '--edition=2021', '--crate-name=kernel_core',
                 '--crate-type=rlib', str(ROOT / 'crates/kernel-core/src/lib.rs'), '-o', str(library)],
                [rustc, '+1.101.0', '--edition=2021', '--test', '-C', 'opt-level=3',
                 str(harness), '--extern', f'kernel_core={library}', '-o', str(binary)],
                [str(binary), '--test-threads=1', '--nocapture'],
            ]
            for name, command in zip(('core', 'compile', 'run'), commands):
                result = subprocess.run(command, cwd=ROOT, env=os.environ,
                                        text=True, capture_output=True, timeout=90)
                log = logs / f'{name}.log'
                log.write_text(result.stdout + result.stderr)
                self.assertEqual(result.returncode, 0, f'see {log}')
            self.assertIn('5 passed', result.stdout)


if __name__ == '__main__':
    unittest.main()
