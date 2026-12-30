//! Compare one project as a folder, a packed archive, one plain file and BYUF.
//! Every line on standard output is `situation,form,trial,nanoseconds,bytes`.
//! Times start after the key service has started and include opening the file,
//! except for recovery, where the unfinished save is put back first.
use super::*;
use std::{collections::HashMap, hint::black_box, os::unix::fs::FileExt, path::PathBuf};

/// Ask the key service once per purpose instead of once per part.
struct Cached<'a>(&'a mut Keys, HashMap<u8, Secret>);
impl Keyring for Cached<'_> {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.0.random(out)
    }
    fn wrap_new(&mut self, id: &[u8; 16]) -> Result<Vec<Envelope>> {
        self.0.wrap_new(id)
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], domain: Domain) -> Result<Secret> {
        if let Some(key) = self.1.get(&(domain as u8)) {
            return Ok(key.clone());
        }
        let key = self.0.key(id, env, domain)?;
        self.1.insert(domain as u8, key.clone());
        Ok(key)
    }
    fn current(&self) -> Result<Option<Head>> {
        self.0.current()
    }
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()> {
        self.0.publish(old, new)
    }
}
fn cached(k: &mut Keys) -> Cached<'_> {
    Cached(k, HashMap::new())
}

struct Bench {
    trials: usize,
    cold: bool,
}
impl Bench {
    /// `prepare` is not timed. The first trial warms up and is not reported.
    fn time<P, T>(
        &self,
        name: &str,
        form: &str,
        mut prepare: impl FnMut() -> Result<P>,
        mut work: impl FnMut(P) -> Result<T>,
    ) -> Result<()> {
        for trial in 0..=self.trials {
            let ready = prepare()?;
            if self.cold {
                // Root on a disposable machine only.
                io(std::process::Command::new("sync").status())?;
                io(fs::write("/proc/sys/vm/drop_caches", "1"))?;
            }
            let start = Instant::now();
            black_box(work(ready)?);
            let ns = start.elapsed().as_nanos();
            if trial > 0 {
                println!("{name},{form},{trial},{ns},");
            }
        }
        Ok(())
    }
}
fn size(name: &str, form: &str, bytes: u64) {
    println!("{name},{form},0,,{bytes}");
}
fn weight(path: &Path) -> Result<u64> {
    let mut sum = 0;
    if path.is_dir() {
        for item in io(fs::read_dir(path))? {
            sum += io(io(item)?.metadata())?.len();
        }
    } else {
        sum = io(fs::metadata(path))?.len();
    }
    Ok(sum)
}
fn open(path: &Path, bulk: bool) -> Result<Store> {
    let mut s = Store::open(path, false, true)?;
    s.bulk = bulk;
    Ok(s)
}
fn every_part(p: &Project, s: &mut Store, k: &mut impl Keyring) -> Result<u64> {
    let mut n = 0;
    for (_, kind) in ITEMS {
        for seq in 0..p.blocks(kind) {
            n += p.read(s, k, kind, seq as u32)?.len() as u64;
        }
    }
    Ok(n)
}
fn whole(path: &Path) -> Result<u64> {
    let mut buf = vec![0; 1 << 17];
    let mut n = 0;
    let mut f = io(File::open(path))?;
    loop {
        match io(Read::read(&mut f, &mut buf))? {
            0 => return Ok(n),
            got => n += got as u64,
        }
    }
}
/// The usual safe way to save one plain file: write all of it anew, then rename.
fn rewrite(path: &Path, offset: u64, replacement: &[u8]) -> Result<()> {
    let pending = path.with_extension("pending");
    let mut out = new_file(&pending)?;
    let mut input = io(File::open(path))?;
    let mut buf = vec![0; 1 << 17];
    loop {
        match io(Read::read(&mut input, &mut buf))? {
            0 => break,
            n => io(out.write_all(&buf[..n]))?,
        }
    }
    io(out.write_all_at(replacement, offset))?;
    io(out.sync_all())?;
    io(fs::rename(&pending, path))?;
    sync_parent(path)
}
/// Check the previous edit before the clock starts. The warm-up also changes the file.
fn time_rewrites(
    bench: &Bench,
    name: &str,
    form: &str,
    path: &Path,
    offset: u64,
    versions: [&[u8]; 2],
) -> Result<()> {
    if versions[0] == versions[1] || versions[0].len() != versions[1].len() {
        return Err(Error::Bounds);
    }
    let mut actual = vec![0; versions[0].len()];
    let mut current = 0;
    let mut check_and_advance = || {
        io(io(File::open(path))?.read_exact_at(&mut actual, offset))?;
        if actual != versions[current] {
            return Err(Error::Integrity);
        }
        current ^= 1;
        Ok(versions[current])
    };
    bench.time(name, form, &mut check_and_advance, |data| {
        rewrite(path, offset, data)
    })?;
    check_and_advance()?;
    Ok(())
}

