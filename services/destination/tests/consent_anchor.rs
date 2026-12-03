//! HOST MODEL tests for N39–N42, the revocation budget reserve and B's
//! conditions R2–R5 on S09 spec 3.4 (PR #747; B conditions
//! issuecomment-7352206038 and joint delta issuecomment-7353294942). Not evidence of TPM, swtpm or native
//! behaviour; N39–N42 stay open until they pass natively. The test anchor uses
//! the chain arithmetic of `update_core::anchor` for domain 2.
use destination_core::consent_anchor::*;
use std::cell::Cell;
use std::rc::Rc;
use update_core::anchor::{chain_after, chain_step, genesis_chain};
use update_core::trial_tpm::anchor_domain;

/// B's minimum per-boot budget for domain 2 (requirement on the S7 constant).
const BUDGET: u32 = 5;
const I0: Digest = [0xa0; 32];
const I1: Digest = [0xa1; 32];
const D: u8 = 3;

/// Persistent mutations left before a power cut (shared by TPM and disk).
type Cut = Rc<Cell<Option<u32>>>;

fn alive(cut: &Cut) -> bool {
    match cut.get() {
        None => true,
        Some(0) => false,
        Some(n) => {
            cut.set(Some(n - 1));
            true
        }
    }
}

struct Tpm {
    chain: Digest,
    instance: Digest,
    budget: u32,
    extends: u32,
    unavailable: bool,
    /// Next extend fails before the TPM write.
    fail_next: Option<AnchorError>,
    /// With `fail_next`: another writer moves the chain to this value.
    foreign_move: Option<Digest>,
    /// The extend that brings `extends` to this value lands, but its response
    /// is lost.
    lose_on: Option<u32>,
    /// The extend with this number (counting landed extends from 1) fails
    /// before the TPM write, like `fail_next`.
    fail_at: Option<(u32, AnchorError)>,
    /// The extend with this number lands, then every read fails (an
    /// unsettled response).
    read_dies_on: Option<u32>,
    /// After `fail_at` fires, every later read fails (B n1 on #813).
    reads_die_after_fail: bool,
    cut: Cut,
}

impl Anchor for Tpm {
    fn read(&self) -> Result<Digest, AnchorError> {
        if self.unavailable || self.cut.get() == Some(0) {
            return Err(AnchorError::Unavailable);
        }
        Ok(self.chain)
    }
    fn extend(&mut self, expected: &Digest, data: &Digest) -> Result<(), AnchorError> {
        if self.read()? != *expected {
            return Err(AnchorError::Conflict);
        }
        if self.budget == 0 {
            return Err(AnchorError::RateLimited);
        }
        self.budget -= 1;
        let numbered = match self.fail_at {
            Some((n, e)) if n == self.extends + 1 => self.fail_at.take().map(|_| e),
            _ => None,
        };
        if numbered.is_some() && self.reads_die_after_fail {
            self.unavailable = true;
        }
        if let Some(e) = self.fail_next.take().or(numbered) {
            if let Some(x) = self.foreign_move.take() {
                self.chain = x;
            }
            return Err(e);
        }
        if !alive(&self.cut) {
            return Err(AnchorError::Unavailable);
        }
        self.chain = chain_after(DOMAIN, expected, data);
        self.extends += 1;
        if self.read_dies_on == Some(self.extends) {
            self.unavailable = true;
            return Err(AnchorError::Unavailable);
        }
        if self.lose_on == Some(self.extends) {
            return Err(AnchorError::Unavailable);
        }
        Ok(())
    }
    fn instance(&self) -> Result<Digest, AnchorError> {
        if self.unavailable {
            return Err(AnchorError::Unavailable);
        }
        Ok(self.instance)
    }
    fn after(&self, prev: &Digest, data: &Digest) -> Digest {
        chain_after(DOMAIN, prev, data)
    }
}

struct Disk {
    store: Option<Store>,
    writes: u32,
    /// The next write reaches the disk but reports failure (B N1).
    persist_but_fail: bool,
    cut: Cut,
}

fn enc(c: &Consent) -> Digest {
    let mut b = [0; 32];
    b[0] = c.activated as u8;
    b[1..5].copy_from_slice(&c.remembered.to_le_bytes());
    b[5..9].copy_from_slice(&c.revoked.to_le_bytes());
    b
}

