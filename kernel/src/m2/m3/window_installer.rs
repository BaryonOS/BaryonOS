//! A start from an installation medium (issue 1623): the installer runs in the
//! place of the volume service. It reads the medium and the target; it may write
//! the target only after init named the disk that the person agreed to, and the
//! kernel has asked the disk itself. There is no volume, key, network or settings
//! service, and only two apps without any storage.
#[cfg_attr(
    not(feature = "native-window-session-installer"),
    allow(unused_imports)
)]
use super::*;

#[cfg(not(feature = "native-window-session-installer"))]
mod start {
    use super::*;
    pub const ELF: &[u8] = &[];
    pub const fn installing() -> bool {
        false
    }
    pub fn manifest(_: &State) {}
    pub fn link(_: &State, _: u64, _: u64) {}
    pub fn unlink(_: &State) {}
    pub fn can_relink(_: &State, _: &[u64]) -> bool {
        true
    }
    pub fn poll(_: &State) {}
    pub fn ended(_: &State) {}
}
#[cfg(feature = "native-window-session-installer")]
mod start {
    use super::*;
    use m5::install;

    pub const ELF: &[u8] = include_bytes!(env!("NOS_INSTALLER_SERVICE_ELF"));
    /// Longest identity in a request of init.
    const MAX_IDENTITY: usize = 64;
    /// 0x54: the right was given already. The only error, with -8, that is no refusal.
    const GIVEN: i64 = -17;

    // Page of the installer.
    const MEDIUM: u64 = 40;
    const TARGET: u64 = 48;
    /// Target READ batching advisory only; the broker still validates every request.
    const READ_LIMIT: u64 = 464;
    /// Most bytes of one question whether a range is zero; 0: the target takes none.
    const ZERO_LIMIT: u64 = 480;
    /// The sectors of the image of the system, and from bit 32 on those of the recovery.
    const IMAGES: u64 = 472;
    /// Why there is no token; 0 when there is one.
    const REASON: u64 = 248;
    /// The 32 bytes of the token.
    const TOKEN: u64 = 256;
    const WRITE: u64 = 112;
    const LENGTH: u64 = 128;
    const IDENTITY: u64 = 136;
    /// Written by the installer, so only shown: 1 to 4 the stages of the work
    /// (`install_plan::wire`), 5 done, 6 stopped, with the reason in `WHY`.
    const PHASE: u64 = 200;
    const WHY: u64 = 224;
    /// Counts the links with the screen, after the words of the link.
    const LINK: u64 = 240;
    /// The size of the medium, and the GUID of its partition table, which no target has.
    const SIZE: u64 = 96;
    const GUID: u64 = 288;
    /// Page of init: names the installer in 0x54.
    const INIT_INSTALLER: u64 = 752;
    #[cfg(feature = "test-window-session-installer")]
    const TEST_SECTORS: u64 = 1000;
    /// TEST: for a target of this size the answer waits five ticks, until this one.
    #[cfg(feature = "test-window-session-installer")]
    const TEST_HOLD: (u64, u64) = (1024 * 1024 * 1024 / 512 / 2, 1008);
    /// Lines about a disk that was looked at, for one start.
    const LOOKS: u64 = 16;

