#!/usr/bin/env python3
"""Render the fixed 100-point OS roadmap; check by default, never run OS tests."""
from __future__ import annotations

import argparse
from collections import Counter
import datetime as dt
import html
import json
import math
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "docs/progress.json"
# One file per task or pull request that leaves the score unchanged (ADR-PROGRESS-ASSESSMENTS-20261125):
# parallel pull requests add distinct files instead of rewriting the shared assessment object.
ASSESSMENTS = "docs/progress/assessments"
ASSESSMENT_FILE = re.compile(r"(\d{4}-\d{2}-\d{2})-[a-z0-9][a-z0-9-]{0,80}\.json")
ASSESSMENT_MAX_BYTES = 16 * 1024
ASSESSMENT_KEYS = {"date", "source_commit", "assessment_basis", "branch", "task", "previous_score", "summary"}
# Optional since CI-PROG-1 P2 (owner, 27 Nov 2026): the criteria whose delivery_review rows the task
# changed. A name for --check-rows only, never proof of ownership or authorisation.
ASSESSMENT_OPTIONAL_KEYS = {"criteria"}
# CI-PROG-1 P1: --check-rows compares delivery_review rows with a base commit (advisory report).
ROW_TEXT_FIELDS = ("description", "observation", "remaining")
ROW_MARKER = re.compile(r"updated (\d{4}-\d{2}-\d{2}) @([0-9a-f]{7,40})\b")  # ADR-PROGRESS-OWN-ROWS-20261127
REVIEW_HEADER_KEYS = ("method_version", "date", "source_commit", "scope")
GUARD_ONLY_KEYS = ("schema_version", "rubric_version", "assessment", "tracks")
README_MARKERS = ("<!-- OS-PROGRESS:BEGIN -->", "<!-- OS-PROGRESS:END -->")
RUBRIC_MARKERS = ("<!-- OS-RUBRIC:BEGIN -->", "<!-- OS-RUBRIC:END -->")
IMPLEMENTATION_STATES = ("implemented", "partial", "missing", "unknown")
EVIDENCE_LEVELS = ("source", "host", "target", "native", "hardware", "human")
EVIDENCE_LABELS = {
    "source": "Source inspection", "host": "Host tests", "target": "Target build",
    "native": "Native QEMU", "hardware": "Physical hardware", "human": "Human evaluation",
}


def require(condition: bool, message: str) -> None:
    """Raise ValueError when a progress invariant is not satisfied."""
    if not condition:
        raise ValueError(message)


def integer(value: object, low: int, high: int) -> bool:
    """Return whether value is a non-boolean integer inside the inclusive range."""
    return type(value) is int and low <= value <= high


def label(value: object) -> bool:
    """Return whether value is safe for the compact Markdown progress tables."""
    return isinstance(value, str) and bool(value.strip()) and not any(c in value for c in "\n\r|<>")


def repository_path(path: object) -> bool:
    """Require a canonical relative POSIX path suitable for Markdown links."""
    return (isinstance(path, str) and re.fullmatch(r"[A-Za-z0-9_./-]+", path) is not None
            and all(part not in ("", ".", "..") for part in path.split("/")))


def evidence_path(path: object) -> bool:
    """Accept existing repository files, never traversal or symlink escapes."""
    if not repository_path(path):
        return False
    target = (ROOT / path).resolve()
    return target.is_relative_to(ROOT) and target.is_file()


def review_reference(value: object) -> bool:
    """Allow local evidence or explicit GitHub source/run/PR references."""
    if evidence_path(value):
        return True
    if not isinstance(value, str):
        return False
    blob = re.fullmatch(r"https://github\.com/BaryonOS/BaryonOS/blob/[0-9a-f]{40}/(.+)", value)
    if blob:
        return repository_path(blob[1])
    return re.fullmatch(
        r"https://github\.com/BaryonOS/BaryonOS/(?:actions/runs/[0-9]+(?:/job/[0-9]+)?"
        r"|pull/[0-9]+(?:#issuecomment-[0-9]+)?)", value
    ) is not None