const TAG_STORE: Digest = [0x53; 32];
const TAG_INTENT: Digest = [0x49; 32];

impl Records for Disk {
    fn load(&self) -> Option<Store> {
        self.store
    }
    fn write(&mut self, s: &Store) -> bool {
        if !alive(&self.cut) {
            return false;
        }
        self.store = Some(*s);
        self.writes += 1;
        !std::mem::take(&mut self.persist_but_fail)
    }
    fn digest(&self, s: &Store) -> Digest {
        let head = chain_step(&TAG_STORE, &s.instance);
        chain_step(&head, &chain_step(&s.prev, &enc(&s.consent)))
    }
    fn intent(&self, instance: &Digest, prev: &Digest, r: Revocation) -> Digest {
        let what = match r {
            Revocation::Activation => [0xff; 32],
            Revocation::Destination(d) => [d; 32],
        };
        let head = chain_step(&TAG_INTENT, instance);
        chain_step(&head, &chain_step(prev, &what))
    }
}

struct World {
    tpm: Tpm,
    disk: Disk,
}

impl World {
    fn new() -> Self {
        let cut: Cut = Rc::new(Cell::new(None));
        World {
            tpm: Tpm {
                chain: genesis_chain(DOMAIN, &I0),
                instance: I0,
                budget: BUDGET,
                extends: 0,
                unavailable: false,
                fail_next: None,
                foreign_move: None,
                lose_on: None,
                fail_at: None,
                read_dies_on: None,
                reads_die_after_fail: false,
                cut: cut.clone(),
            },
            disk: Disk {
                store: None,
                writes: 0,
                persist_but_fail: false,
                cut,
            },
        }
    }
    /// Power cycle: the kernel budget resets, nothing else.
    fn boot(&mut self) -> Facility {
        self.tpm.cut.set(None);
        self.tpm.budget = BUDGET;
        self.tpm.unavailable = false;
        Facility::startup(&mut self.tpm, &self.disk, BUDGET)
    }
    fn cut_after(&self, mutations: u32) {
        self.tpm.cut.set(Some(mutations));
    }
    fn lose_next(&mut self) {
        self.tpm.lose_on = Some(self.tpm.extends + 1);
    }
    fn grant(&mut self, f: &mut Facility, g: Grant) -> Result<(), Fail> {
        f.grant(&mut self.tpm, &mut self.disk, g)
    }
    fn revoke(&mut self, f: &mut Facility, r: Revocation) -> Revoked {
        f.revoke(&mut self.tpm, &mut self.disk, r)
    }
    fn recover(&mut self, f: &mut Facility, user: bool) -> Result<(), Fail> {
        f.recover(&mut self.tpm, &mut self.disk, user)
    }
}

/// Store S1 with activation and a remembered permission for `D`,
/// acknowledged, followed by a restart (fresh budget).
fn s1() -> (World, Facility, Store) {
    let mut w = World::new();
    let mut f = w.boot();
    assert_eq!(f.denial(), Some(Denial::Missing));
    assert_eq!(w.recover(&mut f, true), Ok(()));
    assert_eq!(w.grant(&mut f, Grant::Activation), Ok(()));
    assert_eq!(w.grant(&mut f, Grant::Destination(D)), Ok(()));
    let s1 = w.disk.store.unwrap();
    let f = w.boot();
    assert!(f.activated() && f.remembered(D));
    (w, f, s1)
}

fn denied_all(f: &Facility) -> bool {
    f.denial().is_some() && !f.activated() && !f.remembered(D)
}

#[test]
fn domain_two_is_the_proposed_consent_index() {
    assert_eq!(anchor_domain(DOMAIN).unwrap().handle, 0x0100_B312);
}

/// B R2: `D(intent)` is domain-separated from every store digest.
#[test]
fn intent_digest_never_equals_a_store_digest_on_the_same_prev() {
    let (w, _, s) = s1();
    for r in [Revocation::Activation, Revocation::Destination(D)] {
        assert_ne!(w.disk.intent(&s.instance, &s.prev, r), w.disk.digest(&s));
    }
}

