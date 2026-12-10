# S09 catalog v2: service wiring plan

Status: design note, 9 December 2026. It plans step 3 of
[S09-CATALOG-V2.md](S09-CATALOG-V2.md) section 10 (service half). It is not an
implementation and changes no criterion.

## 1. Starting point

The host pieces are separate, unwired functions in `services/destination`:

| Piece | Function | Spec |
|---|---|---|
| v2 copy codec and validator | `catalog::v2::{decode, CopyV2::encode}` | 5.1, 5.2 |
| v2 mount rule and upgrade check | `catalog::v2::{mount_rule, upgrade_of, one_transition}` | 3.3, 5.3 |
| pre-write transition check | `catalog_transitions_v2` | 5.3 |
| bounded region write | `device::write_within` | 5.6 |
| SEAL backup-time field rule | `wire::seal_time`, `catalog::v2::time_valid` | 4.1, 5.4 |
| META record encoder | `wire::meta_record` | 5.4 |
| DELETE and RECORD-VERIFY field rules | `wire::control_v2_fields` | 5.4, 6 |

The service still reads and writes v1 only. `wire::validate` answers `NoSys`
for operations 12 to 14. Wiring starts only when every piece above is on `main`.

## 2. Slices

Each slice is one draft PR from `main`, landed before the next one starts.
None of them is stacked.

| Slice | Content | Negative tests (host) |
|---|---|---|
| W1 | Mount v2 copies through the mount rule; the service keeps writing v1; a catalog mounted from a v2 copy refuses CREATE, APPEND, SEAL and FORMAT with `Access` -5 (as in the safe path) until W2, because a v1 commit over a v2 copy is the downgrade I1 forbids; INFO `offset` 2 in every mount state | N-V1 to N-V6, the INFO row of N-V20; U2-window and v2-pair writes refused with no device write |
| W2 | Upgrade commit, SEAL v2 with backup time, the owner taken from the higher copy | N-V7, N-V14, the SEAL rows of N-V20 |
| W3 | META (op 13) wherever LIST is admitted | the META rows of N-V20 |
| W4 | RECORD-VERIFY (op 14) and the per-instance VERIFY proof | N-V15 |
| W5 | DELETE (op 12): MARK, erase, REMOVE, the retention guard, the safe path | N-V8, N-V11, N-V16, N-V19, the lane rows of N-V20 |
| W6 | Native stages after the CI owner's pins (O6) | native N-V7, N-V8, N-V16 |

## 3. Binding review conditions

B's conditions from the reviews of #911, #916, #927 and #930 apply to these
slices:

| ID | Condition | Enforced at | Test | Slice |
|---|---|---|---|---|
| B-1 | FNV-64 detects tearing, not tampering | Threat-model paragraph in S09-DESTINATION-SERVICE.md. A writer with device access is out of scope, and no integrity claim is made against one. | none (a claim limit) | W1 |
| B-2 | SEAL takes the owner from the higher copy | The SEAL transition copies `owner` from the decoded higher copy, never from the request or the lower copy | lower copy with a different owner: the committed SEAL keeps the higher owner | W2 |
| B-3 | Blank never auto-formats a scope that holds data | Mount never writes. A blank candidate needs an explicit FORMAT on the control lane, refused in the safe path. | blank catalog area over nonzero data sectors: no device write, blank-candidate reply | W1 |
| B-W1-1 | A v2-mounted catalog is never overwritten with a v1 copy | The gate refusal and the single catalog write path (`write_copy`) both refuse while the mounted copy is v2 | every opcode on every lane kind with a v2-sourced mount: no device write; torn v2 beside v1: the commit targets the torn slot first and the v1 copy stays byte-identical | W1 |
| B-4 | `write_within` trusts `region.end <= scope` | The region comes from a decoded copy, and a scope check runs before every call | region past the scope: refused, no write | W2, W5 |
| B-927-1 | `control_lane` comes from the kernel-bound endpoint (`meta.lane`), never from a request field | The META handler passes `meta.lane == CONTROL` | META on an operation lane gets verified 0 whatever the header holds | W3 |
| B-930-1 | Ops 12 and 14 are admitted only together with the check 6 control-lane list (`Access` -5 on an operation lane) | One change adds them to `validate`, to the control list of check 6 and to the safe-path refusal | lane rows of N-V20, N-V19 | W4, W5 |
| B-930-2 | The DELETE owner ID is checked per origin and is never a principal | Authority comes from the lane and the portal PID. The owner ID is only compared per S09-OWNER-BINDING.md 6. | a matching owner ID on an operation lane is still `Access` | W5 |
| B-930-3 | The N-V16 guard needs native evidence before acceptance | Native stage in W6; S09 stays open until then | native N-V16 | W6 |

## 4. Evidence limits

Host tests and mutants show the logic only. Migration of real v1 media and
runtime integration need their own native evidence (spec section 10 step 4).
Physical tests remain deferred (owner decision of 9 December 2026). No
criterion or score changes until native acceptance.
