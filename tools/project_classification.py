#!/usr/bin/env python3
"""Conservatively classify and synchronise existing GitHub Projects V2 items.

Work Type and Subsystem come only from unambiguous conventional title prefixes
and explicit labels; existing values are never overwritten. Priority, Effort and
planning dates remain specialist-owned. This writer only supports project
single-select fields.

Terminal GitHub facts win: a merged PR or an issue explicitly closed as completed
becomes Done; other closed items become Closed. Existing nonterminal statuses
remain specialist-owned. Draft flags and an explicit ``blocked`` label only
initialise empty statuses or reset a terminal status after reopening. Project
Status is organisational only; it never replaces a GitHub Actions result.

Open issues and pull requests of the repository that are missing from the
project are added (bounded per run). Nothing is added when the project scan was
truncated, so the dry-run and apply outputs stay exact. No issue, PR, label or
milestone is modified.

Afterwards a read-only hygiene report lists open pull requests that miss a
per-PR integrity duty of docs/handoffs/README.md (labels, milestone, issue link,
D3 assessment file), and open issues that miss labels, a milestone or a Priority.
Both kinds also need an assignee and a project item with Status, Subsystem and
Work Type (owner governance decision of 17 December 2026). It only reports: it
never changes the exit code, and it prints issue and pull request numbers and fixed
rule names, never their text. A list cut off by a GraphQL page limit reports the
affected rule as unknown, never as missing.
"""

import argparse
import json
import os
import re
import sys
from urllib import error, request


TYPE_PREFIXES = {
    "feat": "Feature",
    "fix": "Bug",
    "security": "Security",
    "refactor": "Refactor",
    "test": "Test",
    "docs": "Documentation",
    "chore": "Maintenance",
    "build": "Maintenance",
    "ci": "Maintenance",
    "research": "Research",
}
SUBSYSTEM_SCOPES = {
    "kernel": "Kernel",
    "memory": "Memory",
    "scheduler": "Scheduler",
    "ipc": "IPC",
    "security": "Security",
    "storage": "Storage",
    "volume": "Storage",
    "services": "Services",
    "service": "Services",
    "hw": "Hardware",
    "hardware": "Hardware",
    "drivers": "Hardware",
    "net": "Networking",
    "network": "Networking",
    "networking": "Networking",
    "ui": "UI",
    "veld": "UI",
    "materiaal": "UI",
    "toolchain": "Toolchain",
    "cargo": "Toolchain",
    "ci": "CI/CD",
    "ci-cd": "CI/CD",
    "docs": "Documentation",
    "documentation": "Documentation",
}
TITLE_PATTERN = re.compile(
    r"^\s*(feat|fix|security|refactor|test|docs|chore|build|ci|research)"
    r"(?:\(([a-z0-9_.-]+)\))?!?:", re.IGNORECASE
)

STATUS_FIELD = "Status"
BLOCKED_LABELS = {"blocked", "status:blocked"}
# Open items keep every selected nonterminal status, including Blocked.
# Removing a label or changing draft state is not a specialist's status decision.
CORRECTABLE_OPEN_STATUSES = {"", "done", "closed"}
# Candidate option names in order of preference; the first existing one wins.
STATUS_CANDIDATES = {
    "todo": ("Backlog", "Todo", "To do"),
    "in progress": ("In Progress",),
    "in review": ("In Review", "In Progress"),
    "blocked": ("Blocked",),
    "done": ("Done",),
    "closed": ("Closed",),
}
MAX_ADDS_PER_RUN = 50

ITEM_FRAGMENT = """
fragment ClassificationItem on ProjectV2Item {
  id
  content {
    __typename
    ... on Issue {
      id number title state stateReason repository { nameWithOwner }
      labels(first: 50) { nodes { name } }
    }
    ... on PullRequest {
      id number title state isDraft repository { nameWithOwner }
      labels(first: 50) { nodes { name } }
    }
  }
  fieldValues(first: 40) {
    pageInfo { hasNextPage }
    nodes {
      ... on ProjectV2ItemFieldSingleSelectValue {
        name
        field { ... on ProjectV2SingleSelectField { name } }
      }
    }
  }
}
"""

ITEM_QUERY = """
query($item: ID!) {
  node(id: $item) {
    ...ClassificationItem
  }
}
""" + ITEM_FRAGMENT

