//! Register, command and Identify layouts.
//!
//! "Base" is the NVM Express Base Specification 2.4, "NVM" the NVM Command Set
//! Specification 1.3 and "PCIe" the NVMe over PCIe Transport Specification 1.4.

/// Base 3.1.4: controller properties, read and written as 32-bit halves.
pub const CAP_LOW: u64 = 0x00;
pub const CAP_HIGH: u64 = 0x04;
pub const CC: u64 = 0x14;
pub const CSTS: u64 = 0x1c;
pub const AQA: u64 = 0x24;
pub const ASQ_LOW: u64 = 0x28;
pub const ASQ_HIGH: u64 = 0x2c;
pub const ACQ_LOW: u64 = 0x30;
pub const ACQ_HIGH: u64 = 0x34;
pub const CRTO: u64 = 0x68;
/// PCIe 3.1.2: the first doorbell.
pub const DOORBELLS: u64 = 0x1000;

/// Base figure 41: 64-byte commands, 16-byte completions, 4 KiB memory pages, round
/// robin and the NVM Command Set (the last three are 0).
pub const CC_SETTINGS: u32 = 6 << 16 | 4 << 20;
pub const CC_ENABLE: u32 = 1;
pub const CC_SHUTDOWN: u32 = 1 << 14;
/// Base figure 42.
pub const CSTS_READY: u32 = 1;
pub const CSTS_FATAL: u32 = 1 << 1;
pub const CSTS_SHUTDOWN: u32 = 3 << 2;
pub const CSTS_SHUTDOWN_DONE: u32 = 2 << 2;
pub const CSTS_SUBSYSTEM: u32 = 1 << 6;

/// Base figure 36.
pub struct Capabilities {
    /// Largest number of entries of an I/O queue.
    pub queue_entries: u32,
    /// CAP.TO in units of 500 ms.
    pub ready_units: u32,
    /// Bytes between two doorbells.
    pub stride: u64,
    /// The NVM Command Set is supported.
    pub nvm: bool,
    /// The property CRTO holds the time to become ready.
    pub ready_property: bool,
    /// 4 KiB memory pages are supported.
    pub small_pages: bool,
}
impl Capabilities {
    pub fn decode(low: u32, high: u32) -> Self {
        Self {
            queue_entries: (low & 0xffff) + 1,
            ready_units: low >> 24,
            stride: 4 << (high & 0xf),
            nvm: high >> 5 & 1 != 0,
            small_pages: high >> 16 & 0xf == 0,
            ready_property: high >> 27 & 1 != 0,
        }
    }
}

pub const COMMAND_BYTES: usize = 64;
pub const COMPLETION_BYTES: usize = 16;

