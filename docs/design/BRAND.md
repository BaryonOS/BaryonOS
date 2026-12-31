# BaryonOS brand mark

Status: **design**. Mark version 1, 13 November 2026; wordmark version 2,
14 November 2026 (section 4). Branch
`claude/baryon-os-ui-ux-design-152adb`. Version 1 is the shared baseline used
unchanged by all three visual concepts so they can be compared fairly. It is a
starting point, not a frozen design: after the direction is selected, the mark
is refined (geometry, symmetry, optical balance, proportions, materials, boot
symbol, launcher icon, monochrome system icon, small sizes and animated
identity) together with the design system, before native UI integration. The
three coloured particles and the interconnected triangle stay. The mark is generated deterministically
by `ui/design/brand/generate_mark.py`; all SVG files in `ui/design/brand/` are
build outputs of that script. The native renderer does not yet draw the mark;
see [NATIVE-FEASIBILITY.md](NATIVE-FEASIBILITY.md).

The BaryonOS name, logos and marks are project marks. MPL-2.0 grants no rights
to them ([LICENSING.md](../../LICENSING.md), "Trademarks").

## 1. Source and what was preserved

The project owner supplied the original logo as a raster image in the design
session of 13 November 2026. It is kept as
`ui/design/brand/reference/original-logo.webp`.
`mark-original.svg` is a **vector reconstruction** traced from measured
coordinates of that image. It is kept as a selectable option and should be
replaced by the source artwork once that artwork is committed.

The refined mark keeps every structural element of the original:

- three circular nodes, red at the top, blue at the right and green at the
  lower left;
- an angular, bonded triangle in silver that connects the nodes;
- three tapered blades that sweep along the outside of the triangle;
- a dark ground and a slight anticlockwise lean.

The refinement changes proportion and finish only:

| Aspect | Original | Refined |
|---|---|---|
| Geometry | Hand-drawn, irregular | Equilateral node triangle, one circumradius `R` drives every size |
| Lean | About −7° | Exactly −7° (`ROTATION`) |
| Node separation | Bond touches nodes | Clearance ring of 0.07 `R` carves the bond and blades around every node |
| Blades | Uneven wedges, one corner open | Three identical clockwise wedges, wide at the root, tip at the next clearance ring |
| Silver | Flat `#D5D9DE` | Diagonal three-stop gradient `#F4F6F9` → `#D7DCE3` → `#A7B0BC` |
| Node colours | `#FC4539`, `#087EFC`, `#31BC5C` | `#FF4A3D`, `#2585FF`, `#33C46B` on dark; `#D9342A`, `#1061D6`, `#14894A` on light |

## 2. Construction

All values are fractions of the node circumradius `R`.

| Constant | Value | Meaning |
|---|---|---|
| `ROTATION` | −7.0° | Lean of the node triangle; red sits at −97° |
| `NODE` | 0.22 | Node radius |
| `CLEAR` | 0.07 | Clearance ring around each node |
| `BOND_OUTER` | 0.80 | Circumradius of the bond triangle |
| `BOND` | 0.15 | Bond thickness |
| `GAP` | 0.07 | Gap between bond and blade |
| `BLADE` | 0.22 | Blade width at its root |

The compact variant multiplies `NODE` by 1.35, `CLEAR` by 1.3 and `BOND` by 1.6,
and drops the blades. Optical centring uses the bounding box of the nodes, not
the triangle centroid.

## 3. Files and use

| File | Use | Minimum size |
|---|---|---|
| `mark-primary-dark.svg` | Primary mark on deep space | 40 px |
| `mark-primary.svg` | Primary mark, transparent ground, for dark surfaces | 40 px |
| `mark-light.svg` | Primary mark for light surfaces (ink bond, deeper nodes) | 40 px |
| `mark-mono-silver.svg`, `mark-mono-ink.svg` | One-colour reproduction, engraving, monochrome displays | 24 px |
| `mark-compact.svg`, `mark-compact-mono.svg` | Reduced sizes: dock, tab, status area, favicon | 14 px; use below 40 px |
| `app-icon.svg` | Launcher and installer icon on a deep-space tile | 32 px |
| `lockup-dark.svg`, `lockup-light.svg` | Mark with wordmark, horizontal | 24 px mark height |
| `splash.svg` | Static boot frame; final frame of the convergence animation | — |
| `mark-original.svg` | Reconstruction of the original logo, kept as an option | 40 px |
| `docs/pages/assets/share.svg`, `share.jpg` | Sharing image for a link to the website, 1200 × 630 | as given |

