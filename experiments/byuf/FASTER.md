# Faster recovery and the comparison with ordinary files

24 December 2026. An experiment on the host, not native evidence. The library and
the layout did not change. [Reproduction](measure.sh) · [Recovery code](host/src/quick.rs) ·
[Numbers](evidence/faster/) · [Earlier report](REPORT.md)

One machine: a cloud VM with 4 cores and ext4 on a virtual disk, Rust 1.100.0. Times are
medians of 15 runs after one warm-up, in one process, without starting the program
or the key service. Compare forms within this page only. The project is the
synthetic one of the earlier report: 59.6 MB of parts, 48 MB as BYUF.

## Where the recovery time went

The earlier report measured 211 ms. The same program needs 198 ms here.
`Project::recover` runs the full `verify` before it cuts the unfinished tail, and
`verify` reads the file twice: once per save for the digest, and once per part to
hash it again, decrypt it and unpack it. The harness reads per 512 bytes.

| Recovery of 48 MB | Time (ms) |
|---|---:|
| Today | 198 |
| Large reads | 160 |
| Every byte once against the trusted head, one thread | 20.8 |
| The same, four threads | 7.8 |
| Header, footer and directory only: back to work | 0.15 |
| The same, and the table read and checked | 0.19 |
| Trusted head lost: find the last complete save in the file | 0.22 |

The folder needed 0.13 ms and the archive 5.1 ms to remove their unfinished file.
Neither looks at the content. Without the file cache, back to work takes 0.67 ms and
the full check 26 ms. For files of 4 MB and 225 MB, back to work takes 0.03 and
0.54 ms: only the directory grows, by 66 bytes for each 64 KiB. Those two projects
(`inputs/mid`, `inputs/huge`) hold 1 MiB of the text and 3 or 220 MiB of random bytes as
the image. The runs without the file cache need root on a disposable machine.

## Proposal for recovery

1. **Resume.** The trusted head names the end of the confirmed version, and an append
   never touches a byte before it. Open that version and leave the tail alone.
   Nothing is written. Every part is still checked when it is read.
2. **Settle.** Compare every confirmed byte with the head in one pass, then cut the
   tail. The head fixes the last footer, and each footer fixes its own bytes and the
   footer before it, so this needs no key. On damage nothing is cut.

Until step 2 is done, the system has to say that the rest is not checked yet. Older
damage elsewhere in the file then shows up in step 2 or at reading, not before the
file opens. Doing only step 2 before opening is the cautious variant.

One difference with today: step 2 does not decrypt. It proves that the bytes are the
ones that were saved, not that the writer encrypted them correctly. Reading
still proves that per part, and `verify` remains for a file from elsewhere.

**Without the trusted head**, for example on a USB stick, the file is searched backwards
for a commit whose directory is authentic and whose own bytes are complete. This costs
the unfinished tail and the last save. No extra field is needed. It
cannot show that no newer version existed, because anybody who can write the file can
shorten it. The user has to accept the result. The key is always needed.

Tests: a save cut at every byte, every byte of the file changed, every mix of written
and lost sectors of the last save, a shorter or older file, and planted footers. A
changed byte was never returned as content.

## All situations

Milliseconds. "Trial" is measured with this experiment or with a local change of the
library, "today" with the library as it is.

| Situation | Plain file | Folder | Packed archive | BYUF today | BYUF trial |
|---|---:|---:|---:|---:|---:|
| Read one part of 5 KB | 0.001 | 0.003 | 13.6 | 0.20 | 0.18 |
| Read everything | 3.3 | 2.9 | 47.5 | 146 | 33 (4 threads) |
| Read everything and check it | | 25.0 | | 146 | 33 (4 threads) |
| Change a part of 5 KB | 47.3 | 0.34 | 193 | 0.75 | |
| Change one letter in 14.7 MB of text | 50 | 12.1 | | 86 | 1.0 |
| Search the prepared index | | 0.002 | 0.10 | 0.17 | 0.13 |
| Copy | 12.0 | 37.4 | 7.6 | 7.9 | |
| Write 1000 parts of 1 KB | | 183 | 4.2 | 26 | |
| Read 1000 parts of 1 KB | | 4.1 | 1.5 | 15.8 | 12.6 |
| Continue after an interrupted save | | 0.13 | 5.1 | 198 | 0.15 |
| One changed byte noticed, of 100 | | 0 | 4 | 100 | |

| Size in bytes | Plain | Archive | BYUF |
|---|---:|---:|---:|
| Text of 100 | 100 | 100 | 2,048 |
| Text of 10,000 | 10,000 | 1,750 | 4,608 |
| Text of 1,000,000 | 1,000,000 | 168,377 | 260,608 |
| The project | 59,604,529 | 46,777,401 | 48,151,552 |
| The project, DEFLATE level 3 instead of 1 | | | 46,939,136 |
| The project, DEFLATE level 6 | | | 46,681,088 |
| 1000 parts of 1 KB, space on disk | 4,116,480 (folder) | 188,416 | 581,632 |

Only BYUF was encrypted. The archive comes from one compressor at level 3 without a
content checksum. Another archive format can have one.

Where BYUF cannot win: reading plain bytes from memory costs almost nothing, and
decryption and a check always cost something. The difference for one part is 0.2 ms.
A note of 100 bytes needs a header, a key envelope and check values. On a disk with
blocks of 4 KiB both take one block.

## What the current layout costs

- **One changed block means a new copy of the whole part.** `validate` wants the records
  of a kind in the order of their place in the file, so a new block cannot take the
  number of an old one. One letter in the long text adds 4 MB to the file and takes 86 ms.
  A trial that sorts the places before the overlap check takes 1.0 ms and adds 78 KB. An older reader refuses such a file as damaged.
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
native project service does not call `Project::recover`: it replaces a project of at most
64,896 bytes as a whole through the volume. The figures on the website need a new
measurement with production code before they change.
