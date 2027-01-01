# TPM-CRB-TRANSPORT-1 — bounded driver core

Status: separate safe/no_std transport and codec logic in
`drivers/tpm-crb`; opt-in MMIO bootstrap fixture now in implementation per
ADR-052, both native cases now green on `4b09869`. No product kernel grant or cold
rollback anchoring. Host models are exclusively protocol/register tests.
The still mandatory B02/boot/update requirements remain open.

`native-tpm-crb` holds exclusively one fixed supervisor RW/NX/UC mapping
at VA `0x3f180000`, with typed register offsets, checked buffer bounds,
at most 128 B copies, volatile accesses and MFENCE/compiler barriers.
The single claim and quarantine are preserved for the VM lifetime.
No app gets a TPM right; the existing two real CPL3 waiting apps keep
using their original rights and full oracles. The scheduler
polls the existing transport core with real PIT ticks; one read-only
family property query and fully confirmed release are required.
`test-tpm-crb-absent` requires Unsupported/NotStarted/quarantine and zero
writes. Seven adapter boundary rejections must not cause any MMIO write.
Runner: `tools/run_tpm.py --case normal|absent`; swtpm uses exclusively
a managed own Unix socket/state, no real TPM or network connection.
The code below remains the transport contract; old open-status sentences
are not new native acceptance. Current execution: PROJECT-STATE.
Source/artifact/log binding and the preserved first failure are in
`verification/native-test-version/tpm-evidence.json`. Both VMs raw33;
absent makes zero writes, positive gives family `0x322e3000` and confirmed
Idle/relinquish. The existing full CPL3 waiting trials remain green.

## Supported interface contract

The only device model examined is QEMU 10.0.13 `tpm-crb`, locality 0,
MMIO aperture 0xFED40000..0xFED40FFF. The machine compatibility used remains
`pc-q35-8.2`; that is not QEMU version 8.2. The local managed binary reports
10.0.13 Debian 1:10.0.13+ds-0+deb13u1 and advertises `tpm-crb`. No
TPM instance with a backend has been started yet. The configuration below is an expected
model contract based on upstream source, not native discovery evidence.

CRB registers are little-endian 32-bit. ControlRequest/Status/Cancel/Start are
at 0x40/44/48/4C; commandSize/address at 0x58/5C/60, responseSize/address at
0x64/68/6C. Both hardware buffers must be the same region, which starts at 0xFED40080 and
has 1,024 to 3,968 bytes. Other addresses, external RAM/DMA buffers, other sizes,
FIFO interface, other locality or a non-selected CRB
are rejected. There is no automatic FIFO or device fallback.
InterfaceType 1, version 1 or 2, CRB support and selector 1 are required. A TPM may offer
five localities and the idle bypass; the driver uses locality 0 only and never the bypass.
Vendor/revision and transfer width flags are not treated as authority. A version, a capability
or a size that changes while the TPM is in use ends that use.

Without the locality only the interface register and the locality registers read right; a
control register reads `FFh` (PTP 1.06, table 48). The driver therefore reads the place of the
buffer, the status and START only between the grant and the return of the locality.

`Io` owns the single adapter. It provides typed read32/write32(Register),
read_buffer/write_buffer with relative offsets within the fixed hardware buffer,
and quarantine(). Every buffer action is at most 128 B. A future adapter
must itself enforce the bounds, exactly completed copies, UC/device mapping,
compiler/CPU memory ordering and volatile register/buffer accesses.
Buffer writes must be visible before START; response reads follow only after
the confirmed completion. These conditions are not yet an examined unsafe
MMIO implementation. No arbitrary physical pointers or frames
from device data are mapped.

In this QEMU model the buffer is device MMIO, not allocator/user RAM or a
virtio DMA pool. Quarantine prevents reuse or transfer of the device
authority and new writes. It does not prove IOMMU isolation on physical
hardware. A future broker remains responsible for mappings,
capability holder, revocation, deadlines and process death.

## Transport and lifetime

`Transport` is not Clone/Copy and does not release its Io during a
hardware transaction. API: acquire(now,deadline)→Ticket, poll_ready,
execute(&codec::Command,now,deadline,cancel_ticks)→Ticket, poll,
poll_raw (CreateSealed, Unseal, CreatePak and CreateEao only), cancel,
release(now,deadline)→Ticket, poll_released, detach.
Tickets are non-0, checked monotonic and must not be swapped between
operations. Wrong tickets do not change the active transaction and perform
no I/O. A completed response is returned once as its own typed
value; a broker must retain it itself when usercopy has not yet
been confirmed. No request is automatically republished.

The caller supplies real monotonic Sys3/PIT ticks, never user-chosen time or a
poll-count clock. The core has no clock of its own or hidden wait loop: every
poll is bounded, and the future broker must keep polling until the deadline at
the latest and handle loss of ownership. Deadline is absolute, greater
than now and at most 60000 ticks later; cancel_ticks lies in 1..60000. For the
current 100 Hz profile this is at most 600 s, not a standard product timeout.
EAGAIN-like polling does not renew the original deadline.
Time going backwards or overflowing blocks active polls, new commands and release. Already verified Ready/Released/Cancelling ACKs can be returned idempotently without a new clock check or I/O; they confirm exclusively that earlier state and grant no new mutation.

Acquire requests exclusively locality 0, never seize/resetEstablishment. After
confirmed locality, GO_IDLE follows if the device is not Idle, and then COMMAND_READY; only after
the request has been cleared and the device is Ready/START0 can the command buffer be written. Buffers,
locality and status are re-checked before use. Already active
work or a foreign/seized locality is not taken over.

After each response, and after a dropped one, the device goes through Idle back to Ready: a TPM
without the idle bypass takes the next command only then (PTP 1.06, 6.5.3.3 and table 41). It
would ignore a command written straight after a response, and the old response would stand for
the new one. The answer is given to the caller only when the device is Ready again, in the phase
`Finishing`, with `cancel_ticks` as its time limit. A device that answers at once costs no extra
poll. Otherwise each of the three requests can take the 200 ms of the profile (`TIMEOUT_C`), so
0.6 s for one command at most; that counts in the time of the whole operation. The driver keeps
its copy of the answer that long, also of an unsealed secret, and erases it at the end, at a
timeout and at a cancel.

GO_IDLE makes the TPM discard the buffer. It need not clear it, so the driver also writes zeros
in the Ready state: the whole buffer after an acquire and after a response of unknown length,
and otherwise the bytes that the command or the response used, which relies on a TPM that
writes no more than the response size it announces. A second COMMAND_READY ends the reception
that these zeros began. Then the exactly
encoded command is written. This prevents an old success header from being used as a
new result. The new command may be ready immediately;
a previously observed Busy1 is therefore not required. A vanished
START bit alone is insufficient: locality, non-idle status, fixed
buffer descriptors, bounded response header, stable header and the specific
response format must also be correct. Publication follows only after full validation
and actual clearing of the hardware buffer that is now available to the CPU again.

