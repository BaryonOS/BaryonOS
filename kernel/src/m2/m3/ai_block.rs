//! TEST-only read broker for the sealed local artifact fixture.
//! The one fixed virtio function and five pinned kernel pages are the only
//! device/DMA authority; a ring-3 pointer is used only for the final copy.
use super::*;
use capability_core::{Message, BLOCK_READ};
use virtio_blk_driver::{Device, Discovery, DmaPool, Function};
use virtio_core::{Binding, Completion, Phase, Policy, Read, Request};

pub(super) const FIRST_SECTOR: u64 = 4;
pub(super) const ARTIFACT_SECTORS: u64 = ai_artifact::LENGTH.div_ceil(512);
const _: () = assert!(ARTIFACT_SECTORS == 24_569);
const IMAGE_SECTORS: u64 = FIRST_SECTOR + ARTIFACT_SECTORS;
const READ_TIMEOUT: u64 = 20;
const RESET_TIMEOUT: u64 = 10;

struct Runtime {
    info: Option<Discovery>,
    mapped: [u64; 6],
    device: Option<Device>,
    pool: DmaPool,
    policy: Policy,
    data: [u8; 512],
    error: Option<(Request, i64)>,
    resetting: bool,
    reset_deadline: u64,
    offline: i64,
    quarantined: bool,
    now: u64,
}
static mut RUNTIME: Runtime = Runtime {
    info: None,
    mapped: [0; 6],
    device: None,
    pool: DmaPool {
        descriptors: 0,
        available: 0,
        used: 0,
        request: 0,
        bounce: 0,
    },
    policy: Policy::new(),
    data: [0; 512],
    error: None,
    resetting: false,
    reset_deadline: 0,
    offline: 0,
    quarantined: false,
    now: 0,
};

fn runtime() -> &'static mut Runtime {
    // SAFETY: KERNEL-held IF0 service-stack execution; no device IRQ borrows
    // this static and no Runtime reference survives a callback or reschedule.
    unsafe { &mut *ptr::addr_of_mut!(RUNTIME) }
}

pub(super) fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut Paging) {
    let mut pages = [0; 5];
    for page in &mut pages {
        *page = frames
            .allocate(Owner::Kernel, paging::zero_dynamic)
            .unwrap();
        kernel.map(frames, *page, *page, true, false);
    }
    let pool = DmaPool {
        descriptors: pages[0],
        available: pages[1],
        used: pages[2],
        request: pages[3],
        bounce: pages[4],
    };
    pool.validate(PAGE * FRAME_COUNT as u64).unwrap();
    runtime().pool = pool;
    // discover() names only fixed primary BDF 00:05.0. No user address, other
    // PCI function, boot disk or fallback path can select the backing image.
    let info = match virtio_blk_driver::discover() {
        Ok(info) if info.function == Function::Primary => info,
        _ => {
            runtime().offline = -14;
            return;
        }
    };
    let mut mapped = [0u64; 6];
    for region in [
        info.regions.common,
        info.regions.notify,
        info.regions.isr,
        info.regions.device,
    ] {
        let index = region.bar as usize;
        let bar = info.bars[index];
        assert!(bar.base >= 0x8000_0000 && bar.size <= 65_536);
        mapped[index] = 0x3f00_0000 + index as u64 * 65_536;
        let first = u64::from(region.offset) & !(PAGE - 1);
        let end = (u64::from(region.offset) + u64::from(region.length) + PAGE - 1) & !(PAGE - 1);
        for offset in (first..end).step_by(PAGE as usize) {
            let va = mapped[index] + offset;
            let pa = bar.base + offset;
            if kernel.leaf(va) == 0 {
                kernel.map_mmio(frames, va, pa).unwrap();
            }
            assert_eq!(kernel.leaf(va) & (4 | NX | 8 | 16), NX | 8 | 16);
        }
    }
    // SAFETY: The validated BARs have permanent supervisor UC/NX mappings;
    // five distinct kernel-owned RAM pages remain pinned until reboot.
    let device = unsafe { Device::initialize(info, mapped, pool) };
    let r = runtime();
    r.info = Some(info);
    r.mapped = mapped;
    match device {
        Ok(mut device) if device.capacity != IMAGE_SECTORS => {
            // A valid virtio-blk function of the wrong size is still not the
            // pinned TEST artifact image. Disable DMA before quarantining it.
            device.begin_reset();
            r.offline = -14;
            r.quarantined = true;
        }
        Ok(device) => {
            r.device = Some(device);
            r.policy.reset_completed(true).unwrap();
        }
        Err(_) => {
            r.offline = -14;
            r.quarantined = true;
        }
    }
}

fn err(error: virtio_core::Error) -> i64 {
    use virtio_core::Error::*;
    match error {
        Pending | Busy => -8,
        Range | Invalid | WrongTicket | StaleEpoch => -1,
        Protocol => -15,
        Io | Unsupported => -12,
        Timeout => -13,
        Offline | Exhausted => -14,
    }
}

pub(super) fn syscall(s: &mut State, slot: usize, number: u64, a: [u64; 6]) -> (i64, u64) {
    match device_call(s, slot, number, a) {
        Ok(value) => (0, value),
        Err(code) => (code, 0),
    }
}

