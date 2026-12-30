# Faster recovery and the comparison with ordinary files

24 December 2026. Measurements on a host, not native evidence. The recovery functions are
in [`sdk/baryon-format`](../../sdk/baryon-format/src/lib.rs). The stored layout did not
change. [Reproduction](measure.sh) · [Numbers](evidence/faster/) · [Earlier report](REPORT.md)

One machine: a cloud VM with 4 cores and ext4 on a virtual disk, Rust 1.100.0. Times are
medians of 15 runs after one warm-up, in one process, without starting the program
or the key service. Compare forms within this page only. The project is the
synthetic one of the earlier report: 59.6 MB of parts, 48 MB as BYUF.

## Recovery after an interrupted save

For a new host run, use `bash measure.sh recovery-small recovery-large` in the
prepared work directory. The small project uses its own table edit and interrupts the
third save after 100 bytes because it can finish before the larger interruption point.
The large case retains the original offset of twelve pages plus 100 bytes. After each
read mode, the harness repeats recovery outside the timed interval and checks the
confirmed table, text, image and index byte for byte. Discard the entire run if the
command fails, even if it already printed timings. The historical results below
predate this additional check.

The earlier report measured 211 ms. The same program needs 197 ms here. `recover` ran the
full `verify`, which reads the file twice: once per save for the digest, and once per part
to hash it again, decrypt it and unpack it. Now it has two steps:

1. **Read at once.** The trusted head names the end of the confirmed version, and an append
   never touches a byte before it. `resume` opens that version and writes nothing. Every
   part is still checked when it is read. Saving is not possible yet.