`Failure {fault,effect}` distinguishes NotStarted, Unknown and Completed.
NotStarted means exclusively that no START has been published for this command
operation; it promises no absence of locality/Ready state changes.
A returned Ready after cancellation does not resolve the earlier Unknown
transaction. Nor does is_nv_mutation=false promise absence of other TPM or
authorization state effects. Effect becomes Unknown **before** the START write: even a failed write may have
reached the device. Every uncertain error after that remains Unknown.
Completed on a TPM error code means only that a canonical TPM response
was received; it does not mean success, a storage flush or a general
no-side-effects claim. TPM_RC_INITIALIZE, for example, is explicitly
returned and not silently marked as a successful Startup.

On timeout/cancellation, CANCEL1 is written once. Only real START0,
a CANCEL0 write and observed CANCEL0 permit buffer clearing/Ready. The caller
then still receives Timeout/Cancelled with Unknown effect, never a positive
NV mutation confirmation. If the bounded completion/clear ACK is missing,
permanent quarantine follows. No detach, regrant, replay or fabricated
reset confirmation. Quarantine clears the buffer once, before I/O is blocked, but
only when START, CANCEL and Idle all read 0 on an unchanged device in the
transport's own locality, and then asks for Idle; otherwise, and after a failed access or a clock that
went back, it writes nothing. There is deliberately no reset() API. The same applies on
unexpected device reset, changed descriptors, corrupt response or
partial START I/O. Drop calls the quarantine hook once unless never
used or fully released; it performs no hidden device reset.
The adapter must preserve that block in the broker even after its own Drop.

Release requires Ready/START0, requests GO_IDLE and waits for the
cleared request plus Idle1. Only then localityRelinquish and the confirmation
that Assigned and Granted are off. Only after that can detach return the
adapter. Without ACK there is no implicit release.

## TPM2 codecs, authorization and data

The separate codec encodes only Startup(Clear/State), SelfTest(full),
GetCapability(TPM_PROPERTIES, at most 16), NV_ReadPublic, NV_DefineSpace for
one 8 B counter, NV_Read of exactly those 8 B, NV_Increment and GetRandom of 1 to 32
bytes. No Clear, UndefineSpace, hierarchy change, general raw command interface, new
crypto primitive or silent provisioning password.

GetRandom serves the entropy broker and the loader on a machine without virtio-rng
([ADR-ENTROPY-SOURCES-20261230](../decisions/ADR-ENTROPY-SOURCES-20261230.md)). Its answer
crosses the bus in the clear and may be shorter than asked. It is never the only source of
a secret, it reaches a caller only through its own decoder, and both buffers are erased.

