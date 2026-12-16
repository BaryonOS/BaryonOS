# Licensing and scope

Baryon OS is proprietary software. The project owner reserves all rights it
holds in the contents of this repository, except as stated in this file.

## Transition commit

The **transition commit** is the commit that introduced this version of
`LICENSING.md` on the default branch. The **cut-off commit** is the last commit
on the default branch before the transition commit. Both can be identified from
the Git history of this file.

## Current terms

From the transition commit onward:

- changes to project-owned files, and project-owned files that were not covered
  by the Mozilla Public License 2.0 (MPL-2.0) before the transition commit, are
  not licensed under MPL-2.0 or any other open-source licence;
- viewing and forking on GitHub are governed by the GitHub Terms of Service;
- any other use requires a written licence from the project owner, such as a
  published Baryon OS preview or commercial licence.

## Earlier MPL-2.0 grant (unchanged)

Before the transition commit, project-owned files listed in
[MPL-2.0-FILES.txt](MPL-2.0-FILES.txt) were made available under MPL-2.0. The
licence text is in [docs/legal/MPL-2.0.txt](docs/legal/MPL-2.0.txt).

- Every version of a listed file that was published in this repository up to
  and including the cut-off commit remains available under MPL-2.0 on its own
  terms. Nothing in this file revokes, narrows or replaces that grant.
- `MPL-2.0-FILES.txt` is a closed historical record. Its content at the cut-off
  commit defines the earlier scope. Lines added after the cut-off commit grant
  nothing.
- A file version that itself carries an MPL-2.0 notice, such as
  `SPDX-License-Identifier: MPL-2.0`, is available under MPL-2.0 in that
  version. These notices are removed from project-owned files separately; new
  files must not carry them.
- The Token Guard developer tool in [`plugins/token-guard/`](plugins/token-guard/)
  is not part of Baryon OS. It remains available under its own MPL-2.0
  [licence file](plugins/token-guard/LICENSE) until the project owner decides
  otherwise.

## Third-party material

Third-party code, vendored dependencies, fonts, firmware and other assets keep
their own terms. This file does not change them. See
[THIRD-PARTY.md](THIRD-PARTY.md) and the component-specific third-party
documentation.

## Contributions

New contributions are made for the project owner and are not licensed under
MPL-2.0. Contributions from persons other than the project owner are not
accepted until contributor terms are published. Reused code or assets require a
separate provenance and licence review before they are added.

## Distribution

Anyone distributing a version of a file that is available under MPL-2.0 remains
responsible for complying with MPL-2.0 and with the notices required by the
third-party components included in that distribution. A repository licence is
not a release SBOM or a distribution approval.

## Trademarks

No right to the **Baryon OS** name, logos or other marks is granted.
