"""Execute actual kernel pair allocation/admission/dispatch with host MMIO stubs.

This checks the broker's transfer selection and permanent allocation contract,
not native DMA, reset acknowledgement, capability enforcement or page tables.
The real virtio-core descriptor/Policy and driver suites remain separate checks.
"""
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


def block(source, opened):
    depth, end = 1, opened + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[opened:end]


def function(source, name):
    start = source.index("fn " + name + "(")
    opened = source.index("{", start)
    return source[start:opened] + block(source, opened)


def device_dispatch(source, caller):
    body = function(source, caller)
    marker = ".and_then(|device| {"
    if body.count(marker) != 1:
        raise ValueError("missing or ambiguous actual device dispatch")
    return block(body, body.index(marker) + len(marker) - 1)


class VirtioReadPairAdmission(unittest.TestCase):
    def test_actual_allocator_admission_and_transport_selection(self):
        source = (ROOT / "kernel/src/m2/m3/volume.rs").read_text()
        frames = (ROOT / "crates/kernel-core/src/lib.rs").read_text()
        actual = "\n".join(function(source, name) for name in (
            "dma_pool", "pool_pages", "initialize_device", "paired_read",
            "read_range", "drop_pair_witness"))
        actual += ("\nfn prepare_device(device: &mut Device, op: Operation, input: Option<&[u8]>, "
                   "bad_descriptor: bool) -> Result<(), Error> " + device_dispatch(source, "submit"))
        actual += ("\nfn poll_device(device: &mut Device, op: Operation, injection: u8, "
                   "data: &mut [u8]) -> Result<Option<Completion>, Error> "
                   + device_dispatch(source, "advance_lane"))
        # Keep the production unsafe constructor contract on the extracted item.
        actual = actual.replace("fn initialize_device(", "unsafe fn initialize_device(")
        methods = "\n".join(function(source, name) for name in ("virtio_read_pair", "read_pair"))
        reserve = function(frames, "allocate_kernel_pair")
        program = r'''
use virtio_core::{DmaPool, Error, Operation, Completion, whole_sectors};
thread_local! { static TOUCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
fn touched() { TOUCHES.with(|n| n.set(n.get()+1)); }
// Host transport stub only; test_system_harness checks real latch/counter placement.
fn device_access() {}
const PAGE: u64 = 4096;
const FRAME_COUNT: usize = 32;
#[derive(Clone, Copy, PartialEq, Debug)] enum Owner { Free, Kernel }
struct Frames<const N: usize> { owners: [Owner; N] }
impl<const N: usize> Frames<N> {
    fn new() -> Self { let mut s=Self { owners: [Owner::Free; N] }; s.owners[0]=Owner::Kernel; s }
    fn allocate(&mut self, owner: Owner, zero: impl FnOnce(u64)) -> Result<u64, Error> {
        let i=self.owners.iter().position(|v| *v==Owner::Free).ok_or(Error::Exhausted)?;
        zero(i as u64*PAGE); self.owners[i]=owner; Ok(i as u64*PAGE)
    }
    RESERVE
}
mod paging { pub fn zero_dynamic(_: u64) {} }
#[derive(Default)] struct Paging { maps: Vec<u64> }
impl Paging {
    fn map(&mut self, frames: &mut Frames<FRAME_COUNT>, va:u64, pa:u64, write:bool, execute:bool) {
        assert_eq!(va,pa); assert!(write && !execute);
        assert_eq!(frames.owners[(pa/PAGE) as usize],Owner::Kernel);
        self.maps.push(pa);
    }
}
#[derive(Clone, Copy)] struct Discovery;
struct ReadPairPages;
impl ReadPairPages {
    unsafe fn from_owned_pages(pool:DmaPool, first:u64, second:u64, cpu:u64)->Result<Self,Error> {
        virtio_core::ReadPairLayout::new(pool,second,PAGE*FRAME_COUNT as u64)?;
        if first!=pool.bounce || second!=cpu || first.checked_add(PAGE)!=Some(cpu) { return Err(Error::Range); }
        Ok(Self)
    }
}
struct Device { paired:bool, writable:bool, calls:Vec<&'static str>, error:Option<Error> }
impl Device {
    fn new(paired:bool,writable:bool)->Self { Self { paired,writable,calls:vec![],error:None } }
    unsafe fn initialize_profile(_:Discovery,_:[u64;6],_:DmaPool,w:bool,no_flush:bool)->Result<Self,Error> {
        touched(); assert!(!no_flush); Ok(Self::new(false,w))
    }
    unsafe fn initialize_profile_read_pair(_:Discovery,_:[u64;6],_:DmaPool,_:ReadPairPages,w:bool,no_flush:bool)->Result<Self,Error> {
        touched(); assert!(!no_flush); Ok(Self::new(true,w))
    }
    fn prepare_read_pair(&mut self,_:u64)->Result<(),Error> {
        touched(); self.calls.push("pair"); if !self.paired { return Err(Error::Unsupported); }
        self.error.map_or(Ok(()),Err)
    }
    fn prepare_operation(&mut self,op:Operation,_:Option<&[u8]>,_:bool)->Result<(),Error> {
        touched(); self.calls.push("ordinary");
        if op.is_mutating() && !self.writable { return Err(Error::Unsupported); }
        self.error.map_or(Ok(()),Err)
    }
    fn poll_read_pair_into(&mut self,_:u8,data:&mut[u8])->Result<Option<Completion>,Error> {
        touched(); self.calls.push("pair-poll"); if data.len()<8192 { return Err(Error::Range); }
        self.error.map_or(Ok(Some(Completion::Success)),Err)
    }
    fn poll_into(&mut self,_:u8,_:&mut[u8])->Result<Option<Completion>,Error> {
        touched(); self.calls.push("ordinary-poll"); self.error.map_or(Ok(Some(Completion::Success)),Err)
    }
}
struct Lane { read_tail:Option<u64>, device:Option<Device>, nvme:bool }
impl Lane { fn nvme_read(&self)->bool { self.nvme } METHODS }
ACTUAL
fn read(length:u64)->Operation { Operation::Read { sector:4,offset:0,length } }
#[test] fn allocation_maps_the_actual_owned_pair_and_default_stays_five_pages() {
    for paired in [false,true] {
        let mut frames=Frames::new(); let mut paging=Paging::default();
        let (pool,tail)=dma_pool(&mut frames,&mut paging,paired);
        let pages:Vec<_>=pool_pages(pool,tail).collect();
        assert_eq!(pages.len(),if paired {6}else{5});
        assert_eq!(paging.maps,pages);
        assert_eq!(pool.descriptors,PAGE); assert_eq!(pool.bounce,PAGE*5);
        if paired { assert_eq!(tail,Some(PAGE*6)); }
        else { assert_eq!(tail,None); }
        for p in pages { assert_eq!(frames.owners[(p/PAGE) as usize],Owner::Kernel); }
    }
}
#[test] fn pair_exhaustion_cannot_fabricate_or_partly_own_the_pair() {
    let mut frames=Frames::<4>::new(); frames.owners[2]=Owner::Kernel;
    let before=frames.owners;
    assert_eq!(frames.allocate_kernel_pair(|_| panic!("must not zero")),Err(Error::Exhausted));
    assert_eq!(frames.owners,before);
}
#[test] fn exact_pair_is_opt_in_and_scalar_errors_remain_precise() {
    assert_eq!(read_range([0,4,0,8192,0,0],false),Err(-11));
    assert_eq!(read_range([0,4,0,8192,0,0],true),Ok(()));
    assert_eq!(read_range([0,4,1,8192,0,0],true),Err(-1));
    for n in [0,4608,6144,7680,8193] { assert!(read_range([0,4,0,n,0,0],true).is_err()); }
    for n in [512,4096] { assert_eq!(read_range([0,4,0,n,0,0],false),Ok(())); }
    assert_eq!(read_range([0,4,500,12,0,0],false),Ok(()));
    assert_eq!(read_range([0,4,500,13,0,0],true),Err(-1));
}
#[test] fn dispatch_is_per_operation_and_never_retries_pair_failure() {
    let mut d=Device::new(true,true);
    prepare_device(&mut d,read(8192),None,false).unwrap();
    for op in [read(4096),Operation::Write {sector:4,count:8},Operation::Flush] {
        prepare_device(&mut d,op,None,false).unwrap();
    }
    assert_eq!(d.calls,["pair","ordinary","ordinary","ordinary"]);
    d.error=Some(Error::Io); d.calls.clear();
    assert_eq!(prepare_device(&mut d,read(8192),None,false),Err(Error::Io));
    assert_eq!(d.calls,["pair"]);
    d.calls.clear(); assert_eq!(prepare_device(&mut d,read(8192),None,true),Err(Error::Protocol));
    assert!(d.calls.is_empty());
    assert_eq!(prepare_device(&mut d,read(8192),Some(&[1]),false),Err(Error::Invalid));
    assert!(d.calls.is_empty(), "READ input refusal must precede device access");
}
#[test] fn poll_variant_follows_the_pending_length_and_errors_are_preserved() {
    let mut d=Device::new(true,true); let mut data=[0;8192];
    poll_device(&mut d,read(8192),0,&mut data).unwrap();
    poll_device(&mut d,read(4096),0,&mut data).unwrap();
    poll_device(&mut d,Operation::Flush,0,&mut data).unwrap();
    assert_eq!(d.calls,["pair-poll","ordinary-poll","ordinary-poll"]);
    assert_eq!(poll_device(&mut d,read(8192),0,&mut data[..4096]),Err(Error::Range));
    d.error=Some(Error::Protocol);
    assert_eq!(poll_device(&mut d,read(8192),7,&mut data),Err(Error::Protocol));
}
#[test] fn configured_pair_shape_outlives_device_without_advertising_readiness() {
    let lane=Lane {read_tail:Some(PAGE*6),device:None,nvme:false};
    let before=TOUCHES.with(|n|n.get());
    // Pending/failed initialization does not turn a real offline/reset refusal
    // into an unsupported-size error for a client holding the earlier hint.
    assert!(lane.read_pair());
    assert!(!lane.virtio_read_pair());
    assert_eq!(read_range([0,4,0,8192,0,0],lane.read_pair()),Ok(()));
    assert_eq!(TOUCHES.with(|n|n.get()),before);
    let unconfigured=Lane {read_tail:None,device:None,nvme:false};
    assert!(!unconfigured.read_pair());
    assert_eq!(read_range([0,4,0,8192,0,0],unconfigured.read_pair()),Err(-11));
}
#[test] fn initialization_and_reinitialization_keep_mode_and_read_only_selection() {
    let mut frames=Frames::new(); let mut paging=Paging::default();
    let (pool,tail)=dma_pool(&mut frames,&mut paging,true);
    let mut lane=Lane {read_tail:tail,device:None,nvme:false};
    assert!(!lane.virtio_read_pair());
    for _ in 0..2 {
        // The hardware caller, not this host model, must first prove reset ACK.
        drop_pair_witness(&mut lane);
        assert!(lane.device.is_none());
        lane.device=Some(unsafe { initialize_device(Discovery,[0;6],pool,tail,false) }.unwrap());
        assert!(lane.read_pair()); assert!(!lane.device.as_ref().unwrap().writable);
        assert_eq!(prepare_device(lane.device.as_mut().unwrap(),Operation::Write {sector:4,count:1},None,false),Err(Error::Unsupported));
    }
    assert!(matches!(unsafe { initialize_device(Discovery,[0;6],pool,Some(pool.bounce),true) },Err(Error::Range)));
    let default=unsafe { initialize_device(Discovery,[0;6],pool,None,true) }.unwrap();
    assert!(!default.paired && default.writable);
    let mut legacy=Lane {read_tail:None,device:Some(default),nvme:false};
    drop_pair_witness(&mut legacy);
    assert!(legacy.device.is_some(), "legacy quarantine retains its stop handle");
}
'''.replace("ACTUAL", actual).replace("METHODS", methods).replace("RESERVE", reserve)
        logs = ROOT / "build/virtio-admission"
        logs.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="virtio-pair-") as temp:
            folder = Path(temp)
            harness = folder / "admission.rs"
            harness.write_text(program)
            commands = [
                ["rustup", "run", "1.101.0", "rustc", "--edition=2021", "--crate-name", "virtio_core", "--crate-type=rlib", str(ROOT / "crates/virtio-core/src/lib.rs"), "-o", str(folder / "libvirtio_core.rlib")],
                ["rustup", "run", "1.101.0", "rustc", "--edition=2021", "--test", str(harness), "--extern", "virtio_core=" + str(folder / "libvirtio_core.rlib"), "-o", str(folder / "test")],
                [str(folder / "test")],
            ]
            for i, command in enumerate(commands):
                result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, timeout=120)
                log = logs / f"host-admission-{i}.log"
                log.write_text(result.stdout + result.stderr)
                self.assertEqual(result.returncode, 0, f"exit {result.returncode}; see {log}")


if __name__ == "__main__":
    unittest.main()
