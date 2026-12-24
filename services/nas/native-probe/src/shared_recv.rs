//! Demultiplexer for the guest's one shared RECV (word 528), which carries the
//! Key Service's KEY1 replies and the recovery principal's wrapped key-state
//! blob (K option b, #592 addenda 2 and 4). Only the kernel-stamped sender PID
//! and the message shape decide; no payload byte is ever read here.

/// Mirrors `services/keyring` `wire::TAG` and `wire::SIZE`.
pub const KEY1_TAG: u64 = 0x4b45_5931;
pub const KEY1_SIZE: usize = 256;
/// Recovery principal -> guest: one wrapped key-state blob.
/// Mirrors `services/keyring` `persistent::PERSISTENT_BLOB`.
pub const BLOB_TAG: u64 = 0x4e41_5350_424c_4f42;
pub const BLOB_BYTES: usize = 136;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepted {
    Key1,
    Blob,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// A sender other than the two bootstrap PIDs (K3).
    Unknown = 0,
    /// Wrong tag, length or attached capabilities for its sender (B-P02-1).
    Shape = 1,
    /// A blob outside an open custody operation or after the accepted one
    /// (B-P02-3).
    Blob = 2,
    /// A bootstrap PID has exited: fail closed until a fresh record (B-P02-2).
    Stale = 3,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Idle,
    Open,
    BlobAccepted,
}

pub struct SharedRecv {
    keys: u64,
    recovery: u64,
    live: bool,
    operation: Operation,
    dropped: [u64; 4],
}

impl SharedRecv {
    /// Both PIDs come from the kernel-written bootstrap words 536 and 560;
    /// they must be distinct, non-zero processes (K2, K4).
    pub fn new(keys: u64, recovery: u64) -> Option<Self> {
        (keys != 0 && recovery != 0 && keys != recovery).then_some(Self {
            keys,
            recovery,
            live: true,
            operation: Operation::Idle,
            dropped: [0; 4],
        })
    }

    pub fn classify(
        &mut self,
        sender: u64,
        tag: u64,
        len: usize,
        caps: usize,
    ) -> Result<Accepted, Dropped> {
        let result = self.decide(sender, tag, len, caps);
        if let Err(kind) = result {
            self.dropped[kind as usize] += 1;
        }
        result
    }

    fn decide(
        &mut self,
        sender: u64,
        tag: u64,
        len: usize,
        caps: usize,
    ) -> Result<Accepted, Dropped> {
        if !self.live {
            return Err(Dropped::Stale);
        }
        let shape = |want_tag, want_len| tag == want_tag && len == want_len && caps == 0;
        if sender == self.keys {
            return shape(KEY1_TAG, KEY1_SIZE)
                .then_some(Accepted::Key1)
                .ok_or(Dropped::Shape);
        }
        if sender != self.recovery {
            return Err(Dropped::Unknown);
        }
        if !shape(BLOB_TAG, BLOB_BYTES) {
            return Err(Dropped::Shape);
        }
        if self.operation != Operation::Open {
            return Err(Dropped::Blob);
        }
        self.operation = Operation::BlobAccepted;
        Ok(Accepted::Blob)
    }

    /// Opens one custody operation, which accepts at most one blob.
    pub fn begin(&mut self) -> bool {
        let ok = self.live && self.operation == Operation::Idle;
        if ok {
            self.operation = Operation::Open;
        }
        ok
    }

    pub fn end(&mut self) {
        self.operation = Operation::Idle;
    }

    /// The kernel reported `pid` exited. A bootstrap PID invalidates the whole
    /// record, including an open operation, so no partial custody state
    /// survives and a reused PID inherits nothing.
    pub fn exited(&mut self, pid: u64) {
        if pid == self.keys || pid == self.recovery {
            self.live = false;
            self.operation = Operation::Idle;
        }
    }

    pub fn live(&self) -> bool {
        self.live
    }

    pub fn dropped(&self, kind: Dropped) -> u64 {
        self.dropped[kind as usize]
    }
}
