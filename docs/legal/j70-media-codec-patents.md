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

## Freedom-to-operate assessment for H.264 and AAC (D-17, in progress)

Scope set by the owner: H.264 Baseline, Main and High profiles and AAC-LC,
decoder only, independently implemented from the published standards, for
distribution in the EU first and worldwide later. An independent
implementation is not assumed to avoid patents: a decoder that conforms to
the standard performs the claimed decoding steps whoever wrote the code.

### First findings (17 December 2026, `j-observed` from the pools' own lists)

| Item | H.264/AVC | AAC |
| --- | --- | --- |
| Pool list read | Via LA "AVC Attachment 1", dated 1 November 2026, 22 pages | Via LA "AAC Patent License Agreement Patent List", 2026 Q3 edition |
| European patents listed | 63 distinct EP publication numbers, from EP 2,005,607 to EP 4,618,543 | 386 distinct EP publication numbers from 17 licensor entries (25 licensors across all countries), from EP 1,789,954 to EP 4,661,001 |
| Profile mapping | None: the list does not say which patents read on which profile or tool | None: the list covers the whole licensed AAC family, not AAC-LC alone |
| Expiry data | Not in the list | Not in the list; the pool licence runs for renewable five-year terms |

`judgement` on these findings:

- The first H.264 edition dates from 2003 and the first AAC standard from
  the late 1990s, so patents on the original tools that were filed at that
  time have reached the 20-year limit. That alone does not make the baseline
  decoders free: both lists still contain many European patents, and more
  than half of the EP numbers on each list (EP 3,000,000 and above) were published from about 2016
  onward.
- A high EP number does not mean a late expiry. A European divisional
  application keeps its parent's filing date, so a recently published
  divisional of a 2003 parent expires with that parent. Each listed patent
  therefore needs its own register check: filing date, parent, legal status
  in each designated state, and annuities paid.
- Pool lists are the licensors' own declarations of essentiality. They are
  neither complete (patents outside the pool can exist) nor proof that a
  listed patent reads on a given profile.

### Sample of the AVC list (17 December 2026)

The European Patent Register refused automated requests (HTTP 403), so this
sample uses Google Patents as a secondary source. Its "anticipated
expiration" is an estimate, not an official status, and must be confirmed in
the register before any conclusion. The five lowest EP numbers:

| Patent | Filed (priority) | Estimated expiry | Subject of the first claim | Decoder scope |
| --- | --- | --- | --- | --- |
| EP 2,005,607 | 2007 (2006) | 2027-03 | Scalability information messages, H.264 SVC | Outside (SVC, Annex G) |
| EP 2,052,545 | 2007 (2006) | 2027-07 | Multi-pass SVC encoding | Outside (encoder, SVC) |
| EP 2,123,052 | 2007 (2007) | 2027-04 | Quality-scalable stream; claim not yet read | Probably SVC; to verify |
| EP 2,308,239 | 2009 (2008) | 2029-07 | Stereoscopic frame packing for delivery | Outside (encoder; packing, not a coding tool) |
| EP 2,512,135 | 2008 (2007) | 2028-04 | Tiling in multi-view coding; claim not yet read | Probably MVC; to verify |

`judgement`: the oldest European patents in the AVC pool concern the scalable
(SVC) and multi-view (MVC) extensions, which a Baseline, Main and High
decoder does not implement, or encoding. None of the five reads on the
decoder scope on its face. The remaining 58 patents still need the same
check, and the claims of the second and fifth patents need to be read.

### All 63 European AVC pool patents, grouped (17 December 2026)

Header data for the other 58 patents comes from the same secondary source
(titles, filing and priority dates, estimated expiry, divisional links). The
claims have not been read except in the sample above. Divisionals were dated
from their parent filing date, as expected.

| Group | Patents | Priority years | Estimated expiry | Decoder scope (`judgement`, from titles and the sample) |
| --- | --- | --- | --- | --- |
| Scalable coding (SVC) | 3 | 2006–2007 | 2027 | Outside: SVC extension |
| Multi-view tiling and stereoscopic packing | 9 | 2007–2008 | 2028–2029 | Outside: MVC or frame packing |
| HDR and colour metadata and signalling (perceptual luminance, colour management, colour volume, shutter angle and interval, gamut definitions) | 29 | 2010–2019 | 2031–2041 | Probably outside: carried in SEI or metadata, which decoding does not require; the claims must confirm that they do not cover decoding the picture itself |
| HDR data generation (Panasonic family) | 11 | 2014 | 2035 | Probably outside: generating and reproducing HDR data; claims to verify |
| General coding or decoding titles | 11 (Sony 2, Siemens 1, Fraunhofer 1, B1 Institute 7) | 2011–2016 | 2032–2037 | Unknown: claims must be read first |

