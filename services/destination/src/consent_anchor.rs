//! HOST MODEL of the S09 consent-store rollback anchoring (spec section 3.4 of
//! `docs/implementation/S09-DESTINATION-SERVICE.md` as proposed in PR #747,
//! with B's conditions R1-R5; design not accepted, not implemented natively). It models the
//! *S09 consent facility*, a different process from the destination service:
//! the destination service must never link or call this module (N44), which
//! is why it sits behind the non-default `consent-anchor` feature.
//!
//! The anchor side (interface, compare-and-extend, startup rule, errors) is
//! B's contract in `docs/implementation/COLD-FRESHNESS-ANCHOR.md`; domain 2
//! (`0x0100B312`) is pending in B's domain-2 PR. Store authentication and the
//! digest `D(S)` are the B02 record layer, abstracted as [`Records`].
//!
//! Rules modelled (3.4): startup accept / roll forward once / deny-all on
//! `Stale`, `Foreign`, any anchor error or a missing store (rule 4);
//! commit-then-extend for grants, intent-first (I, A1, X) for revocations, a
//! failed I settled only by a new `read()`, never by a second extend (rule 3);
//! acknowledgement only after the last extend (anchor rule (a)); two extends
//! per boot reserved for revocations; recovery to an empty store only on a
//! user action after a successful `read()` (rule 5).
//!
//! Budget (B, #747): one pool per boot. The startup roll-forward is its first
//! extend and is exempt from the revocation reserve; recovery, grants and
//! revocations draw from the same pool, and only revocations may use the
//! reserve. `startup` takes the domain budget as a parameter (S7 passes the
//! kernel's actual value, at least 5).
//!
//! Dialog outcome (#808, B on #787): [`Revoked`] is the outcome column of the
//! per-failure-class table in 3.4 rule 3, one variant per copy row. It follows
//! from what the next startup does with the chain, not from the error name.

pub type Digest = [u8; 32];

/// Anchor domain of the consent store (`0x0100B312`, B allocation, PR #752).
pub const DOMAIN: u8 = 2;
/// Extends per boot that only revocations may use (3.4 rule 3).
pub const REVOCATION_RESERVE: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorError {
    Unavailable,
    Corrupt,
    Conflict,
    RateLimited,
}

