# J-70 media codec patent assessment for FR-A06 and FR-A07

Status: **J assessment; owner decision D-17 taken on 17 December 2026** (see [owner decisions](j70-owner-decisions.md)): H.264 and AAC stay in scope through an independent implementation, subject to a freedom-to-operate assessment. Legal readings
are J's `judgement`, not legal advice. Patent searches were not run; this note
relies on the licensors' own published terms.

## Why it matters now

FR-A06 (play audio) and FR-A07 (play video) in
[FULL-TEST-RELEASE.md](../FULL-TEST-RELEASE.md) require "real agreed common
files", but no format list has been agreed. Product code on `main` contains no
audio or video codec yet (checked on 17 December 2026: no H.264, HEVC, AAC,
MP3, Opus, Vorbis, FLAC, VP8, VP9 or AV1 implementation in `services/`,
`crates/`, `drivers/`, `ui/native/`, `userspace/` or `sdk/`). The format choice
therefore still costs nothing to change. Software patents on codecs can be
enforced in Europe for inventions with technical character (register F-2), and
a paid operating system that decodes a pooled format is an end product under
those pools.

## Licensor terms (primary sources, read 17 December 2026)

| Format | Licensor terms | Source | `judgement` for Baryon OS |
| --- | --- | --- | --- |
| Opus (audio) | Royalty-free; patent grants from Xiph.Org, Broadcom and Microsoft, each ending for a party that sues over Opus | opus-codec.org/license | Suitable default. Other holders have filed IPR disclosures; the page cites counsel that Opus can be implemented without licensing them |
| AV1 (video) | AOMedia Patent License 1.0: no-charge, royalty-free, irrevocable except on defensive termination (s. 1.3) | aomedia.org/license/patent-license | Suitable default. Third-party pool claims outside AOMedia are *to verify* before release |
| VP8, VP9 (video, WebM) | WebM additional IP rights grant: perpetual, worldwide, royalty-free, ending for a party that sues | webmproject.org/license/additional | Suitable. The grant names "the WebM codecs", not VP8 and VP9 individually |
| MP3 (audio) | The Technicolor/Fraunhofer licensing programme ended on 23 April 2017 | iis.fraunhofer.de, mp3 page | Low risk; supporting it improves compatibility |
| AAC (audio) | Via LA pool: a licence "is needed" for end-user encoder and decoder products; per-unit fees on sale | via-la.com, AAC programme | Royalty-bearing. Needs an owner decision, a licence and a budget before shipping |
| H.264/AVC (video) | Via LA pool: per-unit royalties for decoders in PC and OS products above a free threshold, with an annual enterprise cap | via-la.com, AVC/H.264 programme | Royalty-bearing. Same as AAC |
| HEVC/H.265 (video) | Several separate pools | not read | Not recommended; *to verify* if it is ever considered |
| FLAC, Vorbis, WAV/PCM (audio) | Published as free formats | not read in this pass | Expected low risk; *to verify* before the list is final |

All three royalty-free grants above end for a licensee that sues over the
covered patents. That fits the project, which brings no patent claims.

## Proposed acceptance input

For the first Public Preview, J proposes that the "agreed common files" of
FR-A06 and FR-A07 are:
- **audio:** Opus, Vorbis, FLAC, MP3 and WAV/PCM;
- **video:** AV1, VP9 and VP8, in WebM, Matroska or Ogg containers.

H.264, AAC and HEVC stay out until the owner decides to license them (D-17). A
file in an unsupported format must fail with a clear message, never with a
crash, which FR-A06 and FR-A07 already test as "unsupported".

Usability trade-off: many existing user files are H.264/AAC (for example MP4
from phones). Leaving them out keeps the release royalty-free but makes those
files unplayable until a licensed decoder exists. This is a product decision
for the owner, not a legal requirement.

## Decision (17 December 2026)

The owner kept H.264 and AAC in the product scope and asked for an independent
native implementation plus a freedom-to-operate assessment (D-17 in the
[owner decisions](j70-owner-decisions.md)). The royalty-free formats above remain
the low-risk baseline. The original request was:


**D-17.** Approve the royalty-free format list above for FR-A06 and FR-A07, and
decide whether H.264 and AAC are licensed for the commercial release (cost and
contract are owner matters; no licence is requested by J).