def validate_delivery_review(data: dict) -> None:
    """Check the descriptive inventory without assigning acceptance points."""
    review = data["delivery_review"]
    require(type(review["method_version"]) is int and review["method_version"] == 1,
            "Unknown delivery review method")
    require(dt.date.fromisoformat(review["date"]).isoformat() == review["date"],
            "Review date must use YYYY-MM-DD")
    require(re.fullmatch(r"[0-9a-f]{40}", review["source_commit"]) is not None,
            "Review source commit is missing")
    require(label(review["scope"]), "Review scope is missing")
    criteria = review["criteria"]
    require(isinstance(criteria, list) and bool(criteria), "No reviewed criteria")
    gates = {gate["id"]: gate for track in data["tracks"] for gate in track["gates"]}
    seen: set[str] = set()
    for criterion in criteria:
        cid = criterion["id"]
        require(cid in gates and cid not in seen, "Unknown or duplicate reviewed criterion")
        seen.add(cid)
        require(label(criterion["remaining"]), f"{cid}: missing acceptance gap")
        requirements = criterion["requirements"]
        require(isinstance(requirements, list) and bool(requirements), f"{cid}: no reviewed requirements")
        descriptions: set[str] = set()
        for item in requirements:
            for field in ("description", "observation", "remaining"):
                require(label(item[field]), f"{cid}: invalid requirement {field}")
            require(item["description"] not in descriptions, f"{cid}: duplicate requirement")
            descriptions.add(item["description"])
            require(item["implementation"] in IMPLEMENTATION_STATES, f"{cid}: invalid implementation state")
            levels = item["verification"]
            require(isinstance(levels, list) and len(levels) == len(set(levels))
                    and all(level in EVIDENCE_LEVELS for level in levels),
                    f"{cid}: invalid or duplicate evidence level")
            refs = item["evidence"]
            require(isinstance(refs, list) and all(review_reference(ref) for ref in refs),
                    f"{cid}: missing or invalid review reference")
            require(not levels or bool(refs), f"{cid}: evidence level without a reference")
            require(item["implementation"] not in ("implemented", "partial") or bool(refs),
                    f"{cid}: implementation claim without a reference")
    require({cid for cid, gate in gates.items() if gate["status"] == "open"} <= seen,
            "An open criterion is missing from the delivery review")


def load_progress() -> dict:
    """Load and validate the canonical fixed 100-point progress register."""
    data = json.loads(DATA.read_text(encoding="utf-8"))
    require(data.get("schema_version") == 1, "Unknown progress.json schema version")
    require(integer(data.get("rubric_version"), 1, 1000), "Invalid rubric version")
    validate_assessment(data["assessment"])
    tracks = data["tracks"]
    require(isinstance(tracks, list) and bool(tracks), "No rubric tracks")
    identifiers: set[str] = set()
    total = 0
    for track in tracks:
        require(label(track["title"]), "Invalid track title")
        require(re.fullmatch(r"[A-Z]", track["id"]) is not None, "Invalid track ID")
        require(track["id"] not in identifiers, "Duplicate track ID")
        identifiers.add(track["id"])
        require(integer(track["points"], 1, 100), "Invalid track weight")
        subtotal = 0
        for gate in track["gates"]:
            require(re.fullmatch(track["id"] + r"[0-9]{2}", gate["id"]) is not None, "Invalid criterion ID")
            require(gate["id"] not in identifiers, "Duplicate criterion ID")
            identifiers.add(gate["id"])
            require(integer(gate["points"], 1, 100), "Invalid criterion weight")
            require(label(gate["title"]) and label(gate["acceptance"]), "Invalid criterion text")
            require(gate["status"] in ("open", "accepted"), "Status must be open or accepted")
            evidence = gate["evidence"]
            require(isinstance(evidence, list), "Evidence must be a list")
            require(gate["status"] != "accepted" or bool(evidence), f"{gate['id']}: no points without an evidence reference")
            for path in evidence:
                require(evidence_path(path), f"Missing/invalid evidence file: {path}")
            subtotal += gate["points"]
        require(subtotal == track["points"], f"{track['id']}: criterion weights do not add up to the track weight")
        total += subtotal
    require(total == 100, f"Rubric totals {total}; exactly 100 required")
    validate_delivery_review(data)
    data["task_assessments"] = load_task_assessments(data)
    return data


