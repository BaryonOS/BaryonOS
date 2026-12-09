# J-40 internal distribution decision draft

**Recorded:** 2026-12-04T08:50:01Z UTC. **Image:** the selected
`NieuwOS-Testversie-Windows-QEMU.zip` from source
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile
`native-system-materiaal`, package SHA-256
`ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.
The [J-00 record](j00-build-identity.json) fixes its origin. These are J's
internal judgements, not an external certification or a decision to publish.
The project owner decides distribution. No scenario has J-50 approval.

`j-observed` means J examined bytes or a source-bound record; `run-report`
means the CI report alone; `upstream` means the cited primary text at its
stated version or retrieval date; `judgement` means J's application of the
rule. The Netherlands is an **unconfirmed distributor-establishment
assumption (D4)**. It is not a conclusion that Dutch law alone governs a
worldwide download: [Rome II Regulation (EC) 864/2007, Article 8(1)](https://eur-lex.europa.eu/eli/reg/2007/864/oj)
uses the law of the country for which protection is claimed for a non-unitary
intellectual-property infringement. This rule and the specific licence terms
must be considered separately. D4 and the intended audience must be fixed
before a country-specific conclusion.

## Decision table

| Scenario | Current internal verdict | Decisive open condition |
| --- | --- | --- |
| S1. Public source at the selected source commit | **Not yet determinable** | Contributor and material provenance, precise licence scope for 89 candidate files outside the MPL register, and D4. |
| S2. Downloadable copy of the exact selected test image | **Not permitted in this scenario** | The examined copy lacks the full GPL-3.0 and LGPL-3.0 texts and a proven SeaBIOS Corresponding Source route; other component and notice issues also remain. |
| S3. Future supported release based on this image | **Not yet determinable** | No final release package, component manifest, support arrangement, distribution model or EU product-law applicability finding exists. Reusing the current image unchanged would carry S2's SeaBIOS block. |

### S1 — Public source code

**Facts and provenance.** The selected commit is publicly available
(`j-observed`). [LICENSING.md](../../LICENSING.md) and
[MPL-2.0-FILES.txt](../../MPL-2.0-FILES.txt) apply MPL-2.0 to an explicit
set of project-owned software files (`j-observed`). The
[source-scope audit](j10-project-license-scope.json) found 89 candidate
software files outside that register; it does not establish their ownership,
inclusion in this image or intended licence (`j-observed`). Contributor
authority and possible copied material have not been closed (`j-observed`).

**Jurisdiction and primary rule.** Dutch establishment is assumed pending D4;
other countries in which protection is claimed may matter under Rome II
Article 8(1). [MPL-2.0](https://www.mozilla.org/en-US/MPL/2.0/), version 2.0,
§§3.1 and 3.4, governs distribution of Covered Software in Source Code Form
and required notices. The source of rights for files outside the register
must be established separately. For EU product rules, public availability
alone does not settle whether a product is supplied in commercial activity:
[Regulation (EU) 2024/2847](https://eur-lex.europa.eu/eli/reg/2024/2847/oj),
recital 18 and Articles 2(1), 71(2), distinguishes market supply and stages
application. This text was checked on 2026-12-04 (`upstream`).

**Application and verdict (`judgement`): not yet determinable.** The public
repository and the explicit MPL register support a narrow statement about
those registered, project-owned files. They do not prove that every published
file may be relicensed or distributed under the displayed terms, nor that the
CRA exclusion for non-commercial open-source supply applies. The smallest
evidence step is a file-by-file provenance and contributor-rights disposition
for the 89 candidates, a verified source licence notice for each distributed
component, and the owner's D4 and commercial-activity facts. Where rights
cannot be shown, remove or replace that material before distribution.

### S2 — Exact downloadable test image

**Facts and provenance.** The selected package has 20 hash-verified files,
including SeaBIOS `bios-256k.bin` and `VGA.rom` from Ubuntu `seabios`
1.16.3-2 (`j-observed`; [package map](j20-package-files.json)). Its bundled
`SeaBIOS-COPYRIGHT` points to a Debian system path but the package contains
neither the full GPL-3.0/LGPL-3.0 texts nor a source copy or source directions
(`j-observed`; [J-00 analysis](j00-bundle-redistribution.md)). The image is an
Actions artifact whose anonymous API request returned 401 on 2026-12-03;
which signed-in recipients could download it was not tested (`j-observed`;
[F3](j10-f3-artifact-access.md)). D1 directed pausing the upload, with CI
execution parked. This scenario covers a deliberate public download and any
actual conveyance to another party from the current artifact.

**Jurisdiction and primary rule.** D4 and Rome II Article 8(1) are as above.
[LGPL-3.0](https://www.gnu.org/licenses/lgpl-3.0.en.html), 29 June 2007,
§0 incorporates [GPL-3.0](https://www.gnu.org/licenses/gpl-3.0.en.html),
29 June 2007, including §§4 and 6 for object-code conveyance. Section 6(d)
permits a separate source server only with clear directions next to the object
code and continued equivalent access (`upstream`, checked 2026-12-04).

**Application and verdict (`judgement`): not permitted in this scenario.**
The missing licence copies alone prevent this exact package from meeting the
examined GPL/LGPL conveyance condition. Its Corresponding Source route also
lacks the required directions and maintained availability. The smallest
package-preserving remedy, subject to owner D2 option A, is to add the exact
full GPL/LGPL texts, the exact 1.16.3-2 source package and clear adjacent
directions, then verify availability and the rebuilt package bytes. Under D2
option B, omit SeaBIOS and verify the resulting image and launcher contract.
The [F1 public APT bundle](j10-f1-public-qemu-apt.md) is a separate,
also-blocked conveyance and needs its own corrected release identity. The
[file-level SPDX draft](j30-spdx-file-draft.json), unresolved OVMF modules,
original-text and notice defects, and failed exact rebuild add further open
conditions; they cannot rescue the present S2 verdict.

### S3 — Supported release

**Facts and provenance.** No supported release package, support period,
security-contact and disclosure assignment, final SPDX component document,
original-text/notice set, or independently reproduced image hash has been
verified for this selected build (`j-observed`; [J handoff](../handoffs/J/CURRENT.md)).
The selected artifact is a test bundle, not evidence that a supported release
has been placed on the market (`judgement`). The owner's commercial model,
manufacturer/steward role, target countries and D4 remain unspecified.

**Jurisdiction and primary rules.** The NL establishment is only an
assumption. The CRA's [Regulation (EU) 2024/2847](https://eur-lex.europa.eu/eli/reg/2024/2847/oj),
recital 18, Articles 2(1), 13, 14 and 71(2), and Annex III class I item 11,
must be applied to the actual distribution and role. Article 71(2) makes the
general regime applicable from 11 December 2027, while Article 14 reporting
applies from 11 September 2026; this does not by itself establish that this
project is a manufacturer (`upstream`, checked 2026-12-04).
[Directive (EU) 2019/882](https://eur-lex.europa.eu/eli/dir/2019/882/oj),
Articles 2(1)(a), 3(38), 4 and Annex I, covers specified consumer general
purpose computer hardware systems and their operating systems placed on the
market after 28 June 2025, subject to the actual product and national
implementation (`upstream`, checked 2026-12-04). Licence conditions for
included components remain applicable independently of product-law scope.

**Application and verdict (`judgement`): not yet determinable.** A supported
release cannot inherit permission from the test image, and the existing
SeaBIOS defect would block one built from unchanged bytes. The smallest
evidence step is to fix D2–D4, identify the manufacturer/distributor and
commercial relationship and jurisdictions, finish the component/notice and
rebuild dossier, and document the support period, vulnerability handling and
accessibility classification for the actual release. If the CRA or national
accessibility regime applies, perform its required assessment and product
actions before making a positive release judgement. J does not substitute an
SBOM or a test image for conformity evidence.

## Boundaries

This draft does not decide the patent position, whether any source is an
infringing copy, Dutch implementation of Directive 2019/882, GDPR roles for
support data, or the complete CRA conformity route. These need specific
product, operator and provenance facts. The owner decisions D2–D4 remain open;
the project owner has already decided D1. Any future positive verdict requires
a new source-bound check of the actual distribution, not an inference from
this draft.
