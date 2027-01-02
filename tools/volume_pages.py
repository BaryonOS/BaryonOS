"""Read the newest clean v7 root of the cold installation fixture.

The caller checks the table seals and compares the returned allocation set
with all record and map claims. No damaged page is recovered here.
"""

import hashlib
import struct

import volume_disk as disk


META_FIRST = 896
TAIL = 4056
BLOCKS_PER_PAGE = (TAIL - 24) * 8
PLACE_PAGES = 15 * disk.TRAILER * 8


def _layout(sectors: int) -> tuple[int, int, int]:
    """Return record page capacity, first content sector and block count."""
    total = min((sectors - disk.DATA_START) // disk.CHUNK_SECTORS, 0xffff_ffff)
    documents = min(65535, max(512, (sectors + 127) // 128))
    records = (documents + 4) // 5
    rest = total - META_FIRST - 2 * records
    # Each free-map page needs two places of its own.
    maps = min((rest + BLOCKS_PER_PAGE + 1) // (BLOCKS_PER_PAGE + 2), PLACE_PAGES - records)
    content = META_FIRST + 2 * (records + maps)
    blocks = min(total - content, maps * BLOCKS_PER_PAGE)
    if blocks < 512:
        raise ValueError("partition too small for a v7 volume")
    return records, disk.DATA_START + content * disk.CHUNK_SECTORS, blocks


def _listed(payload: bytes, used: set[int]) -> dict[int, int]:
    count, = struct.unpack_from("<H", payload, 480)
    if count > 48 or any(payload[count * 10:480]) or any(payload[482:disk.TRAILER]):
        raise ValueError("invalid v7 page list size or padding")
    result = {}
    previous = -1
    for number, checksum in struct.iter_unpack("<HQ", payload[:count * 10]):
        if number <= previous or number not in used:
            raise ValueError("invalid v7 page list order or page number")
        previous = number
        result[number] = checksum
    return result


def _seal(page: bytes, number: int, kind: int, seed: int) -> tuple[int, int]:
    magic, actual, reserved, index, generation = struct.unpack_from("<8sHHIQ", page)
    checksum, = struct.unpack_from("<Q", page, TAIL)
    if (magic != b"BRYNPAGE" or actual != kind or reserved or index != number
            or not generation or checksum != disk.fnv(page[:TAIL], seed)
            or any(page[TAIL + 8:]) or (kind == 1 and any(page[4024:TAIL]))):
        raise ValueError(f"invalid v7 page {number}")
    return generation, checksum


def root_layout(sectors: int, generation: int, header: bytes, root: list[bytes]):
    """Validate either root without following the older copy into reused pages."""
    if len(header) != 36 or len(root) != 16 or any(len(s) != disk.SECTOR for s in root):
        raise ValueError("invalid v7 root size")
    volume, size, records, free, repairing = struct.unpack("<16sQIII", header)
    if not any(volume) or size != sectors or repairing or not 0 < generation < 1 << 64:
        raise ValueError("invalid or repairing v7 root")
    first_map, content, blocks = _layout(sectors)
    # Store::create populates records 0 through 32 and one free map. The
    # cold saves of document 0 never grow either set, even on a large disk.
    if (records, free) != (7, 1):
        raise ValueError("v7 page counts outside the fresh cold fixture")
    used = {*range(records), first_map}
    places = int.from_bytes(b"".join(s[:disk.TRAILER] for s in root[:-1]), "little")
    if places & ~sum(1 << number for number in used):
        raise ValueError("v7 place bit set for an unused page")
    listed = _listed(root[-1], used)
    return first_map, content, blocks, used, places, listed


def pages(read, sectors: int, generation: int, header: bytes,
          root: list[bytes], *, power_cut: bool = False,
          cut_copies: dict[int, dict[str, str | bool]] | None = None) -> tuple[list[bytes], set[int], int, int]:
    """Read both places of each active page using volume-relative sectors.

    After a power cut the other place may hold any part of an unfinished change.
    When supplied, cut_copies records those exact inactive copies at that cut;
    later clean checks tolerate unchanged residue. Store::clean may also zero a
    sealed future copy, but only with that page's active bytes unchanged."""
    first_map, content, blocks, used, places, listed = root_layout(sectors, generation, header, root)
    seed = disk.fnv(header[:16])
    active = []
    versions = {}
    for number in sorted(used):
        kind = 1 if number < first_map else 2
        second = (places >> number) & 1
        first = disk.DATA_START + (META_FIRST + 2 * number) * disk.CHUNK_SECTORS
        current = read(first + second * disk.CHUNK_SECTORS, disk.CHUNK_SECTORS)
        other_at = first + (1 - second) * disk.CHUNK_SECTORS
        other = read(other_at, disk.CHUNK_SECTORS)
        if len(current) != disk.CHUNK or len(other) != disk.CHUNK:
            raise ValueError("short v7 page read")
        version, checksum = _seal(current, number, kind, seed)
        if version > generation or listed.get(number, checksum) != checksum:
            raise ValueError(f"v7 page {number} disagrees with its root")
        if power_cut:
            if cut_copies is not None and any(other):
                try:
                    future = _seal(other, number, kind, seed)[0] > generation
                except ValueError:
                    future = False
                cut_copies[other_at] = dict(sha256=hashlib.sha256(other).hexdigest(),
                                            active_sha256=hashlib.sha256(current).hexdigest(), future=future)
        else:
            try:
                if any(other):
                    older, _ = _seal(other, number, kind, seed)
                    if older >= version:
                        raise ValueError(f"stale v7 page {number}")
                elif version != 1 or not second:
                    raise ValueError(f"missing prior copy of v7 page {number}")
            except ValueError:
                saved = cut_copies.get(other_at, {}) if cut_copies is not None else {}
                same_active = saved.get("active_sha256") == hashlib.sha256(current).hexdigest()
                unchanged = same_active and saved.get("sha256") == hashlib.sha256(other).hexdigest()
                # Store::scan(clean=true) invalidates an uncommitted future copy before a new write.
                cleaned = same_active and saved.get("future") is True and not any(other)
                if not unchanged and not cleaned:
                    raise
        versions[number] = version
        active.append(current)

    # A commit in another domain leaves the last page list in place.
    # The second formatting commit publishes an empty list.
    latest = max(versions.values())
    # The root that a repair at the start writes has an empty list too.
    if listed or latest > 1 and not power_cut:
        if listed.keys() != {n for n, v in versions.items() if v == latest}:
            raise ValueError("v7 page list disagrees with the newest page writes")

    bitmap = active.pop()[24:TAIL]
    if int.from_bytes(bitmap, "little").bit_length() > blocks:
        raise ValueError("v7 free map marks a block beyond the volume")
    allocated = {8 * i + bit for i, byte in enumerate(bitmap) if byte
                 for bit in range(8) if byte & (1 << bit)}
    return active, allocated, content, blocks