fn device_call(s: &mut State, slot: usize, number: u64, a: [u64; 6]) -> Result<u64, i64> {
    if a[4] != 0 || a[5] != 0 || !matches!(number, 0x40 | 0x41) {
        return Err(-1);
    }
    if number == 0x41 && a[3] != 320 {
        return Err(-11);
    }
    let pid = s.processes[slot].pid;
    let auth = m4::engine()
        .check_block(pid, a[0], BLOCK_READ)
        .map_err(|e| e.code())?;
    let scope = auth.scope();
    if scope.device != 0
        || scope.first_sector != FIRST_SECTOR
        || scope.sector_count != ARTIFACT_SECTORS
    {
        return Err(-5);
    }
    let binding = Binding {
        pid,
        object_key: auth.object_key(),
    };
    if number == 0x40 {
        if a[3] == 0 || a[3] > 128 {
            return Err(-11);
        }
        if a[2].checked_add(a[3]).filter(|end| *end <= 512).is_none() {
            return Err(-1);
        }
        if a[1] >= scope.sector_count {
            return Err(-5);
        }
        let sector = auth.sector(a[1]).map_err(|e| e.code())?;
        let r = runtime();
        if r.offline != 0 {
            return Err(r.offline);
        }
        if r.resetting || r.error.is_some() {
            return Err(-8);
        }
        let capacity = r.device.as_ref().ok_or(-14)?.capacity;
        let request = r
            .policy
            .submit(
                binding,
                Read {
                    sector,
                    offset: a[2],
                    length: a[3],
                },
                capacity,
                s.ticks,
                READ_TIMEOUT,
            )
            .map_err(err)?;
        if let Err(error) = r.device.as_mut().unwrap().submit(sector, false, false) {
            let code = err(error);
            begin_reset(s.ticks);
            return Err(code);
        }
        Ok(request.ticket)
    } else {
        let r = runtime();
        let request = if let Some((request, _)) = r.error {
            request
        } else {
            r.policy.request().ok_or(-1)?
        };
        if request.binding != binding || request.ticket != a[1] {
            return Err(-1);
        }
        let output = m4::plan(s, slot, a[2], 320, true).map_err(|e| e.code())?;
        if let Some((_, code)) = r.error.take() {
            return Err(code);
        }
        let request = r.policy.peek(binding, a[1]).map_err(err)?;
        let mut message = Message::new();
        message.tag = a[1];
        message.len = u32::from(request.length);
        let start = request.offset as usize;
        let length = request.length as usize;
        message.data[..length].copy_from_slice(&r.data[start..start + length]);
        let bytes = message.encode();
        m4::write_plan(&output, &bytes);
        assert_eq!(m4::read_plan(&output), bytes);
        assert_eq!(
            r.policy.consume(binding, a[1]).unwrap(),
            Completion::Success
        );
        Ok(length as u64)
    }
}

fn begin_reset(now: u64) {
    let r = runtime();
    r.policy.start_reset().unwrap();
    r.resetting = true;
    r.reset_deadline = now + RESET_TIMEOUT;
    if let Some(device) = r.device.as_mut() {
        device.begin_reset();
    }
}

pub(super) fn detach(pid: u64) {
    let r = runtime();
    if r.error
        .is_some_and(|(request, _)| request.binding.pid == pid)
    {
        r.error = None;
    }
    if r.quarantined {
        return;
    }
    if r.policy
        .request()
        .is_some_and(|request| request.binding.pid == pid)
    {
        r.error = None;
        begin_reset(r.now);
    }
}

pub(super) fn poll(now: u64) {
    let r = runtime();
    r.now = now;
    if r.resetting {
        if r.device.as_ref().is_some_and(Device::reset_acknowledged) {
            // SAFETY: Reset status0 was observed before any pinned DMA page is
            // reused; the supervisor BAR mappings and page lifetimes persist.
            let device = unsafe { Device::initialize(r.info.unwrap(), r.mapped, r.pool) };
            match device {
                Ok(mut device) if device.capacity != IMAGE_SECTORS => {
                    device.begin_reset();
                    r.offline = -14;
                    r.resetting = false;
                    r.quarantined = true;
                }
                Ok(device) => {
                    r.device = Some(device);
                    r.policy.reset_completed(true).unwrap();
                    r.resetting = false;
                }
                Err(_) => {
                    r.offline = -14;
                    r.resetting = false;
                    r.quarantined = true;
                }
            }
        } else if now >= r.reset_deadline {
            r.policy.reset_completed(false).unwrap_err();
            r.resetting = false;
            r.offline = -13;
            r.quarantined = true;
        }
        return;
    }
    if r.offline != 0 || r.policy.phase() != Phase::Pending {
        return;
    }
    let request = r.policy.request().unwrap();
    // Poll before judging the deadline: a completion already in the used ring is
    // not a timeout, however late this runs.
    let completion = r.device.as_mut().unwrap().poll(0);
    if matches!(&completion, Ok(None)) && r.policy.timeout(now) {
        r.error = Some((request, -13));
        begin_reset(now);
        return;
    }
    match completion {
        Ok(Some((data, Completion::Success))) => {
            r.data = data;
            r.policy
                .complete(request.epoch, request.ticket, Completion::Success)
                .unwrap();
        }
        Ok(Some((_, _))) => {
            r.error = Some((request, -12));
            begin_reset(now);
        }
        Ok(None) => {}
        Err(error) => {
            r.error = Some((request, err(error)));
            begin_reset(now);
        }
    }
}
