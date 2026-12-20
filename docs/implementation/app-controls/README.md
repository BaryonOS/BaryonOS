# Application controls and recovery scenarios

The [professional tasks](../SUITE-TASKS.md) and [product cases](../PRODUCT-TASKS.md)
determine ownership, sequencing and acceptance. This study helps locate controls
inside those applications. Each route combines a reference interaction, a proposed
location, selectable options and a recovery check. Proposals remain subject to
design review and native verification.

## Finding a control

The English tables below are the canonical design proposals. Read the
[route table](routes.csv) first. Each row gives the task, parent route,
reference location, control type, proposed location and expected behaviour.
Use the [choice table](choices.csv) for individual controls. Parent links
allow existing tasks to absorb refinements without a second implementation.
Where an existing release requirement applies, it remains authoritative.

1. Find the existing task ID in the [task index](tasks.csv).
   The first 707 entries cover the original 32 applications. The 43 browser
   scenarios and 113 research scenarios remain distinct from the release rows.
2. Follow its route in the [choice table](choices.csv). The last two digits
   identify a choice within the route. Read the source interaction and proposed
   destination separately. The rows in [routes.csv](routes.csv) identify parent
   routes so the same command can serve multiple entry points.
3. Check keyboard access and conditional states in the [localized source index](nl/Verborgen-bediening.csv).
   A hidden control, a dialog launcher, an initially disabled command and a setting
   with unknown visibility describe different situations. Establish the activation
   condition before adding a button. A schema value alone cannot establish one.
4. Reuse the [shared scenarios](shared.csv) for interruption, access
   and recovery. Record results with the existing task. A second menu entry for
   the same action does not need a separate implementation.

## Five additional areas

The [22 comparison profiles](profiles.csv) describe alternative interaction
patterns for five areas. The 33 earlier areas also have three refinements each.

| Area | Routes | Choices | Example of expected behaviour to investigate |
|---|---:|---:|---|
| Calculator | 25 | 248 | Changing a parameter updates the graph, table and accessible point reader. A discontinuity breaks the curve. |
| Haven | 20 | 159 | Show provenance and required permissions before installation. Preserve the existing version on an interrupted update. |
| Settings | 27 | 235 | Search and category navigation reach the same control. Identify its scope and allow recovery from an unusable display mode. |
| Local assistance | 17 | 131 | Eight profiles inform one comparison. Distinguish temporary context, saved information, a proposed action and permission to execute it. |
| Plain text editor | 24 | 193 | Separate profile, window and document preferences. Preserve line endings, offer a decoding preview and compare a recovery copy before overwriting. See the [editor study](TEXT-EDITOR.md). |

Keep private documents out of history and persistent recovery. Local assistance
operates on the device without network access. Software and model downloads have
separate permissions. Installation does not grant file, device or network access.
Retain existing grants within their bounds and seek permission at a new boundary.

## Reference material

The [localized reading guide](nl/Leeswijzer.md) and [offline viewer](nl/Bedieningsatlas.html)
present the Dutch material. Open the viewer locally in a recent browser.
Filtering and search use embedded data. An explicit source link opens the
publisher’s site. Source codes identify the supporting pattern. The design
proposals can extend beyond observed behaviour. Unknown visibility remains
unverified. A source label alone cannot establish feature parity.

Use a nearby control for common actions, menus for infrequent actions, a side
panel for repeated adjustments and a dialog for a bounded decision. Provide
a keyboard alternative to pointer actions. Show which profile, device or
document is affected. Check empty, busy, successful, denied, interrupted and
recovery states. Preserve input and focus on errors. Include magnification,
screen reader use, silent operation and loss of connectivity.

Local translation assistance used the Dutch-to-English language data from
[OPUS-MT](https://huggingface.co/Helsinki-NLP/opus-mt-nl-en) by Jörg Tiedemann
and Santhosh Thottingal (2020), distributed in
[package 1.8](https://argos-net.com/v1/translate-nl_en-1_8.argosmodel).
The model is credited under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The English tables include terminology edits. The translation model is not
distributed here. Suggested control names still need contextual language review.

## Verification

The second study on 20 December 2026 covers 441 routes and 3,685 choices.
The 1,539 additional choices comprise 573 refinements and 966 choices across
the five areas. The offline document includes 38 application registers and one
shared register. Its 108,092 grouped entries include headings, repetitions,
technical definitions and shortcut references. They cannot establish a count
of distinct implemented features.

The [browser pages](browser.csv) and [observations](nl/Browsermetingen.csv)
retain the earlier clean-session sample. Of 372 observations, 359 have
positions. The diagrams are schematic. Source codes in the document link to
the reference materials. Of 934 further candidate addresses, 887 were readable
by the collection method. Another 4,048 indexed addresses fell outside that
selection. Coverage varies by edition, locale, hardware and configuration.

English tables use comma-separated UTF-8. Localized exports use UTF-8 with a byte order mark and semicolon separators.
The offline document can be checked against the tables from the repository root
with the standard library.

```sh
python3 -B - <<'PY'
import csv, json
from pathlib import Path

root = Path("docs/implementation/app-controls/nl")
def rows(name):
    with (root / name).open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream, delimiter=";"))

page = (root / "Bedieningsatlas.html").read_text(encoding="utf-8")
data = json.loads(next(line[8:-1] for line in page.splitlines() if line.startswith("const M=")))
tasks = rows("Taakkoppeling.csv")
choices = rows("Keuzes-38.csv")
paths = {r[1]: r for r in data["routes"]}
assert len(paths) == len(data["routes"]) == 441
assert len(tasks) == len(data["tasks"]) == 863
assert len(choices) == len({row["Route"] for row in choices}) == 3685
for row, task in zip(tasks, data["tasks"]):
    assert [row["ID"], row["App"]] == task[:2]
    assert row["Routes"].split() == [k for k, r in paths.items() if row["ID"] in r[2]]
for row in choices:
    key, index = row["Route"].rsplit(".", 1)
    route = paths[key]
    assert row["App"] == route[0] and 1 <= int(index) <= len(route[6])
    assert row["Keuze"] == route[6][int(index) - 1]
    assert row["Oorspronkelijke route"] == data["more"].get(key, [""])[0]
delta = [r for r in choices if r["Route"].rsplit(".", 1)[0] in data["more"]]
assert len(delta) == 1539 and delta == rows("Aanvullingen.csv")
def english(name):
    with (root.parent / name).open(encoding="utf-8", newline="") as stream:
        return list(csv.DictReader(stream))

routes = english("routes.csv")
assert [r["Route"] for r in routes] == list(paths)
assert [c["Choice ID"] for c in english("choices.csv")] == [c["Route"] for c in choices]
assert [t["Task"] for t in english("tasks.csv")] == [t["ID"] for t in tasks]
for row in routes:
    key = row["Route"]
    assert row["Tasks"].split() == paths[key][2]
    assert row["Parent route"] == data["more"].get(key, [""])[0]
assert len(english("profiles.csv")) == 22
assert len(english("shared.csv")) == 9
assert len(english("browser.csv")) == 75
PY
```