def validate_assessment(assessment: dict, where: str = "") -> None:
    """Apply the assessment rules to the register header and to every task assessment file."""
    require(dt.date.fromisoformat(assessment["date"]).isoformat() == assessment["date"], where + "Date must use YYYY-MM-DD")
    require(re.fullmatch(r"[0-9a-f]{40}", assessment["source_commit"]) is not None, where + "Full source commit is missing")
    for key in ("branch", "task", "summary"):
        require(label(assessment[key]), f"{where}Invalid assessment field: {key}")
    require(assessment["previous_score"] is None or integer(assessment["previous_score"], 0, 100),
            where + "Invalid previous score")
    require("assessment_basis" not in assessment or label(assessment["assessment_basis"]),
            where + "Invalid assessment field: assessment_basis")


def unique_keys(pairs: list) -> dict:
    """Reject duplicate JSON keys instead of silently keeping the last one."""
    keys = [key for key, _ in pairs]
    require(len(keys) == len(set(keys)), "Duplicate key in assessment file")
    return dict(pairs)


def load_task_assessments(data: dict) -> list[dict]:
    """Validate docs/progress/assessments/*.json: the header rules, plus file-level traceability.

    A task file records a task that left the score unchanged, so its score must be an integer.
    Like the header's previous_score it is the recorded value, not recomputed: tying it to the
    current score would turn main red whenever a score change merges after a newer task file.
    Files never change the score or the generated views.
    """
    folder = ROOT / ASSESSMENTS
    if not folder.exists() and not folder.is_symlink():
        return []
    require(folder.is_dir() and not folder.is_symlink(), "Assessment directory is not a plain directory")
    gates = {gate["id"] for track in data["tracks"] for gate in track["gates"]}
    records = []
    for path in sorted(folder.iterdir()):
        where = f"{path.relative_to(ROOT)}: "
        match = ASSESSMENT_FILE.fullmatch(path.name)
        require(match is not None, where + "name must be YYYY-MM-DD-<lowercase-slug>.json")
        require(path.is_file() and not path.is_symlink(), where + "must be a regular file")
        require(path.stat().st_size <= ASSESSMENT_MAX_BYTES, f"{where}larger than {ASSESSMENT_MAX_BYTES} bytes")
        record = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_keys)
        require(isinstance(record, dict) and ASSESSMENT_KEYS <= set(record) <= ASSESSMENT_KEYS | ASSESSMENT_OPTIONAL_KEYS,
                where + "fields must be exactly " + ", ".join(sorted(ASSESSMENT_KEYS))
                + " (optional: " + ", ".join(sorted(ASSESSMENT_OPTIONAL_KEYS)) + ")")
        validate_assessment(record, where)
        if "criteria" in record:
            named = record["criteria"]
            require(isinstance(named, list) and bool(named) and len(named) == len(set(named))
                    and all(cid in gates for cid in named), where + "criteria must list distinct criterion IDs")
        require(record["date"] == match[1], where + "file name date differs from the assessment date")
        require(integer(record["previous_score"], 0, 100), where + "a task assessment records the unchanged score")
        records.append(record)
    return records


def score(track: dict) -> int:
    """Return accepted points for one product track."""
    return sum(g["points"] for g in track["gates"] if g["status"] == "accepted")


def total_score(data: dict) -> int:
    """Return accepted points across all product tracks."""
    return sum(score(track) for track in data["tracks"])


