# ADR-SYSTEM-LIFECYCLE-20261222 — The product design covers the whole system lifecycle, activities and motion

**Status:** Accepted. The project owner gave the design assignment and approved the resumption of activities on 22 December 2026. The mapping to acceptance rows and the reuse of components are Builder decisions.

**Decision:** The design of Baryon OS covers everything from the first start of the installation medium to the safe disposal of the device, not only the desktop and the apps. The current design release (Horizon 1.6) contains these parts. The native implementation continues in the meantime. Its screens for these parts stay plain and separate from the logic, so that the design can follow without a rebuild.

## Scope

1. Installation, with online, offline, reinstallation and migration paths.
2. Onboarding that asks for goals, and turns the answers into a proposed configuration.
3. Choice, installation and control of local AI.
4. Start, restart, resume, sign-in, lock, sign-out, shutdown and update states.
5. Recovery that works when the desktop does not start.
6. One motion system for all of these parts and for the desktop.
7. Resumption of projects and activities.
8. Safe erasure and disposal of a device.

## Fixed conditions

- **The user decides.** Baryon OS shows a proposed configuration, the reason and the consequence before it applies anything. Every choice can be changed later in Settings, one by one and without a new installation. Several goals can be combined.
- **Security Floor.** No goal, performance setting or energy setting turns off a security, recovery or accessibility function.
- **Honest start.** The start animation follows the real state of the system. It adds no waiting time, shows no invented progress and has a static form.
- **Honest recovery.** The recovery environment offers only actions that the native system can perform. It says which actions can be undone and which can lose data.
- **Motion.** Each animation has a purpose, a duration, a way to interrupt it and a static alternative. An automatic adjustment never overrides an accessibility choice. The earlier decision on reduced motion stays in force.
- **Local AI.** AI is local, controllable and can be turned off completely. There is one optimisation engine. A start never waits for a full benchmark, and a new measurement needs a cause. Since the project-owner decision of 22 December 2026, Autoference is developed again, in its own repository and with its own release criteria; shared parts are agreed as versioned interfaces, and Baryon OS stays fully usable without a local model. This record covers design and interfaces only.

## Resumption of activities

An activity can bring back open documents and material, apps and window positions, workspaces, open proposals and tasks, and the context that the user chose. This works after closing, a restart and an update. On other paired devices it is optional and follows the existing synchronisation design.

- The user chooses what is remembered, and can restore, exclude or delete each part.
- There are no screen recordings and there is no permanent record of behaviour.
- Private and temporary sessions are not remembered.
- A remembered activity holds references and no rights. Every permission is checked again when the activity resumes. Material that is no longer accessible is shown as such.
- It extends Materiaal, workspaces, the session service and the Assistant. There is no second project or file system.

This replaces the postponement of activities in [PRODUCT-SPEC](../implementation/PRODUCT-SPEC.md) section 2. The Materiaal model itself does not change.

## Handover packages

Each design package that goes to implementation contains the shared future vision and the shared rules of behaviour, and names the principle behind each choice that the implementation must keep. It also contains the states, failure cases, light, dark and high-contrast forms, accessibility and motion specifications, the system functions that it needs, acceptance criteria and known technical limits. A problem that occurs in more than one app is solved once, in the shared part.

## Acceptance

The existing FR rows in [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md) remain the contract of the current release. A row below says what the complete experience adds. It does not lower or replace an FR row. Each row needs the native release image, keyboard and screen reader use, and the failure cases.

| Row | Extends | Required outcome | Failure cases |
|---|---|---|---|
| LC-01 | FR-S01, FR-O08, FR-R03 | A person installs Baryon OS online or offline and reaches the desktop. | Too little space, unsupported hardware, lost connection, damaged medium, interruption |
| LC-02 | FR-S01, FR-S03 | Goals lead to a visible proposal. Each accepted part works and can be reset in Settings. | Conflicting goals, refused proposal, setting not possible on this hardware |
| LC-03 | FR-K01, FR-B02, FR-S05 | Every start and resume state shows the real state and leads to sign-in or recovery. | Slow start, failed verification, limited graphics |
| LC-04 | FR-B03, FR-O04, FR-O06 | Recovery starts without the desktop, explains the problem and restores a working system. | Damaged slot, damaged volume, missing recovery key, power cut during recovery |
| LC-05 | FR-L01 | The system proposes a local model with a reason, size and alternatives, and installs it after consent. | Too little memory, failed or altered download, changed hardware, AI turned off |
| LC-06 | FR-L02, FR-L03 | The user sees and revokes what the Assistant may use, and erases its memory. | Revoked permission in use, refused proposal |
| LC-07 | FR-S04, FR-K03, FR-P03 | An activity resumes after closing, a restart and an update, within the choices of the user. | Revoked access, deleted material, excluded app, private session, damaged record |
| LC-08 | FR-U04, FR-U05 | Animations follow the motion specification, and the reduced and static forms keep the same information. | Low frame rate, repeated input, interruption |
| LC-09 | FR-S02, FR-S04 | Lock, user change, sign-out, restart and shutdown keep open work or say what will be lost. | App that does not answer, full disk, failed key service |
| LC-10 | FR-O05 | A device is erased for disposal, and the system says what it could prove. | Interrupted erasure, disk error |

No row is implemented as a whole. Browser prototypes show the design and are no evidence for a row.

**Rollback:** This record can be withdrawn without a change to the system: no code depends on it. The FR rows then remain as they are.
