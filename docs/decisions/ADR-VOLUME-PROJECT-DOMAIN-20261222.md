# ADR-VOLUME-PROJECT-DOMAIN-20261222 — Volume domain 3 for protected projects

**Status:** Proposed by Builder on 22 December 2026, for independent review with the implementation. No product image grants the larger scope yet.

**Decision:** Volume table v5 adds domain 3 with eight objects and its own space. The project service is its only client. Protected projects then no longer share the eight documents and the 160 KiB of the Notes domain, where the test profile of [ADR-BYUF-PROJECT-PROFILE-20261222](https://github.com/BaryonOS/BaryonOS/pull/1529) still keeps them.

## Layout

| Item | v4 | v5 |
|---|---|---|
| Objects | 24 | 32; projects are 24 to 31 |
| Private space of the new domain | – | 400 chunks of 4 KiB, numbers 76 to 475 |
| Table sectors of one copy | 50 | 66; the second extension follows the project chunks |
| Volume scope | 676 sectors | 3,908 sectors, 1.9 MiB |

- **Space for every save:** eight projects, each with the current version and two older ones of at most 16 chunks, and one save in progress, need 400 chunks. A project save therefore never fails because the volume is full. Only the ninth project is refused. A project in the trash still counts, and the refusal must say that the trash can be emptied.
- **Chunk numbers** stay a linear function of the sector address. Numbers 72 to 75 are the sectors of the v4 extension and belong to no domain; a table that names one is refused.
- **No collections and no archive** in this domain, as in the settings domain.

## Rules

- A volume becomes v5 with the first commit in domain 3, from v2, v3 or v4, and stays v5. Until then an image with the project service writes the older format.
- The upgrade writes the extensions first and the base sectors after them. A power cut at any write leaves the volume as it was before or after that commit.
- A reader without v5 refuses the volume and writes nothing. A v5 volume on a smaller scope is refused as well. Going back to an older image therefore needs a restore, not only the older image.
- The endpoint on which a request arrives is its only authority over a domain. The volume service takes a fourth client only together with the settings client, and with the full v5 scope. This uses its last free endpoint: a process can own four.
- The client library accepts domains 0, 1 and 3, never the settings domain.

## Limits

- One object holds at most 64 KiB. The limit of the project format is a little lower: 64,896 stored bytes, with all framing. Larger projects need another object layout, which is separate work.
- One user. A second user needs a domain of its own.
- Permanent deletion releases the space. It does not erase the encrypted bytes, and the interface must not claim that it does.
- Backup and the archive format do not contain domain 3. A product profile needs a backup path for projects, or must say that there is none.
- The durable sign-in keys (O2) are not part of v5. Their storage record names a domain number that the settings use since then, and needs an amendment and its own table version.
- The table in memory grows the volume service object from 28,392 to 36,152 bytes, in every image. The deepest call path in the built service grows from 42,304 to 53,952 bytes of its 64 KiB stack, by adding up the frames in the binary. That count leaves out the admission check for a service that was never mounted. It would not fit, with or without v5, and the native service always mounts first, which marks the check as done. The read-only data grows by 6 KiB to 34 KiB, so its budget in the linker script is 40 KiB.
- The volume service now receives on all four endpoints that a process may own. The test profile that seals the volume through the Key Service gives it a fifth, for the answers of that service. A product with both must first let one endpoint carry two kinds of message, told apart by the sender that the kernel stamps.
- The installer plan still reserves 680 sectors. It grows with the product scope.

**Rollback:** Before a volume holds a project, the change can be reverted: v2, v3 and v4 tables and scopes are unchanged. After the first project save, older code refuses the volume, so a rollback restores a copy from before that save. Projects saved since then are lost with it.

## Evidence

Host tests in `services/volume` cover the upgrade from each older format, a power cut and a torn sector at every write of the upgrade and of later commits, the space guarantee, isolation between the domains and the refusals. The independent reader `tools/volume_disk.py` decodes v5. The Rust service and the independent encoder produce the same volume; each side has a test with the same checksum. The native project profile of [#1529](https://github.com/BaryonOS/BaryonOS/pull/1529) starts from a blank disk, stores a project in domain 3 and cuts the power after each of the 178 disk writes; the volume service used 53,880 bytes of stack there. That evidence belongs to #1529 and is repeated on its final source.
