//! Same-process family, same bytes. Only the four controlled regular files.
use super::*;
use std::io::{BufReader, BufWriter};
fn pack(dest: &Path, src: &Path) -> Result<()> {
    let enc = io(zstd::Encoder::new(BufWriter::new(new_file(dest)?), 3))?;
    let mut tar = tar::Builder::new(enc);
    tar.mode(tar::HeaderMode::Deterministic);
    for (name, _) in ITEMS {
        let mut f = io(File::open(src.join(name)))?;
        io(tar.append_file(name, &mut f))?;
    }
    let mut w = io(io(tar.into_inner())?.finish())?;
    io(w.flush())?;
    io(w.get_ref().sync_all())?;
    sync_parent(dest)
}
fn unpack(path: &Path, target: Option<&Path>, want: &str) -> Result<Vec<u8>> {
    let reader = io(zstd::Decoder::new(BufReader::new(io(File::open(path))?)))?;
    let mut a = tar::Archive::new(reader);
    let mut count = 0;
    let mut data = vec![];
    for item in io(a.entries())? {
        let mut entry = io(item)?;
        let name = ITEMS.get(count).ok_or(Error::Bounds)?.0;
        if !entry.header().entry_type().is_file()
            || entry.path_bytes().as_ref() != name.as_bytes()
            || entry.size() > 100 * 1024 * 1024
        {
            return Err(Error::Integrity);
        }
        if let Some(dir) = target {
            io(std::io::copy(&mut entry, &mut new_file(&dir.join(name))?))?;
        } else if name == want {
            if entry.size() > BLOCK as u64 {
                return Err(Error::Bounds);
            }
            io(entry.read_to_end(&mut data))?;
            return Ok(data);
        }
        count += 1;
    }
    if count != ITEMS.len() || target.is_none() {
        return Err(Error::Missing);
    }
    Ok(data)
}
pub fn run(action: &str, path: &Path, arg: &Path) -> Result<String> {
    let archive = action.starts_with("tar-");
    let op = action.split_once('-').ok_or(Error::InvalidIndex)?.1;
    let dest = if archive {
        path.to_owned()
    } else {
        path.join("table.cbor")
    };
    let pending = dest.with_extension("pending");
    if op == "pack" && !archive {
        io(fs::create_dir(path))?;
        for (name, _) in ITEMS {
            let mut f = new_file(&path.join(name))?;
            io(std::io::copy(&mut io(File::open(arg.join(name)))?, &mut f))?;
            io(f.sync_all())?;
        }
        io(io(File::open(path))?.sync_all())?;
        sync_parent(path)?;
        return Ok("ok".into());
    }
    if op == "pack" && archive {
        pack(path, arg)?;
        return Ok("ok".into());
    }
    if op == "recover" {
        io(fs::remove_file(&pending))?;
        sync_parent(&dest)?;
        return Ok("ok".into());
    }
    if op == "export" && archive {
        io(fs::create_dir(arg))?;
        unpack(path, Some(arg), "")?;
        return Ok("ok".into());
    }
    if op == "search" {
        let data = if archive {
            unpack(path, None, "index.tsv")?
        } else {
            table(&path.join("index.tsv"))?
        };
        return if std::str::from_utf8(&data)
            .map_err(|_| Error::InvalidIndex)?
            .lines()
            .any(|l| l.split_once('\t').is_some_and(|(x, _)| x == WORD))
        {
            Ok("found".into())
        } else {
            Err(Error::Missing)
        };
    }
    if op == "read" {
        let old = if archive {
            unpack(path, None, "table.cbor")?
        } else {
            table(&dest)?
        };
        return Ok(blake3::hash(&old).to_hex().to_string());
    }
    if !matches!(op, "interrupt" | "update") {
        return Err(Error::Unsupported);
    }
    let new = table(arg)?;
    let digest = if archive {
        let dir = dest.with_extension("unpacked");
        io(fs::create_dir(&dir))?;
        unpack(path, Some(&dir), "")?;
        let file = dir.join("table.cbor");
        let old = table(&file)?;
        io(fs::write(&file, new))?;
        pack(&pending, &dir)?;
        for (name, _) in ITEMS {
            io(fs::remove_file(dir.join(name)))?;
        }
        io(fs::remove_dir(dir))?;
        blake3::hash(&old)
    } else {
        let old = table(&dest)?;
        let mut file = new_file(&pending)?;
        io(file.write_all(&new))?;
        io(file.sync_all())?;
        blake3::hash(&old)
    };
    if op == "interrupt" {
        let f = io(std::fs::OpenOptions::new().write(true).open(&pending))?;
        io(f.set_len(io(f.metadata())?.len() / 2))?;
        io(f.sync_all())?;
        return Ok("interrupted".into());
    }
    io(fs::rename(&pending, &dest))?;
    sync_parent(&dest)?;
    Ok(digest.to_hex().to_string())
}