#[test]
fn rewrites_change_only_the_selected_range_and_reject_no_ops() {
    let dir = std::env::temp_dir().join(format!("byuf-edit-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("plain");
    fs::write(&path, b"indexTEXToldimage").unwrap();
    let bench = Bench {
        trials: 2,
        cold: false,
    };
    let run = |versions| time_rewrites(&bench, "table", "plain", &path, 9, versions);
    assert!(run([b"old", b"old"]).is_err());
    assert!(run([b"old", b"long"]).is_err());
    assert!(run([b"bad", b"new"]).is_err());
    run([b"old", b"new"]).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"indexTEXTnewimage");
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

fn vault(root: &Path, name: &str) -> Result<Keys> {
    Keys::open(&root.join(name), true, false)
}

fn check_part(mut expected: impl Read, blocks: impl Iterator<Item = Result<Bytes>>) -> Result<()> {
    let mut buffer = vec![0; BLOCK];
    for block in blocks {
        let actual = block?;
        let chunk = buffer.get_mut(..actual.len()).ok_or(Error::Bounds)?;
        io(expected.read_exact(chunk))?;
        if *actual != *chunk {
            return Err(Error::Integrity);
        }
    }
    if io(expected.read(&mut buffer[..1]))? != 0 {
        return Err(Error::Integrity);
    }
    Ok(())
}

#[test]
fn recovered_part_must_match_every_byte_and_end_at_the_same_position() {
    let blocks = || {
        [b"ab", b"cd"]
            .into_iter()
            .map(|b| Ok(Bytes::new(b.to_vec())))
    };
    check_part(&b"abcd"[..], blocks()).unwrap();
    for wrong in [&b"abce"[..], b"abc", b"abcde"] {
        assert!(check_part(wrong, blocks()).is_err());
    }
}

/// Recovery after an interrupted save, step by step.
fn recovery(b: &Bench, dir: &Path, keys: &Path, src: &Path, edit: &[u8]) -> Result<()> {
    let mut k = vault(keys, "recovery")?;
    let path = dir.join("recovery.byuf");
    {
        let mut s = Store::open(&path, true, true)?;
        let p = pack(&mut s, &mut k, src, false)?;
        // Stop in the middle of the third save.
        let p = p.replace(
            &mut s,
            &mut k,
            Input {
                kind: TABLE,
                data: edit,
            },
        )?;
        let before = s.writes;
        // The small fixture completes before the original interruption point.
        let offset = if src.ends_with("small") {
            100
        } else {
            12 * PAGE as u64 + 100
        };
        let stop = before + offset;
        s.cut = Some(stop);
        let old = io(fs::read(src.join("table.cbor")))?;
        let cut = p.replace(
            &mut s,
            &mut k,
            Input {
                kind: TABLE,
                data: &old,
            },
        );
        if cut.err() != Some(Error::Io) || s.writes != stop {
            return Err(Error::Integrity);
        }
    }
    let end = k.current()?.ok_or(Error::Locked)?.end;
    let mut tail = vec![];
    {
        let mut f = io(File::open(&path))?;
        io(std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(end)))?;
        io(f.read_to_end(&mut tail))?;
    }
    let again = |bulk| {
        let s = open(&path, bulk)?;
        io(s.file.set_len(end))?;
        io(s.file.write_all_at(&tail, end))?;
        io(s.file.sync_all())?;
        Ok(s)
    };
    for (form, bulk) in [("byuf", false), ("byuf large reads", true)] {
        b.time(
            "recover: read only",
            form,
            || again(bulk),
            |mut s| Project::resume(&mut s, &mut k).map(|_| ()),
        )?;
        b.time(
            "recover: read the table",
            form,
            || again(bulk),
            |mut s| Project::resume(&mut s, &mut k)?.read(&mut s, &mut k, TABLE, 0),
        )?;
        b.time(
            "recover: checked and ready to save",
            form,
            || again(bulk),
            |mut s| Project::recover(&mut s, &mut k),
        )?;
        b.time(
            "recover: head lost: proposal",
            form,
            || again(bulk),
            |mut s| Project::last_complete(&mut s, &mut k).map(|_| ()),
        )?;
        b.time(
            "recover: head lost: full check",
            form,
            || again(bulk),
            |mut s| Project::last_complete(&mut s, &mut k)?.check(&mut s, &mut k),
        )?;
        let mut store = again(bulk)?;
        let confirmed = Project::recover(&mut store, &mut k)?;
        // Only the table changed in the last confirmed save. Compare every
        // part outside the timed interval, including the final partial block.
        for (name, kind) in ITEMS {
            let blocks = (0..confirmed.blocks(kind))
                .map(|seq| confirmed.read(&mut store, &mut k, kind, seq as u32));
            if kind == TABLE {
                check_part(edit, blocks)?;
            } else {
                check_part(io(File::open(src.join(name)))?, blocks)?;
            }
        }
    }
    Ok(())
}

struct Forms {
    plain: PathBuf,
    folder: PathBuf,
    tar: PathBuf,
    byuf: PathBuf,
}
fn everyday(b: &Bench, dir: &Path, keys: &Path, src: &Path, edits: [&Path; 2]) -> Result<()> {
    let f = Forms {
        plain: dir.join("plain.bin"),
        folder: dir.join("folder"),
        tar: dir.join("packed.tar.zst"),
        byuf: dir.join("project.byuf"),
    };
    let mut k = vault(keys, "everyday")?;
    let none = Path::new("-");
    let original = table(edits[0])?;
    let changed = table(edits[1])?;
    let mut table_at = 0;
    let mut text_at = 0;
    {
        let mut out = new_file(&f.plain)?;
        for (name, _) in ITEMS {
            if name == "report.md" {
                text_at = io(out.metadata())?.len();
            }
            if name == "table.cbor" {
                table_at = io(out.metadata())?.len();
            }
            io(std::io::copy(
                &mut io(File::open(src.join(name)))?,
                &mut out,
            ))?;
        }
    }
    baseline::run("folder-pack", &f.folder, src)?;
    baseline::run("tar-pack", &f.tar, src)?;
    pack(&mut Store::open(&f.byuf, true, true)?, &mut k, src, false)?;
    for (form, path) in [
        ("plain", &f.plain),
        ("folder", &f.folder),
        ("archive", &f.tar),
        ("byuf", &f.byuf),
    ] {
        size("size", form, weight(path)?);
    }
    let ready = || Ok(());

    b.time("open", "byuf", ready, |()| {
        let mut s = open(&f.byuf, false)?;
        Project::open(&mut s, &mut k)
    })?;
    b.time("open", "byuf large reads", ready, |()| {
        let mut s = open(&f.byuf, true)?;
        Project::open(&mut s, &mut k)
    })?;

    b.time("read one part", "plain", ready, |()| {
        let mut buf = vec![0; original.len()];
        io(io(File::open(&f.plain))?.read_exact_at(&mut buf, table_at))?;
        Ok(buf)
    })?;
    b.time("read one part", "folder", ready, |()| {
        table(&f.folder.join("table.cbor"))
    })?;
    b.time("read one part", "archive", ready, |()| {
        baseline::run("tar-read", &f.tar, none)
    })?;
    for (form, bulk) in [("byuf", false), ("byuf large reads", true)] {
        b.time("read one part", form, ready, |()| {
            let mut s = open(&f.byuf, bulk)?;
            let p = Project::open(&mut s, &mut k)?;
            p.read(&mut s, &mut k, TABLE, 0)
        })?;
    }

    b.time("read all", "plain", ready, |()| whole(&f.plain))?;
    b.time("read all", "folder", ready, |()| {
        ITEMS
            .iter()
            .try_fold(0, |n, (name, _)| Ok(n + whole(&f.folder.join(name))?))
    })?;
    b.time("read all", "folder with checksum", ready, |()| {
        for (name, _) in ITEMS {
            io(blake3::Hasher::new().update_reader(io(File::open(f.folder.join(name)))?))?;
        }
        Ok(())
    })?;
    b.time("read all", "archive", ready, |()| {
        let mut a = tar::Archive::new(io(zstd::Decoder::new(io(File::open(&f.tar))?))?);
        let mut n = 0;
        for e in io(a.entries())? {
            n += io(std::io::copy(&mut io(e)?, &mut std::io::sink()))?;
        }
        Ok(n)
    })?;
    let out = dir.join("unpacked");
    b.time(
        "read all",
        "archive to files",
        || {
            let _ = fs::remove_dir_all(&out);
            Ok(())
        },
        |()| baseline::run("tar-export", &f.tar, &out),
    )?;
    b.time("read all", "byuf", ready, |()| {
        let mut s = open(&f.byuf, false)?;
        let p = Project::open(&mut s, &mut k)?;
        every_part(&p, &mut s, &mut k)
    })?;
    b.time("read all", "byuf large reads", ready, |()| {
        let mut s = open(&f.byuf, true)?;
        let p = Project::open(&mut s, &mut k)?;
        every_part(&p, &mut s, &mut k)
    })?;
    // From here also one key request per purpose instead of one per part.
    for threads in [1, 2, 4] {
        b.time(
            "read all",
            &format!("byuf large reads one key x{threads}"),
            ready,
            |()| every_part_together(&mut open(&f.byuf, true)?, &mut k, threads),
        )?;
    }
    b.time("search word", "folder", ready, |()| {
        baseline::run("folder-search", &f.folder, none)
    })?;
    b.time("search word", "archive", ready, |()| {
        baseline::run("tar-search", &f.tar, none)
    })?;
    for (form, bulk) in [("byuf", false), ("byuf large reads", true)] {
        b.time("search word", form, ready, |()| {
            let mut s = open(&f.byuf, bulk)?;
            let p = Project::open(&mut s, &mut k)?;
            p.search(&mut s, &mut k, WORD)
        })?;
    }

    let copy = dir.join("copy");
    let clean = || {
        let _ = fs::remove_dir_all(&copy);
        let _ = fs::remove_file(&copy);
        Ok(())
    };
    for (form, path) in [("plain", &f.plain), ("archive", &f.tar), ("byuf", &f.byuf)] {
        b.time("copy", form, clean, |()| {
            io(std::io::copy(
                &mut io(File::open(path))?,
                &mut new_file(&copy)?,
            ))
        })?;
    }
    b.time("copy", "folder", clean, |()| {
        io(fs::create_dir(&copy))?;
        ITEMS.iter().try_fold(0, |n, (name, _)| {
            let mut from = io(File::open(f.folder.join(name)))?;
            Ok(n + io(std::io::copy(&mut from, &mut new_file(&copy.join(name))?))?)
        })
    })?;
    clean()?;

    // Edits last: these change the files.
    time_rewrites(
        b,
        "change one part",
        "plain",
        &f.plain,
        table_at,
        [&original, &changed],
    )?;
    let mut n = 0;
    let mut next = || {
        n += 1;
        Ok(edits[n % 2])
    };
    b.time("change one part", "folder", &mut next, |e| {
        baseline::run("folder-update", &f.folder, e)
    })?;
    b.time("change one part", "archive", &mut next, |e| {
        baseline::run("tar-update", &f.tar, e)
    })?;
    for (form, bulk) in [("byuf", false), ("byuf large reads", true)] {
        b.time(
            "change one part",
            form,
            || table(next()?),
            |data| {
                let mut s = open(&f.byuf, bulk)?;
                let p = Project::open(&mut s, &mut k)?;
                p.replace(
                    &mut s,
                    &mut k,
                    Input {
                        kind: TABLE,
                        data: &data,
                    },
                )
            },
        )?;
    }
    // One letter in the middle of the long text. Today all blocks of a kind are replaced.
    let long = f.folder.join("report.md");
    let mut text = io(fs::read(&long))?;
    let middle = text.len() / 2;
    let letter = *text.get(middle).ok_or(Error::Bounds)?;
    for (form, file, base) in [("plain", &f.plain, text_at), ("folder", &long, 0)] {
        time_rewrites(
            b,
            "change one letter in a long text",
            form,
            file,
            base + middle as u64,
            [&[letter], &[letter ^ 1]],
        )?;
    }
    let start = weight(&f.byuf)?;
    b.time("change one letter in a long text", "byuf", ready, |()| {
        let mut s = open(&f.byuf, true)?;
        text[middle] ^= 1;
        let p = Project::open(&mut s, &mut k)?;
        let mut blocks = text.chunks(BLOCK);
        p.replace_stream(&mut s, &mut k, TEXT, |buf| {
            Ok(blocks.next().map(|d| {
                buf[..d.len()].copy_from_slice(d);
                d.len()
            }))
        })
    })?;
    let edits = b.trials as u64 + 1;
    size(
        "growth per letter",
        "byuf",
        (weight(&f.byuf)? - start) / edits,
    );
    // Only the changed block and what follows it in the same part.
    let last = text.len().div_ceil(BLOCK) - 1;
    for (place, i) in [("first", 0), ("middle", last / 2), ("last", last)] {
        let start = weight(&f.byuf)?;
        let form = format!("byuf {place} block");
        b.time("change one letter in a long text", &form, ready, |()| {
            let mut s = open(&f.byuf, true)?;
            text[i * BLOCK] ^= 1;
            let p = Project::open(&mut s, &mut k)?;
            let mut new = text.chunks(BLOCK).nth(i);
            let i = i as u32;
            p.replace_blocks(&mut s, &mut k, TEXT, i..i + 1, |buf| {
                Ok(new.take().map(|d| {
                    buf[..d.len()].copy_from_slice(d);
                    d.len()
                }))
            })
        })?;
        size(
            "growth per letter",
            &form,
            (weight(&f.byuf)? - start) / edits,
        );
    }
    let mut s = open(&f.byuf, true)?;
    let p = Project::open(&mut s, &mut k)?;
    for (i, d) in text.chunks(BLOCK).enumerate() {
        if **p.read(&mut s, &mut k, TEXT, i as u32)? != *d {
            return Err(Error::Integrity);
        }
    }
    drop(s);
    let before = weight(&f.byuf)?;
    let saves = 100;
    for _ in 0..saves {
        let mut s = open(&f.byuf, true)?;
        let p = Project::open(&mut s, &mut k)?;
        p.replace(
            &mut s,
            &mut k,
            Input {
                kind: TABLE,
                data: &table(next()?)?,
            },
        )?;
    }
    size(
        "growth per small change",
        "byuf",
        (weight(&f.byuf)? - before) / saves,
    );

    // What is left after a power loss while saving.
    for (form, path) in [("folder", &f.folder), ("archive", &f.tar)] {
        let op = |s: &str| format!("{}-{s}", if form == "archive" { "tar" } else { form });
        let half = op("interrupt");
        b.time(
            "recover today",
            form,
            || baseline::run(&half, path, next()?),
            |_| baseline::run(&op("recover"), path, none),
        )?;
    }
    Ok(())
}

/// Change one byte at a random place and use everything. Who notices?
fn damage(dir: &Path, keys: &Path, src: &Path, rounds: u64) -> Result<()> {
    let (folder, tar, byuf) = (dir.join("d"), dir.join("d.tar.zst"), dir.join("d.byuf"));
    let mut k = vault(keys, "damage")?;
    baseline::run("folder-pack", &folder, src)?;
    baseline::run("tar-pack", &tar, src)?;
    pack(&mut Store::open(&byuf, true, true)?, &mut k, src, false)?;
    let out = dir.join("d-out");
    let same = |a: &Path| -> Result<bool> {
        for (name, _) in ITEMS {
            if fs::read(a.join(name)).ok() != Some(io(fs::read(src.join(name)))?) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut place = |len: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % len
    };
    let flip = |path: &Path, at: u64| -> Result<()> {
        let f = io(fs::OpenOptions::new().read(true).write(true).open(path))?;
        let mut b = [0];
        io(f.read_exact_at(&mut b, at))?;
        io(f.write_all_at(&[b[0] ^ 0x10], at))
    };
    let (mut unnoticed, mut noticed) = ([0; 3], [0; 3]);
    for _ in 0..rounds {
        // Folder: a place in the files together. Reading never fails.
        let mut at = place(weight(&folder)?);
        for (name, _) in ITEMS {
            let file = folder.join(name);
            let len = io(fs::metadata(&file))?.len();
            if at < len {
                flip(&file, at)?;
                unnoticed[0] += u64::from(!same(&folder)?);
                flip(&file, at)?;
                break;
            }
            at -= len;
        }
        let at = place(weight(&tar)?);
        flip(&tar, at)?;
        let _ = fs::remove_dir_all(&out);
        match baseline::run("tar-export", &tar, &out) {
            Err(_) => noticed[1] += 1,
            Ok(_) => unnoticed[1] += u64::from(!same(&out)?),
        }
        flip(&tar, at)?;
        let at = place(weight(&byuf)?);
        flip(&byuf, at)?;
        let mut s = open(&byuf, true)?;
        let settled = Project::resume(&mut s, &mut k).and_then(|p| p.settle(&mut s, &mut k));
        noticed[2] += u64::from(settled.is_err());
        let used = Project::open(&mut s, &mut k).and_then(|p| every_part(&p, &mut s, &mut k));
        unnoticed[2] += u64::from(used.is_ok() && settled.is_ok());
        drop(s);
        flip(&byuf, at)?;
    }
    for (i, form) in ["folder", "archive", "byuf"].iter().enumerate() {
        size("damage used without a warning", form, unnoticed[i]);
        size("damage noticed", form, noticed[i]);
    }
    Ok(())
}

/// Sizes of small content, and many small parts in one place.
fn small(b: &Bench, dir: &Path, keys: &Path, text: &[u8]) -> Result<()> {
    let mut k = vault(keys, "small-0")?;
    for n in [100, 1000, 10_000, 100_000, 1_000_000] {
        let note = &text[..n];
        size(&format!("text of {n}"), "plain", n as u64);
        size(
            &format!("text of {n}"),
            "archive",
            io(zstd::encode_all(note, 3))?.len() as u64,
        );
        let path = dir.join(format!("note{n}.byuf"));
        k = if n == 100 {
            k
        } else {
            vault(keys, &format!("small-{n}"))?
        };
        let mut s = Store::open(&path, true, true)?;
        let mut parts = note.chunks(BLOCK);
        let p = Project::create(&mut s, &mut k, false, |buf| {
            Ok(parts.next().map(|d| {
                buf[..d.len()].copy_from_slice(d);
                (TEXT, d.len())
            }))
        })?;
        size(&format!("text of {n}"), "byuf", p.head().end);
    }
    let many = 1000;
    let part = |i: usize| &text[i * 1000..][..1000];
    let folder = dir.join("many");
    let tar = dir.join("many.tar.zst");
    let byuf = dir.join("many.byuf");
    let mut k = vault(keys, "many")?;
    let clean = |path: &Path| {
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_file(path);
        Ok(())
    };
    for (form, each) in [("folder", true), ("folder without sync per file", false)] {
        b.time(
            "write 1000 small parts",
            form,
            || clean(&folder),
            |()| {
                io(fs::create_dir(&folder))?;
                for i in 0..many {
                    let mut f = new_file(&folder.join(format!("{i:04}")))?;
                    io(f.write_all(part(i)))?;
                    if each {
                        io(f.sync_all())?;
                    }
                }
                io(io(File::open(&folder))?.sync_all())
            },
        )?;
    }
    b.time(
        "write 1000 small parts",
        "archive",
        || clean(&tar),
        |()| {
            let enc = io(zstd::Encoder::new(new_file(&tar)?, 3))?;
            let mut a = tar::Builder::new(enc);
            for i in 0..many {
                let mut h = tar::Header::new_gnu();
                h.set_size(1000);
                h.set_mode(0o600);
                io(a.append_data(&mut h, format!("{i:04}"), part(i)))?;
            }
            io(io(io(a.into_inner())?.finish())?.sync_all())?;
            sync_parent(&tar)
        },
    )?;
    let create = |k: &mut dyn FnMut(&mut Store) -> Result<Project>| {
        clean(&byuf)?;
        k(&mut Store::open(&byuf, true, true)?)
    };
    let mut round = 0;
    let mut latest = None;
    b.time(
        "write 1000 small parts",
        "byuf",
        || {
            round += 1;
            vault(keys, &format!("many-{round}"))
        },
        |mut k| {
            let mut i = 0;
            create(&mut |s| {
                Project::create(s, &mut k, false, |buf| {
                    if i == many {
                        return Ok(None);
                    }
                    buf[..1000].copy_from_slice(part(i));
                    i += 1;
                    Ok(Some((TEXT, 1000)))
                })
            })?;
            latest = Some(k);
            Ok(())
        },
    )?;
    if let Some(last) = latest {
        k = last;
    }
    let disk = |path: &Path| -> Result<u64> {
        use std::os::unix::fs::MetadataExt;
        if !path.is_dir() {
            return Ok(io(fs::metadata(path))?.blocks() * 512);
        }
        let own = io(fs::metadata(path))?.blocks() * 512;
        io(fs::read_dir(path))?.try_fold(own, |n, e| Ok(n + io(io(e)?.metadata())?.blocks() * 512))
    };
    for (form, path) in [("folder", &folder), ("archive", &tar), ("byuf", &byuf)] {
        size("1000 small parts", form, weight(path)?);
        size("1000 small parts on disk", form, disk(path)?);
    }
    b.time(
        "read 1000 small parts",
        "folder",
        || Ok(()),
        |()| (0..many).try_fold(0, |n, i| Ok(n + whole(&folder.join(format!("{i:04}")))?)),
    )?;
    b.time(
        "read 1000 small parts",
        "archive",
        || Ok(()),
        |()| {
            let mut a = tar::Archive::new(io(zstd::Decoder::new(io(File::open(&tar))?))?);
            let mut n = 0;
            for e in io(a.entries())? {
                n += io(std::io::copy(&mut io(e)?, &mut std::io::sink()))?;
            }
            Ok(n)
        },
    )?;
    b.time(
        "read 1000 small parts",
        "byuf",
        || open(&byuf, false),
        |mut s| {
            let p = Project::open(&mut s, &mut k)?;
            every_part_of(&p, &mut s, &mut k)
        },
    )?;
    b.time(
        "read 1000 small parts",
        "byuf large reads",
        || open(&byuf, true),
        |mut s| {
            let mut k = cached(&mut k);
            let p = Project::open(&mut s, &mut k)?;
            every_part_of(&p, &mut s, &mut k)
        },
    )?;
    Ok(())
}
/// Keys that were already released to this reader, for one file version.
struct Held(Head, HashMap<u8, Secret>);
impl Keyring for Held {
    fn random(&mut self, _: &mut [u8]) -> Result<()> {
        Err(Error::Authorization)
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Err(Error::Authorization)
    }
    fn key(&mut self, _: &[u8; 16], _: &[Envelope], domain: Domain) -> Result<Secret> {
        let key = self.1.get(&(domain as u8));
        key.cloned().ok_or(Error::Authorization)
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(Some(self.0))
    }
    fn publish(&mut self, _: Option<Head>, _: Head) -> Result<()> {
        Err(Error::Authorization)
    }
}
/// Every reader takes the next part that nobody has read yet.
fn every_part_together(s: &mut Store, k: &mut Keys, threads: usize) -> Result<u64> {
    let mut k = cached(k);
    let p = Project::open(s, &mut k)?;
    for (_, kind) in [ITEMS[0], ITEMS[1]] {
        p.read(s, &mut k, kind, 0)?;
    }
    let list: Vec<_> = ITEMS
        .iter()
        .flat_map(|&(_, kind)| (0..p.blocks(kind) as u32).map(move |seq| (kind, seq)))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut jobs = vec![];
        for _ in 0..threads {
            let mut keys = Held(p.head(), k.1.clone());
            let mut own = Store::shared(io(s.file.try_clone())?);
            let (p, list, next) = (&p, &list, &next);
            jobs.push(scope.spawn(move || {
                let mut n = 0;
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&(kind, seq)) = list.get(i) else {
                        return Ok(n);
                    };
                    n += p.read(&mut own, &mut keys, kind, seq)?.len() as u64;
                }
            }));
        }
        jobs.into_iter()
            .try_fold(0, |n, job| Ok(n + job.join().map_err(|_| Error::Io)??))
    })
}
fn every_part_of(p: &Project, s: &mut Store, k: &mut impl Keyring) -> Result<u64> {
    (0..p.blocks(TEXT)).try_fold(0, |n, i| Ok(n + p.read(s, k, TEXT, i as u32)?.len() as u64))
}

/// `measure WORK VAULT WHAT[-SIZE][-cold]`, with the fixtures in `inputs/`.
pub fn run(dir: &Path, keys: &Path, what: &str) -> Result<()> {
    let (what, cold) = what
        .strip_suffix("-cold")
        .map_or((what, false), |w| (w, true));
    let b = Bench { trials: 15, cold };
    let (what, size) = what.split_once('-').unwrap_or((what, "large"));
    let src = &Path::new("inputs").join(size);
    let edit = Path::new(if size == "small" {
        "inputs/small-edit.cbor"
    } else {
        "inputs/large-edit.cbor"
    });
    let text = io(fs::read(src.join("report.md")))?;
    match what {
        "recovery" => recovery(&b, dir, keys, src, &table(edit)?),
        "everyday" => everyday(&b, dir, keys, src, [&src.join("table.cbor"), edit]),
        "damage" => damage(dir, keys, src, 100),
        "small" => small(&b, dir, keys, &text),
        _ => Err(Error::Unsupported),
    }
}