PROJECT_QUERY = """
query($org: String!, $number: Int!, $cursor: String) {
  organization(login: $org) {
    projectV2(number: $number) {
      id
      fields(first: 50) {
        nodes {
          ... on ProjectV2SingleSelectField {
            id
            name
            options { id name }
          }
        }
      }
      items(first: 50, after: $cursor) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          ...ClassificationItem
        }
      }
    }
  }
}
""" + ITEM_FRAGMENT

CONTENT_QUERY = """
query($content: ID!) {
  node(id: $content) {
    ... on Issue { id state repository { nameWithOwner } }
    ... on PullRequest { id state repository { nameWithOwner } }
  }
}
"""

OPEN_CONTENT_QUERY = """
query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    %s(states: OPEN, first: 100, after: $cursor) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes { id number }
    }
  }
}
"""

HYGIENE_QUERY = """
query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    %s(states: OPEN, first: 50, after: $cursor) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title isDraft body
        author { __typename }
        milestone { number }
        labels(first: 50) { totalCount nodes { name } }
        files(first: 100) { totalCount nodes { path } }
        assignees { totalCount }
        projectItems(first: 20) {
          totalCount
          nodes {
            project { number owner { ... on Organization { login } } }
            fieldValues(first: 30) { totalCount nodes { ... on ProjectV2ItemFieldSingleSelectValue {
              name field { ... on ProjectV2SingleSelectField { name } } } } }
          }
        }
      }
    }
  }
}
"""
ISSUE_HYGIENE_QUERY = """
query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    %s(states: OPEN, first: 50, after: $cursor) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title
        author { __typename }
        milestone { number }
        labels(first: 50) { totalCount nodes { name } }
        issueFieldValues(first: 20) { totalCount nodes { ... on IssueFieldSingleSelectValue {
          name field { ... on IssueFieldSingleSelect { name } } } } }
        assignees { totalCount }
        projectItems(first: 20) {
          totalCount
          nodes {
            project { number owner { ... on Organization { login } } }
            fieldValues(first: 30) { totalCount nodes { ... on ProjectV2ItemFieldSingleSelectValue {
              name field { ... on ProjectV2SingleSelectField { name } } } } }
          }
        }
      }
    }
  }
}
"""
# Project #5 board duties (owner governance decision of 17 December 2026).
BOARD_FIELDS = (("Status", "status"), ("Subsystem", "subsystem"), ("Work Type", "work-type"))
# Per-PR integrity duties 2, 4 and 7 (docs/handoffs/README.md); Closes/Fixes/Resolves also link.
LINK_PATTERN = re.compile(
    r"\b(?:refs|part of|closes|fixes|resolves)\s+([\w.-]+/[\w.-]+)?#\d+", re.IGNORECASE)
ASSESSMENT_PATTERN = re.compile(r"docs/progress/assessments/[^/]+\.json")

UPDATE_QUERY = """
mutation($project: ID!, $item: ID!, $field: ID!, $option: String!) {
  updateProjectV2ItemFieldValue(input: {
    projectId: $project, itemId: $item, fieldId: $field,
    value: { singleSelectOptionId: $option }
  }) { projectV2Item { id } }
}
"""

ADD_QUERY = """
mutation($project: ID!, $content: ID!) {
  addProjectV2ItemById(input: { projectId: $project, contentId: $content }) {
    item { id }
  }
}
"""


def unique(values):
    """Return a value only if all recognized signals agree."""
    values = set(values)
    return next(iter(values)) if len(values) == 1 else None


def classify(title, labels):
    """Compute suggestions, without estimating effort or inferring urgency."""
    suggestions = {}
    type_values, subsystem_values = [], []
    match = TITLE_PATTERN.match(title or "")
    if match:
        prefix, scope = (part.lower() if part else None for part in match.groups())
        type_values.append(TYPE_PREFIXES[prefix])
        if scope in SUBSYSTEM_SCOPES:
            subsystem_values.append(SUBSYSTEM_SCOPES[scope])
        elif not scope and prefix in ("ci", "docs"):
            subsystem_values.append("CI/CD" if prefix == "ci" else "Documentation")

    for label in labels:
        label = label.lower().strip()
        if label.startswith("type:"):
            value = label.split(":", 1)[1].strip()
            if value in (name.lower() for name in TYPE_PREFIXES.values()):
                type_values.append(next(name for name in TYPE_PREFIXES.values()
                                        if name.lower() == value))
        elif label.startswith(("subsystem:", "area:")):
            scope = label.split(":", 1)[1].strip()
            if scope in SUBSYSTEM_SCOPES:
                subsystem_values.append(SUBSYSTEM_SCOPES[scope])

    for field, values in (
        ("Work Type", type_values),
        ("Subsystem", subsystem_values),
    ):
        chosen = unique(values)
        if chosen is not None:
            suggestions[field] = chosen
    return suggestions


