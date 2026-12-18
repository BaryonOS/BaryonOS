//! What a device holds before the volume service may treat it as its own
//! (#1209). Detection only: nothing here formats, repairs, erases or implies
//! read or write support for the detected format. Offsets and magics follow
//! the util-linux 2.41.3 libblkid superblock probers unless noted.
use crate::SECTOR;

/// Device sectors read inside an unclaimed scope (see `scope`), each holding
/// one primary or secondary signature location:
/// 8: Linux md v1.2 superblock at 4 KiB.
/// 32, 64, 128, 256: LUKS2 secondary headers at 16, 32, 64 and 128 KiB.
/// 128: Btrfs primary superblock at 64 KiB (magic at 0x40).
/// 256, 264: ZFS uberblocks 0 and 4 of label 0 (128 and 132 KiB).
pub const SCOPE_SECTORS: [u64; 6] = [8, 32, 64, 128, 256, 264];

/// Device sectors 0 to 3 are the head (`head`); the volume scope starts at
/// this device sector, so scope index `i` is device sector `HEAD_SECTORS + i`.
pub const HEAD_SECTORS: u64 = 4;

/// A recognised on-disk format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Gpt = 1,
    Mbr = 2,
    Ext = 3,
    Luks = 4,
    Xfs = 5,
    Lvm2 = 6,
    Btrfs = 7,
    Ntfs = 8,
    Fat = 9,
    ExFat = 10,
    Apfs = 11,
    HfsPlus = 12,
    BitLocker = 13,
    Zfs = 14,
    LinuxRaid = 15,
}

/// The five states the owner decision on #1209 keeps apart. Only `Blank` may
/// ever become ours, and absence of a signature alone is never `Blank`: every
/// inspected byte must be zero and every read must have succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Blank,
    Foreign(Kind),
    /// Non-zero data with no recognised signature.
    Unknown,
    /// A recognised format whose metadata is inconsistent.
    Corrupt(Kind),
    /// A read failed: what the device holds is not known.
    Unreadable,
}

impl Content {
    /// Report word for the kernel evidence: state in bits 0..8 (2 blank,
    /// 1 foreign, 3 unknown, 4 corrupt, 5 unreadable), kind in bits 8..16.
    pub fn code(self) -> u64 {
        match self {
            Self::Blank => 2,
            Self::Foreign(kind) => 1 | (kind as u64) << 8,
            Self::Unknown => 3,
            Self::Corrupt(kind) => 4 | (kind as u64) << 8,
            Self::Unreadable => 5,
        }
    }
}

const GPT: &[u8; 8] = b"EFI PART";
const LUKS: &[u8; 6] = b"LUKS\xba\xbe";
const LUKS2_SECONDARY: &[u8; 6] = b"SKUL\xba\xbe";
const MD: u32 = 0xa92b_4efc;
const ZFS_UBERBLOCK: u64 = 0x00ba_b10c;

