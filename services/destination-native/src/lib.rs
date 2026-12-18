//! Native pieces of the S09 destination service (route step R5,
//! `docs/implementation/S09-R5-DEST-FORMAT.md`).
//!
//! This step holds only the host-testable parts: the FORMAT evidence lines and
//! the `test-dest-id` entropy source. The ring-3 entry around
//! `destination_core::service` follows with the kernel grants (note section
//! 10, step 4).
//!
//! Without `test-dest-id` this crate provides no [`Entropy`] at all, so a
//! FORMAT cannot be built against it: there is no zero or fixed fallback ID.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "test-dest-id")]
pub mod dialog;
#[cfg(feature = "test-dest-id")]
pub mod export;

use core::fmt::{self, Write};
use destination_core::catalog::Catalog;
#[cfg(feature = "test-dest-id")]
use destination_core::{service::Entropy, Status, ID};

/// The fixed test destination ID. Must equal `TEST_ID` in
/// `tools/dest_format_check.py` (pinned by `tests/test_volume_destination_native.py`).
#[cfg(feature = "test-dest-id")]
pub const TEST_ID: [u8; ID] = *b"DEST-TEST-ONLY\x00\x01";

/// Label printed before the FORMAT evidence whenever the fixed ID is in use.
pub const TEST_LABEL: &str = "DEST:ID:TEST-ONLY";

/// FORMAT's entropy under `test-dest-id`: always [`TEST_ID`], no `Entropy`
/// handle held (note section 5).
#[cfg(feature = "test-dest-id")]
pub struct TestId;

#[cfg(feature = "test-dest-id")]
impl Entropy for TestId {
    fn fill(&mut self, id: &mut [u8; ID]) -> Result<(), Status> {
        *id = TEST_ID;
        Ok(())
    }
}

/// The service's evidence lines for a mounted catalog (note section 6): the
/// test label as its own line iff the build carries the fixed ID, then each
/// numbered line exactly once. These are self-reports; the kernel-counted
/// `DEST:IO:*` and `DEST:HANDLES=` lines are not written here.
pub fn evidence(catalog: &Catalog, denials: u64, out: &mut impl Write) -> fmt::Result {
    if cfg!(feature = "test-dest-id") {
        writeln!(out, "{TEST_LABEL}")?;
    }
    writeln!(out, "DEST:CATALOG:SEQ={}", catalog.sequence)?;
    writeln!(out, "DEST:ENTRIES={}", catalog.count)?;
    writeln!(out, "DEST:NEXT_FREE={}", catalog.next_free)?;
    writeln!(out, "DEST:DENIALS={denials}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOPE: u64 = 2040;

    fn lines(catalog: &Catalog) -> String {
        let mut out = String::new();
        evidence(catalog, 0, &mut out).unwrap();
        out
    }

    #[cfg(feature = "test-dest-id")]
    #[test]
    fn fixed_id_build_labels_and_matches_the_golden_evidence() {
        let mut id = [0; ID];
        TestId.fill(&mut id).unwrap();
        assert_eq!(id, TEST_ID);
        let out = lines(&Catalog::formatted(id, SCOPE));
        assert_eq!(out, include_str!("../tests/format-evidence.txt"));
        assert_eq!(out.lines().filter(|l| *l == TEST_LABEL).count(), 1);
    }

    #[cfg(not(feature = "test-dest-id"))]
    #[test]
    fn default_build_prints_no_label() {
        let out = lines(&Catalog::formatted([7; 16], SCOPE));
        assert!(!out.contains("TEST-ONLY"), "{out}");
        assert_eq!(
            out,
            include_str!("../tests/format-evidence.txt").replacen(
                &format!("{TEST_LABEL}\n"),
                "",
                1
            )
        );
    }
}