def derive_status(content, labels, current):
    """Return a terminal fact or an initial/reopened status key, or None.

    ``current`` is the item's present Status option name ("" when empty).
    """
    kind = content.get("__typename")
    state = content.get("state")
    current = (current or "").casefold()
    blocked = any(label.lower().strip() in BLOCKED_LABELS for label in labels)
    if kind == "PullRequest":
        if state == "MERGED":
            return "done"
        if state == "CLOSED":
            return "closed"
        if state != "OPEN" or current not in CORRECTABLE_OPEN_STATUSES:
            return None
        if blocked:
            return "blocked"
        return "in progress" if content.get("isDraft") else "in review"
    if kind == "Issue":
        if state == "CLOSED":
            return "done" if content.get("stateReason") == "COMPLETED" else "closed"
        if state != "OPEN" or current not in CORRECTABLE_OPEN_STATUSES:
            return None
        if blocked:
            return "blocked"
        return "todo"
    return None


def resolve_option(field, key):
    """Return the first existing option for a managed status key."""
    for candidate in STATUS_CANDIDATES.get(key, ()):
        for option in field["options"]:
            if option["name"].casefold() == candidate.casefold():
                return option
    return None


def proposed_updates(item, fields):
    content = item.get("content")
    if not content:
        return []
    if item["fieldValues"]["pageInfo"]["hasNextPage"]:
        raise RuntimeError("Cannot infer empty fields from an incomplete item")
    labels = [node["name"] for node in (content.get("labels") or {}).get("nodes", [])
              if node]
    suggested = classify(content.get("title", ""), labels)
    current = {
        node["field"]["name"]: node["name"] for node in item["fieldValues"]["nodes"]
        if node and node.get("field") and node.get("name")
    }
    updates = []
    for name, desired in suggested.items():
        if name in current or name not in fields:
            continue
        field = fields[name]
        option = next((o for o in field["options"]
                       if o["name"].casefold() == desired.casefold()), None)
        if option:
            updates.append((name, desired, field["id"], option["id"]))

    if STATUS_FIELD in fields:
        present = current.get(STATUS_FIELD, "")
        key = derive_status(content, labels, present)
        option = resolve_option(fields[STATUS_FIELD], key) if key else None
        if option and option["name"].casefold() != present.casefold():
            updates.append((STATUS_FIELD, option["name"],
                            fields[STATUS_FIELD]["id"], option["id"]))
    return updates


def missing_content(project_content_ids, open_items):
    """Open repository items absent from the project, in a stable order."""
    seen, missing = set(project_content_ids), []
    for node in open_items:
        if node["id"] not in seen:
            seen.add(node["id"])
            missing.append(node)
    return missing


def board_hygiene(node, project, org="BaryonOS"):
    """Board duties for one issue or PR: (missing, unknown) rule names.

    Only the organisation's own Project #project counts, never a same-number project
    elsewhere. An item list cut off before the project leaves "project" unknown, never
    missing.
    """
    missing, unknown = [], []
    if not (node.get("assignees") or {}).get("totalCount"):
        missing.append("assignee")
    items = node.get("projectItems") or {}
    nodes = [n for n in items.get("nodes") or [] if n]
    item = next((n for n in nodes if (n.get("project") or {}).get("number") == project
                 and ((n["project"].get("owner") or {}).get("login") or "").lower() == org.lower()),
                None)
    if item is None:
        (unknown if items.get("totalCount", 0) > len(nodes) else missing).append("project")
        return missing, unknown
    field_values = item.get("fieldValues") or {}
    returned = field_values.get("nodes") or []  # other value types come back as {}
    values = {(v.get("field") or {}).get("name") for v in returned if v and v.get("name")}
    cut = field_values.get("totalCount", 0) > len(returned)  # a cut list: unknown, not missing
    for field, rule in BOARD_FIELDS:
        if field not in values:
            (unknown if cut else missing).append(rule)
    return missing, unknown