/// Classify device sectors 0 to 3. Boot-sector file systems are checked
/// before the bare `55 AA` MBR test, because they carry it too.
pub fn head(sectors: &[[u8; SECTOR]; 4]) -> Content {
    let [s0, s1, s2, _] = sectors;
    let fat16 = [b"FAT12   ", b"FAT16   ", b"FAT     "]
        .iter()
        .any(|name| s0[0x36..0x3e] == name[..]);
    let kind = if s0[3..11] == *b"-FVE-FS-" {
        // Vista/7 BitLocker. To Go volumes ("MSWIN4.1") look like FAT and
        // are refused under that name.
        Some(Kind::BitLocker)
    } else if s0[3..11] == *b"NTFS    " {
        Some(Kind::Ntfs)
    } else if s0[3..11] == *b"EXFAT   " {
        Some(Kind::ExFat)
    } else if s0[0x52..0x5a] == *b"FAT32   " || fat16 {
        Some(Kind::Fat)
    } else if s0[32..36] == *b"NXSB" {
        Some(Kind::Apfs)
    } else if s0[..4] == *b"XFSB" {
        Some(Kind::Xfs)
    } else if s0[..6] == *LUKS {
        Some(Kind::Luks)
    } else if le32(s0, 0) == MD {
        // md v1.1 superblock at the start of the device.
        Some(Kind::LinuxRaid)
    } else if s1[..8] == *GPT {
        return if primary_gpt_header_valid(s1) {
            Content::Foreign(Kind::Gpt)
        } else {
            Content::Corrupt(Kind::Gpt)
        };
    } else if s0[510..] == [0x55, 0xAA] {
        // A protective MBR (type 0xEE) promises a GPT header in sector 1.
        if (0..4).any(|entry| s0[0x1BE + 16 * entry + 4] == 0xEE) {
            return Content::Corrupt(Kind::Gpt);
        }
        Some(Kind::Mbr)
    } else if s2[0x38..0x3A] == [0x53, 0xEF] {
        // ext2/3/4 superblock at 1 KiB.
        Some(Kind::Ext)
    } else if s2[..2] == *b"H+" || s2[..2] == *b"HX" {
        // HFS+/HFSX volume header at 1 KiB.
        Some(Kind::HfsPlus)
    } else if sectors.iter().any(|sector| sector[..8] == *b"LABELONE") {
        Some(Kind::Lvm2)
    } else {
        None
    };
    match kind {
        Some(kind) => Content::Foreign(kind),
        None if sectors.iter().flatten().any(|byte| *byte != 0) => Content::Unknown,
        None => Content::Blank,
    }
}

/// Classify the `SCOPE_SECTORS` of a scope that holds data but was never
/// ours (`table::Recovered::Unclaimed`). It is never `Blank`.
pub fn scope(sectors: &[[u8; SECTOR]; SCOPE_SECTORS.len()]) -> Content {
    let [md, luks16, luks32, at64, at128, at132] = sectors;
    let zfs = |ub: &[u8; SECTOR]| {
        let magic = le64(ub, 0);
        magic == ZFS_UBERBLOCK || magic == ZFS_UBERBLOCK.swap_bytes()
    };
    if at64[0x40..0x48] == *b"_BHRfS_M" {
        Content::Foreign(Kind::Btrfs)
    } else if zfs(at128) || zfs(at132) {
        Content::Foreign(Kind::Zfs)
    } else if le32(md, 0) == MD {
        Content::Foreign(Kind::LinuxRaid)
    } else if [luks16, luks32, at64, at128]
        .iter()
        .any(|sector| sector[..6] == *LUKS2_SECONDARY)
    {
        // Head not LUKS, so the primary LUKS2 header is missing.
        Content::Corrupt(Kind::Luks)
    } else {
        Content::Unknown
    }
}

