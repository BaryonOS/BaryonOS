# N02 acceptance — Configuration and everyday internet

- Date: 2026-12-03 (Europe/Amsterdam)
- Reviewed main: `1264487b7ae5be32b8f499f7b27cae9b065a1a6e`
- Criterion owner: N (evidence delivered to the PR guard, 2026-12-03)
- Acceptance by: PR guard, after an independent read-only verification of every box listed below

## Acceptance condition

Address configuration, name resolution, routes, network transitions, and required
internet protocols work on real authorized connections.

## Interpretation of "real authorized connection"

Owner decision of 2 December 2026, item 1
(https://github.com/BaryonOS/BaryonOS/issues/529#issuecomment-7342171388,
refining issuecomment-7342146552): libslirp NAT through the hosted runner network,
with a real resolver and a real external connection, counts as a real authorized
connection. Recorded as ADR-N02-INTERNET-EGRESS-20261202 in docs/DECISIONS.md.
A physical NIC on an operator network stays in the scope of H02/H04 and milestone M9;
it is not claimed here.

## Verified boxes

| Box | Scope | Source | Hosted native evidence |
|---|---|---|---|
| 1 | DNS timeout refused | #662, merged as 6985dcb0 | merge_group run 47124791779 job 144318794485 and main push run 47133574504 job 144350217328, `native-network-slirp-faults`: "slirp-timeout passed=True raw=33" |
| 2 | Truncated and malformed DNS replies refused (no TCP retry) | #662 | same jobs: "slirp-truncated passed=True raw=33" |
| 3 | Late reply to a timed-out or superseded query never accepted | #662 | same jobs: "slirp-stale passed=True raw=33" |
| 4 | App without a UDP/53 grant gets Access on Resolve | already on main | main push run 46076326000 at 0276a05a, jobs 140765008005 and 140765008102 |
| 5 | Native HTTP to one authorized internet destination | #692 (99ebae84), #724 (5e46e5d9, tested head 14034f68) | merge_group run 47124791779 job 144318794495 `native-network-internet` on 5e46e5d9: "N02 native DHCP (slirp-internet) passed=True raw=33"; also green on main push run 47133574504 and merge_group runs 47129281367 and 47130434653 |
| 6 | Link down/up on the libslirp uplink with re-lease and re-resolution | #701, merged as 677fb264 | main push run 47133574504 job 144350217328 on 21e8163c: "slirp-link passed=True raw=33"; also in merge_group run 47124791779 |
| 7 | Meaning of real authorized connection | owner decision, see above | not applicable |

## Box 5 report content

Artifact `native-network-internet-evidence-reports` from run 47124791779, file
`network-dhcp-slirp-internet-report.json`, sha256
`4b05c066d0b522d99645c6d6a5a4be364e2c876c4a90808dcd20b99880dfa094`,
`source_commit` 5e46e5d9, `raw_qemu_exit` 33, `passed` true.

- One native TCP HTTP GET from the guest to 1.1.1.1:80: one connection, request
  accepted, 381 bytes, HTTP status 301 recorded and not followed. App counters record
  status 301, destination 0x01010101, port 80.
- DNS through 1.1.1.1: example.com answered (rcode 0); missing.invalid answered NXDOMAIN.
- Host-side negative egress probes refused: 1.0.0.1:80, 1.1.1.1:443, 8.8.8.8:443,
  the link-local cloud metadata address on port 80, 168.63.129.16, private ranges and IPv6. The positive probe
  1.1.1.1:53/udp answered.

## Limits

- Box 2 covers one truncated and one malformed reply, both refused; DNS over TCP is not implemented.
- The report records a `pcap_sha256`, but the artifact holds no pcap file; the wire
  facts above come from the report's parsed `wire` section.
- The log of box 4 was not re-read; that box relies on the existing reviewed row.
- Physical NIC, operator network, IPv6 and further protocols (TLS is N03) are outside this criterion's accepted scope.
- Hosted QEMU evidence only; no physical-hardware test and no human audit.