def assessment_delta(data: dict) -> str:
    """Describe the score change recorded by the current assessment."""
    previous = data["assessment"]["previous_score"]
    current = total_score(data)
    if previous is None:
        return f"Initial measurement: **{current}%**."
    delta = current - previous
    return f"This task: **{previous}% → {current}% ({delta:+d} percentage point)**."


def delivery_counts(data: dict) -> tuple[Counter, Counter]:
    """Count scoped observations; these counts are never acceptance weights."""
    items = [item for criterion in data["delivery_review"]["criteria"]
             for item in criterion["requirements"]]
    return (Counter(item["implementation"] for item in items),
            Counter(level for item in items for level in item["verification"]))


def delivery_summary(data: dict) -> str:
    """Expose three distinct views without a speculative completion percentage."""
    review = data["delivery_review"]
    implementation, verification = delivery_counts(data)
    count = len(review["criteria"])
    return f"""| View | Recorded result |
|---|---|
| Formal acceptance, whole roadmap | **{total_score(data)}/100 weighted points** |
| Implementation, {count} reassessed criteria | **{implementation['implemented']} implemented**, {implementation['partial']} partial, {implementation['missing']} missing, {implementation['unknown']} unknown scoped requirements |
| Verification, same inventory | **{verification['native']} requirements with native QEMU evidence**; {verification['host']} with host-test evidence; {verification['target']} with target-build evidence; {verification['hardware']} with physical-hardware evidence; {verification['human']} with human-evaluation evidence |

Implementation and verification are a descriptive snapshot from **{review['date']}**, source [`{review['source_commit'][:7]}`](https://github.com/BaryonOS/BaryonOS/tree/{review['source_commit']}). Requirements differ in size, and evidence levels can overlap. These counts are not percentages of OS completion or proof that a whole criterion is accepted."""


def markdown_text(value: str) -> str:
    """Render review prose literally; links belong in explicit evidence fields."""
    return re.sub(r"([\\`*_[\]~!])", r"\\\1", value)


def readme_block(data: dict) -> str:
    """Render the compact README progress section from the canonical rubric."""
    current = total_score(data)
    return f"""{README_MARKERS[0]}
<a id="voortgang-naar-een-volwaardig-zelfstandig-os"></a>
## Progress toward a complete independent OS

![Baryon OS: {current}% of the fixed product roadmap](docs/assets/progress.svg)

**{current}/100 weighted acceptance points.** This is a planning metric for demonstrably accepted functionality, not a time estimate, security guarantee, or claim of parity with existing operating systems.

{delivery_summary(data)}

[Implementation, verification and remaining gaps](docs/PROGRESS.md#implementation-and-verification-snapshot) · [Acceptance criteria](docs/PROGRESS.md#fixed-criteria-register) · [Current project status](docs/PROJECT-STATE.md)
{README_MARKERS[1]}"""


def delivery_block(data: dict) -> str:
    """Render evidence and remaining work for each reviewed acceptance clause."""
    review = data["delivery_review"]
    gates = {gate["id"]: gate for track in data["tracks"] for gate in track["gates"]}
    chunks = ["## Implementation and verification snapshot", "", markdown_text(review["scope"]), "",
              delivery_summary(data), "",
              "Only the fixed register above awards points. An implemented host core or native fixture "
              "can satisfy its stated slice while the product criterion remains open. Source inspection "
              "and target compilation are not executed native tests. Missing evidence is not a pass.", ""]
    for criterion in review["criteria"]:
        gate = gates[criterion["id"]]
        chunks.extend([f"### {gate['id']} — {gate['title']}", "",
                       f"**Remaining acceptance:** {markdown_text(criterion['remaining'])}", "",
                       "| Scoped requirement | Implementation | Recorded verification and observation | Remaining work |",
                       "|---|---|---|---|"])
        for item in criterion["requirements"]:
            levels = ", ".join(EVIDENCE_LABELS[level] for level in item["verification"]) or "No execution evidence"
            source_prefix = f"https://github.com/BaryonOS/BaryonOS/blob/{review['source_commit']}/"
            links = " · ".join(f"[{index + 1}]({ref if ref.startswith('https://') else source_prefix + ref})"
                               for index, ref in enumerate(item["evidence"]))
            observation = f"**{levels}.** {markdown_text(item['observation'])}" + (f" {links}" if links else "")
            chunks.append(f"| {markdown_text(item['description'])} | {item['implementation'].capitalize()} | {observation} | {markdown_text(item['remaining'])} |")
        chunks.append("")
    return "\n".join(chunks)


