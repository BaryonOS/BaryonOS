#![no_main]
include!("common.rs");
const KINDS: [u16; 6] = [INDEX, TEXT, IMAGE, TABLE, 0x1004, 0x7fff];
fn project(d: &[u8], tail: usize) {
    if d.len() < 512 * 3 {
        return;
    }
    let end = (d.len() - tail) as u64;
    if end < 512 {
        return;
    }
    let rev = u64::from_le_bytes(
        d[end as usize - 512 + 40..end as usize - 512 + 48]
            .try_into()
            .unwrap(),
    );
    let head = Head {
        revision: rev,
        end,
        root: [0; 32],
    };
    let mut k = Ring(Some(head));
    let mut s = Ram(d.to_vec());
    let p = match Project::recover(&mut s, &mut k) {
        Ok(p) => p,
        Err(_) => {
            let mut s = Ram(d.to_vec());
            let _ = Project::repair_copy(&mut s, &mut k);
            return;
        }
    };
    let ok = p.verify(&mut s, &mut k).is_ok();
    let mut before = vec![];
    for kind in KINDS {
        for q in 0..p.blocks(kind).min(4) as u32 {
            let r = p.read(&mut s, &mut k, kind, q);
            if ok {
                assert!(r.is_ok())
            }
            before.push((kind, q, r.ok().map(|b| b.to_vec())));
            let _ = p.location(kind, q);
        }
    }
    let _ = p.search(&mut s, &mut k, "dune");
    let mut c = s.clone();
    let mut kc = Ring(k.0);
    let _ = Project::repair_copy(&mut c, &mut kc);
    // An accepted project must survive a save without changing other parts.
    if ok && rev < u64::MAX && p.blocks(TEXT) > 0 {
        if let Ok(n) = p.replace(
            &mut s,
            &mut k,
            Input {
                kind: TEXT,
                data: b"new text",
            },
        ) {
            n.verify(&mut s, &mut k).unwrap();
            for (kind, q, old) in before {
                if kind != TEXT {
                    assert_eq!(
                        n.read(&mut s, &mut k, kind, q).ok().map(|b| b.to_vec()),
                        old
                    )
                }
            }
            assert_eq!(&n.read(&mut s, &mut k, TEXT, 0).unwrap()[..], b"new text");
            Project::open(&mut s, &mut k).unwrap();
        }
    }
}
fn snap(d: &[u8]) {
    use baryon_format::snapshot::Snapshot;
    let key = Zeroizing::new([1; 32]);
    let mut s = Ram(d.to_vec());
    if let Ok(p) = Snapshot::open(&mut s, &key, None) {
        let ok = p.verify(&mut s).is_ok();
        for kind in KINDS {
            for q in 0..p.blocks(kind).min(4) as u32 {
                let r = p.read(&mut s, kind, q);
                if ok {
                    assert!(r.is_ok())
                }
            }
        }
        let _ = p.search(&mut s, "dune");
        let mut o = Ram::default();
        let r = p.rotate(&mut s, &mut o, &key, &mut |b| {
            b.fill(0);
            Ok(())
        });
        if r.is_ok() {
            Snapshot::open(&mut o, &key, None)
                .unwrap()
                .verify(&mut o)
                .unwrap();
        }
    }
    let mut o = Ram::default();
    if Snapshot::repair(&mut s, &mut o, &key, None).is_ok() {
        Snapshot::open(&mut o, &key, None)
            .unwrap()
            .verify(&mut o)
            .unwrap();
    }
}
#[no_mangle]
pub extern "C" fn LLVMFuzzerTestOneInput(p: *const u8, n: usize) -> i32 {
    let r = std::panic::catch_unwind(|| {
        let d = if n == 0 {
            &[][..]
        } else {
            // SAFETY: libFuzzer passes `n` readable bytes at `p` for the whole call.
            unsafe { std::slice::from_raw_parts(p, n) }
        };
        if let Some((&m, d)) = d.split_first() {
            match m % 4 {
                0 => project(d, 0),
                1 => project(d, (m as usize >> 2) * 8),
                _ => snap(d),
            }
        }
    });
    if r.is_err() {
        std::process::abort()
    }
    0
}