`judgement`: the European part of the AVC pool contains no patent from the
original 2003 coding tools. What remains covers extensions, metadata and
later signalling, plus 11 patents with general titles. A decoder limited to
Baseline, Main and High that ignores the optional SEI and metadata messages
appears to avoid the first four groups. The 11 general patents are the open
risk. A first reading (secondary source, claims mostly not yet reached):
EP 2,630,800 (Siemens) claims an encoding method, which is outside a decoder;
the two Sony patents describe colour gamut and luminance SEI signalling; the
Fraunhofer patent describes sub-picture extraction for 360-degree video; and
the seven B1 Institute patents describe 360-degree image partitioning and
projection. None of these points to a Baseline, Main or High decoding tool,
but claim 1 of the remaining ten still has to be read.
Claim 1 of three more is now read or described (secondary source):
EP 2,966,869 (Sony) claims a decoder that extracts colour gamut and reference
display luminance information from the stream and adjusts the dynamic range;
EP 3,414,907 (Fraunhofer) claims a data stream carrying displacement
information for cube-projection subregions; and the description of
EP 3,975,559 and EP 4,387,232 (B1 Institute) states that claim 1 decodes a
360-degree image. Each requires information or processing beyond ordinary
picture decoding, so a decoder that ignores colour volume messages and
performs no 360-degree reconstruction appears to fall outside these claims.
The second Sony patent (EP 3,783,900) claims the same decoder as
EP 2,966,869, so the same reasoning applies. Claim 1 of the five other B1
Institute patents could not be retrieved from the secondary source, whose
pages are cut off before the claims. Their shared description concerns
360-degree image partitioning, resizing and padding of expansion regions.
They stay unverified until the granted texts are read, by hand from the
register or by counsel. This is a technical
classification, not a legal clearance; Q-21 still applies, and AAC (386
European patents) has not been classified yet.

### AAC pool sample (17 December 2026)

The 386 European patents in the AAC list come from 17 licensor entries (some joint),
mostly Dolby (179) and Fraunhofer (129). The lowest EP number is
EP 1,789,954. A secondary-source header check of the 12 lowest numbers
(Google Patents; estimates, to be confirmed in the register) found:

- earliest priorities in 2005 and 2006, with estimated expiry in 2026 and 2027;
- titles on complex-modulated filter banks, time-warped transform coding,
  multi-channel generation and shaping, energy shaping and stereo synthesis.
  These match spectral band replication, parametric stereo, MPEG Surround
  and later unified speech and audio coding, not the AAC-LC toolset.

`judgement`: because the lowest numbers already date from 2005, the European
part of the list appears to hold no patent from the period when AAC-LC was
standardised (the late 1990s, *to verify* against the ISO record). A patent
first filed in 2005 or later cannot validly claim a decoding step that the
earlier published standard already disclosed. That is a prior-art argument
for counsel (Q-21), not a clearance: it does not cover implementation
details claimed later, and the remaining 374 patents are unclassified.
Several patents near the bottom of the list expire during 2026 and 2027.

A second sample took the lowest-numbered European patent of each remaining
licensor entry (11 patents, the same secondary source). Their priorities run
from 2006 to 2010, with estimated expiry from 2026 to 2031. The titles cover
subband filter banks, complex-prediction stereo, high-frequency generation,
binaural spatialisation, spatial downmix, and speech and audio coding
switching (unified speech and audio coding). One patent (EP 1,999,999) is
already marked expired. No licensor's lowest European patent predates 2005,
so the earliest right of every licensor entry is younger than AAC-LC.
`judgement`: the AAC pool's European rights appear to target extensions
(HE-AAC, MPEG Surround, unified speech and audio coding) rather than AAC-LC.
This is the strongest technical finding so far for D-17. Counsel must still
confirm it (Q-21), and implementation-level claims could still read on an
AAC-LC decoder.

### Techniques present on `main` (17 December 2026, `a430dac8f`)

A keyword scan of the Rust sources and manifests (vendored code excluded)
looked for patent-sensitive formats. It found no H.264, HEVC, AAC, MP3,
exFAT or NTFS implementation. The "aac" and "webp" hits are SLAAC and the
`webpki` crate. NTFS appears in one test only. What remains is
`services/image-codec` (JPEG, PNG and deflate) and its SDK examples.
Baseline JPEG and deflate are mature formats. The best-known patents on
them are shown as "Expired - Lifetime" (secondary source, 17 December 2026):
US 4,698,672 (the transform coding patent asserted against JPEG) in 2006,
US 5,051,745 (PKWARE string search and compression) in 2010, and the IBM
arithmetic coding patents US 4,905,297 and US 4,935,882 in 2008 and 2007.
The release scan still repeats this against primary records and covers any
newer optional JPEG extensions. H.264 and AAC
therefore exist only as planned work under D-17, so their freedom-to-operate
check precedes any implementation instead of following it.

### Method for the remaining work

1. For each listed EP patent: record the filing date (or parent filing date),
   status and designated states from the European Patent Register, and the
   resulting latest possible expiry. Patents that have lapsed or expired in
   every EU state drop out. Also check for supplementary protection; none is
   expected for software.
2. For each remaining patent: classify the claims against the decoder scope.
   Which profile or tool do they cover (for example CABAC, 8x8 transform or
   interlaced coding in High and Main; SBR or PS, which are outside AAC-LC)?
   And are the claims limited to encoding?
3. For each remaining claim that reads on the decoder scope: look for a
   design-around that still conforms to the standard (rarely possible for an
   essential claim) or a profile restriction, and record the residual risk.
4. Treat US and other non-EU patents separately before any distribution
   outside the EU.
5. Ask counsel to confirm the claim readings (counsel question Q-21). No
   licence, cost or distribution follows without the owner's approval.

**Q-21.** Does distribution of an independently written H.264 (Baseline, Main,
High) and AAC-LC decoder in the EU infringe any European patent still in force
that is listed in the Via LA AVC and AAC pools, and can any such claim be
avoided by a profile restriction or a design-around that still conforms to
the standard?
