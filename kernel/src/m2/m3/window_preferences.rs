//! Private active-principal PPR channels. All state is kernel-owned; user words
//! only acknowledge copying the compositor's bootstrap, never select authority.
use super::*;

const STORE: u64 = 320;
const SCREEN: u64 = 560;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Principal {
    pub(super) record: capability_core::SessionRecord,
    auth_epoch: u64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    principal: Principal,
    comp: u64,
    store: u64,
}
#[derive(Clone, Copy)]
struct Pair {
    identity: Identity,
    // Two sole RECV handles first; destroying them purges unread frames.
    held: [(u64, u64); 4],
}
#[derive(Clone, Copy)]
struct Private {
    issuer: (u64, u64),
    sequence: u64,
    copied: u64,
    principal: Option<Principal>,
    pair: Option<Pair>,
    failed: Option<Identity>,
}
static mut PRIVATE: Private = Private {
    issuer: (0, 0),
    sequence: 0,
    copied: 0,
    principal: None,
    pair: None,
    failed: None,
};
fn private() -> Private {
    // SAFETY: single CPU, IF=0 and KERNEL held. Copy only, with no reference
    // to this static or user memory retained across scheduling or engine calls.
    unsafe { ptr::addr_of!(PRIVATE).read() }
}
/// The session that is open now.
pub(super) fn principal() -> Option<Principal> {
    private().principal
}
/// Init and its right to open sessions.
pub(super) fn issued() -> (u64, u64) {
    private().issuer
}
fn save(value: Private) {
    // SAFETY: same exclusion as private(); this writes the complete owned value
    // without constructing an aliasing static reference.
    unsafe { ptr::addr_of_mut!(PRIVATE).write(value) };
}
fn live(s: &State, slot: usize) -> bool {
    s.processes[slot].pid != 0
        && !matches!(s.processes[slot].status, Status::Dead | Status::Dying)
        && s.processes[slot].paging.is_some()
}
/// Capture the actual manifest-issued handle, before publishing init word808.
pub(in crate::m2::m3) fn issuer(pid: u64, handle: u64) {
    let mut p = private();
    if p.issuer == (0, 0) && pid != 0 && handle != 0 {
        p.issuer = (pid, handle);
        save(p);
    }
}
fn fields(s: &State, slot: usize, base: u64, values: [u64; 7]) {
    for (index, value) in values.into_iter().enumerate() {
        put(s, slot, base + 8 + index as u64 * 8, value);
    }
}
fn publish(s: &State, p: &Private, pair: Option<Pair>, next: u64) {
    // Both pages are exclusively kernel-updated until the next return to CPL3.
    // Mark both odd, write all fields, then publish the same private even value.
    let screen = live(s, COMP) && p.copied == s.processes[COMP].pid;
    let store = live(s, settings::SLOT);
    if screen {
        put(s, COMP, SCREEN, next - 1);
    }
    if store {
        put(s, settings::SLOT, STORE, next - 1);
    }
    let mut screen_fields = [0; 7];
    let mut store_fields = [0; 7];
    if let Some(pair) = pair {
        let i = pair.identity;
        let r = i.principal.record;
        let packed = u64::from(r.unlock_epoch) | u64::from(r.switch_epoch) << 32;
        screen_fields = [
            i.store,
            pair.held[2].1,
            pair.held[1].1,
            r.user,
            r.key,
            packed,
            i.principal.auth_epoch,
        ];
        store_fields = [
            i.comp,
            pair.held[3].1,
            pair.held[0].1,
            r.user,
            r.key,
            packed,
            i.principal.auth_epoch,
        ];
    }
    if screen {
        fields(s, COMP, SCREEN, screen_fields);
    }
    if store {
        fields(s, settings::SLOT, STORE, store_fields);
    }
    if screen {
        put(s, COMP, SCREEN, next);
    }
    if store {
        put(s, settings::SLOT, STORE, next);
    }
}
fn close(pair: Pair) {
    for (pid, handle) in pair.held {
        // A participant can already have closed its handle or exited. The sole
        // RECV cannot be derived/transferred; closing it also destroys its queue.
        let _ = m4::engine().close(pid, handle);
    }
}
fn revoke(s: &State, forget: bool) {
    let mut p = private();
    if let Some(pair) = p.pair.take() {
        close(pair);
        // A live publication always reserves this final even closure value.
        if let Some(next) = p.sequence.checked_add(2) {
            publish(s, &p, None, next);
            p.sequence = next;
        }
    }
    if forget {
        p.principal = None;
    }
    p.failed = None;
    save(p);
}
/// LOCK0/-8 and every key-service end forbid automatic re-admission.
pub(in crate::m2::m3) fn locked(s: &State) {
    revoke(s, true);
}
/// Runs before engine exit/page reclamation, not merely on a later timer poll.
pub(in crate::m2::m3) fn leaving(s: &State, slot: usize) {
    if matches!(slot, INIT | COMP | AUTH_SLOT | KEY) || slot == settings::SLOT {
        revoke(s, matches!(slot, INIT | AUTH_SLOT | KEY));
        if slot == COMP {
            let mut p = private();
            p.copied = 0;
            save(p);
        }
    }
}
pub(in crate::m2::m3) fn opened(s: &State, slot: usize, key: u64) {
    if !super::super::session::issuer_slot(s, slot) {
        return;
    }
    revoke(s, true);
    let mut p = private();
    let (pid, issue) = p.issuer;
    let record = m4::engine().issued_session_record(pid, issue, key);
    if let Ok(record) = record {
        if pid == s.processes[slot].pid
            && record.state == capability_core::SESSION_ACTIVE
            && record.user != 0
            && record.key >> 32 != 0
            && s.auth.epoch() != 0
        {
            p.principal = Some(Principal {
                record,
                auth_epoch: s.auth.epoch(),
            });
            p.failed = None;
            save(p);
            poll(s);
        }
    }
}
pub(in crate::m2::m3) fn epoch(s: &State) {
    if private()
        .principal
        .is_some_and(|p| p.auth_epoch != s.auth.epoch())
    {
        locked(s);
    }
}
fn channel(e: &mut Engine, owner: u64, sender: u64) -> Result<(u64, u64), Error> {
    let root = e.create_capless_endpoint(owner)?;
    let mut receive = 0;
    let mut send = 0;
    let result = (|| {
        receive = e.derive(owner, root, RECV)?;
        send = e.bootstrap_delegate(owner, root, sender, SEND)?;
        e.close(owner, root)?;
        Ok((receive, send))
    })();
    if result.is_err() {
        if receive != 0 {
            let _ = e.close(owner, receive);
        }
        if send != 0 {
            let _ = e.close(sender, send);
        }
        let _ = e.close(owner, root);
    }
    result
}
pub(in crate::m2::m3) fn poll(s: &State) {
    let mut p = private();
    let Some(principal) = p.principal else {
        return;
    };
    let (pid, issue) = p.issuer;
    if !live(s, INIT)
        || !live(s, AUTH_SLOT)
        || s.processes[INIT].pid != pid
        || principal.auth_epoch != s.auth.epoch()
        || !sign_in::signed_in(s)
        || m4::engine().issued_session_record(pid, issue, principal.record.key)
            != Ok(principal.record)
    {
        return locked(s);
    }
    // LOCK ends KEY, which a later AUTH sign-in need not restart. Its end
    // already revoked the old principal; only opened() admits the fresh one.
    if !live(s, COMP) || !live(s, settings::SLOT) {
        return;
    }
    let comp = s.processes[COMP].pid;
    if p.copied != comp && word(s, COMP, 472) == 1 {
        p.copied = comp;
        save(p);
    }
    if p.copied != comp {
        return;
    }
    let identity = Identity {
        principal,
        comp,
        store: s.processes[settings::SLOT].pid,
    };
    if let Some(pair) = p.pair {
        if pair.identity == identity
            && pair
                .held
                .into_iter()
                .enumerate()
                .all(|(index, (owner, handle))| {
                    m4::engine()
                        .endpoint_queue_ready(owner, handle, if index < 2 { RECV } else { SEND })
                        .is_ok()
                })
        {
            return;
        }
        revoke(s, false);
        p = private();
        p.failed = Some(identity);
        save(p);
        return;
    }
    if p.failed == Some(identity) {
        return;
    }
    // Reserve room for a different even closure sequence before allocating.
    let Some(next) = p
        .sequence
        .checked_add(2)
        .filter(|n| n.checked_add(2).is_some())
    else {
        return;
    };
    let mut held = [(0, 0); 4];
    let result = (|| {
        let e = m4::engine();
        let (rx, tx) = channel(e, identity.store, identity.comp)?;
        held[0] = (identity.store, rx);
        held[2] = (identity.comp, tx);
        let (rx, tx) = channel(e, identity.comp, identity.store)?;
        held[1] = (identity.comp, rx);
        held[3] = (identity.store, tx);
        Ok::<(), Error>(())
    })();
    let pair = Pair { identity, held };
    if result.is_err() {
        close(pair);
        p.failed = Some(identity);
    } else {
        publish(s, &p, Some(pair), next);
        p.pair = Some(pair);
        p.sequence = next;
    }
    save(p);
}