/// Kernel anchor service for [`DOMAIN`], as the holder's capability sees it.
pub trait Anchor {
    fn read(&self) -> Result<Digest, AnchorError>;
    /// Compare-and-extend; never retried blindly by the caller.
    fn extend(&mut self, expected: &Digest, data: &Digest) -> Result<(), AnchorError>;
    fn instance(&self) -> Result<Digest, AnchorError>;
    /// Chain value a successful `extend(prev, data)` leaves (pure).
    fn after(&self, prev: &Digest, data: &Digest) -> Digest;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Consent {
    /// Opt-in for the production destination boundary.
    pub activated: bool,
    /// Remembered permission per destination (bit = destination index).
    pub remembered: u32,
    /// Revoked destinations.
    pub revoked: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    Activation,
    Destination(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revocation {
    /// Opt-out of the production destination boundary.
    Activation,
    Destination(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    pub instance: Digest,
    pub prev: Digest,
    pub consent: Consent,
}

/// B02 record layer for the consent store.
pub trait Records {
    /// The authenticated store, or `None` when missing or unauthenticated.
    fn load(&self) -> Option<Store>;
    /// A1: atomic replace with read-back. `false` usually keeps the previous
    /// copy, but the write may still have reached the disk (for example a
    /// failure reported at the final barrier; B N1).
    fn write(&mut self, s: &Store) -> bool;
    /// `D(S)`; domain-separated from [`Records::intent`].
    fn digest(&self, s: &Store) -> Digest;
    /// `D(intent)` of a revocation intent committed on `prev`.
    fn intent(&self, instance: &Digest, prev: &Digest, r: Revocation) -> Digest;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    Missing,
    Foreign,
    Stale,
    Anchor(AnchorError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Deny-all is in force; only recovery commits.
    Denied,
    /// Recovery is only possible from deny-all.
    NotDenied,
    /// Recovery needs the user present in the trusted dialog.
    UserAbsent,
    /// The last extends of this boot are reserved for revocations.
    Reserve,
    /// An unsaved revocation is pending; a grant could undo it.
    Pending,
    Write,
    Anchor(AnchorError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revoked {
    /// X landed (acknowledged, or settled by a `read()` showing the value
    /// after X): the store is live and no deny-all follows.
    Done,
    /// The store with the change is written and the chain is still at the
    /// value before X (`RateLimited` on X, or a settling `read()` shows `p`):
    /// the boot is deny-all and the next startup rolls it forward once
    /// (3.4 R5 (d)).
    Written,
    /// As `Written`, but the settling `read()` of X failed: the next startup
    /// rolls forward or denies everything.
    WrittenUnsettled,
    /// Known that I has not landed: in-boot only, and a restart may undo it.
    /// Retry only through a new `read()`.
    NotSaved,
    /// I may have landed, but its settling `read()` failed.
    NotSavedUnsettled,
    /// Nothing was extended because this boot's budget is spent (the reserve
    /// refuses, or `RateLimited` on I; B R5 (a)).
    BudgetSpent,
    /// I landed but the store write A1 failed: deny-all for this destination
    /// only in this boot; the next startup denies everything unless the write
    /// reached the disk anyway (B N1).
    Incomplete,
    /// An observed `Conflict`: whole-store deny-all for the rest of the boot
    /// (B R4).
    Conflict,
}

/// B: an extend that fails at kernel step 1 (`Conflict`) or 2
/// (`RateLimited`) never reached the TPM and does not count; every other
/// outcome may have written and counts.
fn refund(used: &mut u32, r: &Result<(), AnchorError>) {
    if matches!(r, Err(AnchorError::Conflict | AnchorError::RateLimited)) {
        *used -= 1;
    }
}

fn bit(d: u8) -> u32 {
    1u32.checked_shl(d.into()).unwrap_or(0)
}

impl Consent {
    fn with(mut self, g: Grant) -> Self {
        match g {
            Grant::Activation => self.activated = true,
            Grant::Destination(d) => {
                self.remembered |= bit(d);
                self.revoked &= !bit(d);
            }
        }
        self
    }
    fn without(mut self, r: Revocation) -> Self {
        match r {
            Revocation::Activation => self.activated = false,
            Revocation::Destination(d) => {
                self.remembered &= !bit(d);
                self.revoked |= bit(d);
            }
        }
        self
    }
}

/// In-boot revocations that are not yet durable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Unsaved {
    opt_out: bool,
    revoked: u32,
}

impl Unsaved {
    fn fold(self, mut c: Consent) -> Consent {
        c.activated &= !self.opt_out;
        c.remembered &= !self.revoked;
        c.revoked |= self.revoked;
        c
    }
}

/// The consent facility's state for one boot.
#[derive(Debug)]
pub struct Facility {
    live: Option<Store>,
    denial: Option<Denial>,
    /// Extends attempted this boot (a lost response still spends budget).
    used: u32,
    budget: u32,
    unsaved: Unsaved,
}

impl Facility {
    /// Startup rule (3.4 rule 4). `budget` is the kernel's per-boot extend
    /// budget of the domain. A denial performs no write and no extend.
    pub fn startup(a: &mut impl Anchor, r: &impl Records, budget: u32) -> Self {
        let mut f = Facility {
            live: None,
            denial: Some(Denial::Missing),
            used: 0,
            budget,
            unsaved: Unsaved::default(),
        };
        let Some(s) = r.load() else { return f };
        let outcome = match (a.instance(), a.read()) {
            (Err(e), _) | (_, Err(e)) => Err(Denial::Anchor(e)),
            (Ok(i), _) if i != s.instance => Err(Denial::Foreign),
            (Ok(_), Ok(chain)) => {
                let d = r.digest(&s);
                if chain == a.after(&s.prev, &d) {
                    Ok(())
                } else if chain != s.prev {
                    Err(Denial::Stale)
                } else if f.used < f.budget {
                    // The roll-forward is exempt from the reserve only
                    // because it is the first extend of the boot (`used` is 0
                    // here); it still counts against the one pool.
                    f.used += 1;
                    let res = a.extend(&s.prev, &d);
                    refund(&mut f.used, &res);
                    res.map_err(Denial::Anchor)
                } else {
                    Err(Denial::Anchor(AnchorError::RateLimited))
                }
            }
        };
        match outcome {
            Ok(()) => {
                f.live = Some(s);
                f.denial = None;
            }
            Err(d) => f.denial = Some(d),
        }
        f
    }

    pub fn denial(&self) -> Option<Denial> {
        self.denial
    }

    /// The production destination boundary may start.
    pub fn activated(&self) -> bool {
        self.live
            .is_some_and(|s| s.consent.activated && !self.unsaved.opt_out)
    }

    /// A remembered permission for destination `d` may be used.
    pub fn remembered(&self, d: u8) -> bool {
        self.live.is_some_and(|s| {
            s.consent.remembered & bit(d) != 0
                && s.consent.revoked & bit(d) == 0
                && self.unsaved.revoked & bit(d) == 0
        })
    }

    fn may_spend(&self, n: u32, reserve: u32) -> bool {
        self.denial != Some(Denial::Anchor(AnchorError::Conflict))
            && self.used + n + reserve <= self.budget
    }

    fn deny(&mut self, d: Denial) {
        self.live = None;
        self.denial = Some(d);
    }

    /// Activation or remembered permission: A1 then X (commit then extend);
    /// effective only after X succeeds.
    pub fn grant(
        &mut self,
        a: &mut impl Anchor,
        r: &mut impl Records,
        g: Grant,
    ) -> Result<(), Fail> {
        let s = self.live.ok_or(Fail::Denied)?;
        if self.unsaved != Unsaved::default() {
            return Err(Fail::Pending);
        }
        if !self.may_spend(1, REVOCATION_RESERVE) {
            return Err(Fail::Reserve);
        }
        let c = a.read().map_err(Fail::Anchor)?;
        let next = Store {
            prev: c,
            consent: s.consent.with(g),
            ..s
        };
        if !r.write(&next) {
            return Err(Fail::Write);
        }
        self.used += 1;
        self.extend(a, &c, &r.digest(&next))?;
        self.live = Some(next);
        Ok(())
    }

    /// B R4: a `Conflict` on any domain-2 extend is deny-all for the rest of
    /// the boot, and no further extend follows.
    fn extend(&mut self, a: &mut impl Anchor, c: &Digest, d: &Digest) -> Result<(), Fail> {
        let res = a.extend(c, d);
        refund(&mut self.used, &res);
        res.map_err(|e| {
            if e == AnchorError::Conflict {
                self.deny(Denial::Anchor(e));
            }
            Fail::Anchor(e)
        })
    }

    /// Revocation or opt-out: I, A1, X. The in-boot effect holds at once and
    /// regardless of the outcome.
    pub fn revoke(&mut self, a: &mut impl Anchor, r: &mut impl Records, rv: Revocation) -> Revoked {
        match rv {
            Revocation::Activation => self.unsaved.opt_out = true,
            Revocation::Destination(d) => self.unsaved.revoked |= bit(d),
        }
        let Some(s) = self.live else {
            return Revoked::NotSaved;
        };
        if !self.may_spend(2, 0) {
            return Revoked::BudgetSpent;
        }
        let Ok(c) = a.read() else {
            return Revoked::NotSaved;
        };
        let i = r.intent(&s.instance, &c, rv);
        let p = a.after(&c, &i);
        self.used += 1;
        let res = a.extend(&c, &i);
        refund(&mut self.used, &res);
        match res {
            Ok(()) => {}
            Err(AnchorError::Conflict) => return self.conflict(),
            Err(AnchorError::RateLimited) => return Revoked::BudgetSpent,
            // Settle by a new read, never by a second extend (B R3): `p` means
            // I landed; `c` means it did not; any other value is a chain moved
            // under its only holder, i.e. `Conflict` (B R4).
            Err(_) => match a.read() {
                Ok(x) if x == p => {}
                Ok(x) if x == c => return Revoked::NotSaved,
                Ok(_) => return self.conflict(),
                Err(_) => return Revoked::NotSavedUnsettled,
            },
        }
        // The chain is past every earlier store; the unsaved bit keeps deny-all
        // for this destination, and the next startup denies or rolls forward.
        let next = Store {
            prev: p,
            // Fold every pending in-boot revocation into this store (B R5 (b)).
            consent: self.unsaved.fold(s.consent.without(rv)),
            ..s
        };
        if !r.write(&next) {
            return Revoked::Incomplete;
        }
        let d = r.digest(&next);
        self.used += 1;
        let res = a.extend(&p, &d);
        refund(&mut self.used, &res);
        let e = match res {
            Ok(()) => return self.done(next),
            Err(AnchorError::Conflict) => return self.conflict(),
            Err(e) => e,
        };
        // A refused X is a budget refusal after A1 (3.4 R5 (d)); any other
        // failure is settled by a new read like I (B R3 applied to X).
        let written = if e == AnchorError::RateLimited {
            Revoked::Written
        } else {
            match a.read() {
                Ok(x) if x == a.after(&p, &d) => return self.done(next),
                Ok(x) if x == p => Revoked::Written,
                Ok(_) => return self.conflict(),
                Err(_) => Revoked::WrittenUnsettled,
            }
        };
        self.deny(Denial::Anchor(e));
        written
    }

    fn conflict(&mut self) -> Revoked {
        self.deny(Denial::Anchor(AnchorError::Conflict));
        Revoked::Conflict
    }

    fn done(&mut self, next: Store) -> Revoked {
        self.live = Some(next);
        self.unsaved = Unsaved::default();
        Revoked::Done
    }

    /// Recovery after denial (3.4 rule 5): a new empty store on top of
    /// `read()`, only on an explicit user action, never with refused content.
    pub fn recover(
        &mut self,
        a: &mut impl Anchor,
        r: &mut impl Records,
        user_present: bool,
    ) -> Result<(), Fail> {
        if self.live.is_some() {
            return Err(Fail::NotDenied);
        }
        if !user_present {
            return Err(Fail::UserAbsent);
        }
        if !self.may_spend(1, REVOCATION_RESERVE) {
            return Err(Fail::Reserve);
        }
        let c = a.read().map_err(Fail::Anchor)?;
        let instance = a.instance().map_err(Fail::Anchor)?;
        let next = Store {
            instance,
            prev: c,
            consent: Consent::default(),
        };
        if !r.write(&next) {
            return Err(Fail::Write);
        }
        self.used += 1;
        self.extend(a, &c, &r.digest(&next))?;
        self.live = Some(next);
        self.denial = None;
        self.unsaved = Unsaved::default();
        Ok(())
    }
}