/// N39. Kills: accepting an authentic store without the chain check.
#[test]
fn n39_old_store_after_revocation_is_stale_on_every_restart() {
    let (mut w, mut f, s1) = s1();
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    assert!(f.activated() && !f.remembered(D));
    w.disk.store = Some(s1); // disk attacker or full-disk image restore
    for _ in 0..2 {
        let (extends, writes) = (w.tpm.extends, w.disk.writes);
        let f = w.boot();
        assert_eq!(f.denial(), Some(Denial::Stale));
        assert!(denied_all(&f));
        // A denial changes nothing, so the next restart sees the same state.
        assert_eq!((w.tpm.extends, w.disk.writes), (extends, writes));
    }
}

/// N40 (a)–(c): a cut after I, A1 or X never makes S1 acceptable, and the
/// dialog never heard "done" before the cut.
#[test]
fn n40_cut_during_revocation() {
    for mutations in 1..=3 {
        let (mut w, mut f, s1) = s1();
        w.cut_after(mutations);
        let r = w.revoke(&mut f, Revocation::Destination(D));
        // Done is reported only once X has succeeded.
        assert_eq!(r == Revoked::Done, mutations == 3);
        let after_cut = w.disk.store;
        let g = w.boot();
        if mutations == 1 {
            // (a) cut after I: every store is behind the chain.
            assert_eq!(g.denial(), Some(Denial::Stale));
        } else {
            // (b) cut after A1 rolls the new store forward once; (c) after X
            // it is accepted. D is revoked in both.
            assert_eq!(g.denial(), None, "cut after {mutations}");
            assert!(g.activated() && !g.remembered(D));
            let extends = w.tpm.extends;
            assert_eq!(w.boot().denial(), None);
            assert_eq!(w.tpm.extends, extends, "roll forward happens once");
        }
        w.disk.store = Some(s1);
        assert_eq!(
            w.boot().denial(),
            Some(Denial::Stale),
            "cut after {mutations}"
        );
        w.disk.store = after_cut;
    }
}

/// #808 table, X row "settled, chain after X": a lost X response that landed
/// is settled by a new `read()` (B R3 applied to X) and is Done, with no
/// deny-all and no second extend.
#[test]
fn n40_lost_final_response_that_landed_is_settled_as_done() {
    let (mut w, mut f, _) = s1();
    w.tpm.lose_on = Some(w.tpm.extends + 2);
    let before = w.tpm.extends;
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    assert_eq!(w.tpm.extends, before + 2, "exactly I and X");
    assert_eq!(f.denial(), None);
    assert!(f.activated() && !f.remembered(D));
    let g = w.boot();
    assert_eq!(g.denial(), None);
    assert!(g.activated() && !g.remembered(D));
}

/// N40 (d): I fails without a cut. In-boot deny for D, reported as not saved;
/// after a restart S1 is accepted (the named residual).
#[test]
fn n40d_failed_intent_keeps_in_boot_revocation_and_is_not_saved() {
    let (mut w, mut f, s1) = s1();
    w.tpm.fail_next = Some(AnchorError::Unavailable);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::NotSaved
    );
    assert!(!f.remembered(D) && f.activated());
    assert_eq!(w.disk.store, Some(s1));
    // A grant would carry D back into a store: refused while pending.
    assert_eq!(w.grant(&mut f, Grant::Activation), Err(Fail::Pending));
    let g = w.boot();
    assert_eq!(g.denial(), None);
    assert!(
        g.remembered(D),
        "residual: an unsaved revocation does not survive"
    );
}

/// N40 (e), B R5: two revocations fit one boot at the minimum budget; a third
/// gets its own budget message and stays in-boot.
#[test]
fn n40e_two_revocations_in_one_boot() {
    let (mut w, mut f, _) = s1();
    assert_eq!(w.grant(&mut f, Grant::Destination(D + 1)), Ok(()));
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    // A grant plus two revocations is exactly the minimum budget.
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D + 1)),
        Revoked::Done
    );
    assert_eq!(
        w.revoke(&mut f, Revocation::Activation),
        Revoked::BudgetSpent
    );
    assert!(!f.activated(), "the third revocation still holds in-boot");
    assert_eq!(w.tpm.budget, 0, "no extend past the budget");
    let g = w.boot();
    assert!(
        g.denial().is_none() && g.activated(),
        "residual: opt-out unsaved"
    );
    assert!(!g.remembered(D) && !g.remembered(D + 1));

    let (mut w, mut f, _) = s1();
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    assert_eq!(w.revoke(&mut f, Revocation::Activation), Revoked::Done);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D + 1)),
        Revoked::BudgetSpent
    );
    assert!(w.boot().denial().is_none() && !w.boot().activated());
}

