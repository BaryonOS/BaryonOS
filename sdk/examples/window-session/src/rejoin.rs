//! How an app gets a new display group when init could not pause it first
//! (recovery contract, "Waiting during recovery").
use nieuw_os_sdk_runtime::{native, Received};

/// Whether init installed another group than the one with this compositor. It does so
/// without an app that answers late, and the pause [7] of that app can then be missing.
pub fn replaced(word: impl Fn(u64) -> u64, compositor: u64) -> bool {
    word(560) != compositor
}

/// For an app that cannot connect: tells init that its group is gone ([7]) and waits for
/// the next one ([8]). `Err` holds any other message that came instead.
pub fn next_group(send: impl Fn(u8), control: impl Fn() -> Option<Received>) -> Result<(), u8> {
    send(7);
    loop {
        match control().map(|message| message.payload()[0]) {
            // Init sent this pause before it read the report.
            None | Some(7) => {
                let _ = native::yield_now();
            }
            Some(8) => return Ok(()),
            Some(other) => return Err(other),
        }
    }
}
