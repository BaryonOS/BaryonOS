# Provenance and rights record · 1.3.0

## Edition 1.3.0

Version 1.3.0 replaces 1.2.0. The project owner requested greater separation from other system cues, including subtle similarities. Codex proposed 128 takes for thirteen cues, selected them using scores, signal checks and AI audio comparisons, and implemented the revision. The comparison used temporary mono excerpts. No third-party recognition service or generative audio service was used. The reference recordings and 46 other master and PCM pairs from 1.2.0 remain unchanged. No external reference audio or third-party preset enters the synthesiser.

The [revision scores](../src/revision.txt) and [selection](../src/selection.json) reproduce the final block of [choices.py](../src/choices.py). The [revision check](../src/revision.py) renders every take with the original seed and checks the [recorded digests](../src/revision.sha256). The source package omits third-party comparison recordings and private working notes. Publication adds no claim about listener recognition or rights clearance.

## Decisions and contributions

The human brief established matter forming through musical relationship. The project owner redirected the work from electronic and overly conventional orchestral sketches, asked for melody-first piano writing, selected 01, 07 and 08 for arrangement, and relayed a listener's preference for 01. That listener proposed the specific pairing of the first fragment's opening and the last fragment's close. The owner requested a continuous 3.5–4 s composition and then selected the 3.820 s recomposition and the sound profile of variant 1. The interpretation here is arrangement 01 as the main reference for timbre and the first, recomposed 01 + 08 as the exact startup. The [reference directory](../reference) contains both recordings, the earlier edit and score data. The [piano manuscripts](../src/motifs.py) include 01 and 08.

Codex proposed the note content, orchestration, bow transitions, raising the close by a semitone, procedural synthesis and implementation, the subsequent individual manuscripts, relative level hierarchy, example playback rules, revisions and presentation. The development is AI-assisted and includes autonomous AI-authored proposals. These are rendered performances of procedural instruments. No human instrumental recording or unreported human contribution is asserted. No identity rights, exclusive authorship or legal clearance are inferred from prompting, local generation, selection or approval.

## Preserved baseline

The Sound Lab holds separate read-only baseline images outside this package. The reference image includes all earlier source modules, melodies, arrangement data and exact selected recordings. The research image includes the earlier reports, plan, working notes in README and the listening comparison page. Previous studies and their original manifests remain in the lab. Their historical provisional labels describe the earlier process.

| Asset | SHA-256 |
|---|---|
| Continuous opening and masters/startup.wav | `15a45e47cb108dbfcf13be5dc52491958a697abab4d6b7bdcdb8f5234c35ad0f` |
| 01 timbre reference | `fdaaab39fc0ea22ba3c1c2602f4851ea8cc246f67bba54bb3f63235fbfdc644a` |
| reference.sqfs | `9782380667ec463d6514df1cc9421621d9be42fc25d1ffd6ff6d0c299102afa0` |
| research.sqfs | `395a52aa902db138a66bc5d8eb137805d1f5dda92747f6fcdf7a1661a69327ee` |

The immutable filesystem images have read-only contents and separate SHA-256 manifests. They were unpacked and verified. They provide no tamper-proof storage guarantee. The host filesystem refused fs-verity on the reference copy. An administrator or the file owner can replace or remove a container. A separate offline copy and retained hashes are appropriate for long-term custody.

## Asset chain

