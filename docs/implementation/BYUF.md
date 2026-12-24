# Baryon Universal Format

## Release contract

On 20 December 2026 the project owner selected **Baryon Universal Format
(`.byuf`) as the release default for new native documents and projects**.
This requirement belongs to [FR-A01 and FR-A02](../FULL-TEST-RELEASE.md#basisprogrammas-en-appbeheer).
The default applies to the first ordinary Save, even for a short note.
A user creating “Orchard” gets `Orchard.byuf` without choosing a codec,
configuring keys or creating a placeholder image. Files must remember the
choice across sessions. A native release must pass the acceptance cases below.

Existing files retain their type. Ordinary Save preserves the current source
format if the editor can do so faithfully. Otherwise offer **Save a copy**
and explain the limitations before writing. Conversion requires a separate
destination and retains the original. Never migrate a disk or change a file
when opening it. Import opaque source bytes if necessary for fidelity, or
refuse the conversion. Explicit exports can remain ordinary Markdown, PNG or
another supported exchange format. Source code, system files, raw media,
executables and third-party formats keep their own contracts.

**Implementation status.** The [SDK project API](../../sdk/byuf-project/src/lib.rs)
implements the default for callers of `Broker::create`. The current desktop
still needs the confined project service and application connection. A
successful SDK test or the ability to identify the format cannot satisfy the
release requirement. See the [measurements and limitations](../../experiments/byuf/REPORT.md).

## User operations and acceptance

| Case | Required result in Files and the editor |
|---|---|
| FirstSave | Create a text document and a mixed project by keyboard. Save without selecting a type. Show one suffix, the confirmed revision and a meaningful name in Files. Close and reopen both. |
| UpdatePart | Edit one part. Preserve all remaining parts, including the original image, comments, revision semantics and unknown optional data. Deny a stale write. Compare untouched payloads byte for byte. |
| DetectType | Recognise a valid project renamed to `.bin`. Reject unsupported or invalid framing even under a familiar suffix. A suffix alone never authorises parsing or execution. |
| SeparateSearch | Grant search only. Find an indexed term. Observe no content-key request or content read. Reject reading or exporting the matching part. Show when the index is missing, stale or inaccessible. |
| LockAndResume | Lock during read, edit and export. End the session. Deny stale handles, wrong keys and another object. Clear views, previews and scratch state. Reauthorise and reopen the confirmed revision after a cold restart. |
| RecoverSave | Interrupt before and after commit, including a partial upload. Recover the last acknowledged revision or a fully confirmed newer one. Keep unsaved input recoverable under the same protection. Give an explicit choice on conflict. |
| SaveFailure | Exercise full storage, bad name, collision, oversize, cancelled consent, failed randomness and denied key access. Retain the original, explain the error and offer retry. Never publish plaintext or silently drop a part. |
| ExportCopy | Display destination, permissions and the exact omissions before creating a new file. Warn when encryption or history will be absent. Verify exported Markdown and PNG against source bytes with an independent reader. Cancellation leaves no partial public output. |
| AccessibleWorkflow | Verify keyboard focus, screen-reader names and status, zoom, high contrast, reduced motion and understandable recovery in supported locales. Validate with users in addition to recording guest frames and serial markers. |

The native demonstration must exercise a single connected user workflow on a
disposable volume, including reboot and export. Preserve the relevant build,
profile, revision and serial/UI evidence. Hardware, accessibility trials and
release acceptance retain their separate evidence requirements.

## Current interfaces and limits

- [Format core](../../sdk/baryon-format/src/lib.rs) uses Rust `no_std + alloc`,
  bounded `Storage` and `Keyring` interfaces and data-only records. The
  [wire specification](../../experiments/byuf/BYUF.md) describes the PRV1
  mutable project and BYUF1.1S immutable transfer profiles. A compact
  directory enables selected reads. Only profitable eligible blocks use
  DEFLATE before authenticated encryption. Small parts and images bypass
  compression. Each reader needs an immutable source during validation.
- [Routing](../../sdk/document-session/src/byuf.rs) checks the full magic,
  profile, length, envelope count, padding and trailer for the small SDK
  profile. Treat this result as an untrusted hint. Authenticate the manifest
  and validate all entries, lengths, order, bounds, critical types and
  overlaps before returning any payload. Reject `0x1001–0x1003` and
  `0x8000–0xffff`. Treat optional `0x1004–0x7fff` records as inert.
  Never run macros, embedded code or a file-supplied decoder. Authenticate
  each requested part before disclosure. Full verification covers the entire
  committed project. A partial read cannot attest to untouched media.
- Another layout gets another name at bytes 8..12; `PRV1` keeps its meaning. A
  record that changes the meaning of the file, such as an owner or a retention
  period, gets a required number from `0x8000`, so that an older version refuses
  the file instead of ignoring the record.
- The members of a team or an organisation never go into the file. The header has
  room for six envelopes, and its hash is part of the associated data of every
  record, so one member more or less would mean encrypting the whole file again. A
  shared file opens with the key of its space, and the list of members belongs to
  the space.
- The [KEY1 binding](../../sdk/byuf-project/src/keys.rs) uses three independent
  32-byte secrets, one each for content, metadata and search. Three separate
  72-byte envelopes occupy the PRV1 slots in that order. KEY1
  `SealRecord` and `UnsealRecord` bind the project ID, domain, object,
  volume revision, kind and schema. The 128-byte bound applies to record
  plaintext. IPC framing and context carry additional bytes. The SDK profile
  and the host participant model use distinct key custody. A matching
  signature alone cannot select a key policy.
- [DocumentSession](../../sdk/document-session/src/lib.rs) uses the existing
  v7 token-checked volume path. The current broker replaces a bounded
  snapshot on save. The inner project starts at revision 1 each time.
  The volume advances its own revision. The **64,896-byte encrypted limit**
  includes all framing. This adapter buffers the small project and requires
  one Markdown part, one tab-separated index and at most one PNG. It
  refuses wider layouts and loss of an existing image. General streaming
  and table updates are demonstrated by the separate host reader.
- **The volume cannot restore a project by itself.** The ordinary
  [v7 restore operation](../../services/volume/src/service.rs) assigns
  a new content revision to unchanged historical bytes. The SDK binds
  each envelope to the original revision, so those bytes cannot be
  opened as the new revision. Files therefore leaves any version with the
  project signature closed, and [DocumentSession](../../sdk/document-session/src/volume.rs)
  refuses to restore it from history or Recently deleted before writing.
  The version stays where it was. A trusted broker must authenticate the selected historical
  version under an explicit recovery grant and seal a new revision.
  Test reopening after history and trash recovery, preserve the original
  on failure and continue to reject unapproved rollback. A service restart
  on the same revision does not exercise this case.
- [`byuf-service`](../../sdk/byuf-service/src/lib.rs) handles the typed
  requests of the confined project service: one client, one open project and
  a new handle for every revision. Restoring an older version needs the user's
  permission from the trusted shell, once per restore. Uploads are bounded before the first byte,
  and a part is authenticated before any of it is returned. Host tests cover
  foreign senders, missing or mismatched permissions, stale handles, malformed frames, a second writer, damaged
  sectors, a lost commit reply, lock and restart. The native process runs in
  test profiles only. After a stop at any request the next
  process finds the old or the new project and can save again, if the restart
  provides the four things that the service ADR lists. No native service
  restarts today.
  A project that fails authentication refuses only itself. The heap peak for
  a maximum-size project was 885,243 bytes on the host, during a save,
  without the three volume buffers and the stack. Create, save and restore
  refuse a project above 64,896 stored bytes. Projects have a volume domain of
  their own with room for eight projects of that size, two older versions of
  each and one save in progress. Projects in the trash count toward the eight.
  The random service allows 64 calls per second. A save above that rate is
  refused as busy, and the project stays open.
- [`Broker::restore`](../../sdk/byuf-project/src/lib.rs) is that path for
  the history of an open project. A one-use grant names the object, its
  current revision and the version to restore. The operation authenticates
  every part under the original revision and seals a new revision. A host
  test covers reopening, wrong or missing grants, failed entropy, a stale
  session and an unreadable current version. Files reaches it only through the
  project service.
- The service's `RECOVER` request does the same for a project that cannot be
  opened. It works only when the stored bytes themselves are damaged or not
  authentic. A device error, a timeout or an unavailable key service never
  leads to it. The user allows it for one object, current revision and version,
  and the attempt must match all three. The older version is authenticated before the first write,
  and the unreadable one stays in the history. A damaged chunk refuses only
  its own project, and the service keeps serving the others.
  Limit: the volume keeps two earlier versions per object. Another program
  with write access to the project therefore removes the last readable version
  with three saves.
- The service also lists, renames, trashes, restores and purges projects, so
  that Files needs no access to their bytes. A rename seals all parts again under
  the new name. That version takes the place of the current one, so the older
  versions stay. Restoring from the trash
  authenticates the kept content first and writes a new revision over the
  deletion in one commit. A damaged project can be trashed. Purging frees the
  space, but the encrypted bytes stay on the disk until that space is used
  again. The name in a list entry is authenticated. The other parts of a
  project that is not open are not. A damaged project has an empty name.
- The service makes the search index from the text at every save: each word
  once, in lower case. The two therefore always belong together. If the project
  only fits without the index, the service stores a marker in its place. The
  index therefore never makes a save fail.
- A search from Files names one project and finds any piece of its stored text
  in upper or lower case. It compares one character at a time in lower case, so
  “GRÖSSE” does not find “Größe”. The search in ordinary documents and in names
  ignores case only for A to Z. The service reads the text for it
  and answers only yes or no. It does not use the index, which holds whole
  words only. Another project can stay open, and its unsaved text is not
  searched. The index remains for a reader that may search but not read.
- [`byuf-client`](../../sdk/byuf-client/src/lib.rs) is the side of Files. It has
  no cryptography, keys or allocation. When the service has ended or was never
  there, every call returns `Gone` and Files keeps its own list. A change
  without a reply is reported as uncertain and is never repeated. The answers
  of the volume service and the project service may arrive on one endpoint. The
  kernel stamps the sender, and each client drops the answers of the other one.
- Files shows projects as **Protected files**, one more choice of its filter,
  because "Projects" already names the groups of documents. The choice exists
  only when init gave Files the channel to the service. The object number alone
  decides who stores the open file: a project goes to the service in every way
  to save, and the volume session of Files refuses project objects itself. A
  save runs in steps, so the window stays responsive. Until the text is with
  the service it can be cancelled. When the service has ended, the list says
  that protected files are unavailable, unsaved text stays open, and documents
  keep working. A search shows the protected files whose name or text matches.
  When a damaged file could not be searched, Files says so. Groups are not
  available for protected files yet. The name keeps its suffix and has at most 27 bytes
  before it.
  The native test [`run_window_files_projects.py`](../../tools/run_window_files_projects.py)
  drives the real app by keyboard: make, save, cold start, reopen and change,
  a damaged file beside a healthy one, a damaged key state, and a service
  that ends during a save.
  It also renames a file, checks the message for a name that is too long, and
  finds no typed name on the disk. It answers the questions of the shell: a
  refusal leaves the disk unchanged, and an allowance restores an older version,
  recovers a damaged file or exports a copy.
- The [name of a project](../decisions/ADR-BYUF-PROJECT-NAMES-20261222.md) is
  an encrypted record of the project itself, kind `0x1004`. The volume only has
  `protected-<object>.byuf`. The number of projects, their sizes and their times
  stay visible.
- Before a restore, a recovery or an export the service has the trusted shell ask
  the user. It tells the shell what it knows itself and never waits for it. Files
  reads the outcome with its own request. The rules are in the
  [project service decision](../decisions/ADR-BYUF-PROJECT-SERVICE-20261222.md)
  under Confirmation. Host tests cover the rules of the service and of the
  [page in the shell](../../sdk/examples/window-session/src/question.rs). Only
  the test profiles have the service and this link. In another image Files shows no protected files.
  A native test disturbs the questions: full endpoints, an answer to another
  question, a setting that changes meanwhile, and the end of the shell or the
  service. None of these gave a permission. The shell removes the question of a
  service that is silent for 25 seconds. After three questions in a row without a
  yes it refuses for five minutes without asking, and Files says that the user
  can try again in a few minutes. When the service has closed its
  handle for a new shell, the shell still starts, and every question is refused.
- Files offers a recovery when the user opens a damaged file. The question names
  the newest older version. If that one is damaged too, a new question names the
  one before it. Without a yes the file stays closed and unchanged. The service
  first checks every stored byte of the current version, and it refuses the
  recovery when that version is whole. A layout or a required record
  that this version does not know is not damage: a newer version may have written
  it. Files then says so, offers no recovery, and the service refuses one.
  The layout name is read before anything else, so damage further on in such a file
  does not hide it. The cost: a file whose layout name itself was changed is not
  offered a recovery either. Search still counts a newer file as damaged.
  In two cases nothing shows that the file is newer, and Files does ask about a
  recovery: the first part of the file fails the check of the volume, or the file has
  the known layout name with an unknown required record and its directory is damaged.
  Under the known layout name, a new flag, another value in the reserved bytes and a
  new compression method count as damage. A later version that needs one of these
  therefore takes a new layout name.
- Files offers the export in the place of Organize, because protected files have
  no groups. After a yes it saves the text as a new ordinary document under the
  same name without the suffix. The project stays as it is. The copy has no
  encryption, history or image, and typing before the answer cancels it.
- Version history in Files also works for a protected file. Reading an older
  version of the open project needs no question, because it changes nothing and
  Files can already read that project. The service authenticates a whole part of
  that version first. A damaged older version has no preview and cannot be
  restored from there, and the open file stays usable. While the question waits,
  Files looks for the outcome and stays responsive. Choosing another version or
  leaving the screen gives the question up.
- The service does not export. Files writes the exported copy itself after the
  user confirmed it in the shell. That confirmation is a conscious choice by the
  user. It is no barrier against a compromised Files while a project is open,
  because Files can then read every part.
- Copied text leaves the protection. Files puts it on the ordinary clipboard,
  where the program that the user pastes into can read it.
- The trusted caller must restrict the broker to one authorised principal,
  object, session and operation. Keep KEY1 and entropy endpoints out of
  Files and the editor. Recheck grants before release of results. Bind
  shutdown and lock to session invalidation. The
  [project service decision](../decisions/ADR-BYUF-PROJECT-SERVICE-20261222.md)
  defines that process boundary for the native release and its open items.
  The SDK library alone supplies no process separation. Preserve the
  existing kernel ABI and volume service.
- Decided for sign-in, not built yet: at a lock the kernel ends and wipes the
  project service together with the Key Service. The volume service gets no such
  request, because it holds no unwrapped key: no service calls `seal_object` or
  `open_object` of `services/volume`, and of a project it receives encrypted bytes only. When
  the volume service itself starts to encrypt objects, it must also drop its
  keys at a lock, and a native test must show that. Ordinary documents are not
  encrypted today, and a lock does not change that. No screen or text may
  claim otherwise.
- Preserve external freshness state independently of the untrusted file.
  A valid previous copy can otherwise be replayed. Keep temporary data,
  thumbnails, search caches and recovery material within the same access
  boundary. Prevent secret output in diagnostics. Report visible lengths,
  names and access patterns as potential disclosures. Memory clearing is
  bounded to buffers under explicit control.

## Product direction beyond the first profile

These are design targets. A capability requires a documented compatible
profile, migration path and measured benefit before deployment.

| User need | Intended behaviour and proof |
|---|---|
| One project across tools | Combine structured text, formulas, tables, slides, layered images, vectors, colour profiles, annotations, layout, timelines, audio, video and 3D parts. Validate editing semantics with synthetic projects per domain. An opaque original alone does not establish editability. |
| Recognisable files | Show a primary kind and additional authenticated labels such as Document, Image, Dataset, Presentation or Hybrid. In Orbital v2, keep familiar shortcuts and expose tools for the selected part. Show a generic locked item until authorised. Do not expose private titles in public headers. |
| Durable reading | Supply a versioned schema, required features, reading order, units, alternative text and a simple protected rendition. Support reflow, fixed print presentation, speech and braille. Preserve unsupported optional parts exactly on save or open read-only. Maintain old/new reader fixtures and standalone public-format exports. |
| Local search and AI | Keep a minimal searchable index under separate consent. Optional summaries and embeddings need a model identifier, source revision, rebuild and removal controls. Enforce object permissions before matching. Measure bytes read, input tokens with the actual tokenizer, latency, memory and recall. The current exact-term test makes no AI claim. |
| Versions and collaboration | Retain confirmed snapshots with bounded history and explicit pruning. Evaluate content-defined chunking only within a permitted local scope. Support offline proposals between explicitly paired devices, visible conflicts, reviewer decisions, undo and replay-safe duplicate handling. Test concurrent edits and deletions before adopting a merge algorithm. |
| Linked work | Allow a table or graphic to refer to an authorised object, part and pinned revision with an integrity digest. Require permission independently of the digest. Preview changes and require acceptance. Show missing sources, handle cycles and preserve a permitted offline copy on export. |
| Portable protection | Support individually authorised recipients, recovery, rotation and removal for future versions. Keep recipient metadata private where feasible. Evaluate a reviewed hybrid ML-KEM-768 and X25519 profile separately from the small KEY1 records. Existing transfer tests use one pre-shared key. They give no post-quantum claim or remote revocation of old copies. |
| Reliable recovery | Retain a protected original and write repaired data to a new file. Offer optional interleaved redundancy for external copies, with explicit storage cost and limits. Verify after repair. Keep independent backup, power-loss and key-loss tests. |
| Responsive work | Compare selective access, progressive previews, reversible edits and bounded buffers on older and newer hardware. Evaluate compact framing below 4 KiB, acceleration or parallel workers only with reproducible gains, a scalar fallback and identical results. Restrict mapped views to immutable authorised pages. Decoding still consumes memory. |

All operations are local by default. AI inference stays on-device. There is
no telemetry, implicit sharing, central collaboration service or automatic
cloud fallback. Avoid cross-user deduplication, access profiling, hidden
payload channels, self-modifying documents and hardware-dependent archives.
System executables stay in their existing loader and signed package path.
Do not promise universal speedups, zero RAM, automatic anonymisation,
permanent offline expiry or recovery from arbitrary damage.

For the prospective key-establishment component see NIST,
[Module-Lattice-Based Key-Encapsulation Mechanism Standard, FIPS 203
(2024)](https://csrc.nist.gov/pubs/fips/203/final). Its inclusion here is
a research reference. Distribution still requires component, licence,
patent, interoperability and name review against the final implementation.