def issue_hygiene(node, project, org="BaryonOS"):
    """Duties an open issue misses: (missing, unknown). Bot issues are exempt.

    Priority is an organisation issue field, so it is checked on issues only; a pull
    request takes its priority from its linked issue.
    """
    if (node.get("author") or {}).get("__typename") == "Bot":
        return [], []
    missing = [] if (node.get("labels") or {}).get("totalCount") else ["labels"]
    if not node.get("milestone"):
        missing.append("milestone")
    field_values = node.get("issueFieldValues") or {}
    returned = field_values.get("nodes") or []  # other field types come back as {}
    board_missing, unknown = board_hygiene(node, project, org)
    if not any(v and (v.get("field") or {}).get("name") == "Priority" and v.get("name")
               for v in returned):
        cut = field_values.get("totalCount", 0) > len(returned)
        (unknown if cut else missing).append("priority")
    return missing + board_missing, unknown


def pr_hygiene(node, project=None, org="BaryonOS", repo="BaryonOS/BaryonOS"):
    """Per-PR duties an open pull request misses: (missing rule names, unknown rule names).

    Bot pull requests are exempt. CI pull requests (a ``ci`` title type or the CI/CD
    subsystem) need no milestone. A cut-off file list leaves the assessment unknown.
    With a project number the board duties of board_hygiene() also apply.
    """
    if (node.get("author") or {}).get("__typename") == "Bot":
        return [], []
    title = node.get("title") or ""
    labels = node.get("labels") or {}
    names = [n["name"] for n in labels.get("nodes") or [] if n]
    match = TITLE_PATTERN.match(title)
    ci = bool(match) and match.group(1).lower() == "ci" or \
        classify(title, names).get("Subsystem") == "CI/CD"
    missing, unknown = [], []
    if not labels.get("totalCount"):
        missing.append("labels")
    if not node.get("milestone") and not ci:
        missing.append("milestone")
    # Only an issue in this repository counts; owner/name comparison is case-insensitive, as on GitHub.
    if not any(m.group(1) is None or m.group(1).lower() == repo.lower()
               for m in LINK_PATTERN.finditer(node.get("body") or "")):
        missing.append("link")
    files = node.get("files") or {}
    paths = [f["path"] for f in files.get("nodes") or [] if f]
    found = any(ASSESSMENT_PATTERN.fullmatch(p) for p in paths)
    if not found and files and files.get("totalCount") == len(paths):
        missing.append("assessment")
    elif not found:  # the file list was cut off or not returned
        unknown.append("assessment")
    if project is not None:
        board_missing, board_unknown = board_hygiene(node, project, org)
        missing += board_missing
        unknown += board_unknown
    return missing, unknown


def print_hygiene(kind, nodes, check):
    flagged = 0
    for node in sorted(nodes, key=lambda n: n["number"]):
        missing, unknown = check(node)
        if missing or unknown:
            flagged += bool(missing)
            draft = " (draft)" if node.get("isDraft") else ""
            parts = [f"missing {', '.join(missing)}"] if missing else []
            parts += [f"unknown {', '.join(unknown)}"] if unknown else []
            print(f"{kind} hygiene #{int(node['number'])}{draft}: {'; '.join(parts)}")
    return flagged


def report_hygiene(token, repo, project=None, org="BaryonOS"):
    """Print the hygiene report; any failure becomes one warning, never an exit code.

    With a project number, open issues are checked too and both kinds get the board duties.
    """
    try:
        nodes = list(open_content(token, repo, "pullRequests", HYGIENE_QUERY))
        flagged = print_hygiene("PR", nodes, lambda n: pr_hygiene(n, project, org, repo))
        print(f"::warning::PR hygiene: {flagged} of {len(nodes)} open pull requests miss a "
              "per-PR duty (report only; docs/handoffs/README.md).")
    except Exception as exc:  # report only: never fail the classification run
        print(f"::warning::PR hygiene report skipped ({type(exc).__name__}).")
    if project is None:
        return
    try:
        nodes = list(open_content(token, repo, "issues", ISSUE_HYGIENE_QUERY))
        flagged = print_hygiene("Issue", nodes, lambda n: issue_hygiene(n, project, org))
        print(f"::warning::Issue hygiene: {flagged} of {len(nodes)} open issues miss a "
              "metadata duty (report only; Project governance of 17 December 2026).")
    except Exception as exc:  # report only: never fail the classification run
        print(f"::warning::Issue hygiene report skipped ({type(exc).__name__}).")


