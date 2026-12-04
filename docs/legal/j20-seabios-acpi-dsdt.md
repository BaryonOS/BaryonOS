# Internal assessment: SeaBIOS ACPI DSDT in the selected test image

**Scenario.** Redistribution by the project owner of the selected Windows
QEMU test image, source `7c42143e63d06b5487a0a48542f97f59f6082bb0`,
artifact `15768601508`, as described in the [J-00 assessment](j00-bundle-redistribution.md).
The jurisdiction is provisionally the Netherlands (owner decision D4 open).
For worldwide downloads, the law of each country for which protection is
claimed can matter under [Rome II, Regulation (EC) 864/2007, Article 8(1)](https://eur-lex.europa.eu/eli/reg/2007/864/oj).
This is J's internal judgement, not an external certification.

**Facts and provenance.** `j-observed`: the pinned Debian SeaBIOS 1.16.3-2
package's `acpi-dsdt.aml` occurs once, byte-identical, inside the exact
selected `bios-256k.bin` at offset 203336. The ROM also equals the pinned
Debian binary package member. `upstream`: the pinned `src/fw/acpi-dsdt.dsl`
header specifies GNU Library GPL version 2; `src/fw/acpi.c`, the upstream
Makefile and Debian rules describe the DSL-to-AML and ROM inclusion path.
`j-observed`: the selected ZIP does not contain the exact original GNU
Library GPL v2.0 text. The text is preserved unchanged in J's dossier from
the [GNU archive](https://ftp.gnu.org/pub/gnu/Licenses/lgpl-2.0.txt), retrieved
2026-12-04, SHA-256 `cc535c21133c895b56b374c8a1dc1eb948d99003ed2b47372069456b62f42b24`.
The [recheck](../verification/j-seabios-acpi-2026-12-04/README.md) records
the exact commands and limitations.

**Primary licence rule.** The [GNU Library General Public License version
2, June 1991](https://www.gnu.org/licenses/old-licenses/lgpl-2.0-standalone.html),
sections 1 and 4, requires the licence copy and corresponding machine-readable
source when its covered library is distributed in object form; section 6
specifies conditions for a work linked with the library. Which section applies
to the compiled DSDT and complete ROM requires a source-to-binary and work
classification beyond the exact-byte comparison.

**Judgement for this component: not yet determinable.** The exact AML
inclusion and the source header make LGPL v2.0 a concrete licence branch,
but `iasl` was unavailable for an independent DSL-to-AML rebuild, and the
complete ROM work classification and any alternative licence grant have not
been established. The smallest conservative change if this branch governs
distribution is to include the original LGPL v2.0 text and the complete
corresponding SeaBIOS source with clear recipient access instructions, then
rebuild or otherwise verify the source-to-AML path. Removing SeaBIOS under
owner D2 option B is the other route. Merely storing the licence text in J's
dossier does not deliver it to recipients. The **whole selected image remains
not permitted in this scenario** under the separate, already established
GPL-3.0/LGPL-3.0 findings in J-00; this component review does not relax that
verdict.
