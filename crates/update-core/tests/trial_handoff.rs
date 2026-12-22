//! The kernel does not link update-core: its trial record and `CONFIRM` bytes
//! come from boot-protocol and must equal the values the loader checks.
use boot_protocol::trial::{TrialHandoff, CONFIRM_INDEX, DIGEST_SEAL, TRIAL_SIZE};
use update_core::trial::{ConfirmRecord, TrialBinding};
use update_core::trial_tpm;

const GOOD: TrialHandoff = TrialHandoff {
    slot: 1,
    attempt: 3,
    health_list: 0x0201,
    generation: 0x0807_0605_0403_0201,
    version: 0x1817_1615_1413_1211,
    digest: [0xa5; 32],
};

#[test]
fn the_kernel_confirms_what_the_loader_accepts() {
    let binding = TrialBinding {
        generation: GOOD.generation,
        version: GOOD.version,
        slot: GOOD.slot,
        attempt: GOOD.attempt,
        health_list: GOOD.health_list,
        digest: GOOD.digest,
    };
    assert_eq!(GOOD.confirmation(), binding.confirmation().encode());
    assert!(ConfirmRecord::decode(&GOOD.confirmation()).is_some());
    assert_eq!(CONFIRM_INDEX, trial_tpm::NV_CONFIRM.handle);
    assert_eq!(DIGEST_SEAL, trial_tpm::DIGEST_SEAL);
}

#[test]
fn only_a_complete_record_validates() {
    let bytes = GOOD.to_bytes();
    assert_eq!(TrialHandoff::decode(&bytes), Some(GOOD));
    assert_eq!(TrialHandoff::decode(&[0; TRIAL_SIZE]), None);
    // Magic, version and size: every other value is refused.
    for at in 0..12 {
        let mut bad = bytes;
        bad[at] ^= 1;
        assert_eq!(TrialHandoff::decode(&bad), None, "byte {at}");
    }
    for bad in [
        TrialHandoff { slot: 2, ..GOOD },
        TrialHandoff { attempt: 0, ..GOOD },
        TrialHandoff { attempt: 4, ..GOOD },
        TrialHandoff {
            generation: 0,
            ..GOOD
        },
        TrialHandoff { version: 0, ..GOOD },
        TrialHandoff {
            digest: [0; 32],
            ..GOOD
        },
    ] {
        assert_eq!(TrialHandoff::decode(&bad.to_bytes()), None, "{bad:?}");
    }
}