def graphql(token, query, variables):
    req = request.Request(
        "https://api.github.com/graphql",
        data=json.dumps({"query": query, "variables": variables}).encode("utf-8"),
        headers={
            "Authorization": "Bearer " + token,
            "Accept": "application/vnd.github+json",
            "Content-Type": "application/json",
            "User-Agent": "baryon-project-classifier",
        },
        method="POST",
    )
    try:
        with request.urlopen(req, timeout=25) as response:
            result = json.load(response)
    except error.HTTPError as exc:
        raise RuntimeError(f"GitHub GraphQL HTTP {exc.code}") from exc
    if result.get("errors"):
        raise RuntimeError("GitHub GraphQL rejected request: " +
                           "; ".join(e.get("message", "unknown") for e in result["errors"]))
    return result["data"]


class MembershipChanged(RuntimeError):
    """The number of entries changed between two valid page counts."""


def pages(fetch, connection):
    """Check that the cursor chain accounts for every distinct item exactly once."""
    cursor, total = None, None
    cursors, ids = set(), set()
    while True:
        root = fetch(cursor)
        page = root[connection]
        count = page["totalCount"]
        if type(count) is not int or count < 0:
            raise RuntimeError(f"Invalid pagination count for {connection}")
        if total is not None and count != total:
            raise MembershipChanged(f"{connection} count changed from {total} to {count}")
        total = count
        for node in page["nodes"]:
            if not isinstance(node, dict) or not node.get("id") or node["id"] in ids:
                raise RuntimeError("Missing or repeated pagination item")
            ids.add(node["id"])
        info = page["pageInfo"]
        more = info["hasNextPage"]
        if type(more) is not bool or len(ids) > total or more != (len(ids) < total):
            raise RuntimeError("Incomplete pagination")
        if more:
            cursor = info["endCursor"]
            if not page["nodes"] or not cursor or cursor in cursors:
                raise RuntimeError("Pagination cursor missing or repeated")
            cursors.add(cursor)
        yield root
        if not more:
            return


def open_content(token, repo, connection, query=OPEN_CONTENT_QUERY):
    """Yield all open issues or pull requests of one repository."""
    owner, name = repo.split("/", 1)

    def fetch(cursor):
        data = graphql(token, query % connection,
                       {"owner": owner, "name": name, "cursor": cursor})
        repository = data.get("repository")
        if repository is None:
            raise RuntimeError("Repository not found or token lacks read access")
        return repository

    for repository in pages(fetch, connection):
        yield from repository[connection]["nodes"]


def in_repository(content, repo):
    return (content.get("repository") or {}).get("nameWithOwner", "").lower() == repo.lower()


def scan_membership(token, org, repo, number, limit, add_missing):
    def fetch(cursor):
        data = graphql(token, PROJECT_QUERY,
                       {"org": org, "number": number, "cursor": cursor})
        project = (data.get("organization") or {}).get("projectV2")
        if project is None:
            raise RuntimeError("Project not found or token lacks Projects access")
        return project

    seen, updates = 0, []
    content_ids, truncated = set(), False
    for project in pages(fetch, "items"):
        project_id = project["id"]
        fields = {node["name"]: node for node in project["fields"]["nodes"]
                  if node and node.get("name") and "options" in node}
        connection = project["items"]
        for item in connection["nodes"]:
            if limit is not None and seen >= limit:
                truncated = True
                break
            seen += 1
            content = item["content"] or {}
            if content.get("__typename") in ("Issue", "PullRequest") and not content.get("id"):
                raise RuntimeError("Project item lacks a content ID")
            if content.get("id"):
                content_ids.add(content["id"])
            if not in_repository(content, repo):
                continue
            for proposal in proposed_updates(item, fields):
                _, _, field_id, option_id = proposal
                updates.append((content["number"], content["id"], proposal, {
                    "project": project_id, "item": item["id"],
                    "field": field_id, "option": option_id,
                }))
        if truncated or not connection["pageInfo"]["hasNextPage"]:
            break
        if limit is not None and seen >= limit:
            truncated = True  # more pages exist beyond the limit
            break

    missing = []
    if truncated:
        raise RuntimeError("Project scan truncated by --limit")
    if add_missing:
        open_items = list(open_content(token, repo, "issues"))
        open_items += list(open_content(token, repo, "pullRequests"))
        missing = missing_content(content_ids, open_items)
        if len(missing) > MAX_ADDS_PER_RUN:
            print(f"{len(missing)} open items missing; adding the first {MAX_ADDS_PER_RUN}.")
            missing = missing[:MAX_ADDS_PER_RUN]

    return seen, project_id, fields, updates, missing


