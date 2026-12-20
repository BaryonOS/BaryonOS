//! Only raw, independent 32-byte PSKs from a private input pipe. No passphrases.
use super::*;
use baryon_format::snapshot::Snapshot;
use zeroize::Zeroizing;
fn secret() -> Result<Secret> {
    let mut key = Zeroizing::new([0; 32]);
    std::io::stdin()
        .read_exact(&mut *key)
        .map_err(|_| Error::Locked)?;
    Ok(key)
}
pub(super) fn run(op: &str, path: &Path, arg: &Path, start: Instant) -> Result<()> {
    let key = secret()?;
    let mut rng = io(File::open("/dev/urandom"))?;
    let mut entropy = |dst: &mut [u8]| io(rng.read_exact(dst));
    let mut pending = PendingCopy(None);
    let mut s = Store::open(path, op == "seal", op == "seal")?;
    let mut answer = String::from("ok");
    if op == "seal" {
        pending.0 = Some(path);
        Snapshot::create(&mut s, &key, &mut entropy, parts(arg))?;
        Snapshot::open(&mut s, &key, None)?.verify(&mut s)?;
        sync_parent(path)?;
    } else if op == "repair" || op == "rotate" {
        let mut out = Store::open(arg, true, true)?;
        pending.0 = Some(arg);
        if op == "repair" {
            Snapshot::repair(&mut s, &mut out, &key, None)?;
        } else {
            let new = secret()?;
            if *new == *key {
                return Err(Error::Authorization);
            }
            let source = Snapshot::open(&mut s, &key, None)?;
            source.rotate(&mut s, &mut out, &new, &mut entropy)?;
            Snapshot::open(&mut out, &new, None)?.verify(&mut out)?;
        }
        sync_parent(arg)?;
    } else {
        let snapshot = Snapshot::open(&mut s, &key, None)?;
        match op {
            "verify" => snapshot.verify(&mut s)?,
            "read" => {
                answer = blake3::hash(&snapshot.read(&mut s, TABLE, 0)?)
                    .to_hex()
                    .to_string()
            }
            "export" => {
                snapshot.verify(&mut s)?;
                io(fs::create_dir(arg))?;
                for (name, kind) in ITEMS {
                    let mut file = new_file(&arg.join(name))?;
                    for n in 0..snapshot.blocks(kind) {
                        io(file.write_all(&snapshot.read(&mut s, kind, n as u32)?))?;
                    }
                    io(file.sync_all())?;
                }
            }
            "search" => {
                if snapshot.search(&mut s, WORD)? {
                    answer = "found".into()
                } else {
                    return Err(Error::Missing);
                }
            }
            _ => return Err(Error::Unsupported),
        }
    }
    pending.0 = None;
    println!(
        "{op} {} {} {answer} size={} read={}",
        start.elapsed().as_nanos(),
        rss(),
        s.extent()?,
        s.reads
    );
    Ok(())
}