/// B R3: a lost I that landed is settled by a new `read()`; the revocation
/// completes with exactly I and X, never a second I.
#[test]
fn lost_intent_response_is_settled_by_read_not_by_a_second_extend() {
    let (mut w, mut f, s1) = s1();
    w.lose_next();
    let before = w.tpm.extends;
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    assert_eq!(w.tpm.extends, before + 2, "exactly I and X");
    w.disk.store = Some(s1);
    assert_eq!(w.boot().denial(), Some(Denial::Stale));
}

/// I landed but reads fail afterwards: unsettled, not saved, nothing written.
#[test]
fn unsettled_intent_is_not_saved_and_writes_nothing() {
    let (mut w, mut f, s1) = s1();
    w.tpm.read_dies_on = Some(w.tpm.extends + 1);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::NotSavedUnsettled
    );
    assert!(!f.remembered(D));
    assert_eq!(w.disk.store, Some(s1));
    // The chain moved past S1: the restart denies instead of accepting S1.
    assert_eq!(w.boot().denial(), Some(Denial::Stale));
}

/// B R4: Conflict on any extend is deny-all with no further extend this boot.
#[test]
fn conflict_on_any_extend_gives_deny_all_without_further_extends() {
    let (mut w, mut f, _) = s1();
    w.tpm.fail_next = Some(AnchorError::Conflict);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Conflict
    );
    assert!(denied_all(&f));

    let (mut w, mut f, _) = s1();
    w.tpm.fail_next = Some(AnchorError::Conflict);
    assert_eq!(
        w.grant(&mut f, Grant::Destination(D + 1)),
        Err(Fail::Anchor(AnchorError::Conflict))
    );
    assert!(denied_all(&f));
    let extends = w.tpm.extends;
    assert_ne!(w.recover(&mut f, true), Ok(()));
    assert_ne!(w.revoke(&mut f, Revocation::Activation), Revoked::Done);
    assert_eq!(w.tpm.extends, extends);
}

#[test]
fn opt_out_follows_the_revocation_order() {
    let (mut w, mut f, s1) = s1();
    w.cut_after(1);
    assert_eq!(
        w.revoke(&mut f, Revocation::Activation),
        Revoked::Incomplete
    );
    assert!(!f.activated());
    w.disk.store = Some(s1);
    assert!(denied_all(&w.boot()));
}

/// Anchor rule (a): a grant whose X fails is not effective in this boot.
#[test]
fn grant_is_acknowledged_only_after_extend() {
    let (mut w, mut f, _) = s1();
    w.tpm.fail_next = Some(AnchorError::Unavailable);
    assert_eq!(
        w.grant(&mut f, Grant::Destination(D + 1)),
        Err(Fail::Anchor(AnchorError::Unavailable))
    );
    assert!(!f.remembered(D + 1));
}

/// N41: missing, squatted or failing anchor, unauthenticated store.
#[test]
fn n41_anchor_errors_and_missing_store_deny_all() {
    let (mut w, _, _) = s1();
    w.tpm.unavailable = true; // index absent, squatted, or a run-time fault
    let f = Facility::startup(&mut w.tpm, &w.disk, BUDGET);
    assert_eq!(f.denial(), Some(Denial::Anchor(AnchorError::Unavailable)));
    assert!(denied_all(&f));

    let (mut w, _, _) = s1();
    w.disk.store = None; // unauthenticated store: the record layer returns none
    assert_eq!(w.boot().denial(), Some(Denial::Missing));
}

