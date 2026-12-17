//! Signatures of a device that is already in use (#1209). The volume service
//! never writes its first format marker to a device that carries one of these
//! outside its own scope; nothing here reformats, repairs or erases.
use crate::SECTOR;

/// The first signature found in device sectors 0 to 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    /// GPT header signature `EFI PART` at the start of sector 1.
    Gpt,
    /// MBR boot signature `55 AA` at offset 510 of sector 0.
    Mbr,
    /// ext2/3/4 superblock magic `0xEF53` at byte 1024 + 0x38 (sector 2).
    Ext,
}

/// `sectors` are device sectors 0, 1 and 2. GPT is checked before MBR because
/// a GPT disk also carries a protective MBR.
pub fn signature(sectors: &[[u8; SECTOR]; 3]) -> Option<Foreign> {
    if sectors[1][..8] == *b"EFI PART" {
        Some(Foreign::Gpt)
    } else if sectors[0][510..] == [0x55, 0xAA] {
        Some(Foreign::Mbr)
    } else if sectors[2][0x38..0x3A] == [0x53, 0xEF] {
        Some(Foreign::Ext)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_signature_is_found_and_a_blank_or_near_miss_device_is_not() {
        let blank = [[0u8; SECTOR]; 3];
        assert_eq!(signature(&blank), None);
        let mut gpt = blank;
        gpt[0][510..].copy_from_slice(&[0x55, 0xAA]);
        gpt[1][..8].copy_from_slice(b"EFI PART");
        assert_eq!(signature(&gpt), Some(Foreign::Gpt));
        let mut mbr = blank;
        mbr[0][510..].copy_from_slice(&[0x55, 0xAA]);
        assert_eq!(signature(&mbr), Some(Foreign::Mbr));
        let mut ext = blank;
        ext[2][0x38..0x3A].copy_from_slice(&[0x53, 0xEF]);
        assert_eq!(signature(&ext), Some(Foreign::Ext));
        // One byte off or byte-swapped is not a signature.
        let mut near = blank;
        near[0][510..].copy_from_slice(&[0xAA, 0x55]);
        near[1][..8].copy_from_slice(b"EFI PARU");
        near[2][0x38..0x3A].copy_from_slice(&[0xEF, 0x53]);
        assert_eq!(signature(&near), None);
    }
}
