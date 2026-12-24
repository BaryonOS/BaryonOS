//! Commands operate on synthetic research files in an exclusive directory.
mod adapter;
#[cfg(feature = "comparison")]
mod baseline;
#[cfg(feature = "comparison")]
mod measure;
mod portable;
#[cfg(any(test, feature = "comparison"))]
mod quick;
use adapter::{io, new_file, sync_parent, Keys, Store};
use baryon_format::*;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    time::Instant,
};
const ITEMS: [(&str, u16); 4] = [
    ("index.tsv", INDEX),
    ("report.md", TEXT),
    ("table.cbor", TABLE),
    ("image.png", IMAGE),
];
const WORD: &str = "veldlab";
fn rss() -> u64 {
    fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find(|line| line.starts_with("VmHWM:"))
        .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
        .unwrap_or_default()
}
fn table(file: &Path) -> Result<Vec<u8>> {
    let f = io(File::open(file))?;
    let mut v = vec![];
    io(f.take(BLOCK as u64 + 1).read_to_end(&mut v))?;
    if v.len() > BLOCK || v.is_empty() {
        return Err(Error::Bounds);
    }
    Ok(v)
}
fn pack(s: &mut Store, k: &mut Keys, src: &Path, parity: bool) -> Result<Project> {
    Project::create(s, k, parity, parts(src))
}
fn parts(src: &Path) -> impl FnMut(&mut [u8]) -> Result<Option<(u16, usize)>> + '_ {
    let mut files = ITEMS.into_iter();
    let mut file = None;
    move |buf| loop {
        if let Some((kind, ref mut f)) = file {
            let mut count = 0;
            while count < buf.len() {
                let n = io(Read::read(f, &mut buf[count..]))?;
                if n == 0 {
                    break;
                }
                count += n;
            }
            if count > 0 {
                return Ok(Some((kind, count)));
            }
        }
        let Some((name, kind)) = files.next() else {
            return Ok(None);
        };
        file = Some((kind, io(File::open(src.join(name)))?));
    }
}
// Only ever remove a new, incomplete repair copy. The input is immutable.
struct PendingCopy<'a>(Option<&'a Path>);
impl Drop for PendingCopy<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.0 {
            let _ = fs::remove_file(path);
        }
    }
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let get = |i: usize| args.get(i).map(String::as_str).ok_or(Error::InvalidIndex);
    let action = get(0)?;
    let path = Path::new(get(1)?);
    let dir = Path::new(get(2)?);
    let start = Instant::now();
    if let Some(op) = action.strip_prefix("snapshot-") {
        return portable::run(op, path, dir, start);
    }
    #[cfg(feature = "comparison")]
    if action == "measure" {
        return measure::run(path, dir, get(3)?);
    }
    #[cfg(feature = "comparison")]
    if action.starts_with("tar-") || action.starts_with("folder-") {
        let answer = baseline::run(action, path, dir)?;
        println!(
            "{} {} {} {}",
            action,
            start.elapsed().as_nanos(),
            rss(),
            answer
        );
        return Ok(());
    }
    if action == "provision" {
        Keys::open(dir, true, false)?;
        return Ok(());
    }
    let create = matches!(action, "pack" | "parity");
    let mut keys = Keys::open(dir, create, action == "search")?;
    if create {
        if args.len() > 9 {
            return Err(Error::TooLarge);
        }
        for r in args.iter().skip(4) {
            keys.recipients
                .push(Keys::open(Path::new(r), false, false)?);
        }
    }
    let mut pending = PendingCopy(None);
    let fixed = if action == "repair" {
        let dest = Path::new(get(3)?);
        let mut target = new_file(dest)?;
        pending.0 = Some(dest);
        io(std::io::copy(&mut io(File::open(path))?, &mut target))?;
        io(target.sync_all())?;
        dest
    } else {
        path
    };
    let mut s = Store::open(
        fixed,
        create,
        create
            || matches!(
                action,
                "update" | "interrupt" | "unpublished" | "recover" | "repair"
            ),
    )?;
    let p = if create {
        pack(&mut s, &mut keys, Path::new(get(3)?), action == "parity")?
    } else if action == "recover" {
        let recovered = Project::recover(&mut s, &mut keys)?;
        let stale = dir.join("pending");
        if io(stale.try_exists())? {
            io(fs::remove_file(&stale))?;
            sync_parent(&stale)?;
        }
        recovered
    } else if action == "repair" {
        Project::repair_copy(&mut s, &mut keys)?
    } else {
        Project::open(&mut s, &mut keys)?
    };
    for seq in 0..p.blocks(IMAGE) {
        let (a, n) = p.location(IMAGE, seq as u32)?;
        s.images.push((a, a + n as u64));
    }
    let mut answer = String::from("ok");
    match action {
        "pack" | "parity" | "recover" => {}
        "read" | "update" | "interrupt" | "unpublished" => {
            let old = p.read(&mut s, &mut keys, TABLE, 0)?;
            answer = blake3::hash(&old).to_hex().to_string();
            if action != "read" {
                let new = table(Path::new(get(3)?))?;
                if old.as_slice() == new {
                    return Err(Error::InvalidIndex);
                }
                if action == "interrupt" {
                    s.cut = Some(get(4)?.parse().map_err(|_| Error::Bounds)?);
                }
                keys.fail_publish = action == "unpublished";
                let result = p.replace(
                    &mut s,
                    &mut keys,
                    Input {
                        kind: TABLE,
                        data: &new,
                    },
                );
                if matches!(action, "interrupt" | "unpublished") {
                    if !matches!(result, Err(Error::Io)) || s.cut.is_some_and(|n| s.writes != n) {
                        return Err(Error::Integrity);
                    }
                    answer = "interrupted".to_owned();
                } else {
                    result?;
                }
            }
        }
        "search" => {
            if !p.search(&mut s, &mut keys, WORD)? || keys.counts[0] != 0 {
                return Err(Error::InvalidIndex);
            }
            answer = "found".to_owned();
        }
        "verify" => p.verify(&mut s, &mut keys)?,
        "repair" => {
            sync_parent(fixed)?;
            pending.0 = None;
        }
        "export" => {
            let out = Path::new(get(3)?);
            io(fs::create_dir(out))?;
            for (name, kind) in ITEMS {
                let mut f = new_file(&out.join(name))?;
                let blocks = p.blocks(kind);
                if blocks == 0 {
                    return Err(Error::Missing);
                }
                for seq in 0..blocks {
                    io(f.write_all(&p.read(&mut s, &mut keys, kind, seq as u32)?))?;
                }
            }
        }
        "locations" => {
            for (name, kind) in ITEMS {
                let (at, n) = p.location(kind, 0)?;
                println!("{name} {at} {n}");
            }
        }
        _ => return Err(Error::Unsupported),
    }
    if matches!(action, "read" | "update" | "search") && s.image_reads != 0 {
        return Err(Error::Integrity);
    }
    let nanos = start.elapsed().as_nanos();
    println!("{} {} {} {} size={} read={} written={} image_reads={} content_keys={} metadata_keys={} index_keys={}",action,nanos,rss(),answer,s.extent()?,s.reads,s.writes,s.image_reads,keys.counts[0],keys.counts[1],keys.counts[2]);
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("BYUF: {e:?}");
        std::process::exit(2)
    }
}
