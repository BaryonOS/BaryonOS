# Baryon OS Sonic Design System · 1.3.0

**The Symphony of Matter** is the Baryon OS system sound collection. Version 1.3.0 supersedes 1.2.0. All 59 event identifiers are stable. The recordings for 05, 06, 13, 20, 28–30, 32, 33, 47 and 54–56 changed. The 3.820 s startup and 45 other recordings are unchanged.

This is an asset and source package. Playback in the operating system still needs native integration. A successful operation must be confirmed before a cue can play. Silent mode and accessible, non-auditory feedback apply independently of playback.

Start with the unmodified [opening](masters/startup.wav) and [arrangement 01](reference/01.wav). Compare [notice](masters/notice.wav) and [message](masters/message.wav), [device arrival](masters/device.connected.wav) and [departure](masters/device.disconnected.wav), then [error](masters/error.wav) and [recovery](masters/recovered.wav). Start low. The expanded repository edition includes a self-contained `index.html` listening lab, the `listening/Symphony-of-Matter.mp3` preview, four opening parts, 133 studies and the Orbital FLAC set in `orbital/`. Open the local HTML file in a browser and press Play. The compact Builder archive can regenerate these previews.

| Read or use | Purpose |
|---|---|
| [Musical system](docs/DESIGN.md) | Notes, motifs, instrument models, spectrum, spatial balance and composition rules |
| [Map](records/map.csv) · [machine-readable events](native/events.json) | 42 inherited IDs plus 17 optional extensions, triggers, accessible equivalents, defaults, category, priority, cooldown, duration, assets and hashes |
| [Native contract](docs/NATIVE.md) · [format probe](src/periods.rs) | Read-only product reconciliation, single-client constraints, Rust handling and remaining acceptance |
| [Orbital timing](docs/ORBITAL.md) | Motion, onset, binding, cancellation and reduced motion |
| [Scores](records/score.json) · [source](src) | Final parts, base manuscripts, amendments and synthesis |
| [Masters](masters) · [derived PCM](native/pcm) | PCM24 WAV for production review and padded S16LE for the proposed transport |
| [Research](docs/RESEARCH.md) · [assessment](docs/ASSESSMENT.md) | Scientific rationale, signal checks, limitations and a proposed human protocol |
| [Measurements](records/measurements.csv) · [pairs](records/pairs.csv) · [drafts](records/auditions.csv) | Numeric evidence and reproducibility |
| [Provenance](docs/PROVENANCE.md) | Human direction, AI proposals and implementation, tools, ownership boundaries and archive digests |

## Verify or regenerate

Run these commands at the root of this edition or an extracted Builder archive. The first check covers the supplied files. The second runs the synthesiser, the 128 revision takes and the acoustic checks in a fresh, isolated filesystem. It compares all 269 generated files with [the production manifest](records/generated.sha256). The reference recordings and verification input stay read-only.

```bash
sha256sum --quiet -c SHA256SUMS
bash src/reproduce.sh
```

The [provenance record](docs/PROVENANCE.md) lists the reference versions. The isolated script uses Linux, Bubblewrap, the system Python with NumPy and SciPy, BLAS, FFmpeg and FFprobe under `/usr`. It needs no network. If set, `ECC_SKILL` names a local directory containing an optional verification checklist. Reproduction also works without that directory. The supplied checks rely on Python assertions. Leave optimisation disabled.

The repository build reads the generated `ui/design/system/tokens.css`, `ui/design/fonts/Inter[opsz,wght].ttf` and `ui/design/fonts/OFL-Inter.txt` from the same commit. Check the design source at the repository root with `python3 -B tools/gen_design_tokens.py --check`. The standalone HTML embeds the font, its licence and the generated stylesheet with the logo-only colour declarations omitted. The static mark keeps its own colours. Packaging puts the same inputs into `reference/design/` so that an extracted Builder archive can reproduce the page without a repository.

For manual generation, copy src, reference and records/generated.sha256 into a new workspace using the same directory names. When starting from the repository, also copy the three design inputs above into `reference/design/system/` and `reference/design/fonts/` respectively. Run from that root. Use a fresh directory for each change. The final checksum comparison is for an unchanged reproduction.

```bash
export OPENBLAS_NUM_THREADS=1
mkdir -p records logs/ui
python3 -B src/reference_check.py
python3 -B src/compose.py
python3 -B src/revision.py
python3 -B src/audit.py
python3 -B src/listening.py
python3 -B src/page.py
sha256sum --quiet -c records/generated.sha256
rustc --edition 2021 -D warnings src/periods.rs -o logs/periods
logs/periods
node src/browser.cjs
```

The browser check uses muted Chrome at `/usr/bin/google-chrome`, headless Web Audio and locally installed Playwright available to Node. The Rust probe checks all 59 pairs and rejects malformed frames, headers, samples and padding. The preview is self-contained and does not require the test runtime. For packaging, also copy README.md and docs, then run `python3 -B src/package.py` from the writable copy. Install squashfs-tools locally before packaging. The verification stage decodes every FLAC and compares it with the unpadded event PCM. It creates versioned, individually hashed archive images and ZIP files in the sibling delivery folder. A different payload requires another version. Compression and floating-point builds may affect reproducibility on other hosts.

## Further evaluation

A useful first decision is whether the B–A interruption and the new high D over a low F♯ in recovery are clearly distinct when attention is elsewhere. The next comparison is notice versus network loss with optional events enabled. Daily comfort, stereo placement, device compatibility and long-term recognition await human review. Keep the approved opening and all original scores unchanged alongside any future revision.