def rubric_block(data: dict) -> str:
    """Render the generated criteria register, including the current total score."""
    chunks = [RUBRIC_MARKERS[0], f"**Current score: {total_score(data)}/100.**", ""]
    for track in data["tracks"]:
        chunks.append(f"### {track['id']} — {track['title']} ({score(track)}/{track['points']})\n")
        chunks.append("| Criterion | Points | Status | Acceptance and evidence |\n|---|---:|---|---|")
        for gate in track["gates"]:
            state = "Accepted" if gate["status"] == "accepted" else "Open"
            links = " · ".join(f"[evidence {i + 1}](../{path})" for i, path in enumerate(gate["evidence"]))
            acceptance = gate["acceptance"] + (" " + links if links else "")
            chunks.append(f"| **{gate['id']} — {gate['title']}** | {gate['points']} | {state} | {acceptance} |")
        chunks.append("")
    chunks.extend([delivery_block(data), RUBRIC_MARKERS[1]])
    return "\n".join(chunks)


def svg(data: dict) -> str:
    """Render the local progress graphic from the canonical rubric (Orbitaal identity)."""

    current = total_score(data)
    date = html.escape(data["assessment"]["date"])
    fraction = current / 100
    # Orbit gauge: the arc starts at the top and runs clockwise; a light blade marks its leading edge.
    cx, cy, r = 136, 128, 86
    circumference = 2 * math.pi * r
    arc = circumference * fraction
    angle = math.radians(-90 + 360 * fraction)
    bx1, by1 = cx + (r - 11) * math.cos(angle), cy + (r - 11) * math.sin(angle)
    bx2, by2 = cx + (r + 11) * math.cos(angle), cy + (r + 11) * math.sin(angle)
    # Linear track with the design-system progress treatment: muted fill ending in a 3 px blade.
    track_x, track_w = 286, 626
    fill_w = track_w * fraction
    blade_x = track_x + max(0.0, min(fill_w - 3, track_w - 3))
    ticks = "".join(
        f'<text x="{track_x + track_w * step / 4:.1f}" y="200">{step * 25}%</text>' for step in range(5)
    )
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 960 256" role="img" aria-labelledby="title description">
  <title id="title">Baryon OS: {current}% of the fixed product roadmap</title>
  <desc id="description">{current} of 100 weighted acceptance points. Zero means no fully accepted criterion; one hundred means a complete independent OS on supported hardware. Assessed on {date}. Partial implementation is reported separately. Not a time or security score.</desc>
  <defs>
    <radialGradient id="p-space" cx=".18" cy=".45" r=".9"><stop offset="0" stop-color="#121A2C"/><stop offset=".6" stop-color="#090B12"/><stop offset="1" stop-color="#05060A"/></radialGradient>
    <linearGradient id="p-silver" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#F4F6F9"/><stop offset=".55" stop-color="#D7DCE3"/><stop offset="1" stop-color="#A7B0BC"/></linearGradient>
    <filter id="p-glow" x="-1" y="-1" width="3" height="3"><feGaussianBlur stdDeviation="3"/><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter>
    <mask id="p-clear" maskUnits="userSpaceOnUse"><rect x="-10000" y="-10000" width="20000" height="20000" fill="#fff"/><circle cx="436.02" cy="220.99" r="135.80" fill="#000"/><circle cx="800.85" cy="705.13" r="135.80" fill="#000"/><circle cx="199.15" cy="779.01" r="135.80" fill="#000"/></mask>
  </defs>
  <rect width="960" height="256" rx="16" fill="url(#p-space)"/>
  <rect x=".5" y=".5" width="959" height="255" rx="15.5" fill="none" stroke="#232A47"/>
  <circle cx="{cx}" cy="{cy}" r="{r + 22}" fill="none" stroke="#232A47" stroke-dasharray="2 7"/>
  <circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="#1A1F38" stroke-width="12"/>
  <circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="url(#p-silver)" stroke-width="12" stroke-dasharray="{arc:.2f} {circumference:.2f}" transform="rotate(-90 {cx} {cy})"/>
  <line x1="{bx1:.2f}" y1="{by1:.2f}" x2="{bx2:.2f}" y2="{by2:.2f}" stroke="#E6EBF5" stroke-width="3" stroke-linecap="round" filter="url(#p-glow)"/>
  <text x="{cx}" y="{cy + 14}" fill="#EEF1F8" font-family="Inter,system-ui,sans-serif" font-size="44" font-weight="600" text-anchor="middle" font-variant-numeric="tabular-nums">{current}%</text>
  <text x="{cx}" y="{cy + 38}" fill="#A9B2CB" font-family="Inter,system-ui,sans-serif" font-size="12" text-anchor="middle" letter-spacing="1.5">ACCEPTED</text>
  <g transform="translate(286 30) scale(.026)"><g fill="url(#p-silver)" mask="url(#p-clear)"><path fill-rule="evenodd" d="M444.55,290.47 736.41,677.78 255.05,736.89Z M465.02,457.21 581.77,612.14 389.23,635.78Z"/></g><circle cx="436.02" cy="220.99" r="103.95" fill="#FF4A3D"/><circle cx="800.85" cy="705.13" r="103.95" fill="#2585FF"/><circle cx="199.15" cy="779.01" r="103.95" fill="#33C46B"/></g>
  <text x="324" y="50" fill="#A9B2CB" font-family="Inter,system-ui,sans-serif" font-size="13" font-weight="600" letter-spacing="2">BARYON OS · INDEPENDENT KERNEL · INDEPENDENT PRODUCT</text>
  <text x="286" y="98" fill="#EEF1F8" font-family="Inter,system-ui,sans-serif" font-size="24" font-weight="600">From independent kernel to daily-use OS</text>
  <text x="286" y="126" fill="#A9B2CB" font-family="Inter,system-ui,sans-serif" font-size="15">{current} / 100 acceptance points · reassessed {date}</text>
  <rect x="{track_x}" y="160" width="{track_w}" height="10" rx="5" fill="#1A1F38"/>
  <rect x="{track_x}" y="160" width="{fill_w:.2f}" height="10" rx="5" fill="#A9B2CB"/>
  <rect x="{blade_x:.2f}" y="157" width="3" height="16" rx="1.5" fill="#E6EBF5" filter="url(#p-glow)"/>
  <g fill="#9BA2BC" font-family="Inter,system-ui,sans-serif" font-size="12" text-anchor="middle" font-variant-numeric="tabular-nums">{ticks}</g>
  <text x="286" y="234" fill="#9BA2BC" font-family="Inter,system-ui,sans-serif" font-size="13">No criteria accepted</text>
  <text x="912" y="234" fill="#9BA2BC" font-family="Inter,system-ui,sans-serif" font-size="13" text-anchor="end">Complete independent OS</text>