Commands are at most `MAX_COMMAND` = 512 B, responses at most `MAX_RESPONSE` = 1024 B (raised from 128 B/512 B for O2 sealing, B #564 c7581921528). Tag, big-endian length,
command code, count, order, fixed nvIndex, name algorithm, counter type,
authPolicy length and datasize are checked. Every command encoder
checks input/output space before output mutation. The command value borrows
only the written caller buffer. The caller protects/clears its own RAM;
the transport core keeps no second RAM copy of the password command.

NV authorization is an explicitly caller-supplied TPM_RS_PW borrow
(max 32 B, no Default/Debug). An empty value is only possible through an
explicitly empty caller value, never a hidden fallback. The host tests
use visible synthetic values and perform no NV write on a
TPM. The current codec profile is not a worked-out production auth policy.
PW sessions offer no encryption of the command buffer or cryptographic
response HMAC. The TPM/MMIO chain remains trusted; the ordinary app must not get any
right to it. For counters, AUTHWRITE/AUTHREAD, counter type and
SHA256 name algorithm apply; dictionary attack protection is not disabled.
Only the dynamic WRITTEN bit is additionally accepted.

A password response requires empty nonce/HMAC and continueSession 1, not 0.
Properties are bounded and strictly ascending; foreign capabilities or
non-canonical more/count fields fail. NV_ReadPublic returns an **opaque**
structurally fitting name: the codec does not compute or authenticate the
SHA256 digest and thereby proves no lineage. That belongs later to the
reviewed key/provisioning service outside the kernel. Error responses have
exactly the fitting 10 B header; no partial data is accepted.

### REL-05 policy-session, NV and PCR codecs (B03 step S3)

For REL-05 (`docs/implementation/B03-REL05-TRIAL-BOOT-TPM.md`, section 13,
step S3) the codec additionally encodes: `StartAuthSession` for a policy
session only (tpmKey and bind `TPM_RH_NULL`, i.e. unsalted and unbound, empty
salt, symmetric `TPM_ALG_NULL`, authHash SHA-256, caller nonce 16–32 B);
`PolicyPCR` with an empty `pcrDigest` over one SHA-256 PCR 0–23;
`PolicyCommandCode`; owner-authorized `NV_DefineSpace` with an explicit
public area (ordinary 1–64 B or counter 8 B, nameAlg SHA-256, empty index
authValue, `authPolicy` empty or 32 B); `NV_Write` of 1–64 B with
`authHandle` = the index and either a password or a policy session;
`NV_Increment` with the same two authorization forms (a policy session for a
POLICYWRITE counter such as `GEN`; the counter attributes are not widened);
`FlushContext` of a policy session; password `NV_Read` of 1–64 B; `PCR_Read` and `PCR_Extend` of one SHA-256 PCR; and
`NV_ReadPublic` decoded into attributes (with type), size and `authPolicy`.
Maximum command sizes are 59, 26, 18, 109, 99, 67, 20, 97, 14, 63 (password
`NV_Increment`), 31 (policy `NV_Increment`) and 14 B (`FlushContext`). The
largest combination (a 32 B password with 64 B of NV data, 131 B) fits since
`MAX_COMMAND` became 512 B; a command larger than the caller's buffer is
refused before any output byte changes.

After owner proof the HAUTH loader checks the lockout authorization flag.
Only a clear flag permits a dictionary attack policy write using the current
empty lockout authorization. The loader verifies the pinned values before
setting the new lockout secret. A power cut after policy verification leaves
the next boot able to finish the binding without rewriting the policy.

An existing lockout authorization permits read-only policy verification.
Drift stops the boot with `DA_UNVERIFIED` before any lockout attempt.
This also applies to interrupted older enrollments that already set the
secret without pinning the policy. Recovery of those states requires
separate proof of lockout authority.

For the cold-freshness anchor and M1-HAUTH
(`docs/implementation/COLD-FRESHNESS-ANCHOR.md`, TEST profile only) the codec
additionally encodes: `NV_DefineSpace` of an extend index (exactly 32 B);
`NV_Extend` of one 32 B digest with `authHandle` = the index (password);
owner-authorized `NV_UndefineSpace`; `HierarchyChangeAuth` for the owner and
lockout hierarchies only (endorsement and platform are not encodable);
owner-authorised `NV_Write` of 1–64 B at offset 0 (`authHandle` =
`TPM_RH_OWNER`, `Request::NvWriteOwner`, for the OWNERWRITE `HAUTH`); and the
policy-session read of the 64 B `HAUTH` secret (`Request::NvReadSecret`).
Maximum sizes are 97, 63, 93, 131 and 35 B (a 32 B ownerAuth with 64 B of
data). `DictionaryAttackParameters` (`authHandle` = `TPM_RH_LOCKOUT`,
password session; 71 B with a 32 B lockoutAuth) lets the HAUTH loader pin
maxTries 32, recoveryTime 600 s and lockoutRecovery 86400 s (B, #564 ADR
item 7; `docs/verification/o2-loader-da-20261210/`); it carries the lockout
secret in clear like the commands below. `HierarchyChangeAuth`, `NV_UndefineSpace`, the owner
`NV_Write` and the `HAUTH` read carry the hierarchy secret in clear in the
command or response buffer; the caller wipes those buffers and never formats
them. A policy-session `NV_Read` exists only as that secret read: its
response decodes only through `Command::decode_secret` into a caller-owned
64 B buffer that is written after every check has passed; `Command::decode`
returns `Error::Input` for it, and `Transport::execute` refuses it before any
register or buffer access, because the kernel maps the CRB buffer.
Golden bytes are the commands swtpm 0.10.1 accepted
(`docs/verification/b03-rel05-hauth-probe-20261125/`,
`docs/verification/b03-rel05-squat-probe-20261125/`). No `TPM2_Clear`,
`ClearControl` or platform-hierarchy command is encoded.

A policy session is sent with an empty nonce, empty HMAC and
continueSession clear, so the TPM flushes it after one successful use; after
a failed command (for example `TPM_RC_POLICY_FAIL`) it stays loaded and the
caller flushes it with `FlushContext`. The TPM sizes nonceTPM to the caller's
initial nonce (TPM 2.0 Part 1, 16.6.3.2), so the `StartAuthSession` reply must
carry a nonceTPM of exactly the requested 16–32 B, and the handle records that
size. Every policy-authorized response must then carry a nonceTPM of that size,
attributes 0 and an empty HMAC (2 + n + 3 B). Golden fixtures for a 16 B session
(`StartAuthSession`, policy `NV_Write`, policy `NV_Increment`, `FlushContext`)
are the swtpm bytes in
`docs/verification/b03-rel05-probe-20261125/transcript-u1u7.txt`. `PCR_Read` refuses an empty or different selection, which is
how an unallocated SHA-256 bank appears. `NV_ReadPublic` still returns the
name unverified; REL-05 callers compare the decoded fields with
`update_core::trial_tpm::NvSpec::matches`. `Command::decode` exposes the same
response validation for a transport other than CRB (the loader's firmware
TCG2 path, S6). Host tests in `drivers/tpm-crb/tests/codec.rs` check golden
bytes, every size bound, truncated and malformed responses, and that the
`NV_DefineSpace` public area equals `NvSpec::encode_public` for all REL-05
and anchor indices. This is host evidence only; swtpm acceptance is S5.

### O2 sealing codecs (B decision #564 c7581921528)

For the O2 sealed key the codec additionally encodes: a trial policy session
(`StartTrialSession`, TPM_SE_TRIAL) and `PolicyGetDigest`, so the two branch
digests and their `PolicyOR` are computed by the TPM, not by project crypto;
`PolicyPCR` over a SHA-256 PCR set with an optional expected `pcrDigest`
(`PolicyPcrSet`, O2 uses PCRs 7 and 13); `PolicyAuthValue`; `PolicyPassword`;
`PolicyOR` of 2..=8 digests; owner-authorised `CreatePrimary` of the TCG ECC
P-256 storage primary (`CreateSrk`; the returned public area must match the
template, a transient handle and the name are returned); `Create` of the
sealed keyedHash object with attributes fixedTPM | fixedParent |
adminWithPolicy, userWithAuth and noDA clear, a 32 B authValue and 1..=64 B
of data (`CreateSealed`); `Load` of the stored private (1..=256 B) and public
(78 B) areas, whose header is checked before submission (`LoadSealed`);
`Unseal` with a policy session (`Unseal`); and `FlushContext` of a transient
object (`FlushObject`). `CreateSrk` is 131 B plus the ownerAuth,
`CreateSealed` 119 B plus the data, `LoadSealed` 109 B plus the private area.

`Unseal` sends the authValue in clear in the authorization HMAC field, which
the TPM accepts after `PolicyPassword`; this needs no HMAC in the caller and
is labelled TEST/vTPM only, because on hardware it would put the authValue
on the bus. A hardware path needs parameter encryption, which the salted
session below does not offer.
The `Create` and `Unseal` responses decode only through
`Command::decode_create` and `Command::decode_unsealed` into caller-owned
buffers, written only after every check; `Command::decode` refuses both.
The CRB transport completes them only through
`Transport::poll_raw(ticket, now, &mut [u8; MAX_RESPONSE])`, and `poll`
rejects them (and `poll_raw` every other command) with `Fault::State` before
any access. `poll_raw` applies every check of the two decoders: a malformed
response quarantines, a TPM error returns `Fault::Tpm` with the device
buffer wiped, and only a checked response is copied into the caller buffer
(the rest zeroed) after the device buffer is wiped; the internal copy is
then wiped, also on quarantine. The caller decodes with the same `Command`
and wipes its buffers. The HAUTH secret read stays refused at `execute`.
`refusal` classifies
`Error::Tpm` codes as `AuthFail`, `Lockout`, `Integrity`, `PolicyFail` or
`Other`; a policy that matches neither `PolicyOR` branch fails at `PolicyOR`
with TPM_RC_VALUE, not at Unseal. The creation ticket digest is 1..=64 B
(libtpms uses SHA-512). Host tests in `drivers/tpm-crb/tests/o2.rs`; the
swtpm round trip `drivers/tpm-crb/examples/o2_swtpm.rs` and its transcript
are in `docs/verification/o2-vtpm-codec-20261210/` (TEST evidence only).

### O2 operations (`src/o2.rs`)

`o2::Exchange` composes the typed operations of
[ADR-O2-RECOVERY-20261210](../decisions/ADR-O2-RECOVERY-20261210.md) item 7:
PCR read, create PAK, create EAO, define, advance and read the epoch, seal,
approve, unseal, mark, renew, check, read the lockout interval, and four for security keys. The caller supplies only the data of an operation. Command
codes, order, handles, templates and the PCR selection are fixed. The epoch
indices are `0x0100_B320` to `0x0100_B327`, one for each account. The last byte of
a `DefineEpoch`, `EpochAdvance`, `EpochRead`, `Approve`, `Unseal`, `Mark`, `Renew`, `Check`, `Share` or `Change` request is the number of
the index, 0 to 7, and in a `Replace` request the last byte before the new authValue; any other value is refused before the first command. An exchange ends with no object or session of its own
left in the TPM, also after a refusal, and wipes its buffers when dropped. After
a protocol error or `abort` it has no reply and yields only the flush commands
for what is loaded, which the caller still sends. A command that cannot be
encoded is an error from `command`: the caller then calls `abort`. The
caller's command and response buffers hold authValues and `U` in clear; the
caller erases them.

The PAK signs only a digest that the exchange computes itself, in software, so no
operation takes a digest:

- `Approve` takes the generation of the blob and signs three approvals in one reply,
  for PCR 13 = `P_CLOSED`, `P_OPEN` and `P_SEALED` (the constants `PHASES`). The
  exchange reads PCR 7, PCR 13 and the counter and name of the epoch index in the same
  program. Unless PCR 13 is `P_CLOSED`, it ends before it loads the PAK.
- `Mark` takes the account, the sequence number and the TSS digest, and signs the
  statement of the mark with the counter that the exchange read.
- `Renew` is for a new password in a recovery start. Unless PCR 13 is `P_RECOVERY`, it ends
  before it loads the PAK. It takes the generation, what `Mark` takes, and the stored
  signatures of the approval for `P_CLOSED` and of the mark. The PAK first signs a fixed
  digest that is neither an approval nor a mark, and the exchange drops that signature: it
  proves that the authValue of the caller belongs to the loaded PAK. Then the TPM verifies
  both stored signatures over digests that the exchange computes from PCR 7, the index name
  and the counter of now. Only after that the PAK signs the three approvals and the mark for
  the next generation and the next value of the counter. Any refusal ends the program
  before something is signed that can be stored. The verification tickets stay in the exchange.
  In a keyed exchange both verifications run in the session, so that nobody on the bus can
  answer for the TPM that a signature is right.

- `Check` looks at a renewed or changed set before it is stored, only at `P_RECOVERY` or `P_CLOSED`. The TPM
  loads its sealed object and verifies its three approvals, over digests that the exchange
  computes for the given generation and the next value of the counter. It signs and opens
  nothing. Success is no proof of origin: a foreign set with a PAK and approvals of its own passes
  too. It means something only right after `Renew` or `Change`, which prove the PAK. It checks neither the
  mark nor what the disk holds afterwards.

- `Reapprove` is `Renew` for a start whose PCR 7 is not the one of the stored approval, after
  a firmware update. The request has the fields of `Change` and that stored PCR 7. In its byte
  the password object keeps its generation or takes the next one, and a share stays or is absent.
  A new share, and in a password exchange any share, is refused before the first command. The
  reply is that of `Change`. The verification uses the stored PCR 7 and the new signatures the one of now.
  The exchange ends before it loads the PAK unless the PCR 7 of now is the one given to
  `Exchange::checked`, which is for the kernel and for a value that the loader checked. No
  loader makes that check yet.

- `Adopt` signs the mark and the approvals of an account that gets new keys in another TPM, only
  at `P_RECOVERY`, for the given generation and the next value of the counter. Nothing stored
  says that the caller may have this, so two things from the kernel do: the PCR 7 that the loader
  checked (`Exchange::checked`), and the Name of the PAK that `CreatePak` returned with the
  number that `DefineEpoch` took (`Exchange::made`), both in this same start. Without them, or
  for another PAK or number, the exchange ends before it loads the PAK. The Name of the PAK is
  computed from the request, not taken from the TPM. So it approves no older set. The kernel
  keeps one such pair in memory (`o2::Witness`) and forgets it at its first use, also when that
  fails, at the next `CreatePak`, at a lock and when the sign-in service ends. In a keyed
  exchange the kernel cannot prove the answer to `CreatePak`; only the sign-in service can. So
  the kernel keeps the pair only from an exchange that ended well, and drops it when the service
  reports an answer that it does not trust.

- `MakeRoom` and `Prove` are for the kernel alone (ADR-TPM-RECOVERY-PROOF-20270101, items 2 and 6).
  The service only asks for them: the request and the reply are empty, and the exchange has no
  session and no question. Both end before the first command without the PCR 7 that the loader checked.
  - `MakeRoom` reads the Name and the content of `FLOOR` and of the policy record. When both are
    there, written, with the exact Name and valid content, it removes nothing and succeeds. When the TPM
    says that one is not there, or answers with another public area or other content, it removes the
    eight epoch indices. An error or a malformed answer ends it where it is: before the first removal
    with nothing removed, and later the next start does the rest. So does a record whose Name has a hash
    other than SHA-1 or SHA-2 with 256, 384 or 512 bits: then only clearing the TPM helps. It is refused after
    a `Prove` in the same start, because that names one of the counters. This is the second of
    the two places that remove an index of an account.
  - `Prove` makes the index `0x0100_B307` again and writes the proof in one command, and reads
    its Name and content back. The kernel gives the whole content, and the account in it is
    the one of the last `Adopt`, `Renew` or `Reapprove` that ended well, followed by a `Check` of the
    same set that ended well too, both collected by the service. One start proves one account.
    After `Renew` and `Reapprove` the TPM verified the stored approval of that account. After `Adopt` the
    kernel knows only that its keys are of this start: that the recovery key opened it is the word of
    the sign-in service, which alone holds that key. The same holds for the consent before `MakeRoom`.
  - The answers are not authenticated. Whoever can change them on the bus can also remove the
    indices, because the owner password is empty. So the loader trusts neither: it reads everything
    in a proven session of its own.

- `Exchange::only_new` is for every `DefineEpoch` of a recovery start: the exchange then removes
  no index. In a keyed exchange it ends when the audited answer says that the index is there;
  in a password exchange the TPM refuses the definition.

- `Interval` reads `TPM_PT_LOCKOUT_INTERVAL`: the seconds after which a TPM that is locked
  out takes one attempt again. It has no session, also in a keyed exchange, and nobody signs
  the answer. So it is only for the text of a screen, never for a decision. Zero means that
  the TPM counts no failures, not that there is no wait.

- `SealShare`, `Share`, `Change` and `Replace` are for security keys
  (ADR-SECURITY-KEY-RECORDS-20270101). No profile of the kernel offers them yet: without the
  feature `security-key` of this crate no number of a caller names one. They exist only as an
  exchange that the principal authorizes, so the share never crosses the interface in clear.
  - `SealShare` makes the share: as `Seal`, with an empty authValue and `noDA`. Only its policy
    opens it, which ends with `PolicyAuthorize`.
  - `Share` is `Unseal` of it, without `PolicyAuthValue`. It succeeds in every approved start
    and says nothing about a person. The kernel writes the fixed part of the policyRef.
  - `Change` is `Renew` for an ordinary start and for both objects. One byte says whether
    the password object gets the next generation and whether the share is absent, new or kept. The
    TPM verifies the stored approval and mark first, and that of a share that is kept. It
    signs the mark and the approvals of both objects for the next counter, so no change leaves one of
    them behind.
  - `Replace` is `Change` for a new `U`: a new PAK signs the next set. The old PAK proves itself
    and the TPM verifies what it signed, exactly as in `Change`. Then the old PAK leaves the TPM and
    the new one is loaded. The password object and the share are always new. Without the Name of a
    PAK that `CreatePak` returned in the same start (`Exchange::made`), or for another PAK, the
    exchange ends before it loads one.

The kernel offers `Renew` and `Check` only in the recovery environment, and there no other
operation than `Pcrs`, `EpochRead` and `Seal`. With the record `boot_protocol::recovery_start`
of the loader, which says that it checked the PCR 7 of this start, the environment also has `Reapprove`,
`Adopt` and the operations that make keys, and on a TPM without a complete registration `MakeRoom`
and `Prove` (`kernel_core::auth_tpm::in_recovery`). No loader writes that record yet.

With its feature `security-key`, which no product, installer or trial profile has, the kernel
also lets the sign-in service change an account that exists:

- `CreatePak`, `Seal`, `SealShare`, `Check`, `Change` and `Replace` need no enrolment right, also
  after a sign-in, once the kernel itself read `P_CLOSED` from PCR 13. In a trial start, in any
  other start and before that reading they are refused, or keep the rule of the enrolment right.
  What the first four make has no approval, and the last two sign only after the TPM verified
  what is stored.
- `CreateEao`, `DefineEpoch`, `Approve` and `Mark` get nothing from this. They keep the
  enrolment right, which ends at the first `Unseal` or `Share`.
- The kernel keeps the Name of one PAK, from a `CreatePak` that ended well and in time. It
  gives that Name to one `Replace`, also when that fails, and forgets it at the next `CreatePak`. After a lock
  or for another sign-in process it counts no longer. The sign-in service builds the request from the
  answer that it verified, so a false answer on the interface makes the Names differ.

The caller cannot name a value of PCR 13, an index name or a bound, and a PCR 7 only in
`Reapprove`, where nothing new is signed for it. An approval
for a later PCR 7 has no operation yet, and one for a later epoch in an ordinary start only `Change` and `Replace`. The exchange does not check that
the generation is that of a stored blob. In an exchange authorized by the principal, the
principal must compute the digest of each `Sign` itself and compare it before it
authorizes it. For `Renew`, `Reapprove`, `Change` and `Replace` it also compares the digest and the signature in both
`VerifySignature` commands with the stored records, and authorizes the first `Sign` after
them only when the HMAC of both answers is right. Nothing does this yet: the change that
adds the system call has to.

An object or session that nothing can flush would stay loaded until a TPM reset,
and three of them end the service. The caller therefore gives the TPM up when a
command gets no answer while `loading` holds, and when `leaked` holds: after an
unusable answer to such a command or to a flush, or a flush that the TPM refuses
for good with a code that is not about the handle. A refused flush does not
change the result of a finished program. `discard` wipes request and reply at
once, also while a command is under way, and keeps only the handles.

`DefineEpoch` first removes an index that an interrupted enrolment left. It
removes the index of a complete enrolment as well, so the caller must choose a
number that no stored set names. `enrol` in `services/auth` takes the lowest free
one from the list of its caller, which must hold the index of every stored set.
The kernel does not know the sets and cannot check this. The
condition C6 of the ADR excludes `NV_UndefineSpace`, so a product that enrols
needs an amendment of that condition first.
`services/auth/examples/sign_in_swtpm.rs` runs enrolment and unlock on it
against a disposable swtpm (TEST evidence, no hosted job yet).

Syscall `0x94 AUTH_TPM(op, pointer, length, question, phase, 0)` runs one operation
for the kernel-pinned AUTH process, in profiles with `native-auth-tpm`;
`native-window-session-net` has none. Every operation is an exchange authorized by AUTH (below);
there is no way without the session. Phase 0 submits the part of the request that is no secret
(`Op::keyed_request`). Phase 1 looks: 1624 bytes (`o2::Look`) with the number of the open
question, the enrolled Name of the endorsement key, the answers of the TPM and the command to
sign. Without a command this is the end of the operation, which is delivered once; a question
can be looked at again. Phase 2 answers the question with that number. An answer of a wrong
length, also an empty one, ends the operation, and its end must still be looked at before the
next one. `question` is 0 in the other phases. The result is 0, the positive
response code of a TPM that refused, or a negative kernel error: -1 no such
operation, phase, argument or open question with that number, or a request that no TPM can take, -3 a buffer that
the caller may not use, -4 nothing
to collect or to answer, -5 not AUTH or no enrolment right, -7 busy, -8 not finished, -9 TPM
unavailable, 10 s over (the operation can have taken effect) or an update trial
that goes first, -11 length, -12 this computer started without a TPM (nothing was
sent), -13 the enrolment right ended with a sign-in in this start (nothing was sent). The end of the AUTH process
or a LOCK discards the operation. The kernel wipes its own copy of the request and
the reply at once. The bytes of a command that is under way stay in the shared
buffer until the TPM has answered or the command is cancelled. After a hang they
stay there, and a TPM that finishes later can still add its answer, for Unseal
the secret in encrypted form. Nothing in this session wipes that; the driver clears the
buffer before its first command after the next start. That command can still take
effect in the TPM; its reply opens nothing. The kernel looks at the TPM once per
tick until its objects are flushed. The kernel grants the enrolment right
(`CreatePak`, `CreateEao`, `DefineEpoch`, `Seal`, `Approve`, `Mark`, `SealShare`) at launch, and does so only in
the profiles with `native-sign-in` and in the TEST profile `test-window-session-auth-tpm`. The
right ends for the rest of the start at the first `Unseal` or `Share` that the TPM does not refuse, also when it
was discarded or too late and the answer is unknown; an AUTH that starts again does not get it back. The 12 cases
of the latter run on GitHub in
`b03-product-boot`, against a disposable swtpm.

`enrol` does not try the new set. The caller unlocks once with it before it
reports the account as created.

Only the approval that the TPM verified during the unseal moves the epoch
counter. `unlock` takes the approval with the highest bound whose policy digest
fits the running state, so a record with an altered or added approval can make
an unlock fail, as any altered record can, but cannot open the account, move
the counter or use up an attempt: the TPM refuses its signature.

`native-window-session-product` has `native-auth-tpm`, for a virtual TPM only: its kernel
stops without a hypervisor (`WINDOW:FAIL:NOT_A_VIRTUAL_MACHINE`). Before it supports a real computer it needs the following:

- **Condition C2.** The operations have no `MARK_VERIFY`.
- **Condition C7.** The kernel pins the AUTH slot only. There is no recovery
  principal that is the one holder, with the enrolment right, in a boot that the
  loader marked with `P_RECOVERY`. AUTH now has that right at every start until
  the first sign-in, not only in the first setup of a device.
- **Amendment of condition C6** for `NV_UndefineSpace` (above).
- **Time limits.** The kernel gives every command outside AUTH, every cancel and every request or
  release of the locality 2.1 s (`orderly::COMMAND`). The PC Client Platform TPM Profile
  1.06 (TCG) lets a TPM take 750 ms for `PCR_Extend` and `GetCapability`, 2,000 ms for
  `GetRandom` and `HierarchyChangeAuth` (table 22; `NV_Read` too, but only before the OS starts), and 2,000 ms to end a
  cancelled command (table 23, `TIMEOUT_B`). It gives no time for `Create`, `Load`,
  `Unseal`, `NV_Write` and `Shutdown`: 2.1 s is a choice there. An operation of AUTH has
  10 s for all its commands together, which the profile does not cover either. A TPM that
  does not end a cancelled command is given up until a restart; when AUTH loses the TPM
  before an update trial has decided, a healthy update ends as unconfirmed. No physical
  TPM was measured. `TPMCRB:TIMEOUT:` reports each limit that passed with the decimal
  number of the command (`TPM_CC`), or 0 for the locality.
- **Suspend** only while no operation is active, with the steps of "Orderly
  stop" below. No profile has both a TPM and suspend yet.

This command only checks that `native-auth-tpm` compiles with the network product
without a sign-in, including the rule that the update trial goes before AUTH:

```sh
for name in $(grep -rhoE 'env!\("NOS_[A-Z0-9_]+_ELF"\)' kernel/src | cut -d'"' -f2 | sort -u); do
  export "$name=/dev/null"
done
cargo +1.101.0 check --locked --release -p os-kernel --target x86_64-unknown-none \
  --features native-window-session-net,native-auth-tpm
```

Three more limits must be resolved before a release uses these operations:

- **Room for more accounts.** Each account has its own epoch index, but the
  record store holds the sets of one account. The service loop, which does not
  exist yet, must refuse a second account until that store has room for it, and
  every enrolment while a stored side cannot be read. The core in
  `services/auth` does neither. The lockout counter of the TPM stays common to all
  accounts: wrong secrets for one account delay the others too.
- **Empty owner password.** `CreateSrk`, define and undefine use it. After the
  M1-HAUTH provisioning, which only TEST loaders contain, both enrolment and
  unlock are refused with `0x9a2`. Unlock then needs a persistent storage root
  key that the loader creates before it sets the owner password.
- **Lockout limits.** These operations neither set nor check them, so without the
  M1-HAUTH provisioning they are the TPM's defaults. With an empty lockout
  authorization, anyone who can send raw TPM commands can reset the failure
  count. Provisioning must set that authorization (open).

### Exchange authorized by the principal (`Exchange::keyed`)

The same operations, `Interval` without a session, but the kernel holds no authValue and no `U`. The
principal computes them with `crates/tpm-session`; the kernel keeps the fixed
program, templates and handles. AUTH does this for every operation of syscall 0x94
(`services/auth/src/keyed.rs`), so no authValue and no `U` crosses the TPM interface in
clear, and AUTH uses no value that the enrolled TPM did not sign, except `Interval`, for a
text. One answer it does not
see: that `Check` could load the sealed object. Its bytes come from a checked `Create`. The kernel's own
reading of PCR 13 has no session: whoever changes it can stop a sign-in or have the wrong
list of operations offered, and the policies in the TPM still decide.

On a computer without a virtual random device the random numbers of the TPM cross the same
connection in clear. Against somebody who listens there only those of the processor count,
which are always joined with them (ADR-ENTROPY-SOURCES-20261230).

The trust in this TPM rests on that Name, which the loader takes from the firmware variable
`REGISTERED` (boot services only). Whoever can rewrite it, through a fault in the firmware or
with a programmer on the flash chip, can name another TPM, and AUTH then gives that one the
values made from the password. The session protects the connection, not that variable.

The loader hands the Name of the endorsement key that it proved, or enrolled, to the kernel
in the BootInfo record `boot_protocol::endorsement`. The kernel gives it to AUTH with every
question. Without one every operation ends as unavailable (`TPMCRB:SIGN_IN:NO_KEY`). The
loader of `test-window-session-auth-tpm` enrols nothing and names the key that the TPM has.

AUTH draws the ephemeral secret and the first nonce before it submits the operation: on a
computer without a virtual random device the generator of the kernel needs the same TPM.

The kernel first creates the endorsement key, or reads the stored RSA key at one of its two places
(ADR-B03-TPM-IDENTITY-20261222, second amendment), and starts one session that is salted to it: a
policy session for `Unseal` and an HMAC session for the others (Part 1, 19.6.8 and 19.6.13; Part 3, 11.1). While `waiting` holds, `command`
gives an error and the caller shows `question` to the principal:

- the number of the question, unique over all exchanges since the start. It is no
  secret and proves nothing about who answers;
- the complete answers since the last question that the principal needs, one after the
  other: those of `CreatePrimary`, or for a stored RSA key `ReadPublic`, of the endorsement
  key, `StartAuthSession`, the
  `NV_ReadPublic` of the epoch index and each command that the principal authorized. The
  others, such as a flush or a load, are left out;
- the next command, with zeros in the nonce, the HMAC and an encrypted parameter.

`answer` takes that number and exactly `answer_len` bytes. An answer to any other
question than the open one is refused and changes nothing, so a late answer cannot
reach or stop a newer exchange. For `StartAuthSession` these are the
ephemeral point x and y, 48 bytes each, and the nonce, 128 bytes together. For an RSA key they are
the 256 bytes of the ciphertext and the nonce, 288 together. For any other command they are
the nonce, the HMAC and the parameter that the principal encrypted. Another
length aborts the exchange; then only flushes are left. `discard` at a question
aborts too, because no command is under way. A command that the TPM did not start (`TPM_RC_RETRY`) is sent again with
the same bytes and without another question.

Duties of the principal:

- compare the Name of the endorsement key with the enrolled one, or the salt goes
  to whoever answered;
- check the HMAC of each answer before it uses anything from it, and take the
  Name of each parent from a checked answer. The response HMAC does not cover a
  handle: a swapped handle makes the next command fail, because its cpHash holds
  the Name (Part 1, 16 and 18.7);
- use a nonce once, also after an error, and an ephemeral secret and its salt for
  one session. `tpm-session` takes both by value and refuses to sign a command
  whose attributes do not say what happened to its secret;
- compare the Name of the epoch index in a checked answer or an accepted command
  with the expected Name. `EpochName` is an answer without an HMAC;
- after `EpochAdvance`, read the epoch with `EpochRead`. The increment itself runs in a
  policy session without an HMAC, so its answer proves nothing. Whoever holds back
  the increment can still deliver it later: a read that shows the old value means
  "not counted yet" and never "will not be counted".

A changed or invented answer can stop an operation; it cannot make a principal
that follows these duties accept a wrong value. The one exception is `Interval`: it has
no question and no session, and its answer is only a text for the screen.

Duties of the kernel:

- take an answer only from the process that owns the exchange, and check that
  before the number;
- keep the TPM step busy while a question waits: no other operation and no
  `TPM2_Shutdown(CLEAR)` goes in between;
- when it has to stop while a question waits, call `abort` at once, send the
  flushes and count the operation as not ended. That holds back no `CLEAR`: the question
  of `Unseal` comes before the only command that can cost an attempt;
- keep the end of a stopped operation until AUTH has collected it.

The time that AUTH needs counts in the 10 s of the operation.

### Orderly stop (`src/orderly.rs`)

A TPM may count a stop without `TPM2_Shutdown` as a failed authorization, always
or only when a key with dictionary attack protection was used since the start
(TPM 2.0 Part 1, 19.8.6). libtpms does the second. An unlock uses such a key, so
without the command a few power cuts after a sign-in lock the right password out
(issue 1675). The codec has `Shutdown` with `CLEAR` and `STATE` (Part 3, 9.4).

**Rest.** The kernel sends `CLEAR` when no operation is under way, none waits,
no update trial is decided and the last command is 200 ms old. The 200 ms are
meant to let the operations of one unlock share one command; a longer gap between
two of them costs one more. Every other command makes the state not orderly again,
so each use ends in a new `CLEAR`, except after a wrong secret; the first one of a
boot covers the loader. `TPMCRB:CLEAR` reports it. A power cut during a use or in
those 200 ms still counts as one failed attempt. On a TPM that counts always, so
does one during the start, until the first `CLEAR`.

**Wrong secret.** After a wrong secret the kernel sends no `CLEAR`, neither at rest
nor at a power-off, a restart or the reset of an unhealthy update trial, until an
`Unseal` succeeds. The reason was found in the source, not seen on a device: while
libtpms (0.10.2, `SessionProcess.c`, `IncrementLockout`) cannot write its
non-volatile memory, it keeps a failed attempt in RAM, and `TPM2_Shutdown` does not
write it. After `CLEAR` a restart would forget the guess; without it the restart
itself counts. A wrong secret is `TPM_RC_AUTH_FAIL`, and also an `Unseal` that was
cancelled or got no usable answer in time, because the TPM may have counted it.
Only `Unseal` uses a key that counts attempts, and libtpms writes a waiting count
before it checks such a key; a success of another command proves nothing. The cost:
a power-off, restart or power cut takes one extra attempt of the 32 when no `Unseal`
has succeeded since a wrong secret, or since an `Unseal` that was cancelled or got no
usable answer. A timeout of any other operation costs nothing extra.

**Wear.** Each `CLEAR` writes non-volatile memory, and AUTH decides how often the TPM
is used: without a limit a compromised AUTH could cause about five of them in a
second. After 16 in one start, refused ones included, the rest is 60 s instead of
200 ms, so a power cut within 60 s of a use then counts. A power-off or restart
does not wait for that rest.

**Refusal.** An error code or a timeout of this command does not cost AUTH the
TPM: the kernel tries again after 1 s, three times in all, and then waits for the
next use or the stop. `TPMCRB:CLEAR_REFUSED` reports it. A TPM that does not cancel it either is given up, like for any other
command.

**Power-off and restart.** After the apps have stopped the session waits for that
`CLEAR`, without the 200 ms, and for the release of the locality. It ends in the
same tick, so nothing uses the TPM after it. It waits 3 s at most and then goes on. `TPMCRB:STOP:` reports
`ORDERLY`, `LATE`, `WITHHELD`, `ABSENT` or `UNAVAILABLE`. The last two wait for
nothing. `WITHHELD` (after a wrong secret) does not wait for a `CLEAR`, but does wait,
within the same 3 s, for a running command or write and for the locality. A TPM that
needs its full 2 s for a running command and then for `CLEAR` ends in `LATE`.

**A fatal error, a panic and the automatic reset** never touch the TPM. They are
orderly when the TPM was at rest, and otherwise count like a power cut.

**Update trial.** Its commands go first and are followed by the usual `CLEAR`. An
unhealthy trial ends in a reset, so it sends `CLEAR` itself, after `SEAL`. A
failure of that command changes neither the verdict nor the reset.

**Suspend** is not built. It needs `STATE` instead of `CLEAR` as the last command
with no `CLEAR` after it, a wait like that of the power-off, and after the resume
a new request of the locality and a state that is not orderly. The firmware sends
`Startup(STATE)`; EDK II falls back to `Startup(CLEAR)` when the TPM refuses, SeaBIOS
does not. Without `STATE` before the suspend the TPM refuses `Startup(STATE)`.

**Test programs.** swtpm 0.10.1 sends `Shutdown` itself before a reset, which hid
this defect. `tools/run_tpm.py` and `sign_in_swtpm` pass `disable-auto-shutdown`
when `--print-capabilities` lists it; swtpm gained both in 0.8.0, so an older one
hides nothing. `tools/tpm_seed.py` sends the command itself,
because its stop is not that of a guest. `tools/run_window_session.py --auth-tpm`
cuts the power of a signed-in session at rest in four boots; the TPM allows eight
failed attempts, so its count is exact. The last boot enters a wrong secret, the right one, rests, enters a
wrong one and powers off: the TPM has counted three attempts, the last for the
power-off. The TEST fixtures with `native-tpm-crb`
send none: they give the TPM back after one query and use no such key.

### Measurement of one TPM (`native-tpm-measure`)

Step 3 of [ADR-TRIAL-INSTALLATION](../decisions/ADR-TRIAL-INSTALLATION-20261231.md), as a kernel of its
own without a disk, USB, a process or an installer. The setting `BARYON_TRIAL_EK_NAME` names the
endorsement key of the one computer; `tools/run_tpm_measure.py` tries it with a software TPM.
It runs the sign-in's own `auth-core`, exchanges, encrypted sessions and limits, on an account that
nobody has, and needs two starts:

1. Short commands; the key; an account, three times; signing in with it, three times; the orderly stop.
2. Compares PCR 7 and the count of wrong attempts with start 1; short commands; the key again; removes
   everything and reads that back; cancels one command; the orderly stop. It opens no sealed value,
   so a TPM that hangs on the cancel cannot count an attempt.

Between the starts the TPM keeps two indices at `0x0100_B3F0` and `0x0100_B3F8`, which no product
makes, and on a computer that is named by its RSA key also that key, at the project's own place. The
second index is a note of 8 bytes: which part is done, the count at the end of start 1, and the first
6 bytes of PCR 7. The installer refuses a TPM that still has one of them. After any other end the next start only removes.
PCR 13 is extended as at every start of the product, until the power goes off.

It clears nothing, changes no password or limit and tries no wrong password. It stops before the
first write when an owner or endorsement password is set, the TPM is locked out or one wrong attempt
away from it, its limits are not
those of a supported computer, one of the places is in use, or the key is another one. A command that
the TPM did not do (`YIELDED`, `TESTING`, `NV_RATE`, `RETRY`) is sent again after 50 ms, for 5 s.

The screen gives the slowest time of each command (`C` and the TPM command code in decimal) and of
each operation (`O` and the number of `Op`) in microseconds. **Not measured:** the counter of an
account, because a counter leaves a trace in the TPM after it is removed: the index here is an ordinary
one (feature `measure-index`), and the time of `C311` (`NV_Write`) is an estimate for it. Also not:
the operations of a recovery start, and an attempt that is really counted. The line `A KEY FROM A PASSWORD`
is the slowest derivation (ADR-PASSWORD-DERIVATION-20261231) with the code of the sign-in, but in the kernel
and with its compiler settings; above 1 second the numbers of the derivation are looked at again.
A software TPM says nothing about these times.

### O2 recovery codecs (B, #1060 c7583190128)

The codec also encodes, per #1060: `Sign` of a 32 B digest with the PAK
(HMAC-SHA-256, NULL hashcheck ticket) decoded to a 32 B MAC (other schemes and
hashes are `Protocol`);
`VerifySignature` (HMAC-SHA-256, no authValue needed) decoded to an opaque `VerifiedTicket`
(TPM_ST_VERIFIED, 32..=64 B digest, no digest in `Debug`);
`PolicyAuthorize` with a 0..=32 B `policyRef`, a SHA-256 `Name` and that
ticket; `PolicyNvCounterAtMost`, a `PolicyNV` whose authHandle and nvIndex
are the index (empty AUTHREAD password), comparing the 8 B value at offset 0
with TPM_EO_UNSIGNED_LE; `PolicySecretObject`, a `PolicySecret` authorized by
a loaded object; `NvDefineEpoch`, the owner-authorized (empty ownerAuth) 8 B
counter with `EPOCH_ATTRIBUTES` = 0x0204_0018 (B's NO_DA amendment, K GO
#1080 c7584774170 on condition that the index authValue stays empty and
writes stay policy-only; the encoder always sends an empty index auth); `CreatePak` with the fixed K C4 template (keyedHash, HMAC-SHA-256,
sign, fixedTPM | fixedParent | sensitiveDataOrigin | userWithAuth | noDA),
whose response decodes only through `Command::decode_pak` into caller-owned
buffers and through `Transport::poll_raw`;
and `LoadPak`, which checks the public area against the template before
submission. `CreateEao` and `LoadEao` do the same for the epoch authority
object (#1060 @b9b7b9f4): a keyedHash data object with fixedTPM |
fixedParent | userWithAuth | noDA (sign, decrypt and sensitiveDataOrigin
clear), empty authPolicy, NULL scheme and one fixed non-secret data byte
`0x00`, because swtpm refuses empty data with TPM_RC_ATTRIBUTES; its response
decodes only through `Command::decode_eao` and `Transport::poll_raw`. The epoch
write policy is `PolicySecret(EAO)` followed by
`PolicyCommandCode(NV_Increment)`. `Sign`, `PolicySecretObject`, `CreatePak` and `CreateEao` carry the password
in clear (TEST/vTPM only, like `Unseal`). Host tests in
`drivers/tpm-crb/tests/recovery.rs`; the swtpm round trip, including PolicyNV
during lockout and the PolicyAuthorize chain with a host-hashed aHash (B:
`approvedPolicy` and `aHash` are computed in software, no `TPM2_Hash`), is in
`docs/verification/o2-recovery-codec-20261210/`.

### Salted session codecs (REL-05 step S3b)

`CreateEk` recreates the ECC P-384 endorsement key (template H-3 of the TCG EK
Credential Profile 2.5), that of P-384 with SHA-256 (template L-2 with this curve) or that of
RSA-2048 (template L-1), and returns its public area, which
must match the template. `StoreEk` keeps the RSA key at one of two fixed places and `ReadEk` reads it there.
`RemoveOwnEk` takes it out of the place of Baryon OS (`0x8101b320`), never out of the place of other
systems. Only the loader of a trial image sends it, at the end of a trial, after it has read that the key has the
Name of that trial. That key alone, without a record of a trial, is enough for it; a person confirms it, and an owner
password or an owner hierarchy that is off refuses it. `StartSaltedSession` starts an unbound HMAC
session salted to that key, SHA-256, without parameter encryption, and
`FlushSalted` ends it. `encode_audited` encodes `PCR_Read` of one PCR,
`NV_ReadPublic`, `NV_Read` of 1..=64 B at offset 0 or the question whether the TPM has the
curve P-384 with the attributes
continueSession and audit. The caller supplies the command HMAC.

This crate computes no HMAC. `AuditedCommand::decode` gives the caller the
command code, parameters, nonce, attributes and HMAC of a well-formed response,
and interprets the parameters only when the caller accepts them; otherwise the
result is `Error::Unauthenticated`. A TPM error has no session and stays
`Error::Tpm`: it is never authenticated. The CRB transport does not carry these
commands yet; the loader exchange of the next step does. The protocol and its
keys are in `crates/tpm-session`
([ADR-B03-TPM-IDENTITY-20261222](../decisions/ADR-B03-TPM-IDENTITY-20261222.md)).

`BARYON_SWTPM` names another software TPM for the trials. A TPM without P-384 needs swtpm and
libtpms 0.10 with a custom profile, and a libtpms in which `src/tpm2/RuntimeAlgorithm.c` lets
P-384 and SHA-384 be left out. The hosted checks use the packaged one, which has them; there
the installer, the first start and `sign_in_swtpm rsa` cover the RSA key, and the first start and
`sign_in_swtpm sha256` that of P-384 with SHA-256.

## Rollback, boot, updates and privacy

`services/keyring/src/persistent.rs` requires an independently trusted
minimum_generation. The same number next to a recovery blob or on the same
rollbackable disk is not an anchor. This driver does not call restore_persistent
and does not yet make that guarantee true. A TPM counter alone also does not yet bind
a key lineage, authenticated snapshot, two-copy journal, flush ordering,
crash outcome or user confirmation. Uncertain NV_Increment/Define outcomes
must not be re-executed; first a genuinely examined
reconciliation/recovery contract is needed.

The still open cold trial requires separate disposable swtpm state and
OS disk, with a new QEMU/swtpm process per cold start. Rolling back only the disk
while the independent TPM anchor stays current must be
rejected. If a host administrator also rolls back TPM state/snapshots, that
independence assumption is gone; no false protection is claimed against
that. No personal disk, real NAS, physical TPM or firmware is
used here. Missing swtpm is no reason to present a test password, RAM value
or stored snapshot as a hardware anchor.

TPM presence does not create an authenticated boot/update chain or PQC guarantee.
The existing boot/signature/PQC contracts and the privacy Security Floor continue
to apply in full. No vendor account, cloud key, telemetry, external
storage or extra network right is introduced. Per property the
TCB remains named: the transport boundary relies on Io, device, clock and exclusive broker;
cold anti-rollback additionally on provisioning/auth, key codec, crash/disk commit,
boot/update trust and the genuinely independent persistent TPM state.

## Source check and still open normative check

The CRB interface was read against the TCG PC Client Platform TPM Profile for TPM 2.0, version
1.06 (30 April 2025): sections 6.4.2.2, 6.5.3 and 7.2 for the registers and states, and tables
22 and 23 for the time limits. This is a reading by the project, no claim of TCG compliance.
The host tests have a model of a TPM with the rules of that text. FIFO/CRB are not equated. Parts
1 to 3 of the TPM 2.0 Library were read only where this file names them.

The implementation sources actually read so far are:

- QEMU 10.0.13, commit 98f88efe8f07067667b8d9b1a5ce9551d34036c1:
  hw/tpm/tpm_crb.c, include/hw/acpi/tpm.h, tests/qtest/tpm-crb-test.c.
  Register definitions/layout, Ready/Start/completion/Idle/locality and the
  immediate-versus-deferred completion have been checked.
- Tianocore edk2-stable202502, commit fbe0805b2091393406952e84724188f8c1941837:
  MdePkg/Include/IndustryStandard/TpmPtp.h and Tpm20.h, plus
  SecurityPkg/Library/Tpm2CommandLib/Tpm2NVStorage.c. The Tpm20 header refers
  historically to Library rev 0.96; that is not a current normative spec check.
- Microsoft/TCG TPM2 reference, commit ee21db0a941decd3cac67925ea3310873af60ab3:
  TPMCmd/tpm/src/main/SessionProcess.c, BuildResponseSessions: PW response sets
  continueSession and empty nonce/HMAC. This implementation likewise does not replace the
  text of the Library.

Precise URLs, local content hashes, query results and the managed QEMU binary hash
are under drivers/tpm-crb/verification. Upstream source has been read, not adopted as
C code or built along: QEMU GPL2+, edk2 BSD-2-Clause-Patent,
Microsoft/TCG reference BSD licence with explicit patent disclaimer. The
reference itself states “This code is informative”. The notices and terms
remain with their sources.
There are no new Cargo dependencies. No general
project licence is chosen here and no legal audit is claimed.

Still open: independent source review, real swtpm
backend, unsafe/MMIO adapter, capability/broker grants, native transport and
cold failure/rollback trials, full boot/update/PQC/B02 integration and
product acceptance. Host tests and target build earn no points for this.
