# ADR-SERVICE-TABLE-20261222 — One table and one kernel path replace an ended service

**Status:** Accepted as an implementation decision of the integration workstream under `ADR-SERVICE-RECOVERY-20261222` (rules 1, 2, 3, 6 and 7 of its contract). The network service is the first entry. The volume and the key service follow.

**Decision:** `kernel/src/m2/m3/window_services.rs` holds a constant table of services that may end without ending the session. Init asks for a replacement, and the kernel decides. System call 0x53, which already replaces the compositor group, gets phase 2 for one service.

**Rollback:** Remove the table entry. The end of the network service is then critical again and restarts the machine, as `ADR-AUTOMATIC-RESET-20261222` describes. No stored data depends on this change.

## Authority

- Only the init process of the manifest can ask. It needs the launch right that it already has for the compositor group, and the process handle of the ended service.
- New authority: init gets one handle per table entry. Without the launch right the handle only shows the state of the process. No argument can name a slot, an image or a grant.
- The compositor group and a service are different requests. The launch right with the handle of the one does not start the other.
- The new process gets a new identity, the grants of the manifest and the next epoch. The kernel copies nothing from the old process, and no other process may hold the new network or entropy grant.

## Order

1. The old process has ended, and its authority and memory are gone.
2. The network device has acknowledged its reset. Until then the kernel answers "not yet". A device that never acknowledges stays off, because it may still write to its pages.
3. The kernel checks the limits, frames, process identity and table places. A refusal changes nothing.
4. The attempt is counted. The device starts again with cleared pages, and the new process gets its grants. If a step fails, the process is removed with everything that it got, and the service stays off.

The epoch of the network link counts on after a device restart, so an old epoch never names a new link.

The kernel stops the network device after a device error, such as a transmit timeout. The kernel then tells the network service with a separate code, and the service ends, because only a replacement starts the device again. The limits below count this end too. The code is given from the moment the device stops, so the service can end before the reset is acknowledged. When a device then never acknowledges it, no replacement starts and no service reports that the network is off; the session goes on. Where a replacement does not help, the service stays and reports that it is offline: a machine without a network card, a device that never acknowledged its reset, and a link that used up its budget of changes. That budget holds for the whole start, so a replacement does not get the device back either.

## Address of the replacement

A replacement of the network service asks the DHCP server for the address of the service before it (the request of RFC 2131 section 4.3.2 for a client that knows its address). It does not search again and does not wait the random one to ten seconds of a first start, because that wait spreads machines that start together.

- The kernel hands the address over in the start record of the service. It is a request and grants nothing: the server and the conflict probe decide.
- The kernel hands over only an address that was reported on the link generation that was current while the device still ran. Another network must not learn the address. The device is stopped between the two services, so a change of network in that gap is not seen. The gap is at most the two seconds of the table; a later change that lengthens it must drop the address, because it would then be sent once on a network that may be another one (RFC 7844, section 3).
- The service uses the address for its first link only. A refusal, or two seconds without an answer, leads to a normal start at once.
- The conflict probe of RFC 5227 is not shortened. In the virtual machine the address was in use again 5.3 seconds after the request (4 to 7 seconds by design), so the target of five seconds for one service is not met by this.

## Limits

The kernel counts, whatever init asks. One service gets three replacements in a series: at once, after one second and after two seconds. All services and the compositor group together get seven. Ten minutes without a replacement end a series. This count replaces the one that init kept for the compositor group.

After the limit the network service stays off. The session goes on offline. For the compositor group init ends the session, and the machine restarts.

The frames of an ended service stay available without a separate reservation, because no system call of this profile takes frames. A profile with process memory needs a reservation first. The build stops if both are combined.

A trial start of an update does not count as healthy while the network service is off. This also holds when the network card is the cause: its driver is part of the image, so the previous image stays, and the update can be tried again.

## Open

- **A pending entropy request.** If a process ends while it waits for random data, the kernel switches the random source off until the next start. A network service that ends at that moment does not come back online.
- **The conflict probe of a replacement.** Whether a lease that the server confirms on an unchanged link may be used without a new probe needs its own decision.
- **Hangs.** A service that runs but does not answer is not detected.
- **Clients.** The product profile has no clients of the network service, so there is no channel to renew and no old epoch that a client could send. Test profiles with clients keep the old behaviour: the end of the service is critical.
- **Physical devices.** All results come from a virtual network device.

## Evidence

Host tests cover the verdict, the limits, the device restart and the link epochs (`crates/capability-core/tests/window_retirement.rs`, `drivers/virtio-net/src/tests.rs`). Native cases of `tools/run_window_session_net.py`, with the faults of `test-window-session-net-recovery`:

| Case | Fault | Required result |
|---|---|---|
| `service-fault` | Invalid instruction | One replacement and a new address |
| `service-exit` | Exit | One replacement and a new address |
| `service-device` | The network device stops | One replacement, the device starts again and a new address |
| `service-limit` | Every process fails | Three replacements, then offline while the session runs |
| `service-and-display` | Network and compositor at the same time | Both come back |