Clear space around the mark equals one node diameter on every side. The mark
is never rotated beyond its fixed lean, outlined, recoloured per node outside
the variants above, placed on a busy image without a backing tile, or used as
a button that grants a capability.

## 4. Wordmark

**Version 2, 14 November 2026.** "Baryon OS" is set in Saira SemiBold (weight
600) at 125 % width, tracking 0, with a word space; "OS" takes the secondary
text colour. Colours are the Orbitaal v1 text tokens: `#EEF1F8` and `#A9B2CB`
on dark, `#111726` and `#424B62` on light. The setting was selected by a blind
AI review of seven candidates under a rule committed before judging
([logotype review](../verification/logotype-review-20261114/README.md)); it is
AI judgement, not user testing. It keeps the original artwork's structure:
wide, squared letterforms, a visible gap and a two-tone "OS". The gap belongs
to the artwork only; in running text the product name stays "BaryonOS"
([NAMING-AND-IA.md](NAMING-AND-IA.md)).

This is a departure from the project owner's preference for one family across
wordmark and interface: the wordmark is Saira, the interface is Inter
([TYPOGRAPHY.md](TYPOGRAPHY.md)). The project owner can redirect it; the best
one-family candidate was Inter 700 at +0.03 em (67.50 against 72.75).

The generator traces the glyphs to outline paths at build time, so neither the
SVG files nor a future native image depend on Saira at run time. Saira is
OFL-licensed and declares no Reserved Font Name; provenance and hashes are in
[ui/design/fonts/FONTS.md](../../ui/design/fonts/FONTS.md). Version 1 (Archivo
600 + 300, no space) is in Git history at `6d5678d0`. The original raster
wordmark (`ui/design/brand/reference/original-logo.webp`) stays the reference
and the reversible fallback.

Open items from the review:

- At 14 px on dark the secondary "OS" recedes. Its contrast is 9.38:1, so the
  cause is stroke weight; a minimum lockup size or a heavier "OS" at small
  sizes is to be decided.
- Small lockups and the boot line run long against the mark; the lockup
  proportion (mark radius 0.96 × wordmark size, inherited from version 1) is to
  be rechecked for the wider face.
- Beside 15 px interface text the wordmark reads as a separate brand voice.
  Use it on brand surfaces (boot, lock screen, About, installer), not as an
  interface heading.
- Native: the wordmark is not part of the text atlas. A native lockup needs an
  outlined or pre-rendered asset per size.