/// N42: recovery needs a user action and a successful `read()`; it commits an
/// empty store after which S1 and S2 are both stale.
#[test]
fn n42_recovery_after_denial() {
    let (mut w, mut f, s1) = s1();
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    let s2 = w.disk.store.unwrap();
    w.disk.store = Some(s1);
    let mut f = w.boot();
    assert!(denied_all(&f));

    assert_eq!(w.recover(&mut f, false), Err(Fail::UserAbsent));
    w.tpm.unavailable = true;
    let writes = w.disk.writes;
    assert_eq!(
        w.recover(&mut f, true),
        Err(Fail::Anchor(AnchorError::Unavailable))
    );
    assert_eq!(
        w.disk.writes, writes,
        "nothing committed after a read error"
    );
    w.tpm.unavailable = false;

    assert_eq!(w.recover(&mut f, true), Ok(()));
    assert!(!f.activated() && !f.remembered(D), "no carry-over");
    assert_eq!(w.recover(&mut f, true), Err(Fail::NotDenied));
    for old in [s1, s2] {
        w.disk.store = Some(old);
        assert_eq!(w.boot().denial(), Some(Denial::Stale));
    }
}

/// N42: `Foreign` (replaced TPM) is handled like `Stale`; recovery anchors
/// the empty store on the new instance.
#[test]
fn n42_foreign_is_recovered_on_the_new_instance() {
    let (mut w, _, s1) = s1();
    w.tpm.instance = I1;
    w.tpm.chain = genesis_chain(DOMAIN, &I1);
    let mut f = w.boot();
    assert_eq!(f.denial(), Some(Denial::Foreign));
    assert!(denied_all(&f));
    assert_eq!(w.recover(&mut f, true), Ok(()));
    assert_eq!(w.disk.store.unwrap().instance, I1);
    assert_eq!(w.boot().denial(), None);
    w.disk.store = Some(s1);
    assert_eq!(w.boot().denial(), Some(Denial::Foreign));
}

/// Two extends per boot stay reserved for a revocation; a lost response still
/// counts against the budget.
#[test]
fn grants_never_consume_the_revocation_reserve() {
    let (mut w, mut f, _) = s1();
    w.lose_next(); // the first grant's X lands but its reply is lost
    let mut attempted = 0;
    for d in 8..30 {
        match w.grant(&mut f, Grant::Destination(d)) {
            Ok(()) | Err(Fail::Anchor(AnchorError::Unavailable)) => attempted += 1,
            Err(Fail::Reserve) => break,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(attempted, BUDGET - REVOCATION_RESERVE);
    assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), Revoked::Done);
    assert!(!f.remembered(D));
}

/// B's worst case at the minimum budget: a failed roll-forward attempt,
/// recovery, a grant and a revocation are exactly five extends.
#[test]
fn worst_case_boot_fits_the_minimum_budget() {
    let (mut w, mut f, _) = s1();
    w.cut_after(1); // grant A1 lands, X is cut: the next boot must roll forward
    assert!(w.grant(&mut f, Grant::Destination(D + 1)).is_err());
    w.tpm.fail_next = Some(AnchorError::Unavailable); // the roll-forward fails
    let mut f = w.boot();
    assert_eq!(f.denial(), Some(Denial::Anchor(AnchorError::Unavailable)));
    assert_eq!(w.recover(&mut f, true), Ok(()));
    assert_eq!(w.grant(&mut f, Grant::Activation), Ok(()));
    assert_eq!(w.revoke(&mut f, Revocation::Activation), Revoked::Done);
    assert_eq!(w.tpm.budget, 0);
}

/// B: `Conflict` and `RateLimited` never reached the TPM and do not count.
#[test]
fn refused_extends_do_not_spend_the_pool() {
    let (mut w, mut f, _) = s1();
    w.tpm.budget = 0; // the TPM-side limit is hit before the facility's own
    assert_eq!(
        w.grant(&mut f, Grant::Destination(D + 1)),
        Err(Fail::Anchor(AnchorError::RateLimited))
    );
    w.tpm.budget = BUDGET;
    for d in 8..30 {
        if w.grant(&mut f, Grant::Destination(d)) == Err(Fail::Reserve) {
            break;
        }
    }
    assert_eq!(
        w.tpm.budget, REVOCATION_RESERVE,
        "the refused extend was not counted"
    );
}