</svg>
'''


def replace_block(path: Path, markers: tuple[str, str], block: str) -> str:
    """Replace exactly one generated marker block in a UTF-8 text file."""
    text = path.read_text(encoding="utf-8")
    begin, end = markers
    require(text.count(begin) == 1 and text.count(end) == 1, f"{path.name}: expected exactly one marker pair")
    start = text.index(begin)
    stop = text.index(end)
    require(start < stop, f"{path.name}: reversed markers")
    return text[:start] + block + text[stop + len(end):]


def age_warning(data: dict, today: dt.date) -> str:
    """Return an advisory line for open criteria not reviewed for over two weeks; never a gate."""
    review = data["delivery_review"]
    still_open = {gate["id"] for track in data["tracks"] for gate in track["gates"] if gate["status"] == "open"}
    old = [row["id"] for row in review["criteria"] if row["id"] in still_open and (today - max(
        dt.date.fromisoformat(day) for day in
        [review["date"], *(mark[:10] for item in (row, *row["requirements"]) for mark in row_markers(item))])).days > 14]
    return ("::warning title=Progress review (advisory)::Not reviewed for more than 14 days: "
            + ", ".join(old) if old else "")


def git(*args: str) -> subprocess.CompletedProcess:
    """Run a read-only git query in the repository root."""
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False)


def criterion_label(value: object) -> str:
    """Print only well-formed criterion IDs; reports never echo row text."""
    return value if isinstance(value, str) and re.fullmatch(r"[A-Z][0-9]{2}", value) else "invalid-id"


def row_markers(item: dict | None) -> set[str]:
    """Return the valid `updated YYYY-MM-DD @<sha>` markers in a row's text fields."""
    found = set()
    for field in ROW_TEXT_FIELDS if item else ():
        for date, sha in ROW_MARKER.findall(str(item.get(field, ""))):
            try:
                if dt.date.fromisoformat(date).isoformat() == date:
                    found.add(f"{date} @{sha}")
            except ValueError:  # not a calendar date: this marker is invalid, keep scanning
                continue
    return found


def added_assessment_criteria(base: str) -> set[str]:
    """Union of the optional `criteria` of assessment files absent at base (also on merge_group composites)."""
    listed = git("ls-tree", "--name-only", base, ASSESSMENTS + "/")
    require(listed.returncode == 0, "base assessment list unreadable")
    at_base = {Path(name).name for name in listed.stdout.splitlines()}
    folder = ROOT / ASSESSMENTS
    named: set[str] = set()
    for path in sorted(folder.glob("*.json")) if folder.is_dir() else ():
        if path.name not in at_base:
            criteria = json.loads(path.read_text(encoding="utf-8")).get("criteria", [])
            if isinstance(criteria, list):
                named.update(cid for cid in criteria if isinstance(cid, str))
    return named


def row_findings(base: dict, head: dict, named: set[str]) -> tuple[list[str], list[str]]:
    """Compare two registers; return changed criterion IDs and findings as fixed rule names plus IDs."""
    findings = [f"guard-only-change: {key}" for key in GUARD_ONLY_KEYS if base.get(key) != head.get(key)]
    old_review, new_review = base["delivery_review"], head["delivery_review"]
    findings += [f"header-changed: delivery_review.{key}" for key in REVIEW_HEADER_KEYS
                 if old_review.get(key) != new_review.get(key)]
    old = {c["id"]: c for c in old_review["criteria"]}
    new = {c["id"]: c for c in new_review["criteria"]}
    changed = sorted((cid for cid in old.keys() | new.keys() if old.get(cid) != new.get(cid)), key=str)
    source = new_review["source_commit"]
    # Local evidence renders as blob/<header source_commit>/<path> (delivery_block); a commit absent
    # from this clone (shallow, or orphaned by a squash merge) is unknown, never missing.
    have_source = (isinstance(source, str) and re.fullmatch(r"[0-9a-f]{40}", source) is not None
                   and git("cat-file", "-e", source + "^{commit}").returncode == 0)
    for cid in changed:
        label_ = criterion_label(cid)
        if cid not in named:
            findings.append(f"criterion-not-named-in-added-assessment: {label_}")
        if cid not in new:
            findings.append(f"criterion-removed: {label_}")
            continue
        base_rows = old.get(cid, {}).get("requirements", [])
        before = {item["description"]: item for item in base_rows}
        # Fresh means absent from every base row of the criterion, so a renamed row cannot reuse its old marker.
        base_markers = set().union(*map(row_markers, base_rows))
        for index, item in enumerate(new[cid]["requirements"], 1):
            prior = before.get(item["description"])
            if item == prior:
                continue
            where = f"{label_} row {index}"
            if not row_markers(item) - base_markers:
                findings.append(f"row-without-new-updated-marker: {where}")
            added = [ref for ref in item["evidence"]
                     if not ref.startswith("https://") and ref not in (prior or {}).get("evidence", [])]
            if added and not have_source:
                findings.append(f"evidence-source-commit-unknown: {where}")
            elif any(git("cat-file", "-e", f"{source}:{ref}").returncode != 0 for ref in added):
                findings.append(f"evidence-not-at-source-commit: {where}")
    return [criterion_label(cid) for cid in changed], findings


def report_rows(base: str) -> int:
    """CI-PROG-1 P1 advisory report: exit 1 with findings, 0 without; a report failure is never a gate."""
    try:
        require(re.fullmatch(r"[0-9a-f]{7,40}", base) is not None, "base must be a hexadecimal commit")
        shown = git("show", f"{base}:docs/progress.json")
        require(shown.returncode == 0, "base register unreadable")
        changed, findings = row_findings(json.loads(shown.stdout), json.loads(DATA.read_text(encoding="utf-8")),
                                         added_assessment_criteria(base))
    except Exception as exc:  # advisory by design (owner, 27 Nov 2026): report, never block
        print(f"Progress row report skipped ({type(exc).__name__}).")
        return 0
    print(f"Progress row report (advisory, CI-PROG-1) against {base[:12]}: changed criteria: "
          f"{', '.join(changed) or 'none'}; {len(findings)} finding(s). Named criteria are not proof of ownership.")
    for finding in findings:
        print(f"- {finding}")
    return 1 if findings else 0


def main() -> int:
    """Check or update the generated progress views."""
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="Check rubric, evidence references, and generated views (default)")
    mode.add_argument("--write", action="store_true", help="Update README, criteria table, and local SVG")
    mode.add_argument("--check-rows", action="store_true",
                      help="Advisory: report delivery_review row changes against --base (ADR-PROGRESS-OWN-ROWS-20261127)")
    parser.add_argument("--base", help="Base commit for --check-rows")
    args = parser.parse_args()
    if args.check_rows:
        if not args.base:
            parser.error("--check-rows needs --base <commit>")
        return report_rows(args.base)
    try:
        data = load_progress()
        outputs = {
            ROOT / "README.md": replace_block(ROOT / "README.md", README_MARKERS, readme_block(data)),
            ROOT / "docs/PROGRESS.md": replace_block(ROOT / "docs/PROGRESS.md", RUBRIC_MARKERS, rubric_block(data)),
            ROOT / "docs/assets/progress.svg": svg(data),
        }
        stale = [path for path, content in outputs.items() if not path.is_file() or path.read_text(encoding="utf-8") != content]
        if args.write:
            for path in stale:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(outputs[path], encoding="utf-8")
        elif stale:
            print("Stale progress view: " + ", ".join(str(p.relative_to(ROOT)) for p in stale), file=sys.stderr)
            print("Review docs/progress.json and run tools/progress.py --write.", file=sys.stderr)
            return 1
        print(f"Baryon OS: {total_score(data)}/100 points ({total_score(data)}%); rubric v{data['rubric_version']}; "
              f"{len(data['task_assessments'])} task assessment file(s); {'updated' if args.write else 'consistent'}.")
        if warning := age_warning(data, dt.date.today()):
            print(warning)
        print("This checks calculation, references, and generated views; it does not run native tests or assess evidence content.")
        return 0
    except (ValueError, KeyError, TypeError, OSError) as exc:
        print(f"Progress check rejected: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