    /// What the target still has to say before it may be written.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Step {
        /// The request for its identity.
        Identity(u64),
        /// It is the disk that the person agreed to, with `capacity` sectors. The header of
        /// a partition table in `sector` comes next, once no other request is in the way.
        Agreed { capacity: u64, sector: u64 },
        /// The request for that header.
        Table {
            capacity: u64,
            sector: u64,
            ticket: u64,
        },
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Right {
        /// Nobody has asked.
        Open,
        /// The target is being asked.
        Asked {
            step: Step,
            length: usize,
            identity: [u8; MAX_IDENTITY],
        },
        /// Given for this disk; init has not heard it yet.
        Given {
            length: usize,
            identity: [u8; MAX_IDENTITY],
        },
        /// Init has collected the successful grant.
        Answered,
        Refused(i64),
    }
    struct Install {
        /// Of this start; the process slot forgets it when the installer ends.
        pid: u64,
        right: Right,
        links: [u64; 2],
        looks: u64,
        phase: u64,
        over: bool,
    }
    static mut INSTALL: Install = Install {
        pid: 0,
        right: Right::Open,
        links: [0; 2],
        looks: 0,
        phase: 0,
        over: false,
    };
    fn install() -> &'static mut Install {
        // SAFETY: KERNEL held, IF=0, nonreentrant manifest, poll, exit and system
        // call paths; no borrow survives scheduling.
        unsafe { &mut *ptr::addr_of_mut!(INSTALL) }
    }

    pub fn installing() -> bool {
        crate::m2::from_medium()
    }
    fn alive(s: &State) -> bool {
        !matches!(s.processes[VOLUME].status, Status::Dead | Status::Dying)
    }

    pub fn manifest(s: &State) {
        let BootDisk::Installer { identity, .. } = crate::m2::disk() else {
            return;
        };
        let [init, installer] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
        let e = m4::engine();
        let mut read = |device, sector_count: Option<u64>| {
            sector_count.map_or(0, |sector_count| {
                let scope = BlockScope {
                    device,
                    first_sector: 0,
                    sector_count,
                };
                e.create_block_device_with_rights(installer, scope, BLOCK_READ)
                    .unwrap()
            })
        };
        let images = crate::m2::medium().map_or(0, |medium| {
            let [system, recovery] = medium.images().map(u64::from);
            system | recovery << 32
        });
        let medium = read(1, crate::m2::medium().map(|medium| medium.sectors()));
        let target = read(0, install::sectors());
        serial::write(if medium != 0 {
            b"DISK:CAPTURED\n"
        } else {
            b"DISK:REJECTED:NO_COPY\n"
        });
        #[cfg(feature = "test-window-session-installer")]
        if medium != 0 && install::medium_refuses_writes(s, init) {
            serial::write(b"TEST:INSTALLER_MEDIUM_READ_ONLY\n");
        }
        let entropy = e.create_entropy(installer).unwrap();
        for (at, value) in [
            (32, 1),
            (MEDIUM, medium),
            (TARGET, target),
            (READ_LIMIT, m5::read_limit()),
            (ZERO_LIMIT, m5::zero_limit()),
            (IMAGES, images),
            (64, entropy),
            (88, init),
            (SIZE, identity.size().unwrap()),
        ] {
            put(s, VOLUME, at, value);
        }
        for (at, word) in (GUID..)
            .step_by(8)
            .zip(crate::m2::disk().medium_guid().unwrap().as_chunks::<8>().0)
        {
            put(s, VOLUME, at, u64::from_le_bytes(*word));
        }
        // Only to name it: init can see it end, and cannot end it.
        let name = e.create_process_with(init, installer, OBSERVE).unwrap();
        put(s, INIT, INIT_INSTALLER, name);
        // TEST: init chooses its questions by the size of the target.
        #[cfg(feature = "test-window-session-installer")]
        put(s, INIT, TEST_SECTORS, install::sectors().unwrap_or(0));
        // Without a token no question of init reaches a disk, so nothing ever gets
        // a right to write one. The token itself is never printed.
        let token = crate::m2::take_install().0.and_then(|token| {
            if install::target_sector_mismatch() {
                Err(u64::from(install_plan::wire::SECTOR_SIZE))
            } else {
                Ok(token)
            }
        });
        match token {
            Ok(token) => {
                for (at, word) in (TOKEN..).step_by(8).zip(token.as_chunks::<8>().0) {
                    put(s, VOLUME, at, u64::from_le_bytes(*word));
                }
            }
            Err(reason) => {
                put(s, VOLUME, REASON, reason);
                install().right = Right::Refused(-5);
                print_number(b"INSTALLER:NO_TOKEN:", reason);
                let why = install_plan::wire::Cannot::from_reason(reason.try_into().unwrap_or(0));
                serial::write(b"INSTALLER:SUPPORT:");
                serial::write(why.code().as_bytes());
                serial::write(b"\n");
            }
        }
        install().pid = installer;
        serial::write(b"INSTALLER:START\n");
    }

    /// The link of the current screen with the installer. A new screen gets a new one.
    pub fn link(s: &State, comp: u64, _generation: u64) {
        if !installing() || !alive(s) {
            return;
        }
        let installer = s.processes[VOLUME].pid;
        let e = m4::engine();
        let (from_screen, to_installer) = channel(e, installer, comp);
        let (from_installer, to_screen) = channel(e, comp, installer);
        for (at, value) in [
            (720, to_installer),
            (728, from_installer),
            (736, installer),
            (744, 1),
        ] {
            put(s, COMP, at, value);
        }
        for (at, value) in [(56, from_screen), (72, to_screen), (80, comp)] {
            put(s, VOLUME, at, value);
        }
        put(s, VOLUME, LINK, word(s, VOLUME, LINK) + 1);
        install().links = [from_screen, to_screen];
        // The page of a new screen starts empty.
        #[cfg(feature = "test-window-session-installer")]
        if word(s, VOLUME, LINK) > 1 {
            let filled = [720, 728].iter().all(|at| word(s, COMP, *at) != 0);
            require(
                filled && word(s, COMP, 736) == installer && word(s, COMP, 744) == 1,
                b"INSTALLER_LINK",
            );
            print_number(b"TEST:INSTALLER_LINK:", word(s, VOLUME, LINK));
        }
    }
    pub fn can_relink(s: &State, exiting: &[u64]) -> bool {
        if !alive(s) {
            return true;
        }
        let pid = s.processes[VOLUME].pid;
        let e = m4::engine();
        e.available_slots(pid) >= 2
            && e.can_create_owned_endpoints_after_closing(pid, &install().links, 1, exiting)
    }
    pub fn unlink(s: &State) {
        if installing() && alive(s) {
            for handle in install().links {
                close_recorded(m4::engine(), s.processes[VOLUME].pid, handle);
            }
        }
    }

    /// 0x45 gave the installer an answer about this disk.
    pub fn looked(device: usize, sectors: u64) {
        let install = install();
        if device == 0 && !install.over && install.looks < LOOKS {
            install.looks += 1;
            print_number(b"INSTALLER:TARGET:", sectors);
        }
    }

    /// 0x54, only for init: let the installer write the target, when that disk
    /// itself still says to be `identity`. -8: asked, call again. `GIVEN`: the right
    /// was given, but not to this question. Every other error means that no right
    /// was given; once the disk was asked it also means that none will be.
    pub fn grant(s: &State, slot: usize, a: [u64; 6]) -> Result<(), i64> {
        if !installing() {
            return Err(-2);
        }
        if slot != INIT || s.processes[INIT].status == Status::Dead || runtime().init_done {
            return Err(-5);
        }
        let init = s.processes[INIT].pid;
        let question = question(s, slot, a);
        match install().right {
            Right::Open => {
                let (length, identity) = question?;
                if !alive(s) {
                    return Err(-5);
                }
                let ticket = match install::ask(s, init) {
                    Ok(ticket) => ticket,
                    // The installer has a request on this disk.
                    Err(-8) => return Err(-8),
                    Err(code) => return refuse(code),
                };
                #[cfg(feature = "test-window-session-installer")]
                put(s, INIT, TEST_HOLD.1, s.ticks + 5);
                install().right = Right::Asked {
                    step: Step::Identity(ticket),
                    length,
                    identity,
                };
                Err(-8)
            }
            Right::Asked {
                step,
                length: l,
                identity: i,
            } => {
                if question == Ok((l, i)) && alive(s) {
                    return Err(-8);
                }
                // `decide` takes the answer, and then refuses.
                install().right = Right::Asked {
                    step,
                    length: 0,
                    identity: i,
                };
                Err(question.err().unwrap_or(-5))
            }
            Right::Given {
                length: l,
                identity: i,
            } => {
                if question != Ok((l, i)) {
                    return Err(GIVEN);
                }
                install().right = Right::Answered;
                #[cfg(feature = "test-window-session-installer")]
                serial::write(b"TEST:INSTALLER_GRANT_ANSWERED\n");
                Ok(())
            }
            Right::Answered => Err(GIVEN),
            Right::Refused(code) => Err(code),
        }
    }
    /// The identity in a request of init about this installer.
    fn question(s: &State, slot: usize, a: [u64; 6]) -> Result<(usize, [u8; MAX_IDENTITY]), i64> {
        if a[3..].iter().any(|v| *v != 0) || !(1..=MAX_IDENTITY as u64).contains(&a[2]) {
            return Err(-1);
        }
        let named = m4::engine()
            .check_process(s.processes[slot].pid, a[0], OBSERVE)
            .map_err(|e| e.code())?;
        if named.child != install().pid {
            return Err(-5);
        }
        let length = a[2] as usize;
        let mut identity = [0; MAX_IDENTITY];
        let plan = m4::plan(s, slot, a[1], a[2], false).map_err(|e| e.code())?;
        m4::read_plan_into(&plan, &mut identity[..length]);
        Ok((length, identity))
    }
    fn refuse(code: i64) -> Result<(), i64> {
        install().right = Right::Refused(code);
        serial::write(b"INSTALLER:REFUSED\n");
        Err(code)
    }

    /// Give the right in the same kernel entry that sees the last answer of the disk.
    fn decide(s: &State) {
        let Right::Asked {
            step,
            length,
            identity,
        } = install().right
        else {
            return;
        };
        let [init, installer] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
        #[cfg(feature = "test-window-session-installer")]
        if install::sectors() == Some(TEST_HOLD.0) && s.ticks < word(s, INIT, TEST_HOLD.1) {
            return;
        }
        // Also while the disk is asked, the question can turn out to be wrong and the
        // installer can end.
        let stands = length != 0 && alive(s) && crate::m2::medium().is_some();
        let answered = match step {
            Step::Identity(ticket) => match install::answer(init, ticket) {
                None => return,
                Some(answer) => answer.and_then(|drive| {
                    let agreed = drive.sector_size == 512
                        && !drive.identity().is_empty()
                        && drive.identity() == &identity[..length];
                    let capacity = drive.capacity;
                    agreed
                        .then_some(Step::Agreed {
                            capacity,
                            sector: 1,
                        })
                        .ok_or(-5)
                }),
            },
            Step::Agreed { .. } if !stands => Err(-5),
            Step::Agreed { capacity, sector } => match install::read_sector(s, init, sector) {
                Err(-8) => return,
                asked => asked.map(|ticket| Step::Table {
                    capacity,
                    sector,
                    ticket,
                }),
            },
            Step::Table {
                capacity,
                sector,
                ticket,
            } => match install::table(init, ticket) {
                None => return,
                // The medium itself, or a drive with the same image.
                Some(Ok(guid)) if of_medium(guid) => Err(-5),
                Some(Ok(_)) if sector == 1 && capacity > 2 => Ok(Step::Agreed {
                    capacity,
                    sector: capacity - 1,
                }),
                Some(Ok(_)) if stands && install::sectors() == Some(capacity) => {
                    return give(s, installer, capacity, length, identity)
                }
                Some(answer) => Err(answer.err().unwrap_or(-5)),
            },
        };
        match answered {
            Ok(step) => {
                install().right = Right::Asked {
                    step,
                    length,
                    identity,
                }
            }
            Err(code) => {
                let _ = refuse(code);
            }
        }
    }
    fn of_medium(table: Option<[u8; 16]>) -> bool {
        table.is_some() && table == crate::m2::disk().medium_guid()
    }
    fn give(
        s: &State,
        installer: u64,
        sector_count: u64,
        length: usize,
        identity: [u8; MAX_IDENTITY],
    ) {
        let scope = BlockScope {
            device: 0,
            first_sector: 0,
            sector_count,
        };
        let e = m4::engine();
        let Ok(write) =
            e.create_block_device_with_rights(installer, scope, BLOCK_WRITE | BLOCK_FLUSH)
        else {
            let _ = refuse(-6);
            return;
        };
        put(s, VOLUME, LENGTH, length as u64);
        for (i, part) in identity.chunks_exact(8).enumerate() {
            let value = u64::from_le_bytes(part.try_into().unwrap());
            put(s, VOLUME, IDENTITY + i as u64 * 8, value);
        }
        // Discard reports left on the service page before the grant.
        put(s, VOLUME, PHASE, 0);
        put(s, VOLUME, WHY, 0);
        install::open();
        install().right = Right::Given { length, identity };
        serial::write(b"INSTALLER:WRITE_RIGHT\n");
        put(s, VOLUME, WRITE, write);
    }

    pub fn poll(s: &State) {
        if !installing() || !alive(s) {
            return;
        }
        decide(s);
        progress(s);
    }
    fn granted() -> bool {
        matches!(install().right, Right::Given { .. } | Right::Answered)
    }
    fn progress(s: &State) {
        // The installer can change its own page, including its copy of the handle.
        if install().over || !granted() {
            return;
        }
        let phase = word(s, VOLUME, PHASE);
        if phase <= install().phase || word(s, VOLUME, WRITE) == 0 {
            return;
        }
        match phase {
            1..=4 => {
                install().phase = phase;
                print_number(b"INSTALLER:STEP:", phase);
            }
            5 => over(None),
            6 => over(Some(word(s, VOLUME, WHY))),
            _ => {}
        }
    }
    fn over(stopped: Option<u64>) {
        if install().over {
            return;
        }
        install().over = true;
        match stopped {
            None => serial::write(b"INSTALLER:DONE\n"),
            Some(why) => print_number(b"INSTALLER:STOPPED:", if why <= 6 { why } else { 0 }),
        }
    }
    /// Its handles go with it, so the target cannot be written any more.
    pub fn ended(s: &State) {
        // It may have stopped right after its last word; its page is still there.
        progress(s);
        #[cfg(feature = "test-window-session-installer")]
        print_number(b"TEST:INSTALLER_EXIT:", s.last_event.code);
        if granted() {
            over(Some(0));
        }
        install().links = [0; 2];
    }
}
#[cfg(feature = "native-sign-in")]
pub(in super::super) use start::installing as is_installing;
pub(super) use start::{can_relink, ended, installing, link, manifest, poll, unlink, ELF};
#[cfg(feature = "native-window-session-installer")]
pub(in super::super) use start::{grant, looked};

/// The processes of this start. A recovery environment has no network, no Key Service and
/// no app that runs (`end_apps`).
pub(in super::super) fn starts(slot: usize) -> bool {
    // Without a sign-in service there is no slot for it either.
    #[cfg(feature = "native-window-session-recovery")]
    if RECOVERY {
        return slot < SLOTS && slot != KEY && !(slot > CALC && slot < AUTH_SLOT);
    }
    !installing()
        || matches!(
            slot,
            INIT | VOLUME | MATERIAL | COMP | SOURCE | POLICY | CALC
        )
}
/// The screen and init want at least two.
pub(super) fn app_count() -> usize {
    if installing() || RECOVERY {
        2
    } else {
        APP_COUNT
    }
}