/// B R5 (b): a later revocation folds an earlier unsaved one into its store,
/// so completing it never brings the earlier destination back.
#[test]
fn later_revocation_folds_an_unsaved_one() {
    let (mut w, mut f, _) = s1();
    assert_eq!(w.grant(&mut f, Grant::Destination(D + 1)), Ok(()));
    w.tpm.fail_next = Some(AnchorError::Unavailable);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::NotSaved
    );
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D + 1)),
        Revoked::Done
    );
    assert!(!f.remembered(D) && !f.remembered(D + 1));
    let g = w.boot();
    assert!(!g.remembered(D) && !g.remembered(D + 1), "D stays revoked");
}

/// B C1 (joint delta on #747): a failed I during which the chain moved to a
/// foreign value is `Conflict`: whole-store deny-all, no further extend.
#[test]
fn foreign_chain_move_during_a_failed_intent_is_deny_all() {
    let (mut w, mut f, _) = s1();
    w.tpm.fail_next = Some(AnchorError::Unavailable);
    w.tpm.foreign_move = Some([0x77; 32]);
    let writes_before = w.disk.writes;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Conflict
    );
    assert_eq!(f.denial(), Some(Denial::Anchor(AnchorError::Conflict)));
    assert!(denied_all(&f));
    // B nit: a foreign value is never taken as "I landed", so no A1 write.
    assert_eq!(
        w.disk.writes, writes_before,
        "no store write after a foreign move"
    );
    let (extends, writes) = (w.tpm.extends, w.disk.writes);
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D + 1)),
        Revoked::NotSaved
    );
    assert_eq!(w.grant(&mut f, Grant::Activation), Err(Fail::Denied));
    assert_eq!(w.recover(&mut f, true), Err(Fail::Reserve));
    assert_eq!(w.tpm.extends, extends, "no extend after the Conflict");
    assert_eq!(w.disk.writes, writes, "no store write after the Conflict");
}

/// B R5, Codex P2 on #755: the TPM refuses the final extend X with
/// `RateLimited` (`TPM_RC_NV_RATE`) while local budget remains. The dialog
/// gets the written-budget outcome of 3.4 R5 (d), the boot is deny-all, and
/// the next startup rolls the written store forward once.
#[test]
fn rate_limited_final_extend_reports_budget_spent() {
    let (mut w, mut f, _) = s1();
    w.tpm.budget = 1;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Written
    );
    assert!(denied_all(&f));
    w.tpm.budget = u32::MAX;
    let g = w.boot();
    assert_eq!(g.denial(), None);
    assert!(g.activated() && !g.remembered(D));
}

/// B N2: the startup roll-forward and recovery draw from the one pool, so
/// fewer grants fit afterwards and the revocation reserve still holds.
#[test]
fn roll_forward_and_recovery_spend_the_same_pool() {
    let grants_then_revoke = |w: &mut World, f: &mut Facility| {
        let mut attempted = 0;
        for d in 8..30 {
            match w.grant(f, Grant::Destination(d)) {
                Ok(()) => attempted += 1,
                Err(Fail::Reserve) => break,
                Err(e) => panic!("{e:?}"),
            }
        }
        assert_eq!(attempted, BUDGET - REVOCATION_RESERVE - 1);
        assert_eq!(w.revoke(f, Revocation::Destination(8)), Revoked::Done);
    };

    let (mut w, mut f, _) = s1();
    w.cut_after(1); // A1 lands, X is cut: the next boot rolls forward
    assert!(w.grant(&mut f, Grant::Destination(D + 1)).is_err());
    let mut f = w.boot();
    assert_eq!(f.denial(), None);
    assert_eq!(w.tpm.budget, BUDGET - 1, "the roll-forward was spent");
    grants_then_revoke(&mut w, &mut f);

    let mut w = World::new();
    let mut f = w.boot();
    assert_eq!(w.recover(&mut f, true), Ok(()));
    grants_then_revoke(&mut w, &mut f);
}

