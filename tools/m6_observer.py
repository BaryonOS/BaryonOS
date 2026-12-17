"""Native negative block-observer cases shared by the M6b and M6c harnesses (#1305).

The object or catalog service injects block syscalls that the kernel must reject
without I/O: either while no client request is active, or beside its own live
request. The normal scenario then completes unchanged, so the final journal and
disk image equal the normal case. Values: (observer_denials, rejected calls).
"""
from __future__ import annotations

OBSERVER_CASES = {
    "observer-order": (2, 2),         # FLUSH before any WRITE, WRITE before a request
    "observer-repeat-write": (1, 1),  # exact WRITE replay after its PUT completed
    "observer-repeat-flush": (1, 1),  # FLUSH replay after its PUT completed
    "observer-busy": (0, 2),          # duplicate WRITE and FLUSH while each is pending
    "observer-abi": (0, 3),           # malformed WRITE/FLUSH arguments beside a live WRITE
    "observer-get-abi": (0, 3),       # malformed POLL arguments beside a live WRITE
}


def observer_markers(prefix: str, case: str) -> tuple[str, ...]:
    """Exact guest lines of one observer case in serial order; empty otherwise."""
    if case not in OBSERVER_CASES:
        return ()
    denials, calls = OBSERVER_CASES[case]
    return (f"{prefix}:OBSERVER:DENIALS:{denials}", f"{prefix}:OBSERVER:INVALID_CALLS:{calls}",
            f"{prefix}:OBSERVER:INVALID_NO_IO:PASS")
