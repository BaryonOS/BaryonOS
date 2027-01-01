use crate::aml::AmlError;

#[derive(Clone, Debug)]
pub struct OpRegion {
    pub space: RegionSpace,
    pub base: u64,
    pub length: u64,
}

impl OpRegion {
    pub(crate) fn new(space: RegionSpace, base: u64, length: u64) -> OpRegion {
        OpRegion { space, base, length }
    }

    /// The address of an access, which must lie in the region as a whole.
    pub(crate) fn place(&self, offset: usize, length: usize) -> Result<u64, AmlError> {
        let offset = offset as u64;
        match offset.checked_add(length as u64) {
            Some(end) if end <= self.length => self.base.checked_add(offset).ok_or(AmlError::OutsideRegion),
            _ => Err(AmlError::OutsideRegion),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum RegionSpace {
    SystemMemory,
    SystemIO,
    PciConfig,
    EmbeddedControl,
    SmBus,
    SystemCmos,
    PciBarTarget,
    Ipmi,
    GeneralPurposeIo,
    GenericSerialBus,
    Pcc,
    Oem(u8),
}

impl From<u8> for RegionSpace {
    fn from(value: u8) -> Self {
        match value {
            0 => RegionSpace::SystemMemory,
            1 => RegionSpace::SystemIO,
            2 => RegionSpace::PciConfig,
            3 => RegionSpace::EmbeddedControl,
            4 => RegionSpace::SmBus,
            5 => RegionSpace::SystemCmos,
            6 => RegionSpace::PciBarTarget,
            7 => RegionSpace::Ipmi,
            8 => RegionSpace::GeneralPurposeIo,
            9 => RegionSpace::GenericSerialBus,
            10 => RegionSpace::Pcc,
            _ => RegionSpace::Oem(value),
        }
    }
}