def run(token, org, repo, number, limit, apply, add_missing=True):
    # Discard the whole read on concurrent changes. Never replay mutations.
    try:
        scan = scan_membership(token, org, repo, number, limit, add_missing)
    except MembershipChanged as exc:
        print(f"{exc}. Restarting the membership scan once.")
        scan = scan_membership(token, org, repo, number, limit, add_missing)

    seen, project_id, fields, updates, missing = scan
    changed = 0
    for number, content_id, proposal, variables in updates:
        field, value, _, _ = proposal
        if apply:
            # A specialist may have changed the item while later pages were read.
            current = graphql(token, ITEM_QUERY, {"item": variables["item"]})["node"]
            if (not current or current["id"] != variables["item"]
                    or (current.get("content") or {}).get("id") != content_id
                    or not in_repository(current["content"], repo)
                    or proposal not in proposed_updates(current, fields)):
                print(f"SKIP #{number}: {field} proposal no longer current")
                continue
        print(f"{'APPLY' if apply else 'DRY-RUN'} #{number}: {field} = {value}")
        if apply:
            graphql(token, UPDATE_QUERY, variables)
            changed += 1
    added = 0
    for node in missing:
        if apply:
            current = graphql(token, CONTENT_QUERY, {"content": node["id"]})["node"]
            if (not current or current.get("id") != node["id"] or current.get("state") != "OPEN"
                    or not in_repository(current, repo)):
                print(f"SKIP #{node['number']}: no longer open in this repository")
                continue
        print(f"{'APPLY' if apply else 'DRY-RUN'} #{node['number']}: add to project")
        if apply:
            graphql(token, ADD_QUERY, {"project": project_id, "content": node["id"]})
            added += 1
    print(f"Scanned {seen} items; suggested {len(updates)}; updated {changed}; "
          f"missing {len(missing)}; added {added}.")
    if not apply:
        print("Dry-run: no project fields or items were modified.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--organization", default="BaryonOS")
    parser.add_argument("--repository", default="BaryonOS/BaryonOS")
    parser.add_argument("--project", type=int, default=5)
    parser.add_argument("--limit", type=int, help="Optional Project scan limit (default: all pages)")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--no-add-missing", action="store_true",
                        help="Do not add open issues/PRs missing from the project")
    parser.add_argument("--skip-without-token", action="store_true",
                        help="Exit 0 with a warning when the token is not configured")
    args = parser.parse_args()
    if args.limit is not None and not 1 <= args.limit <= 1000:
        parser.error("--limit must be between 1 and 1000")
    if args.repository.count("/") != 1:
        parser.error("--repository must be owner/name")
    token = os.environ.get("BARYON_PROJECTS_TOKEN")
    if not token:
        if args.skip_without_token:
            print("::warning::BARYON_PROJECTS_TOKEN is not configured; "
                  "Project synchronisation skipped.")
            return 0
        parser.error("BARYON_PROJECTS_TOKEN is required (Projects read/write permission)")
    code = 0
    try:
        run(token, args.organization, args.repository, args.project, args.limit,
            args.apply, add_missing=not args.no_add_missing)
    except (RuntimeError, error.URLError, KeyError, TypeError) as exc:
        print(f"Project classification failed: {exc}", file=sys.stderr)
        code = 1
    report_hygiene(token, args.repository, args.project, args.organization)
    return code


if __name__ == "__main__":
    sys.exit(main())
