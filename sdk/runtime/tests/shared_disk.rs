//! Two programs with a right on one disk. The drive forgets every write without a completed flush
//! at each reset, and a failed request resets it, as the kernel does. The kernel tells only the
//! program that asked.
use nieuw_os_sdk_runtime::{block::Unflushed, Error};

#[derive(Default)]
struct Drive {
    resets: u32,
    /// Values that a power cut keeps, and what the drive only accepted, per program.
    durable: [Vec<u32>; 2],
    accepted: [Vec<u32>; 2],
}

impl Drive {
    fn reset(&mut self) {
        self.resets += 1;
        self.accepted = Default::default();
    }
    /// A request gives the number from before the reset that its own failure causes.
    fn request(&mut self, fails: bool) -> Result<u32, Error> {
        if fails {
            self.reset();
            return Err(Error::Kernel(-16));
        }
        Ok(self.resets)
    }
    fn flush(&mut self, fails: bool) -> Result<u32, Error> {
        let result = self.request(fails)?;
        for (kept, new) in self.durable.iter_mut().zip(&mut self.accepted) {
            kept.append(new);
        }
        Ok(result)
    }
}

/// How many saves were confirmed, and how many of those the drive had lost.
fn run(seed: u64, compared: bool) -> (u32, u32) {
    let mut state = seed;
    let mut next = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) % below
    };
    let mut drive = Drive::default();
    let mut users: [(Unflushed, Vec<u32>); 2] = Default::default();
    let (mut saved, mut lost) = (0, 0);
    for value in 0..400 {
        let who = next(2) as usize;
        let fails = next(12) == 0;
        let (unflushed, upload) = &mut users[who];
        if next(4) != 0 {
            match drive.request(fails) {
                Ok(resets) => {
                    drive.accepted[who].push(value);
                    unflushed.used(resets);
                    upload.push(value);
                }
                // The service ends this upload. The adapter still knows about it.
                Err(_) => upload.clear(),
            }
            continue;
        }
        let result = drive.flush(fails);
        let confirmed = if compared {
            unflushed.flushed(result).is_ok()
        } else {
            result.is_ok()
        };
        if confirmed && !upload.is_empty() {
            saved += 1;
            lost += u32::from(!upload.iter().all(|v| drive.durable[who].contains(v)));
        }
        upload.clear();
    }
    (saved, lost)
}

#[test]
fn a_confirmed_save_is_on_the_disk_whatever_the_other_program_does() {
    let (mut saved, mut lost_without) = (0, 0);
    for seed in 1..=500 {
        let (confirmed, lost) = run(seed, true);
        assert_eq!(lost, 0, "seed {seed}");
        saved += confirmed;
        lost_without += run(seed, false).1;
    }
    // Saves still succeed after an error, and without the number this test does find lost ones.
    assert!(
        saved > 5_000 && lost_without > 500,
        "{saved} {lost_without}"
    );
}

/// A mount reads what an earlier process left in the drive, and confirms it with a flush.
#[test]
fn a_reset_between_the_first_read_and_its_flush_is_noticed() {
    let mut mount = Unflushed::default();
    let mut drive = Drive::default();
    mount.used(drive.request(false).unwrap());
    let _ = drive.request(true);
    assert!(mount.flushed(drive.flush(false)).is_err());
    mount.used(drive.request(false).unwrap());
    assert!(mount.flushed(drive.flush(false)).is_ok());
}
