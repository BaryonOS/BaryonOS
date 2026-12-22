# ADR-BYUF-PROJECT-PROFILE-20261222 — Native test profile for protected projects

**Status:** Proposed by Builder on 22 December 2026, for independent review with the implementation. It covers the TEST profile only. The product profile needs the conditions below.

**Decision:** `test-window-session-projects` runs the project service of [ADR-BYUF-PROJECT-SERVICE-20261222](https://github.com/BaryonOS/BaryonOS/pull/1519) next to the networked desktop. It fixes how the process is connected and how its keys survive a power-off. Product images contain none of it.

## Process and grants

- The service has its own slot before the settings slot. It is the only client of volume domain 3 ([ADR-VOLUME-PROJECT-DOMAIN-20261222](ADR-VOLUME-PROJECT-DOMAIN-20261222.md)) and of key domain 2. Init alone manages keys and is the only client of volume domain 1.
- A process may own four endpoints, and only the owner can receive on one. The service owns one each for client requests, volume answers and init, and one shared by key and random answers. It has one call open at a time and checks the request number of every answer.
- The trusted shell therefore gets no endpoint of its own later. It must share the client endpoint with Files. The service tells them apart by the sender that the kernel reports, never by a message field.
- A windowless probe takes the place of Files. It keeps the link of Files to volume domain 0. Files already owns four endpoints, so it receives the answers of the volume and of the project service on one, through separate handles, and must check the sender of each answer.
- The desktop does not wait for the probe. An end of the service makes only projects unavailable.
- Init restores the keys before its loop and stores new keys inside it. A Key Service or volume service that does not answer delays the desktop by at most 30 seconds for each exchange. A product profile needs a step that does not hold up init.
- Init gives up its key management and volume links when the key state is settled. It cannot export, replace or delete the key state after that.
- The probe keeps the general links of an app slot to init and the compositor. It does not answer a pause, so the desktop cannot recover from an end of the compositor while the probe runs. This holds for the test profile only.

## Key state

1. The service makes three keys and reports that to init.
2. Init exports the wrapped key state and commits it as the first object of volume domain 1.
3. Only after a confirmed commit does init allow the service to accept projects.
4. Every later start restores that object. A damaged, unreadable, rewritten or deleted state is refused. It is never answered with new keys, because that would silently abandon every project sealed under the old ones.

New keys are made only when the volume never held a key state. A table from which the entry vanished looks the same as a first start. Power loss does not cause that, but tampering or an old disk copy can. The service then makes new keys, refuses the existing project and leaves its bytes unchanged.

**Invariant:** no project reaches the disk before the state of its keys does.

## Evidence

`tools/run_window_projects.py` cuts the power after each disk write of the first start and reads the disk with the independent volume oracle. It then starts the distinct states, two cold restarts, five kinds of key-state damage and a damaged project. The `-end` build lets the service fault while its client waits.

The gate cuts writes in the order in which the device received them. It does not cover the loss of an unflushed write behind a later one, or a physical disk.

## Conditions for the product profile

- **Secret and freshness.** This profile uses a public TEST secret and a generation number compiled into init. A sealed secret and the TPM anchor of ADR-B02-T3-ANCHOR-20261127 must replace both. Until then, rollback of the whole disk is not detected.
- **Vanished key state.** The service must refuse to make keys while its domain holds a project.
- **Read errors.** An unreadable sector must affect only the object that holds it.
- **Ending.** Init or the shell must be able to end the service on lock and sign-out.

**Rollback:** Remove the two features, the kernel module, the init step and the gate. No product data exists in this format.