- Resolved (17 December 2026): the mark's node colours (`#FF4A3D`,
  `#33C46B`, `#2585FF`) differ from Orbitaal's place colours (`#FF5C50`,
  `#42D27F`, `#5AA2FF`), where colour means place. The project owner decided
  that the mark's colours are brand identity colours, a group separate from
  the semantic colours. They never signal place, status or network. The
  static mark preserves the bonded triad
  ([ADR-ORBITAL-BRAND-COLOURS-20261217](../decisions/ADR-ORBITAL-BRAND-COLOURS-20261217.md),
  [DESIGN-SYSTEM.md §22](DESIGN-SYSTEM.md#22-brand-identity-colours-and-semantic-colours)).

## 5. How the mark informs the system

The interface takes a grammar from the mark rather than copies of it.

- **Three bonded parts.** Composition favours three-part groupings: a window is
  title, content and status; Orbit is apps, running work and system status; the
  permission question is who, what and where. Three-part rhythm is a default,
  not a rule that overrides content.
- **Geometry.** The 60° triangle and the −7° lean appear only in identity
  moments: boot, sign-in, the menu button, empty states and progress. Ordinary
  controls stay rectilinear, so the mark stays special.
- **Clearance rings.** A node never touches its bond. The same rule gives
  focus rings and status dots a visible gap from their surface.
- **Icon logic.** System icons are drawn on a 24-unit grid with round joins.
  Where an icon needs an accent it uses a single node-dot, never the full
  triangle. The full mark is reserved for BaryonOS itself. Such a node-dot
  takes a neutral or place colour under the icon rules, never a brand colour
  ([DESIGN-SYSTEM.md §22](DESIGN-SYSTEM.md#22-brand-identity-colours-and-semantic-colours)).
- **Colour.** Superseded on 17 December 2026 by
  [DESIGN-SYSTEM.md §22](DESIGN-SYSTEM.md#22-brand-identity-colours-and-semantic-colours):
  the mark's red, green and blue are brand identity colours, used only on the
  mark, brand surfaces and the pointer. The static mark keeps the bonded
  triad. Direction E can move or temporarily hide constituents. Geometry
  communicates the action independently of colour.
- **Motion.** In the convergence animation the three nodes arrive from three
  orbits, the bond draws, and the blades sweep once (see the design system,
  motion tokens). Loading states reuse the three nodes as a small orbit. Under
  reduced motion the final frame appears with a short fade only.
- **Trust.** Trusted system surfaces (sign-in, lock, permission questions) carry
  the compact mark in a fixed position. This makes them recognisable. It does
  not prove them genuine: an app can imitate pixels, so secrets are only entered
  through the session-service route
  ([DESKTOP-SHELL.md](../implementation/DESKTOP-SHELL.md) §1).

## 6. On the website

**Sharing image.** `docs/pages/assets/share.jpg` is the picture a link to the
site shows elsewhere. It is the dark lockup over the first-light ground of the
site, with no other text, so one picture serves every language. The lockup sits
in the middle square of the picture and stays whole when a service crops to
1:1. No star lies inside the clear space of the lockup: the ground behind the
mark is plain, as §3 asks. `share.svg` is the source. The picture is rendered
from it with

```bash
inkscape docs/pages/assets/share.svg --export-type=png --export-filename=share.png -w 1200 -h 630
magick share.png -strip -sampling-factor 4:4:4 -quality 90 docs/pages/assets/share.jpg
```

A page names it with an absolute address in `og:image`, with
`og:image:width` 1200, `og:image:height` 630 and `og:image:alt` "Baryon OS".
The lockup inside `share.svg` is a copy of the site's
`docs/pages/assets/lockup-dark.svg`; when that lockup changes, the copy changes
with it.

**The four states of a claim.** The site says of each claim how far it is:
Demonstrated, Experimental, Planned or Long-term direction. The word carries
the meaning and is translated with the page. A small mark before it repeats the
state by shape, never by colour: a filled dot, a half-filled dot, a ring and a
dashed ring. Use it as

```html
<strong class="status-mark" data-status="demonstrated">Demonstrated</strong>
```

with `experimental`, `planned` and `direction` for the other three. Any other
value draws no mark. The mark is drawn by `site-4.css` and takes the colour of
the text; one rule is there to keep the four shapes in forced colours, and one
to keep the fills in print. Use it in running text, a list or a table, at 14 px
or larger, not inside a heading or the title of a card. It is not a button, has
no background tile, and never stands without its word. A long word may wrap;
the mark stays before its first word.

**A site without a mark of its own.** A site of the family that has no mark
yet, such as the Autoference site, shows its name as text in the place of the
lockup: `<a class="brand brand-name" href="/">Autoference <small>by Baryon
OS</small></a>`. It never borrows the Baryon OS lockup as its own.

## 7. Regeneration

```bash
python3 -B ui/design/brand/generate_mark.py
```

Requires Python 3 with Pillow and NumPy for the wordmark tracing. The output is
deterministic for a given font file; the Saira hash is pinned in FONTS.md.
