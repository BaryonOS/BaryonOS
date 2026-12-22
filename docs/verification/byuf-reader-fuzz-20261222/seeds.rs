include!("common.rs");
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut i = 0;
    let mut put = |m: u8, d: &[u8]| {
        let mut v = vec![m];
        v.extend_from_slice(d);
        std::fs::write(format!("{dir}/seed{i}"), v).unwrap();
        i += 1;
    };
    let long = "orchard ".repeat(200);
    let mut x = 1u32;
    let big: Vec<u8> = (0..40000)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 24) as u8
        })
        .collect();
    let sets: [Vec<(u16, &[u8])>; 4] = [
        vec![(IMAGE, &big[..]), (TEXT, b"t"), (INDEX, b"dune\tx\n")],
        vec![(INDEX, b"dune\tfield notes\n"), (TEXT, b"hello")],
        vec![
            (INDEX, b"a\tb\n"),
            (TEXT, long.as_bytes()),
            (TEXT, b"second"),
            (IMAGE, b"\x89PNG"),
        ],
        vec![(TEXT, b""), (TABLE, b"1\t2"), (0x1004, b"other")],
    ];
    for set in &sets {
        for rs in [false, true] {
            let (mut s, mut k) = (Ram::default(), Ring(None));
            let mut it = set.iter();
            let p = Project::create(&mut s, &mut k, rs, |b| {
                Ok(it.next().map(|(t, d)| {
                    b[..d.len()].copy_from_slice(d);
                    (*t, d.len())
                }))
            })
            .unwrap();
            put(0, &s.0);
            p.replace(
                &mut s,
                &mut k,
                Input {
                    kind: TEXT,
                    data: b"changed",
                },
            )
            .unwrap();
            put(0, &s.0);
            let mut t = s.0.clone();
            t.extend_from_slice(&[7; 8]);
            put(5, &t);
        }
        let mut s = Ram::default();
        let mut it = set.iter();
        let key = Zeroizing::new([1; 32]);
        baryon_format::snapshot::Snapshot::create(
            &mut s,
            &key,
            &mut |b| {
                b.fill(0);
                Ok(())
            },
            |b| {
                Ok(it.next().map(|(t, d)| {
                    b[..d.len()].copy_from_slice(d);
                    (*t, d.len())
                }))
            },
        )
        .unwrap();
        put(2, &s.0);
    }
}