2. **Check, then save.** `settle` compares every confirmed byte with the head, without a key,
   and then removes the unfinished save. After that, saving works again. On damage, a read
   error or a later save, complete or damaged, nothing is removed. An interrupted save whose
   footer reached the disk before its parts looks like a damaged one, so a person has to
   choose then. A flush before the footer (#1903) prevents that on storage that honours it;
   older files and other storage keep the question. `check_some` does the check in pieces, so that a service can answer other
   requests in between.

| 48 MB, milliseconds | Before | Now | Now, large reads |
|---|---:|---:|---:|
| Content can be read | 197 | 0.21 | 0.14 |
| The table is read | 197 | 0.27 | 0.20 |
| Checked, saving is possible | 197 | 46 | 28 |
| Head lost: version proposed | | 0.25 | 0.18 |
| Head lost: proposal checked in full | | 202 | 169 |

"Large reads" asks the disk for a whole request at once. The harness normally reads per 512
bytes. For a file of 4 MB the two steps take 0.03 and 3.6 ms, and for 225 MB 0.67 and 209 ms.
Without the file cache, the 48 MB file takes 0.96 and 49 ms.

The folder needed 0.12 ms and the archive 5.6 ms to remove their unfinished file. Neither
looks at the content. For BYUF, reading is about as fast, but saving has to wait for the check.

Until step 2 is done, the system has to say that the rest is not checked yet. Step 2 shows
that the bytes are the ones that were saved, not that the writer encrypted them correctly.
Reading still shows that per part, and `verify` remains for a file from elsewhere.

**Without the trusted head**, for example on a USB stick, `last_complete` searches backwards
for a complete save. It compares the bytes of that save only, so older parts can still be
damaged: `check` has to run before a person decides. It reports a later save that is damaged
or cannot be read, and a trusted head that names a version this file does not lead to. It cannot show that no newer version
existed, because anybody who can write the file can shorten it. Anybody who can append can
also add 65 false footers. The search then stops with an error and removes nothing. The key is always
needed.

## All situations

Milliseconds. Times include opening the files, with exceptions that favour BYUF slightly:
its file is already open for "Read 1000 parts" and for both rows after an interrupted save,
as in the recovery table above. The save times were measured with one flush per save, before
the extra flush of #1903.

The historical plain-file saves and the folder text save rewrote unchanged bytes.
The plain-file part read also assumed a fixed 5,123 bytes. Exclude these cells
from comparisons of equivalent edits or reads.

For a new host run, use `bash measure.sh everyday-small everyday-large` with
the prepared fixtures. The plain file now reads the actual table length and
alternates between two distinct tables of that length. The plain file and
folder alternate the same middle text byte as BYUF. Both rewrites patch a
temporary copy before flushing and renaming it. The harness checks the affected
range before each timed rewrite and after the last one. This can warm the cache.
The checks cover the rewritten range only. Discard all rows if the run fails.

| Situation | Plain file | Folder | Packed archive | BYUF | BYUF, large reads |
|---|---:|---:|---:|---:|---:|
| Read one part of 5 KB | 0.001 | 0.003 | 14.1 | 0.21 | 0.18 |
| Read everything | 5.8 | 6.9 | 22.6 | 155 | 138 |
| Read everything and check it | | 29.0 | | 155 | 138 |
| Change a part of 5 KB | 51 | 0.39 | 200 | 0.77 | 0.71 |
| Change one letter in 14.7 MB of text | 52 | 13.7 | | | 88 |
| Search the prepared index | | 0.002 | 0.11 | 0.18 | 0.15 |
| Copy, not flushed to disk | 15.9 | 15.3 | 11.3 | 11.4 | |
| Write 1000 parts of 1 KB | | 179 | 4.3 | 27 | |
| Read 1000 parts of 1 KB | | 4.2 | 1.5 | 15.9 | 12.9 |
| Read after an interrupted save | | 0.12 | 5.6 | 0.21 | 0.14 |
| Save after an interrupted save | | 0.12 | 5.6 | 46 | 28 |
| Changed byte noticed, of 100 | | 0 | 4 | 100 | |

For the 1000 parts, "large reads" also asks for each key once instead of once per part, so
the gain cannot be given to the large reads alone. The damage row is one fixed series of 100
changed bytes.

The folder flushes each of the 1000 files. With one flush for the directory only, it takes
9.9 ms, but a power loss can then empty files.

**Read everything, step by step.** Large reads alone bring 155 to 138 ms. One request per key
instead of one per part changes nothing measurable (138). Two threads take 70 ms and four
take 34 ms. A native process has one thread today, so BaryonOS cannot use that gain yet.

| Size in bytes | Plain | Archive | BYUF |
|---|---:|---:|---:|
| Text of 100 | 100 | 100 | 2,048 |
| Text of 10,000 | 10,000 | 1,750 | 4,608 |
| Text of 1,000,000 | 1,000,000 | 168,377 | 260,608 |
| The project | 59,604,529 | 46,777,401 | 48,151,552 |
| The project, DEFLATE level 3 instead of 1 | | | 46,939,136 |
| The project, DEFLATE level 6 | | | 46,681,088 |
| 1000 parts of 1 KB, space on disk | 4,116,480 (folder) | 188,416 | 581,632 |

The levels come from changing the one number in `deflate`. The time to save at those levels
was not measured in these runs. All other BYUF figures on this page use level 1. Only BYUF was encrypted. The archive comes from one compressor at level 3
without a content checksum. Another archive format can have one.

## A small change in a long text

30 December 2026, on another day and a newer version of the code, so compare within this
table only ([numbers](evidence/faster/partial-save.csv)). DEFLATE level 3, with the flush
before the footer and large reads. The layout did not change.

`replace_stream` compresses, encrypts and writes all 238 blocks again for one letter.
`replace_blocks` leaves the blocks before the change where they are and writes the changed
ones. It checks the blocks after them and seals them again, without compressing them. The
records stay in the order that every reader demands. Blocks may differ in length, so inserted
text moves no other block boundary.

| One letter in 15.5 MB of text | Milliseconds | Bytes added |
|---|---:|---:|
| Plain file, all parts together | 67 | |
| Folder, the text rewritten | 19.1 | |
| BYUF, the whole part | 158 | 2,856,960 |
| BYUF, change in the first block | 21.2 | 2,856,960 |
| BYUF, change in the middle | 12.9 | 1,466,880 |
| BYUF, change in the last block | 2.0 | 64,000 |

At the start of a long text the folder stays ahead by 2 ms. The larger cost is growth: 2.9 MB
per save there. Only another layout, and compaction, solve that. The caller has to know which
blocks changed. A damaged block after the change stops the save.

Where BYUF cannot win: reading plain bytes from memory costs almost nothing, and
decryption and a check always cost something. A note of 100 bytes needs a header, a key
envelope and check values. On a disk with blocks of 4 KiB both take one block.

## What the current layout costs

No layout change is needed for the recovery above. These points wait for one decision together.

- **One changed block means a new copy of what follows it in the part.** `validate` wants the records
  of a kind in the order of their place in the file, so a new block cannot take the
  number of an old one. One letter at the start of the long text adds 2.9 MB to the file.
  A [trial](evidence/faster/one-block-trial.patch) that sorts the places before the overlap
  check took 1.0 ms and added 78 KB, against 79 ms in the
  [same run](evidence/faster/one-letter-trial.csv). An older reader refuses such a file as damaged.
- **Inserting text moves everything after it.** The number of a block is part of its
  authentication. A stable block number, with the order in the directory, avoids that.
- **Every save writes the whole directory.** A change of 5 KB adds 64 KB to this
  project. Two levels would bring that down to roughly 12 KB (calculated, not built).
- **A part has no identity of its own**, only a kind. Two images cannot be replaced
  separately.
- **4,096 blocks**, so at most 256 MiB.
- **Old versions stay in the file** and make it grow. Compaction does not exist.
- **What a person without the key sees:** no names or content. The size, the number of
  saves, the size of each save and the number of blocks are visible.
- **The last footer can share a physical 4 KiB sector with the next save.** Power loss
  on such a drive could then touch confirmed bytes. Ending each save on 4 KiB avoids it.

## Not shown here

Real power loss, a real disk, the native system, older processors, several computers. The
native project service does not call these functions: it replaces a project of at most
64,896 bytes as a whole through the volume. The figures on the website need a new
measurement with production code before they change.

`inputs/mid` and `inputs/huge` hold 1 MiB of the text and 3 or 220 MiB of random bytes as the
image. The runs without the file cache need root on a disposable machine. The "before" column
is [recovery-before.csv](evidence/faster/recovery-before.csv), made with the code of
`deb4bac0`; its lines marked "experiment" belong to a first version that was not kept.

## Reproduce a host summary

For one raw, headerless CSV from the current host measurement program, run
`python3 -B experiments/byuf/aggregate.py everyday small warm COMMIT CSV_SHA256 FILE`
from the repository root. Supply the actual suite (`everyday` or `recovery`), fixture
(`small`, `mid` or `large`), cache condition, full source commit and CSV digest from
the run record. Keep the fixture hashes and test conditions with that record.
The runner replaces each CSV only after the measurement command succeeds.
If it fails, a previous CSV may still exist. Check the exit status for that run.
Only the CSV digest can be checked against the supplied metadata. Do not label
an unverified cache state as cold.

The JSON output separates logical bytes from nanoseconds. Each timed series has
15 trials after one excluded warm-up. The nearest-rank 95th percentile is the
maximum for this sample size. Missing comparisons and operation-specific limits
travel with the measurements. In particular, deleting an unfinished write and
checking all previously committed content provide different guarantees.
