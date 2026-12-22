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
3. Check keyboard access and conditional states in the reference interaction.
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

The `F` codes in the tables identify supporting sources in a separate research
index. That index is not part of this repository, so the codes cannot be
resolved here. The design proposals can extend beyond observed behaviour.
Unknown visibility remains unverified. A source label alone cannot establish
feature parity.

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
These counts describe design proposals. They cannot establish a count of
distinct implemented features. The [browser pages](browser.csv) come from an
earlier clean-session sample. Coverage varies by edition, locale, hardware
and configuration.

The tables use comma-separated UTF-8. Check their links from the repository
root with the standard library.

```sh
python3 -B - <<'PY'
import csv
from pathlib import Path

def table(name, key, count):
    path = Path("docs/implementation/app-controls") / name
    with path.open(encoding="utf-8", newline="") as stream:
        rows = {row[key]: row for row in csv.DictReader(stream)}
    assert len(rows) == count, (name, len(rows))
    return rows

routes = table("routes.csv", "Route", 441)
tasks = table("tasks.csv", "Task", 863)
for name, row in routes.items():
    assert not row["Parent route"] or row["Parent route"] in routes, name
    assert all(name in tasks[task]["Routes"].split() for task in row["Tasks"].split()), name
for name, row in tasks.items():
    assert all(name in routes[route]["Tasks"].split() for route in row["Routes"].split()), name
for name, row in table("choices.csv", "Choice ID", 3685).items():
    assert row["Area"] == routes[name.rsplit(".", 1)[0]]["Area"], name
for name, row in table("browser.csv", "Page", 75).items():
    assert row["Route"] in routes, name
table("shared.csv", "Check", 9)
table("profiles.csv", "Reference pattern", 22)
PY
```