/// #808 table, "before I" rows: `RateLimited` on I is BudgetSpent (one outcome
/// with the reserve path); a failing `read()` before I is NotSaved with no
/// extend. Both leave the old store acceptable at the next startup.
#[test]
fn outcome_before_intent() {
    let (mut w, mut f, old) = s1();
    w.tpm.budget = 0;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::BudgetSpent
    );
    assert!(!f.remembered(D) && f.denial().is_none());
    assert_eq!(w.disk.store, Some(old));
    assert!(w.boot().remembered(D), "next startup accepts the old store");

    let (mut w, mut f, old) = s1();
    w.tpm.unavailable = true;
    let extends = w.tpm.extends;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::NotSaved
    );
    assert_eq!(w.tpm.extends, extends, "no extend was issued");
    assert_eq!(w.disk.store, Some(old));
    assert!(w.boot().remembered(D));
}

/// #808 table, A1 row: I landed and the store write failed. Incomplete is
/// deny-all for this destination only in this boot; the next startup denies
/// everything, unless the write reached the disk anyway (B N1), in which case
/// it rolls the new store forward.
#[test]
fn outcome_incomplete_when_the_store_write_fails() {
    let (mut w, mut f, _) = s1();
    assert_eq!(w.grant(&mut f, Grant::Destination(D + 1)), Ok(()));
    let s = w.disk.store;
    w.cut_after(1); // I lands; A1 is cut
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Incomplete
    );
    assert_eq!(w.disk.store, s, "nothing written");
    assert_eq!(f.denial(), None, "not whole-store");
    assert!(f.activated() && f.remembered(D + 1) && !f.remembered(D));
    assert_eq!(w.grant(&mut f, Grant::Activation), Err(Fail::Pending));
    assert!(denied_all(&w.boot()), "chain at I matches no store");

    let (mut w, mut f, _) = s1();
    w.disk.persist_but_fail = true;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Incomplete
    );
    let g = w.boot();
    assert_eq!(g.denial(), None, "the persisted store rolls forward");
    assert!(g.activated() && !g.remembered(D));
}

/// #808 table, X rows: a failed X settled by a new `read()` (never a second
/// extend). `p` is Written; a failing read is Written, unsettled; both are
/// deny-all now and roll forward once at the next startup. A `Conflict`, or a
/// foreign value on the read, is Conflict and the restart denies everything.
#[test]
fn outcome_of_a_failed_final_extend() {
    for (read_dies, outcome) in [(false, Revoked::Written), (true, Revoked::WrittenUnsettled)] {
        let (mut w, mut f, _) = s1();
        if read_dies {
            w.cut_after(2); // I and A1 land; X and every read after it fail
        } else {
            w.tpm.fail_at = Some((w.tpm.extends + 2, AnchorError::Unavailable));
        }
        let extends = w.tpm.extends;
        assert_eq!(w.revoke(&mut f, Revocation::Destination(D)), outcome);
        assert_eq!(w.tpm.extends, extends + 1, "X did not land, no retry");
        assert!(denied_all(&f));
        let g = w.boot();
        assert_eq!(g.denial(), None, "{outcome:?} rolls forward");
        assert!(g.activated() && !g.remembered(D));
        assert_eq!(w.boot().denial(), None, "once");
    }

    for foreign in [None, Some([0x77; 32])] {
        let (mut w, mut f, _) = s1();
        let x = w.tpm.extends + 2;
        let e = if foreign.is_some() {
            AnchorError::Unavailable
        } else {
            AnchorError::Conflict
        };
        w.tpm.fail_at = Some((x, e));
        w.tpm.foreign_move = foreign;
        assert_eq!(
            w.revoke(&mut f, Revocation::Destination(D)),
            Revoked::Conflict
        );
        assert_eq!(f.denial(), Some(Denial::Anchor(AnchorError::Conflict)));
        assert!(denied_all(&f));
    }
}

/// B n1 on #813 (mutant M11): a `RateLimited` final extend is `Written`
/// without a settling read. With every read after I failing, a model that
/// also settles a rate-limited X by read would answer `WrittenUnsettled`.
#[test]
fn rate_limited_final_extend_is_written_without_a_read() {
    let (mut w, mut f, _) = s1();
    let x = w.tpm.extends + 2;
    w.tpm.fail_at = Some((x, AnchorError::RateLimited));
    w.tpm.reads_die_after_fail = true;
    assert_eq!(
        w.revoke(&mut f, Revocation::Destination(D)),
        Revoked::Written
    );
    assert!(denied_all(&f));
}