/// One command (Base figure 93). Reserved and unused fields stay 0.
#[derive(Clone, Copy)]
pub struct Command {
    // Private: only the functions below make a command, and `look-only` leaves two of them.
    opcode: u8,
    namespace: u32,
    /// PRP entry 1.
    data: u64,
    /// PRP entry 2: 0, the second page of a transfer of two, or the list of a longer one.
    second: u64,
    /// Command dwords 10 to 12.
    words: [u32; 3],
}
impl Command {
    const fn new(opcode: u8, namespace: u32, data: u64, words: [u32; 3]) -> Self {
        Self {
            opcode,
            namespace,
            data,
            second: 0,
            words,
        }
    }
    /// Base 5.2.14. `structure` is the CNS value.
    pub const fn identify(structure: u32, namespace: u32, data: u64) -> Self {
        Self::new(0x06, namespace, data, [structure, 0, 0])
    }
    /// Base 5.2.30.1.4: Get Features for the current state of the write cache.
    pub const fn cache_state() -> Self {
        Self::new(0x0a, 0, 0, [0x06, 0, 0])
    }
    /// Base 5.2.30.1.5: Set Features for one queue pair; both numbers are 0's based.
    #[cfg(not(feature = "look-only"))]
    pub const fn one_queue_pair() -> Self {
        Self::new(0x09, 0, 0, [0x07, 0, 0])
    }
    /// Base 5.3.1: contiguous, without interrupts.
    #[cfg(not(feature = "look-only"))]
    pub const fn create_completion(entries: u32, data: u64) -> Self {
        Self::new(0x05, 0, data, [(entries - 1) << 16 | 1, 1, 0])
    }
    /// Base 5.3.2: contiguous, with completion queue 1.
    #[cfg(not(feature = "look-only"))]
    pub const fn create_submission(entries: u32, data: u64) -> Self {
        Self::new(0x01, 0, data, [(entries - 1) << 16 | 1, 1 << 16 | 1, 0])
    }
    /// Base 5.3.4.
    #[cfg(not(feature = "look-only"))]
    pub const fn delete_submission() -> Self {
        Self::new(0x00, 0, 0, [1, 0, 0])
    }
    /// Base 5.3.3.
    #[cfg(not(feature = "look-only"))]
    pub const fn delete_completion() -> Self {
        Self::new(0x04, 0, 0, [1, 0, 0])
    }
    /// Base 7.2.
    #[cfg(not(feature = "look-only"))]
    pub const fn flush(namespace: u32) -> Self {
        Self::new(0x00, namespace, 0, [0; 3])
    }
    /// NVM 3.3.4 (read) and 3.3.6 (write). `blocks` is at least 1.
    #[cfg(not(feature = "look-only"))]
    pub const fn transfer(write: bool, namespace: u32, block: u64, blocks: u32, data: u64) -> Self {
        let opcode = if write { 0x01 } else { 0x02 };
        let words = [block as u32, (block >> 32) as u32, blocks - 1];
        Self::new(opcode, namespace, data, words)
    }
    /// The second page, or the PRP list of a transfer of more than two pages (Base 4.3.1).
    #[cfg(not(feature = "look-only"))]
    pub const fn with_second(mut self, page: u64) -> Self {
        self.second = page;
        self
    }
    pub fn encode(self, identifier: u16) -> [u8; COMMAND_BYTES] {
        let mut bytes = [0; COMMAND_BYTES];
        let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
        put(0, &[self.opcode]);
        put(2, &identifier.to_le_bytes());
        put(4, &self.namespace.to_le_bytes());
        put(24, &self.data.to_le_bytes());
        put(32, &self.second.to_le_bytes());
        for (i, word) in self.words.iter().enumerate() {
            put(40 + 4 * i, &word.to_le_bytes());
        }
        bytes
    }
}

/// Identify structures (CNS values, Base figure 336).
pub const IDENTIFY_NAMESPACE: u32 = 0x00;
pub const IDENTIFY_CONTROLLER: u32 = 0x01;
pub const ACTIVE_NAMESPACES: u32 = 0x02;

/// Offsets in the Identify Controller structure (Base figure 338).
pub mod controller {
    /// Largest transfer, as a power of two of the smallest page. 0: no limit.
    pub const LARGEST_TRANSFER: usize = 77;
    pub const SERIAL: usize = 4;
    pub const MODEL: usize = 24;
    pub const SHUTDOWN_LATENCY: usize = 88;
    pub const KIND: usize = 111;
    pub const ENTRY_SIZES: usize = 512;
    pub const LAST_NAMESPACE: usize = 516;
    pub const WRITE_CACHE: usize = 525;
}
/// Offsets in the Identify Namespace structure (NVM figure 123).
pub mod namespace {
    pub const SIZE: usize = 0;
    /// NLBAF, counted from 0, and NULBAF, counted from 1.
    pub const LAST_COMMON_FORMAT: usize = 25;
    pub const UNIQUE_FORMATS: usize = 82;
    pub const FORMAT: usize = 26;
    pub const PROTECTION: usize = 29;
    pub const ATTRIBUTES: usize = 99;
    pub const FORMAT_LIST: usize = 128;
}
