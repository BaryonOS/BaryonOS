# s09-destination-core-20261123

Review records for S09. Sanitisation note (2026-12-02T12:57Z): the local account's home
path and account name were replaced in place with the placeholders `<home>/`
and `<user>` under the C1 route of the owner sanitisation decision
(#667 issuecomment-7342729293). No other byte changed. These files are not
hash-bound: they are listed in no `SHA256SUMS` or manifest, the SHA-256 and git
blob ID of their prior bytes appear nowhere in the tree, and no signature or
accepted criterion cites them. The prior bytes stay verifiable at commit
`6985dcb07a562acf2b6ebaf21a673bab6ae39881`. This is a sanitised file, not the original.

Changed files: `CODE-REVIEW-O14-O16-1.md`, `CODE-REVIEW-O14-O16-2.md`, `CODE-REVIEW-O17-O18.md`, `CODE-REVIEW-REV3.md`.
