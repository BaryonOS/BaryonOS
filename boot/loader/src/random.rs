//! Secret bytes of the product loader: the token of an installation and what a TPM
//! session needs (ADR-ENTROPY-SOURCES-20261230).
//!
//! In a virtual machine the random generator of its firmware is enough, as before. On a
//! computer the processor and the TPM are both required, with the tests and the generator
//! of the Key Service. What the firmware offers there is mixed in and never counts.
use super::{
    tpm_probe::{exchange, firmware_random, has_firmware_random, Fail, Tpm, Wiped},
    Firmware,
};
use crate::serial;
use kernel_core::entropy::{processor, Gather};
use keyring_core::{seed, EntropySource, HealthFailure, Status, SECOND_ENTROPY};
use nieuw_os_tpm_crb::codec::{asks_again, encode, Error, Request, MAX_COMMAND, MAX_RANDOM, MAX_RESPONSE};

/// CPUID.1:ECX[31], set by hypervisors for their guests.
fn hypervisor() -> bool {
    core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0
}

/// One word of the processor's entropy source, or none yet. Only the 64-bit form.
fn rdseed() -> Option<u64> {
    let (word, valid): (u64, u8);
    // SAFETY: `from_processor` checked that the processor has the instruction. It changes
    // only the output register and the flags.
    unsafe {
        core::arch::asm!("rdseed {}", "setc {}", out(reg) word, out(reg_byte) valid,
            options(nomem, nostack));
    }
    if valid == 0 {
        core::hint::spin_loop();
        return None;
    }
    Some(word)
}

fn from_processor(out: &mut [u8]) -> Result<(), Status> {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    if __cpuid(0).eax < 7 || __cpuid_count(7, 0).ebx & (1 << 18) == 0 {
        return Err(Status::Entropy);
    }
    processor(rdseed, out).map_err(|_| Status::Entropy)
}

fn from_tpm(tpm: &Tpm, out: &mut [u8; SECOND_ENTROPY]) -> Result<(), Fail> {
    const FAILED: Fail = (b"RNG_TPM", 0);
    let mut gather = Gather::new(SECOND_ENTROPY).ok_or(FAILED)?;
    loop {
        let count = gather.ask(MAX_RANDOM as usize) as u8;
        let mut command = [0; MAX_COMMAND];
        let command = encode(Request::GetRandom { count }, &mut command).map_err(|_| FAILED)?;
        let mut response = Wiped([0; MAX_RESPONSE]);
        let size = exchange(tpm.protocol, tpm.submit, command.bytes(), &mut response.0)?;
        let bytes = match command.decode_random(&response.0[..size]) {
            Ok(bytes) => bytes,
            // The rounds bound how often it may ask for that.
            Err(Error::Tpm(code)) if asks_again(code) => &[],
            Err(_) => return Err(FAILED),
        };
        if gather.answer(bytes).map_err(|_| FAILED)? {
            out.copy_from_slice(gather.bytes().ok_or(FAILED)?);
            return Ok(());
        }
    }
}

struct Computer<'a>(&'a Firmware);
impl EntropySource for Computer<'_> {
    fn read(&mut self, out: &mut [u8]) -> Result<(), Status> {
        from_processor(out)
    }
    fn second(&mut self, out: &mut [u8; SECOND_ENTROPY]) -> Result<bool, Status> {
        match Tpm::locate(self.0) {
            Ok(Some(tpm)) => from_tpm(&tpm, out).map(|()| true).map_err(|_| Status::Entropy),
            _ => Err(Status::Entropy),
        }
    }
}

/// Bytes for one secret, from a seed of its own. `purpose` is a different fixed text for
/// each kind of secret. On a failure `out` holds nothing that may be used.
pub(super) fn secret(fw: &Firmware, purpose: &[u8], out: &mut [u8]) -> Result<(), Fail> {
    if hypervisor() && has_firmware_random(fw) {
        return firmware_random(fw, out);
    }
    let mut generator = None;
    seed(&mut Computer(fw), &mut generator).map_err(|reason| {
        let source: &[u8] = match reason {
            // Named here, because a caller may say only that a TPM session failed.
            HealthFailure::SecondSource | HealthFailure::SecondRepetition => {
                serial::write(b"BOOT:RNG_TPM:FAILED\n");
                b"RNG_TPM"
            }
            _ => {
                serial::write(b"BOOT:RNG_PROCESSOR:FAILED\n");
                b"RNG_PROCESSOR"
            }
        };
        (source, reason as u64)
    })?;
    // Used where it is: a moved generator would leave its key behind.
    let generator = generator.as_mut().ok_or((b"RNG_PROCESSOR" as &[u8], 0))?;
    let mut extra = Wiped([0; 32]);
    if firmware_random(fw, &mut extra.0).is_ok() {
        generator.reseed(&extra.0);
    }
    generator.purpose(purpose);
    generator.fill(out);
    Ok(())
}

/// Bytes for a number that only has to differ. They never go into a key, a nonce or a token.
pub(super) fn identifier(fw: &Firmware, out: &mut [u8]) -> Result<(), Fail> {
    firmware_random(fw, out)
        .or_else(|_| from_processor(out).map_err(|_| (b"RNG_PROCESSOR" as &[u8], 0)))
}