/// UEFI 2.11 §5.3. Check only what the primary header can establish.
/// The head grant cannot verify device capacity, the array CRC or the backup.
fn primary_gpt_header_valid(sector: &[u8; SECTOR]) -> bool {
    let size = le32(sector, 12) as usize;
    let alternate = le64(sector, 32);
    let first = le64(sector, 40);
    let last = le64(sector, 48);
    let table = le64(sector, 72);
    let entries = u64::from(le32(sector, 80));
    let stride = u64::from(le32(sector, 84));
    // Two u32 fields fit in a u64 product. Reserve at least 16 KiB per array.
    let blocks = (entries * stride).max(16_384).div_ceil(SECTOR as u64);
    if !(92..=SECTOR).contains(&size)
        || sector[size..].iter().any(|&byte| byte != 0)
        || le32(sector, 20) != 0
        || le64(sector, 24) != 1
        || entries == 0
        || stride < 128
        // Earlier GPT revisions allowed any eight-byte multiple.
        || !stride.is_multiple_of(8)
        || table < 2
        || first.saturating_sub(table) < blocks
        || first > last
        || alternate.saturating_sub(last) <= blocks
    {
        return false;
    }
    let mut header = [0u8; SECTOR];
    header[..size].copy_from_slice(&sector[..size]);
    header[16..20].fill(0);
    crc32(&header[..size]) == le32(sector, 16)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn le32(sector: &[u8; SECTOR], at: usize) -> u32 {
    u32::from_le_bytes([sector[at], sector[at + 1], sector[at + 2], sector[at + 3]])
}

fn le64(sector: &[u8; SECTOR], at: usize) -> u64 {
    u64::from(le32(sector, at)) | u64::from(le32(sector, at + 4)) << 32
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLANK: [[u8; SECTOR]; 4] = [[0; SECTOR]; 4];

    fn with(sector: usize, at: usize, bytes: &[u8]) -> [[u8; SECTOR]; 4] {
        let mut device = BLANK;
        device[sector][at..at + bytes.len()].copy_from_slice(bytes);
        device
    }

    fn gpt(valid: bool) -> [[u8; SECTOR]; 4] {
        let mut device = with(0, 510, &[0x55, 0xAA]);
        device[0][0x1BE + 4] = 0xEE;
        let header = &mut device[1];
        header[..8].copy_from_slice(GPT);
        header[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[24..32].copy_from_slice(&1u64.to_le_bytes());
        header[32..40].copy_from_slice(&2047u64.to_le_bytes());
        header[40..48].copy_from_slice(&34u64.to_le_bytes());
        header[48..56].copy_from_slice(&2014u64.to_le_bytes());
        header[72..80].copy_from_slice(&2u64.to_le_bytes());
        header[80..84].copy_from_slice(&128u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        let crc = crc32(&header[..92]) ^ u32::from(!valid);
        header[16..20].copy_from_slice(&crc.to_le_bytes());
        device
    }

    #[test]
    fn crc32_matches_the_ieee_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn every_head_signature_names_its_kind() {
        let mut fat = with(0, 0x36, b"FAT16   ");
        fat[0][510..].copy_from_slice(&[0x55, 0xAA]);
        let mut ntfs = with(0, 3, b"NTFS    ");
        ntfs[0][510..].copy_from_slice(&[0x55, 0xAA]);
        for (device, kind) in [
            (with(0, 3, b"-FVE-FS-"), Kind::BitLocker),
            (ntfs, Kind::Ntfs),
            (with(0, 3, b"EXFAT   "), Kind::ExFat),
            (fat, Kind::Fat),
            (with(0, 0x52, b"FAT32   "), Kind::Fat),
            (with(0, 32, b"NXSB"), Kind::Apfs),
            (with(0, 0, b"XFSB"), Kind::Xfs),
            (with(0, 0, LUKS), Kind::Luks),
            (with(0, 0, &MD.to_le_bytes()), Kind::LinuxRaid),
            (gpt(true), Kind::Gpt),
            (with(0, 510, &[0x55, 0xAA]), Kind::Mbr),
            (with(2, 0x38, &[0x53, 0xEF]), Kind::Ext),
            (with(2, 0, b"H+"), Kind::HfsPlus),
            (with(2, 0, b"HX"), Kind::HfsPlus),
            (with(0, 0, b"LABELONE"), Kind::Lvm2),
            (with(3, 0, b"LABELONE"), Kind::Lvm2),
        ] {
            assert_eq!(head(&device), Content::Foreign(kind), "{kind:?}");
        }
    }

    #[test]
    fn gpt_checksum_cannot_validate_impossible_primary_geometry() {
        for (at, value) in [
            (24, 2u64),
            (32, 2014),
            (40, 33),
            (48, 33),
            (72, 1),
            (72, u64::MAX),
            (80, u64::MAX),
        ] {
            let mut device = gpt(true);
            let header = &mut device[1];
            header[at..at + 8].copy_from_slice(&value.to_le_bytes());
            header[16..20].fill(0);
            let crc = crc32(&header[..92]);
            header[16..20].copy_from_slice(&crc.to_le_bytes());
            assert_eq!(head(&device), Content::Corrupt(Kind::Gpt), "offset {at}");
        }
    }

    #[test]
    fn gpt_legacy_entry_size_still_needs_aligned_entries_and_reserved_space() {
        for (stride, expected) in [
            (136u32, Content::Foreign(Kind::Gpt)),
            (132, Content::Corrupt(Kind::Gpt)),
        ] {
            let mut device = gpt(true);
            let header = &mut device[1];
            header[40..48].copy_from_slice(&36u64.to_le_bytes());
            header[48..56].copy_from_slice(&2012u64.to_le_bytes());
            header[84..88].copy_from_slice(&stride.to_le_bytes());
            header[16..20].fill(0);
            let crc = crc32(&header[..92]);
            header[16..20].copy_from_slice(&crc.to_le_bytes());
            assert_eq!(head(&device), expected);
        }
    }

    #[test]
    fn gpt_reserved_tail_is_outside_the_header_checksum() {
        let mut device = gpt(true);
        device[1][511] = 1;
        assert_eq!(head(&device), Content::Corrupt(Kind::Gpt));
    }

    #[test]
    fn damaged_gpt_is_corrupt_and_stray_bytes_are_unknown_not_blank() {
        assert_eq!(head(&gpt(false)), Content::Corrupt(Kind::Gpt));
        let mut protective = gpt(true);
        protective[1] = [0; SECTOR];
        assert_eq!(head(&protective), Content::Corrupt(Kind::Gpt));
        assert_eq!(head(&BLANK), Content::Blank);
        // One stray byte anywhere, or a near miss, is unknown content.
        assert_eq!(head(&with(3, 511, &[1])), Content::Unknown);
        assert_eq!(head(&with(0, 510, &[0xAA, 0x55])), Content::Unknown);
        assert_eq!(head(&with(1, 0, b"EFI PARU")), Content::Unknown);
        assert_eq!(head(&with(2, 0x38, &[0xEF, 0x53])), Content::Unknown);
    }

    #[test]
    fn scope_signatures_name_their_kind_and_anything_else_is_unknown() {
        let blank = [[0u8; SECTOR]; SCOPE_SECTORS.len()];
        let at = |index: usize, offset: usize, bytes: &[u8]| {
            let mut sectors = blank;
            sectors[index][offset..offset + bytes.len()].copy_from_slice(bytes);
            scope(&sectors)
        };
        assert_eq!(at(3, 0x40, b"_BHRfS_M"), Content::Foreign(Kind::Btrfs));
        assert_eq!(
            at(4, 0, &ZFS_UBERBLOCK.to_le_bytes()),
            Content::Foreign(Kind::Zfs)
        );
        assert_eq!(
            at(5, 0, &ZFS_UBERBLOCK.to_be_bytes()),
            Content::Foreign(Kind::Zfs)
        );
        assert_eq!(
            at(0, 0, &MD.to_le_bytes()),
            Content::Foreign(Kind::LinuxRaid)
        );
        for index in 1..5 {
            assert_eq!(at(index, 0, LUKS2_SECONDARY), Content::Corrupt(Kind::Luks));
        }
        assert_eq!(scope(&blank), Content::Unknown);
        assert_eq!(at(3, 0x41, b"_BHRfS_M"), Content::Unknown);
    }

    #[test]
    fn codes_keep_state_and_kind_apart() {
        assert_eq!(Content::Blank.code(), 2);
        assert_eq!(Content::Foreign(Kind::Btrfs).code(), 0x701);
        assert_eq!(Content::Unknown.code(), 3);
        assert_eq!(Content::Corrupt(Kind::Gpt).code(), 0x104);
        assert_eq!(Content::Unreadable.code(), 5);
    }
}