- [Manuscripts](../src/scores.txt) and [selections](../src/choices.py) give all 58 new event scores. The [event JSON](../native/events.json) maps every master to its own dithered derivative by hash. [Reference check](../src/reference_check.py) independently regenerates 01 + 08 and 01 with the original code. The approved startup is directly copied. The other events have fresh excitation, arrangement and envelopes. No audio sample forms an instrument input.
- [Instrument code](../src/instrument.py) fixes the seed namespace and deterministic generator labels. Non-startup takes use matter1/event/instrument/onset/note for the individual excitation and matter1/event for dither. Stable key tuning, board and room seeds are shared. [Score data](../records/score.json) gives the final parts. [Draft manifest](../records/auditions.csv) links the 133 retained studies to their measurements. The earlier discovery archive is not required for reproduction.
- The four separately accessible opening parts are re-synthesised contributions with a shared master gain. The 320 kb/s MP3 and audition sequences are for listening. The abbreviated timing demonstrations document optional events and intentional preemption. The implementation uses raw interleaved audio. The Orbital package preserves that quantisation losslessly in stereo FLAC without period padding.
- The lab uses the canonical Baryon OS mark from ui/design/brand/mark-primary.svg at 5e2dbb73131404a827920c7fdd6dacea0a0b7591, SHA-256 `406d43a5767e681cf4c0f443c2a9038927d3ce0f8f22bfaa410c420397e624e4`. Its status is separate from rights in the music. The canvas artwork is local code. There are no imported recordings, commercial presets or external audio generators.

## Offline presentation

The repository edition embeds the canonical Orbital v2 stylesheet generated by `tools/gen_design_tokens.py` from `ui/design/system/tokens.source.json`. Its local font URL becomes a data URL containing the unmodified Inter 4.001 font from `ui/design/fonts/Inter[opsz,wght].ttf`. Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter). The SIL Open Font License 1.1 notice is available under **Inter font licence** in the standalone lab and as `reference/design/fonts/OFL-Inter.txt` in the Builder archive. The presentation revision changes the HTML digest. All recordings, score data and playback policy remain unchanged.

## Tools and distribution boundary
- [CPython](https://docs.python.org/3.14/license.html) 3.14.4, PSF licence and historical notices. [NumPy](https://numpy.org/about/) 2.3.5 and [SciPy](https://github.com/scipy/scipy/blob/main/LICENSE.txt) 1.16.3, BSD-3-Clause core as confirmed by local package copyright files. Platform BLAS/LAPACK and third-party notices belong to the installed distributions. No library code is compiled into the audio. Preserve applicable notices if those packages are ever redistributed.
- [FFmpeg and FFprobe](https://www.ffmpeg.org/legal.html) 8.0.1, distribution package 7:8.0.1-3ubuntu2+esm5. The local `ffmpeg -L` reports GPL terms. [LAME](https://lame.sourceforge.io/license.txt) via libmp3lame0 3.101~svn6525+dfsg-2ubuntu0.1, local package LGPL-2+. FFmpeg is a separate command for measurement, decode and MP3 export. No FFmpeg or LAME binary is shipped. The [GNU output discussion](https://www.gnu.org/licenses/gpl-faq.html#GPLOutput) distinguishes a program from data it produces. No reusable library code, audio samples or templates were incorporated into the output. Recheck obligations if binaries or source libraries will ship.
- Node.js 26.15.1 ([licence and third-party notices](https://github.com/nodejs/node/blob/main/LICENSE)), [Playwright](https://github.com/microsoft/playwright/blob/main/LICENSE) 1.62.1 Apache-2.0, installed Google Chrome 159.0.8154.112 as local test browser only. The lab works as a standalone HTML file and uses Web Audio and Canvas. No player framework, Chrome binary or browser dependency bundle is redistributed. No external web request at playback. Bubblewrap 0.11.1 provided process isolation. ECC 2.2.3 and Ponytail 5.4.0 provided workflow instructions, not audio assets. Context7 supplied Playwright documentation, no content for the music.
- Rust 1.100.0 was used only for the offline validator. Bubblewrap 0.11.1 and squashfs-tools 4.7.5 are external reproducibility and packaging tools. Their local Debian copyright records identify LGPL-2+ and GPL-2+ respectively for the programs. This release bundles none of their binaries or source. Standard Python ZIP support produces the portable copy.
- The scientific references and Playwright documentation informed design and tests. No audio data was submitted to a generative service. The standalone listening file needs no connection, plugin, account, subscription or credit.

Repository publication follows the project terms in `LICENSING.md`. The included Inter font retains its own licence. No third-party sound samples or embedded tool runtimes are included. Tool licensing is distinct from rights in the resulting audio. Publication does not establish worldwide uniqueness, rights clearance or production integration.
