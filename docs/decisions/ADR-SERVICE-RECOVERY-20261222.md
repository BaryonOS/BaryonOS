# ADR-SERVICE-RECOVERY-20261222 — Recoverable services, isolated drivers and an independent recovery environment

**Status:** Accepted. The project owner approved the direction, the owner decisions below and the target values on 22 December 2026. The mechanisms are implementation decisions within these rules. Nothing here is implemented yet.

**Decision:** Independent recovery of system services is a basic property of the architecture, not a later extension. A full system restart is the last resort for a failed service.

## Owner decisions

1. **Binding recovery criteria.** Recoverability and recovery times become release criteria after a reproducible baseline measurement. Until then the targets are provisional: display 2 s, a single system service 5 s, automatic reset after a confirmed fatal failure 30 s, no loss of storage transactions that were confirmed as durable, and as much of the active session, documents, Materiaal, activities and workspaces kept as possible. The method is in [TEST-STRATEGY](../TEST-STRATEGY.md#service-recovery).
2. **One security floor, three system states.** The states are normal, limited and recovery. The Security Floor is the same in each and cannot be lowered. Protective measures may apply to one component without a new system state.
3. **Automatic protection must not cause the outage.** Its limits are in the [contract](../implementation/SERVICE-STATE-CONTRACT.md#automatic-protection).
4. **No dependence on generative AI.** AI may analyse, explain and propose. Detection, containment, integrity checks and recovery work completely without it, and it holds no authority in them.
5. **One recovery mechanism.** Services share one contract and one kernel path. A service does not get its own restart implementation.
6. **Drivers leave the kernel in phases.** The first test release does not require all drivers to be outside the kernel. The trust boundary and interfaces are fixed now, in [DRIVER-ARCHITECTURE](../drivers/DRIVER-ARCHITECTURE.md#driver-isolation-boundary), so that new drivers do not depend on an architecture that has to be replaced.
7. **Fault and compromise are different.** After an ordinary software fault a service may continue from trusted state. A state that may be compromised is never restored blindly.
8. **The recovery environment is independent** of the desktop, its services, its configuration and the user volume.

## Architecture contracts

| Subject | Where |
|---|---|
| Restartable services, kept state, revoked authority, renewed connections, transactional replacement, integrity, controlled component replacement, repeated recovery | [SERVICE-STATE-CONTRACT](../implementation/SERVICE-STATE-CONTRACT.md) |
| Driver boundary, order of moving drivers, IOMMU | [DRIVER-ARCHITECTURE](../drivers/DRIVER-ARCHITECTURE.md#driver-isolation-boundary) |
| Recovery environment and recovery copies | [SERVICE-STATE-CONTRACT](../implementation/SERVICE-STATE-CONTRACT.md#independent-recovery-environment), [ADR-B03-RECOVERY-SLOTS-20261222](ADR-B03-RECOVERY-SLOTS-20261222.md) |
| Order of work A to D and published evidence | [K05, section 9](../implementation/K05-PROCESS-MANAGEMENT.md#9-recovery-of-product-services-state-and-proposed-order-22-december-2026) |

Priority A stays first: automatic reset, watchdog, bounded recovery attempts, state and recovery contracts, and a persistent crash and incident record. Other work continues, but does not add a dependency that breaks these contracts.

## Acceptance

The rows extend the FR rows that they name and do not lower or replace them. All are open and need the native release image, including the failure cases.

| Row | Extends | Required outcome | Failure cases |
|---|---|---|---|
| RC-01 | FR-K01 | A confirmed fatal failure leads to a restart without human action. | Kernel stop, hang with interrupts off, failure during start, repeated failure |
| RC-02 | FR-K02, FR-O04 | Each restartable service returns within its limit while other applications keep working. | Exit, fault, hang, failure during replacement, no free resources |
| RC-03 | FR-K03 | Authority and connections of the failed instance end and the replacement gets only its manifest rights. | Old handle, old epoch, old process identity, delayed reply |
| RC-04 | FR-O01, FR-O04 | No confirmed storage transaction is lost. An unknown result is reported as unknown and resolved by reading. | Fault before, during and after commit |
| RC-05 | FR-K02 | Several failures at once, or a failed recovery manager, end in a working, limited or restarted system, never in a stopped one while a verified image can still run. | Pairs of services, all restartable services, init |
| RC-06 | FR-O04, FR-B03 | Attempts are bounded, also across restarts. After the limit the limited state or recovery starts. | Crash loop during start, input that fails every time |
| RC-07 | FR-B04 | After a sign of compromise, recovery uses verified images and new authority and does not trust the old state. | Altered image, altered state, failed authentication, false alarm |
| RC-08 | FR-B03, FR-O06 | Recovery starts and works without the desktop, and recovery copies survive a compromised desktop. | Damaged release slots, damaged volume, attempt to erase copies |
| RC-09 | FR-R02 | Recovery and performance stay stable through a series of intensive runs (amended 22 December 2026, [ADR-ENDURANCE-SERIES-20261222](ADR-ENDURANCE-SERIES-20261222.md)). | Injected faults under processor, graphics, memory and storage load |
| RC-10 | FR-B04 | An incident record survives a restart, is bounded and contains no user content. | Full record, damaged record, power cut during write |

Virtual-machine results do not establish physical behaviour. RC-01, RC-02, RC-04 and RC-09 also need the reference hardware.

**Rollback:** The record can be withdrawn without a change to the system, because no code depends on it yet. The FR rows then remain as they are.
