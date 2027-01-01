//! Install into a new image file, for the independent reader and for a virtual machine:
//! `disk_image FIRMWARE STORE NEW_IMAGE SECTORS`. It never opens an existing file, so
//! never a real disk.
use install_plan::*;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;

struct Image(File);
impl ReadOnlyTarget for Image {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        let sectors = self.0.metadata().ok()?.len() / SECTOR as u64;
        Some((DiskIdentity::new(b"image")?, sectors))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        self.0.read_at(out, first * SECTOR as u64).ok()
    }
}
impl WritableTarget for Image {
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()> {
        self.0.write_all_at(bytes, first * SECTOR as u64).ok()
    }
    fn flush(&mut self) -> Option<()> {
        self.0.sync_data().ok()
    }
}

struct Files([File; 2]);
impl Medium for Files {
    /// The length in each manifest in sectors, rounded up to 4096 bytes.
    fn images(&self) -> [u32; 2] {
        [INBOX, RECOVERY_INBOX].map(|sector| {
            let mut length = [0; 4];
            let at = sector * SECTOR as u64 + 16;
            self.0[1].read_exact_at(&mut length, at).unwrap();
            u32::from_le_bytes(length).div_ceil(4096) * 8
        })
    }
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        let file = &self.0[usize::from(part == Part::Store)];
        file.read_at(out, first * SECTOR as u64).ok()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [firmware, store, image, sectors] = &args[..] else {
        panic!("usage: disk_image FIRMWARE STORE NEW_IMAGE SECTORS")
    };
    let mut medium = Files([firmware, store].map(|path| File::open(path).unwrap()));
    let mut new = File::options();
    new.read(true).write(true).create_new(true);
    let file = new.open(image).expect("a new file");
    file.set_len(sectors.parse::<u64>().unwrap() * SECTOR as u64)
        .unwrap();
    let (mut random, mut token) = ([0; 64], [0; 32]);
    let mut source = File::open("/dev/urandom").unwrap();
    source.read_exact(&mut random).unwrap();
    source.read_exact(&mut token).unwrap();

    let mut target = Image(file);
    let entry = scan(&mut target, &mut medium).unwrap();
    let consent = plan(&[entry], &entry.identity).unwrap().confirm();
    let consent = consent.expect("the image is large enough");
    let approved = revalidate_target(&[entry], consent, target, &mut medium, |_| true).unwrap();
    install(
        approved,
        &mut medium,
        Ids::from_random(random, token).unwrap(),
        |_| true,
    )
    .unwrap();
}
