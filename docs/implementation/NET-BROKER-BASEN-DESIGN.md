---
title: FR-R02 BASE_n and network slot re-binding
type: architecture
created: 2026-12-04
updated: 2026-12-04
sources:
  - code: kernel/src/m2/m3/cycle.rs
  - code: kernel/src/m2/m3/network.rs
  - code: kernel/src/m2/m3/network_service.rs
  - code: sdk/examples/network-service/src/service.rs
  - code: docs/implementation/NET-BROKER-BASELINE-MARKER.md
verified_at: a793be24c64e27b5f9ddb21fca0b206fb3928aa3
---

# FR-R02 BASE_n and network slot re-binding

**Status.** TEST design for exact-contract review. N owns the broker boundary
and the comparable baseline definition. K owns kernel retirement, re-grant and
sampling. B reviews the authority change. R owns the runner and preregistration.

This revision carries forward [option A at `cf87a78e`](https://github.com/BaryonOS/BaryonOS/commit/cf87a78ec3d7814081d97d35f51c463edf48961b),
[K's design conditions](https://github.com/BaryonOS/BaryonOS/pull/779#issuecomment-7385518374),
[B's BN1–BN7](https://github.com/BaryonOS/BaryonOS/pull/779#issuecomment-7385818969)
and [R's two-slot rule](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7385183094).
[B's follow-up](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7407819174)
requires closing both old slot pairs before any re-grant. K and B review the
exact implementation. Product profiles require separate authority for post-boot
grants.

## Landed baseline

The existing [baseline marker](NET-BROKER-BASELINE-MARKER.md) covers a single
designated step-(4) client per boot. #838 landed at `97f3c202` and closes the two
recorded service-side handles for slot A after its AFTER verdict and before
its engine record dies. It leaves slot B's existing path in place. The service
normally marks `Retire` in its own slot state and closes its handles only after
an IPC failure or during teardown. The combined profile must keep one network
owner alive so the comparison can detect resource drift across cycles. A
per-cycle service restart would erase that evidence.

K's #802 at `6fd4c5d4` emits `CYCLE:BEGIN:<n>` on the TEST cycle path and the
end-of-cycle memory lines. It provides the ordered cycle marker. The re-grant
must attach to creation of a manifest-bound client after the process exists.

## Slot authority and ordering

1. Each cycle repeats manifest slots A and B. A has the only AFTER verdict.
   B remains diagnostic. K identifies both roles using kernel-held launch
   records. The host runner observes the guest and supplies the registered
   inputs. The guest kernel creates both clients.
2. The kernel records the full service-side handle values from the two
   directions of each boot-equivalent channel pair. `RECV` stays with the
   receiver and `SEND` with its corresponding peer. The cycle TEST profile
   uses no helper aliases. Sequence the A close after its AFTER verdict.
   Close B at its kernel-observed exit. Accept only `Ok` or `BadHandle`, where
   `BadHandle` means that exact generation has already closed. Keep the
   kernel's internal record until both old pairs are accounted for.
3. Before granting either new pair, require a live boot-designated service,
   the fixed manifest roles and the kernel's closed-slot records. For all
   four old service-side handle values, require `resolve(service, old)` to
   return `BadHandle`. An occupied slot terminates the TEST with
   `NETSVC:FAIL:BASELINE_REBIND`. The kernel accepts at most one pair per role
   and reports quota and invalid errors separately. An unsuccessful grant
   must leave no client runnable with a partial pair. K specifies the cleanup
   path before implementation.
4. After creating each new manifest client and before it can run, issue the
   corresponding boot-equivalent pair in the same kernel pass. Publish the
   handles and PID before publishing that slot's next generation. The
   kernel makes its authority decisions from its own records. Mailbox words
   and service-written status are diagnostic inputs that can fail a run.
5. The cycle feature excludes product and `native-smp` combinations at
   compile time. The kernel holds the existing serialization boundary for
   every grant and related publication. The grant creates no new capability
   type, right, syscall or IPC message.

## Proposed broker mailbox

Offsets are bytes in the network service's startup page. The current manifest
at `9a681be6` writes the existing handle and PID words below. Candidate
locations `704` and `712` have no current reader or writer in the network
service, its kernel integration or its runner. K confirms the reservation
and profile gate before code.

| Slot | Ingress RECV | Response SEND | Client PID | Proposed generation |
| --- | ---: | ---: | ---: | ---: |
| A | 56 | 64 | 72 | 704 |
| B | 80 | 88 | 96 | 712 |

The cycle profile starts each slot at one. Use the exact next nonzero
`u64` generation with checked addition and terminal refusal on overflow.
At the loop boundary the service checks the generation before consuming the
new tuple. A repeated generation preserves existing state. A skipped,
rolled-back or invalid generation, or a new generation for a live slot,
terminates the probe before publishing an owner change. Apply the tuple only
after retiring the old slot, clearing its pending reply and applying existing
socket retirement. Authenticate post-rebind requests using the kernel sender
and the new slot binding.

The ordinary service shuts down after both slots retire. The cycle TEST
profile needs an explicit bounded end and a way to keep the broker alive
between cycles. K and N also need to pin a deterministic order in which the
service reaches its disabled state for both old slots before intake of the
next tuple. K's grant remains kernel-triggered, with no authority decision or
re-grant timing driven by a service mailbox acknowledgement. An early
published generation on a live broker slot fails the TEST. This scheduling
and teardown interface is open for K/N review.

## Comparable sampling and runner proof

Use K's P1 condition in every cycle, including the first. Sample once at the
first applicable service NIC syscall when the service is ready (word `400`),
both grants for the cycle are present in the kernel records and the request
counter (word `432`) still equals its starting value for that cycle. The boot
value is zero. Keep the existing single-cycle BASE_1 behavior. Add a cycle
profile scheduling proof that P1 appears before the first client marker. A
`CYCLE:BEGIN` marker alone does not establish P1 or slot readiness.

The runner requires `CYCLE:BEGIN:<n>`, one BASE_n pair, client markers, then
A's AFTER pair and one verdict in each window. It recomputes strict equality
between `BASE_n` and `BASE_1` and between A's AFTER pair and that cycle's BASE.
A missing or duplicated BASE, any late BASE or mismatched count fails the
window. B's marker is diagnostic. The engine handle count is authoritative.
The service socket counter (word `672`) is untrusted and may only fail a run.

## Implementation order and evidence

| Slice | Owner and required evidence |
| --- | --- |
| 5a | Landed in #838. Designated A close and native baseline/leak controls. |
| 5b | K owns both-slot retire, re-grant, publication and P1 hooks, and updates the kernel contract. Require distinct occupied-slot, quota and invalid refusal cases, a raw-35 native mutation for omitted retirement/free check, and profile exclusion tests. K and B review the exact head. |
| 5c | N owns broker generation intake. Cover stale or skipped generation, live-slot change, old sender or pending reply reuse, and bounded cycle TEST teardown. |
| 5d | K/N/CI integrate two native cycles. R verifies the runner windows, exact equality, one A verdict per cycle and a cycle-two leak refusal. Existing N01 and baseline/leak controls remain applicable. |

This contract revision does not run two cycles. FR-R02 combined-cycle and
24-hour acceptance still require their registered evidence.
