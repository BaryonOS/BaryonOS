#![no_std]

//! Pure, bounded extraction of ACPI S3/S5 settings and FACS observations.
//!
//! This crate validates the supplied FADT and DSDT byte snapshots itself. It
//! does not discover/map firmware tables, interpret AML methods, authorize a
//! shutdown request, or perform hardware I/O.

const SDT_HEADER_LEN: usize = 36;
const FADT_MIN_LEN: usize = 116;
const MAX_TABLE_LEN: usize = 1024 * 1024;
const MAX_AML_TERMS: usize = 65_536;
const MAX_ROOT_SCOPE_DEPTH: usize = 8;
const PM1_CNT_LEN_OFFSET: usize = 89;
const FADT_FLAGS_OFFSET: usize = 112;
const FADT_SMI_CMD_OFFSET: usize = 48;
const FADT_ACPI_ENABLE_OFFSET: usize = 52;
const FADT_DSDT_OFFSET: usize = 40;
const FADT_X_DSDT_OFFSET: usize = 140;
const FADT_PM1A_CNT_OFFSET: usize = 64;
const FADT_PM1B_CNT_OFFSET: usize = 68;
const FADT_X_PM1A_CNT_OFFSET: usize = 172;
const FADT_X_PM1B_CNT_OFFSET: usize = 184;
const FADT_PM1A_EVT_OFFSET: usize = 56;
const FADT_PM1B_EVT_OFFSET: usize = 60;
const PM1_EVT_LEN_OFFSET: usize = 88;
const FADT_X_PM1A_EVT_OFFSET: usize = 148;
const FADT_X_PM1B_EVT_OFFSET: usize = 160;
const FADT_RESET_REG_OFFSET: usize = 116;
const FADT_RESET_VALUE_OFFSET: usize = 128;
const FADT_RESET_REG_SUP: u32 = 1 << 10;
/// Real-mode wake entries must lie in conventional memory below the
/// legacy video/BIOS window and be 16-byte aligned (CS:IP = entry>>4:0).
const REAL_MODE_WAKE_LIMIT: u64 = 0xa_0000;
const FADT_HW_REDUCED_ACPI: u32 = 1 << 20;
const AML_NAME_OP: u8 = 0x08;
const AML_SCOPE_OP: u8 = 0x10;
const AML_METHOD_OP: u8 = 0x14;
const AML_IF_OP: u8 = 0xa0;
const AML_ELSE_OP: u8 = 0xa1;
const AML_EXT_OP: u8 = 0x5b;
const AML_PACKAGE_OP: u8 = 0x12;
const AML_VAR_PACKAGE_OP: u8 = 0x13;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TableTooShort,
    TableTooLarge,
    TableLengthMismatch,
    InvalidSignature,
    InvalidChecksum,
    InvalidFadtLength,
    UnsupportedHardwareReducedAcpi,
    MissingDsdtAddress,
    InvalidTableSourceAddress,
    DsdtAddressMismatch,
    InvalidPm1Length,
    MissingPm1aRegister,
    InvalidGas,
    InvalidRegisterAddress,
    AliasedRegisters,
    MalformedAml,
    UnsupportedAml,
    MissingS5Object,
    DuplicateS5Object,
    InvalidS5Package,
    SleepTypeOutOfRange,
    MissingS3Object,
    DuplicateS3Object,
    InvalidS3Package,
    MissingFacsAddress,
    ConflictingFacsAddresses,
    FacsAddressMismatch,
    InvalidFacsAlignment,
    UnsupportedFacsFields,
    InvalidPm1EventLength,
    MissingPm1aEventBlock,
    InvalidWakeEntry,
    ExtendedVectorUndefined,
    ResetUnsupported,
}

/// One PM1 control-register setting extracted from the validated tables.
///
/// The fields and constructor are private. This value contains parsed data,
/// not authority to perform I/O; it must never be accepted from an IPC caller
/// as a shutdown command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pm1Setting {
    address: u16,
    sleep_type: u8,
}

impl Pm1Setting {
    pub const fn address(self) -> u16 {
        self.address
    }

    pub const fn sleep_type(self) -> u8 {
        self.sleep_type
    }

    /// Returns the masked register value after a caller has read the current
    /// register value. No register access is performed by this crate.
    pub const fn apply_to(self, current: u16) -> u16 {
        let fields = (0b111 << 10) | (1 << 13);
        (current & !fields) | ((self.sleep_type as u16) << 10) | (1 << 13)
    }
}

/// Opaque S5 settings derived only from a validated FADT and its DSDT.
///
/// The addresses are read-only observations, not a generic port-I/O API.
/// Kernel integration must independently validate its ACPI snapshot and must
/// not accept this structure, or its fields, from an untrusted process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct S5Plan {
    pm1a: Pm1Setting,
    pm1b: Option<Pm1Setting>,
}

impl S5Plan {
    pub const fn pm1a(self) -> Pm1Setting {
        self.pm1a
    }

    pub const fn pm1b(self) -> Option<Pm1Setting> {
        self.pm1b
    }
}

/// The FADT RESET_REG as one System-I/O byte write. Parsed data only: like
/// `Pm1Setting`, it grants no port access and must not come from IPC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResetRegister {
    port: u16,
    value: u8,
}

impl ResetRegister {
    pub const fn port(self) -> u16 {
        self.port
    }

    pub const fn value(self) -> u8 {
        self.value
    }
}

/// Opaque S3 observations; this does not authorize sleep or a resume jump.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct S3Plan {
    settings: S5Plan,
    pm1a_event: Pm1Event,
    pm1b_event: Option<Pm1Event>,
    facs: FacsInfo,
}

impl S3Plan {
    pub const fn pm1a(self) -> Pm1Setting {
        self.settings.pm1a
    }

    pub const fn pm1b(self) -> Option<Pm1Setting> {
        self.settings.pm1b
    }

    pub const fn pm1a_event(self) -> Pm1Event {
        self.pm1a_event
    }

    pub const fn pm1b_event(self) -> Option<Pm1Event> {
        self.pm1b_event
    }

    pub const fn facs(self) -> FacsInfo {
        self.facs
    }
}

/// One validated legacy PM1 event block: status register first, enable
/// register at `status + length / 2` (ACPI FADT `PM1_EVT_LEN`). Parsed data
/// only; it grants no port access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pm1Event {
    status: u16,
    block_length: u8,
}

impl Pm1Event {
    /// WAK_STS in the PM1 status register (write-one-to-clear).
    pub const WAKE_STATUS: u16 = 1 << 15;

    pub const fn status(self) -> u16 {
        self.status
    }

    pub const fn enable(self) -> u16 {
        self.status + (self.block_length / 2) as u16
    }

    pub const fn block_length(self) -> u8 {
        self.block_length
    }
}

/// How a FACS that defines no X_Firmware_Waking_Vector (ACPI 1.0b, version
/// 0) is treated when the caller also offers a 32-bit protected-mode entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtendedVectorPolicy {
    /// Specification only: a version-0 FACS receives the real-mode vector
    /// alone, and offering a 32-bit entry for it is an error.
    Specification,
    /// Fixed QEMU 8.2 q35 + edk2/OVMF profile: QEMU builds a version-0 FACS,
    /// edk2's S3 resume reads offset 24 of every FACS as the extended vector,
    /// and edk2's own 16-bit transfer stub cannot run under QEMU TCG. The
    /// kernel therefore stores its 32-bit entry into that reserved field,
    /// which discovery validated as zero, and the disarm plan restores zero.
    Edk2Version0Extended,
}

/// The FACS stores that arm (or disarm) the OSPM waking vectors.
///
/// Pure data: the kernel performs the stores into the validated, NVS-backed
/// FACS itself and reads them back. `extended_vector` is `Some(value)` when
/// offset 24 is written (0 clears it), and `ospm_flags` when offset 36 is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WakePlan {
    legacy: u32,
    extended: Option<u64>,
    ospm_flags: Option<u32>,
}

impl WakePlan {
    pub const LEGACY_VECTOR_OFFSET: usize = 12;
    pub const EXTENDED_VECTOR_OFFSET: usize = 24;
    pub const OSPM_FLAGS_OFFSET: usize = 36;

    /// 16-bit real-mode entry (0 = disarmed).
    pub const fn legacy_vector(self) -> u32 {
        self.legacy
    }

    /// Value stored at offset 24, if this plan writes it.
    pub const fn extended_vector(self) -> Option<u64> {
        self.extended
    }

    /// OSPM flags with 64BIT_WAKE_F cleared, for FACS versions >= 2.
    pub const fn ospm_flags(self) -> Option<u32> {
        self.ospm_flags
    }
}

/// Whether the store `address..address + length` lies entirely inside the
/// FACS extent `extent_address..extent_address + extent_length` that discovery
/// proved to be ACPI NVS. An empty extent or any address overflow is outside.
pub fn store_within_extent(
    extent_address: u64,
    extent_length: usize,
    address: u64,
    length: usize,
) -> bool {
    let (Some(extent_end), Some(end)) = (
        extent_address.checked_add(extent_length as u64),
        address.checked_add(length as u64),
    ) else {
        return false;
    };
    extent_length != 0 && address >= extent_address && end <= extent_end
}

/// Validated FACS fields, not a callable or authorized waking target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FacsInfo {
    source_address: u64,
    version: u8,
    hardware_signature: u32,
    firmware_waking_vector: u32,
    x_firmware_waking_vector: u64,
    flags: u32,
    ospm_flags: u32,
}

impl FacsInfo {
    pub const fn source_address(self) -> u64 {
        self.source_address
    }

    /// 0 for an ACPI 1.0b FACS (no version field), otherwise the field value.
    pub const fn version(self) -> u8 {
        self.version
    }

    /// Firmware hardware signature; a change across a wake means the
    /// platform configuration changed and resume must not be trusted.
    pub const fn hardware_signature(self) -> u32 {
        self.hardware_signature
    }

    /// Plans arming a 16-bit real-mode entry (nonzero, 16-byte aligned,
    /// below 0xA0000) and optionally a 32-bit protected-mode entry (nonzero,
    /// 16-byte aligned, below 4 GiB; firmware enters it with paging off).
    /// 64BIT_WAKE_F is always cleared, so no firmware long-mode entry exists.
    pub fn wake_plan(
        self,
        real_mode_entry: u64,
        protected_entry: Option<u64>,
        policy: ExtendedVectorPolicy,
    ) -> Result<WakePlan, Error> {
        if real_mode_entry == 0
            || !real_mode_entry.is_multiple_of(16)
            || real_mode_entry >= REAL_MODE_WAKE_LIMIT
        {
            return Err(Error::InvalidWakeEntry);
        }
        if let Some(entry) = protected_entry {
            if entry == 0 || !entry.is_multiple_of(16) || entry > u64::from(u32::MAX) {
                return Err(Error::InvalidWakeEntry);
            }
        }
        let extended = match (self.defines_extended(policy), protected_entry) {
            (true, entry) => Some(entry.unwrap_or(0)),
            (false, None) => None,
            (false, Some(_)) => return Err(Error::ExtendedVectorUndefined),
        };
        Ok(WakePlan {
            legacy: real_mode_entry as u32,
            extended,
            ospm_flags: self.cleared_ospm_flags(),
        })
    }

    /// Plans clearing every waking vector that arming under `policy` may set.
    pub fn disarmed_plan(self, policy: ExtendedVectorPolicy) -> WakePlan {
        WakePlan {
            legacy: 0,
            extended: self.defines_extended(policy).then_some(0),
            ospm_flags: self.cleared_ospm_flags(),
        }
    }

    fn defines_extended(self, policy: ExtendedVectorPolicy) -> bool {
        self.version >= 1 || policy == ExtendedVectorPolicy::Edk2Version0Extended
    }

    fn cleared_ospm_flags(self) -> Option<u32> {
        (self.version >= 2).then_some(self.ospm_flags & !1)
    }

    pub const fn firmware_waking_vector(self) -> u32 {
        self.firmware_waking_vector
    }

    pub const fn x_firmware_waking_vector(self) -> u64 {
        self.x_firmware_waking_vector
    }

    /// The extended vector supersedes the legacy vector when nonzero.
    pub const fn waking_vector(self) -> u64 {
        if self.x_firmware_waking_vector != 0 {
            self.x_firmware_waking_vector
        } else {
            self.firmware_waking_vector as u64
        }
    }

    pub const fn flags(self) -> u32 {
        self.flags
    }

    pub const fn ospm_flags(self) -> u32 {
        self.ospm_flags
    }
}

/// Resolve a validated FADT's FACS pointer before taking its bounded snapshot.
/// The returned address grants no memory access; the kernel must authorize it.
pub fn fadt_facs_address(fadt: &[u8]) -> Result<u64, Error> {
    validate_sdt(fadt, *b"FACP")?;
    if fadt.len() < FADT_MIN_LEN {
        return Err(Error::InvalidFadtLength);
    }
    let legacy = u64::from(read_u32(fadt, 36).ok_or(Error::InvalidFadtLength)?);
    if fadt.len() > 132 && fadt.len() < 140 {
        return Err(Error::InvalidFadtLength);
    }
    let extended = if fadt.len() >= 140 {
        read_u64(fadt, 132).ok_or(Error::InvalidFadtLength)?
    } else {
        0
    };
    // This profile rejects contradictory pointers instead of preferring X_FIRMWARE_CTRL.
    if legacy != 0 && extended != 0 && legacy != extended {
        return Err(Error::ConflictingFacsAddresses);
    }
    let address = if extended != 0 { extended } else { legacy };
    if address == 0 {
        return Err(Error::MissingFacsAddress);
    }
    if address & 63 != 0 {
        return Err(Error::InvalidFacsAlignment);
    }
    if address.checked_add(64).is_none() {
        return Err(Error::InvalidTableSourceAddress);
    }
    Ok(address)
}

/// Validates S3 settings and an exact, FADT-bound FACS snapshot.
/// All source metadata must come from the trusted kernel snapshot reader.
/// No firmware code, I/O, table mutation or waking-vector jump is performed.
pub fn parse_s3(tables: AcpiTableSnapshot<'_>, facs: TableSnapshot<'_>) -> Result<S3Plan, Error> {
    let settings = parse_sleep(tables, b"_S3_").map_err(|error| match error {
        Error::MissingS5Object => Error::MissingS3Object,
        Error::DuplicateS5Object => Error::DuplicateS3Object,
        Error::InvalidS5Package => Error::InvalidS3Package,
        other => other,
    })?;
    let (pm1a_event, pm1b_event) = parse_pm1_events(tables.fadt.bytes, settings)?;
    for table in [tables.fadt, tables.dsdt, facs] {
        if table.source_address == 0
            || table
                .source_address
                .checked_add(table.bytes.len() as u64)
                .is_none()
        {
            return Err(Error::InvalidTableSourceAddress);
        }
    }
    let address = fadt_facs_address(tables.fadt.bytes)?;
    if address != facs.source_address {
        return Err(Error::FacsAddressMismatch);
    }
    let bytes = facs.bytes;
    if bytes.len() < 64 {
        return Err(Error::TableTooShort);
    }
    if bytes.len() > MAX_TABLE_LEN {
        return Err(Error::TableTooLarge);
    }
    if bytes.get(..4) != Some(b"FACS") {
        return Err(Error::InvalidSignature);
    }
    if read_u32(bytes, 4) != Some(bytes.len() as u32) {
        return Err(Error::TableLengthMismatch);
    }
    // FACS is shared firmware state, not a checksum-bearing SDT.
    let hardware_signature = read_u32(bytes, 8).ok_or(Error::TableTooShort)?;
    let flags = read_u32(bytes, 20).ok_or(Error::TableTooShort)?;
    let ospm_flags = read_u32(bytes, 36).ok_or(Error::TableTooShort)?;
    let legacy_vector = read_u32(bytes, 12).ok_or(Error::TableTooShort)?;
    let extended_vector = read_u64(bytes, 24).ok_or(Error::TableTooShort)?;
    let version = bytes[32];
    let zero_from = |start: usize| bytes[start..].iter().all(|byte| *byte == 0);
    let fields_valid = match version {
        // ACPI 1.0b (QEMU 8.2 + OVMF): offsets 24..64 are reserved, so the
        // extended vector, version and OSPM flags must all read as zero.
        0 => flags & !1 == 0 && zero_from(24),
        // ACPI 2.0/3.0: X_Firmware_Waking_Vector exists but no OSPM flags and
        // no 64-bit wake, so a nonzero extended vector is a 32-bit entry.
        1 => flags & !1 == 0 && zero_from(33) && extended_vector <= u64::from(u32::MAX),
        2 | 3 => {
            flags & !3 == 0
                && ospm_flags & !1 == 0
                && (ospm_flags & 1 == 0 || flags & 2 != 0)
                && (extended_vector <= u64::from(u32::MAX) || ospm_flags & 1 != 0)
                && bytes[33..36].iter().all(|byte| *byte == 0)
                && zero_from(40)
        }
        _ => false,
    };
    if !fields_valid
        || (extended_vector == 0 && legacy_vector >= 0x10_0000)
        || read_u32(bytes, 16).ok_or(Error::TableTooShort)? & !3 != 0
    {
        return Err(Error::UnsupportedFacsFields);
    }
    Ok(S3Plan {
        settings,
        pm1a_event,
        pm1b_event,
        facs: FacsInfo {
            source_address: address,
            version,
            hardware_signature,
            firmware_waking_vector: legacy_vector,
            x_firmware_waking_vector: extended_vector,
            flags,
            ospm_flags,
        },
    })
}

/// One selected table from the bounded, kernel-owned ACPI snapshot.
///
/// The metadata is not an authorization token: callers must obtain it from the
/// kernel snapshot handoff, and the kernel must validate the same ranges
/// independently. This crate still verifies the bytes and FADT/DSDT binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TableSnapshot<'a> {
    bytes: &'a [u8],
    source_address: u64,
}

impl<'a> TableSnapshot<'a> {
    pub const fn new(bytes: &'a [u8], source_address: u64) -> Self {
        Self {
            bytes,
            source_address,
        }
    }
}

/// The selected FADT and DSDT extents from one versioned kernel snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcpiTableSnapshot<'a> {
    fadt: TableSnapshot<'a>,
    dsdt: TableSnapshot<'a>,
}

impl<'a> AcpiTableSnapshot<'a> {
    pub const fn new(fadt: TableSnapshot<'a>, dsdt: TableSnapshot<'a>) -> Self {
        Self { fadt, dsdt }
    }
}

/// Validates raw SDT snapshots and extracts the legacy x86 S5 settings.
///
/// The source addresses in `tables` must originate in the trusted, bounded
/// kernel snapshot handoff, not caller-chosen IPC fields. The table slices
/// must contain exactly the respective SDT-declared lengths.
pub fn parse_s5(tables: AcpiTableSnapshot<'_>) -> Result<S5Plan, Error> {
    parse_sleep(tables, b"_S5_")
}

fn parse_sleep(tables: AcpiTableSnapshot<'_>, selected: &[u8; 4]) -> Result<S5Plan, Error> {
    let fadt = tables.fadt.bytes;
    let dsdt = tables.dsdt.bytes;
    validate_sdt(fadt, *b"FACP")?;
    validate_sdt(dsdt, *b"DSDT")?;
    if tables.fadt.source_address == 0 {
        return Err(Error::InvalidTableSourceAddress);
    }
    if fadt.len() < FADT_MIN_LEN {
        return Err(Error::InvalidFadtLength);
    }

    let declared_dsdt_address = fadt_dsdt_address(fadt)?;
    if tables.dsdt.source_address == 0 || declared_dsdt_address != tables.dsdt.source_address {
        return Err(Error::DsdtAddressMismatch);
    }

    let flags = read_u32(fadt, FADT_FLAGS_OFFSET).ok_or(Error::InvalidFadtLength)?;
    if flags & FADT_HW_REDUCED_ACPI != 0 {
        return Err(Error::UnsupportedHardwareReducedAcpi);
    }

    let pm1_length = *fadt
        .get(PM1_CNT_LEN_OFFSET)
        .ok_or(Error::InvalidFadtLength)?;
    if pm1_length < 2 {
        return Err(Error::InvalidPm1Length);
    }

    let pm1a_address = pm1_register_address(
        fadt,
        FADT_PM1A_CNT_OFFSET,
        FADT_X_PM1A_CNT_OFFSET,
        pm1_length,
    )?
    .ok_or(Error::MissingPm1aRegister)?;
    let pm1b_address = pm1_register_address(
        fadt,
        FADT_PM1B_CNT_OFFSET,
        FADT_X_PM1B_CNT_OFFSET,
        pm1_length,
    )?;
    if let Some(pm1b) = pm1b_address {
        if ranges_overlap(pm1a_address, pm1b) {
            return Err(Error::AliasedRegisters);
        }
    }

    let (sleep_type_a, sleep_type_b) = parse_aml_sleep(&dsdt[SDT_HEADER_LEN..], selected)?;
    Ok(S5Plan {
        pm1a: Pm1Setting {
            address: pm1a_address,
            sleep_type: sleep_type_a,
        },
        pm1b: pm1b_address.map(|address| Pm1Setting {
            address,
            sleep_type: sleep_type_b,
        }),
    })
}

fn validate_sdt(bytes: &[u8], signature: [u8; 4]) -> Result<(), Error> {
    if bytes.len() < SDT_HEADER_LEN {
        return Err(Error::TableTooShort);
    }
    if bytes.len() > MAX_TABLE_LEN {
        return Err(Error::TableTooLarge);
    }
    if bytes.get(..4) != Some(signature.as_slice()) {
        return Err(Error::InvalidSignature);
    }
    let declared = read_u32(bytes, 4).ok_or(Error::TableTooShort)? as usize;
    if declared != bytes.len() {
        return Err(Error::TableLengthMismatch);
    }
    if bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
        return Err(Error::InvalidChecksum);
    }
    Ok(())
}

/// Validates a raw FADT snapshot and extracts RESET_REG/RESET_VALUE. Only the
/// System-I/O byte form (q35: ICH9 RST_CNT) is accepted; a memory or PCI
/// configuration reset register is refused, never guessed.
pub fn parse_reset(fadt: &[u8]) -> Result<ResetRegister, Error> {
    validate_sdt(fadt, *b"FACP")?;
    let flags = read_u32(fadt, FADT_FLAGS_OFFSET).ok_or(Error::InvalidFadtLength)?;
    // An ACPI 1.0 FADT ends before RESET_VALUE.
    let value = *fadt
        .get(FADT_RESET_VALUE_OFFSET)
        .ok_or(Error::ResetUnsupported)?;
    if flags & FADT_RESET_REG_SUP == 0 {
        return Err(Error::ResetUnsupported);
    }
    let gas = &fadt[FADT_RESET_REG_OFFSET..FADT_RESET_VALUE_OFFSET];
    if gas[0] != 1 || gas[1] != 8 || gas[2] != 0 || gas[3] > 1 {
        return Err(Error::InvalidGas);
    }
    let address = read_u64(gas, 4).ok_or(Error::InvalidGas)?;
    if address == 0 || address > u64::from(u16::MAX) {
        return Err(Error::InvalidRegisterAddress);
    }
    Ok(ResetRegister {
        port: address as u16,
        value,
    })
}

/// The port and the byte that ask the firmware for ACPI mode. `None` when the FADT names no
/// port or no byte: ACPI mode is then always on. A port in a PM1 block of the FADT or of
/// `plan` is refused, so this byte can never reach a power register.
pub fn parse_acpi_enable(fadt: &[u8], plan: S5Plan) -> Result<Option<(u16, u8)>, Error> {
    validate_sdt(fadt, *b"FACP")?;
    let port = read_u32(fadt, FADT_SMI_CMD_OFFSET).ok_or(Error::InvalidFadtLength)?;
    let value = *fadt
        .get(FADT_ACPI_ENABLE_OFFSET)
        .ok_or(Error::InvalidFadtLength)?;
    if port == 0 || value == 0 {
        return Ok(None);
    }
    let port = u16::try_from(port).map_err(|_| Error::InvalidRegisterAddress)?;
    let inside = |start: u64, length: u8| {
        start != 0 && (start..start.saturating_add(length.into())).contains(&port.into())
    };
    let planned = [Some(plan.pm1a), plan.pm1b];
    let mut hit = (planned.iter().flatten()).any(|pm1| inside(pm1.address.into(), 2));
    for (legacy, extended, length) in [
        (
            FADT_PM1A_EVT_OFFSET,
            FADT_X_PM1A_EVT_OFFSET,
            PM1_EVT_LEN_OFFSET,
        ),
        (
            FADT_PM1B_EVT_OFFSET,
            FADT_X_PM1B_EVT_OFFSET,
            PM1_EVT_LEN_OFFSET,
        ),
        (
            FADT_PM1A_CNT_OFFSET,
            FADT_X_PM1A_CNT_OFFSET,
            PM1_CNT_LEN_OFFSET,
        ),
        (
            FADT_PM1B_CNT_OFFSET,
            FADT_X_PM1B_CNT_OFFSET,
            PM1_CNT_LEN_OFFSET,
        ),
    ] {
        let length = *fadt.get(length).ok_or(Error::InvalidFadtLength)?;
        let legacy = read_u32(fadt, legacy).ok_or(Error::InvalidFadtLength)?;
        hit |= inside(legacy.into(), length);
        hit |= read_u64(fadt, extended + 4).is_some_and(|start| inside(start, length));
    }
    if hit {
        return Err(Error::AliasedRegisters);
    }
    Ok(Some((port, value)))
}

/// The DSDT address a FADT declares (X_DSDT before DSDT). The kernel uses it
/// only to choose which bytes to snapshot; `parse_s5` re-checks the binding.
pub fn fadt_dsdt_address(fadt: &[u8]) -> Result<u64, Error> {
    if fadt.len() > FADT_X_DSDT_OFFSET && fadt.len() < FADT_X_DSDT_OFFSET + 8 {
        return Err(Error::InvalidFadtLength);
    }
    if fadt.len() >= FADT_X_DSDT_OFFSET + 8 {
        let extended = read_u64(fadt, FADT_X_DSDT_OFFSET).ok_or(Error::InvalidFadtLength)?;
        if extended != 0 {
            return Ok(extended);
        }
    }
    let legacy = read_u32(fadt, FADT_DSDT_OFFSET).ok_or(Error::InvalidFadtLength)?;
    if legacy == 0 {
        return Err(Error::MissingDsdtAddress);
    }
    Ok(u64::from(legacy))
}

fn pm1_register_address(
    fadt: &[u8],
    legacy_offset: usize,
    gas_offset: usize,
    block_length: u8,
) -> Result<Option<u16>, Error> {
    if fadt.len() > gas_offset && fadt.len() < gas_offset + 12 {
        return Err(Error::InvalidFadtLength);
    }
    let legacy = read_u32(fadt, legacy_offset).ok_or(Error::InvalidFadtLength)?;

    let address = if fadt.len() >= gas_offset + 12 {
        let gas = &fadt[gas_offset..gas_offset + 12];
        let extended_address = read_u64(gas, 4).ok_or(Error::InvalidGas)?;
        if extended_address == 0 {
            u64::from(legacy)
        } else {
            validate_pm1_gas(gas, block_length)?;
            extended_address
        }
    } else {
        u64::from(legacy)
    };

    if address == 0 {
        return Ok(None);
    }
    validate_pm1_address(address, block_length).map(Some)
}

/// Extracts the PM1a/PM1b event blocks for the S3 route. The blocks must be
/// 16-bit System-I/O ranges of `PM1_EVT_LEN` (even, >= 4) bytes that alias
/// neither each other nor a PM1 control register.
fn parse_pm1_events(fadt: &[u8], controls: S5Plan) -> Result<(Pm1Event, Option<Pm1Event>), Error> {
    let length = *fadt
        .get(PM1_EVT_LEN_OFFSET)
        .ok_or(Error::InvalidFadtLength)?;
    if length < 4 || !length.is_multiple_of(2) {
        return Err(Error::InvalidPm1EventLength);
    }
    let block = |legacy_offset: usize, gas_offset: usize| -> Result<Option<Pm1Event>, Error> {
        if fadt.len() > gas_offset && fadt.len() < gas_offset + 12 {
            return Err(Error::InvalidFadtLength);
        }
        let legacy = read_u32(fadt, legacy_offset).ok_or(Error::InvalidFadtLength)?;
        let mut address = u64::from(legacy);
        if fadt.len() >= gas_offset + 12 {
            let gas = &fadt[gas_offset..gas_offset + 12];
            let extended = read_u64(gas, 4).ok_or(Error::InvalidGas)?;
            if extended != 0 {
                if gas[0] != 1
                    || u16::from(gas[1]) != u16::from(length) * 8
                    || gas[2] != 0
                    || !(gas[3] == 0 || gas[3] == 2)
                {
                    return Err(Error::InvalidGas);
                }
                address = extended;
            }
        }
        if address == 0 {
            return Ok(None);
        }
        let last = address
            .checked_add(u64::from(length) - 1)
            .ok_or(Error::InvalidRegisterAddress)?;
        if last > u64::from(u16::MAX) {
            return Err(Error::InvalidRegisterAddress);
        }
        Ok(Some(Pm1Event {
            status: address as u16,
            block_length: length,
        }))
    };
    let a =
        block(FADT_PM1A_EVT_OFFSET, FADT_X_PM1A_EVT_OFFSET)?.ok_or(Error::MissingPm1aEventBlock)?;
    let b = block(FADT_PM1B_EVT_OFFSET, FADT_X_PM1B_EVT_OFFSET)?;
    let overlaps = |event: Pm1Event, start: u16, len: u32| {
        let event_start = u32::from(event.status);
        let other = u32::from(start);
        event_start < other + len && other < event_start + u32::from(length)
    };
    let controls_list = [
        Some(controls.pm1a.address),
        controls.pm1b.map(|c| c.address),
    ];
    for event in [Some(a), b].into_iter().flatten() {
        for control in controls_list.iter().flatten() {
            if overlaps(event, *control, 2) {
                return Err(Error::AliasedRegisters);
            }
        }
    }
    if let Some(b) = b {
        if overlaps(a, b.status, u32::from(length)) {
            return Err(Error::AliasedRegisters);
        }
    }
    Ok((a, b))
}

fn validate_pm1_gas(gas: &[u8], block_length: u8) -> Result<(), Error> {
    let space_id = *gas.first().ok_or(Error::InvalidGas)?;
    let bit_width = *gas.get(1).ok_or(Error::InvalidGas)?;
    let bit_offset = *gas.get(2).ok_or(Error::InvalidGas)?;
    let access_size = *gas.get(3).ok_or(Error::InvalidGas)?;
    if space_id != 1
        || bit_width != 16
        || bit_offset != 0
        || !(access_size == 0 || access_size == 2)
        || block_length < 2
    {
        return Err(Error::InvalidGas);
    }
    Ok(())
}

fn validate_pm1_address(address: u64, block_length: u8) -> Result<u16, Error> {
    if block_length < 2 {
        return Err(Error::InvalidPm1Length);
    }
    let last = address
        .checked_add(1)
        .ok_or(Error::InvalidRegisterAddress)?;
    if address == 0 || last > u64::from(u16::MAX) {
        return Err(Error::InvalidRegisterAddress);
    }
    Ok(address as u16)
}

fn ranges_overlap(a: u16, b: u16) -> bool {
    let a_start = u32::from(a);
    let b_start = u32::from(b);
    a_start < b_start + 2 && b_start < a_start + 2
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let field = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let field = bytes.get(offset..offset.checked_add(8)?)?;
    Some(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

fn parse_aml_sleep(aml: &[u8], selected: &[u8; 4]) -> Result<(u8, u8), Error> {
    let mut cursor = 0usize;
    let mut terms = 0usize;
    let mut found = None;
    let mut scope_ends = [0usize; MAX_ROOT_SCOPE_DEPTH];
    let mut scope_depth = 0usize;
    let mut end = aml.len();
    let mut if_end = None;
    while cursor < aml.len() {
        if cursor == end {
            if scope_depth == 0 {
                break;
            }
            scope_depth -= 1;
            end = scope_ends[scope_depth];
            if_end = None;
            continue;
        }
        let aml = &aml[..end];
        terms += 1;
        if terms > MAX_AML_TERMS {
            return Err(Error::MalformedAml);
        }
        match aml[cursor] {
            AML_NAME_OP => {
                cursor += 1;
                let (name, name_len, is_root_segment) = parse_name_string(&aml[cursor..])?;
                cursor = cursor.checked_add(name_len).ok_or(Error::MalformedAml)?;
                if is_root_segment && name == selected {
                    if found.is_some() {
                        return Err(Error::DuplicateS5Object);
                    }
                    let (types, object_len) = parse_s5_package(&aml[cursor..])?;
                    cursor = cursor.checked_add(object_len).ok_or(Error::MalformedAml)?;
                    found = Some(types);
                } else {
                    let object_len = skip_data_object(&aml[cursor..])?;
                    cursor = cursor.checked_add(object_len).ok_or(Error::MalformedAml)?;
                }
                let _ = name;
            }
            AML_SCOPE_OP => {
                let (scope_end, body_start) = package_bounds(aml, cursor + 1)?;
                let (_, name_len, _) = parse_name_string(&aml[body_start..scope_end])?;
                let name_end = body_start + name_len;
                if aml.get(body_start..name_end) == Some(&[0x5c, 0x00][..]) {
                    if scope_depth == MAX_ROOT_SCOPE_DEPTH {
                        return Err(Error::MalformedAml);
                    }
                    scope_ends[scope_depth] = end;
                    scope_depth += 1;
                    end = scope_end;
                    cursor = name_end;
                } else {
                    cursor = skip_namespace_package(aml, cursor + 1, PackageHeader::Name)?;
                }
            }
            AML_METHOD_OP => {
                cursor = skip_namespace_package(aml, cursor + 1, PackageHeader::NameAndFlags)?;
            }
            AML_EXT_OP => {
                let opcode = *aml.get(cursor + 1).ok_or(Error::MalformedAml)?;
                match opcode {
                    // AML namespace containers are skipped as bounded packages:
                    // bytes inside another scope/method cannot impersonate the
                    // root-level _S5 declaration.
                    0x81..=0x87 => {
                        let kind = match opcode {
                            0x81 => PackageHeader::NameAndFlags,
                            0x82 | 0x85 => PackageHeader::Name,
                            0x83 => PackageHeader::NameAndFixedBytes(6),
                            0x84 => PackageHeader::NameAndFixedBytes(3),
                            0x86 => PackageHeader::TwoNamesAndFlags,
                            0x87 => PackageHeader::TwoNamesTermArgAndFlags,
                            _ => return Err(Error::UnsupportedAml),
                        };
                        cursor = skip_namespace_package(aml, cursor + 2, kind)?;
                    }
                    // Mutex and Event have a NameString and no package body.
                    0x01 | 0x02 => {
                        let (_, name_len, _) =
                            parse_name_string(aml.get(cursor + 2..).ok_or(Error::MalformedAml)?)?;
                        cursor = cursor
                            .checked_add(2 + name_len)
                            .ok_or(Error::MalformedAml)?;
                        if opcode == 0x01 {
                            cursor = cursor.checked_add(1).ok_or(Error::MalformedAml)?;
                        }
                        if cursor > aml.len() {
                            return Err(Error::MalformedAml);
                        }
                    }
                    // OperationRegion is name, space ID, and two TermArgs.
                    0x80 => {
                        let (_, name_len, _) = parse_name_string(&aml[cursor + 2..])?;
                        cursor = cursor
                            .checked_add(2 + name_len)
                            .ok_or(Error::MalformedAml)?;
                        cursor = cursor.checked_add(1).ok_or(Error::MalformedAml)?;
                        if cursor > aml.len() {
                            return Err(Error::MalformedAml);
                        }
                        for _ in 0..2 {
                            let term_len = skip_term_arg(&aml[cursor..])?;
                            cursor = cursor.checked_add(term_len).ok_or(Error::MalformedAml)?;
                        }
                    }
                    _ => return Err(Error::UnsupportedAml),
                }
            }
            0x06 => {
                // AliasOp: SourceObject followed by AliasObject. Through a second name a skipped
                // block could change the sleep object unseen.
                cursor += 1;
                for _ in 0..2 {
                    let (name, name_len, _) = parse_name_string(&aml[cursor..])?;
                    if name.ends_with(selected) {
                        return Err(Error::UnsupportedAml);
                    }
                    cursor = cursor.checked_add(name_len).ok_or(Error::MalformedAml)?;
                }
            }
            0x15 => {
                // ExternalOp: NameString, ObjectType, and ArgumentCount.
                cursor += 1;
                let (_, name_len, _) = parse_name_string(&aml[cursor..])?;
                cursor = cursor
                    .checked_add(name_len + 2)
                    .ok_or(Error::MalformedAml)?;
                if cursor > aml.len() {
                    return Err(Error::MalformedAml);
                }
            }
            block @ (AML_IF_OP | AML_ELSE_OP) => {
                // Firmware of physical PCs has these at the root. Its branch is unknown without an
                // interpreter; the check after the loop keeps it away from the object.
                let (block_end, body_start) = package_bounds(aml, cursor + 1)?;
                let well_formed = if block == AML_IF_OP {
                    body_start < block_end
                } else {
                    if_end == Some(cursor)
                };
                if !well_formed {
                    return Err(Error::MalformedAml);
                }
                cursor = block_end;
                if_end = (block == AML_IF_OP).then_some(block_end);
            }
            0xa3 => cursor += 1, // NoopOp
            _ => return Err(Error::UnsupportedAml),
        }
    }
    // The table can run code while it loads, also in what is skipped here: a condition, a method that
    // an operand calls, another scope. So the name may stand nowhere else, also not in a text,
    // through which AML can reach an object.
    if aml.windows(4).filter(|name| name == selected).count() > 1 {
        return Err(Error::UnsupportedAml);
    }
    found.ok_or(Error::MissingS5Object)
}

fn parse_name_string(bytes: &[u8]) -> Result<(&[u8], usize, bool), Error> {
    let mut cursor = 0usize;
    let mut root = false;
    let mut parents = 0usize;
    if bytes.get(cursor) == Some(&0x5c) {
        root = true;
        cursor += 1;
    } else {
        while bytes.get(cursor) == Some(&0x5e) {
            parents += 1;
            cursor += 1;
        }
    }
    let prefix_end = cursor;
    let count = match bytes.get(cursor).copied().ok_or(Error::MalformedAml)? {
        0x00 => return Ok((&[], cursor + 1, false)),
        0x2e => {
            cursor += 1;
            2
        }
        0x2f => {
            let count = usize::from(*bytes.get(cursor + 1).ok_or(Error::MalformedAml)?);
            cursor += 2;
            if count == 0 {
                return Err(Error::MalformedAml);
            }
            count
        }
        _ => 1,
    };
    let names_len = count.checked_mul(4).ok_or(Error::MalformedAml)?;
    let end = cursor.checked_add(names_len).ok_or(Error::MalformedAml)?;
    let segments = bytes.get(cursor..end).ok_or(Error::MalformedAml)?;
    for segment in segments.as_chunks::<4>().0 {
        if !valid_name_seg(segment) {
            return Err(Error::MalformedAml);
        }
    }
    let one_root_segment = count == 1 && parents == 0 && (root || prefix_end == 0);
    Ok((segments, end, one_root_segment))
}

fn valid_name_seg(segment: &[u8]) -> bool {
    segment.len() == 4
        && (segment[0] == b'_' || segment[0].is_ascii_uppercase())
        && segment[1..]
            .iter()
            .all(|byte| *byte == b'_' || byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

fn parse_s5_package(bytes: &[u8]) -> Result<((u8, u8), usize), Error> {
    if bytes.first() != Some(&AML_PACKAGE_OP) {
        return Err(Error::InvalidS5Package);
    }
    let (end, body_start) = package_bounds(bytes, 1)?;
    let count = *bytes.get(body_start).ok_or(Error::MalformedAml)?;
    if count != 2 && count != 4 {
        return Err(Error::InvalidS5Package);
    }
    let mut cursor = body_start + 1;
    let first = parse_integer(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
    cursor += first.1;
    let second = parse_integer(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
    cursor += second.1;
    if count == 4 {
        for _ in 0..2 {
            let reserved = parse_integer(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
            if reserved.0 != 0 {
                return Err(Error::InvalidS5Package);
            }
            cursor += reserved.1;
        }
    }
    if cursor != end {
        return Err(Error::InvalidS5Package);
    }
    if first.0 > 7 || second.0 > 7 {
        return Err(Error::SleepTypeOutOfRange);
    }
    Ok(((first.0 as u8, second.0 as u8), end))
}

fn parse_integer(bytes: &[u8]) -> Result<(u64, usize), Error> {
    let opcode = *bytes.first().ok_or(Error::MalformedAml)?;
    match opcode {
        0x00 => Ok((0, 1)),        // ZeroOp
        0x01 => Ok((1, 1)),        // OneOp
        0xff => Ok((u64::MAX, 1)), // OnesOp
        0x0a => Ok((u64::from(*bytes.get(1).ok_or(Error::MalformedAml)?), 2)),
        0x0b => Ok((u64::from(read_u16(bytes, 1).ok_or(Error::MalformedAml)?), 3)),
        0x0c => Ok((u64::from(read_u32(bytes, 1).ok_or(Error::MalformedAml)?), 5)),
        0x0e => Ok((read_u64(bytes, 1).ok_or(Error::MalformedAml)?, 9)),
        _ => Err(Error::InvalidS5Package),
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let field = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([field[0], field[1]]))
}

fn skip_data_object(bytes: &[u8]) -> Result<usize, Error> {
    let opcode = *bytes.first().ok_or(Error::MalformedAml)?;
    match opcode {
        0x00 | 0x01 | 0xff => Ok(1),
        0x0a => bytes.get(1).map(|_| 2).ok_or(Error::MalformedAml),
        0x0b => bytes.get(1..3).map(|_| 3).ok_or(Error::MalformedAml),
        0x0c => bytes.get(1..5).map(|_| 5).ok_or(Error::MalformedAml),
        0x0e => bytes.get(1..9).map(|_| 9).ok_or(Error::MalformedAml),
        0x0d => {
            let terminator = bytes[1..]
                .iter()
                .position(|byte| *byte == 0)
                .ok_or(Error::MalformedAml)?;
            Ok(terminator + 2)
        }
        0x11 | AML_PACKAGE_OP | AML_VAR_PACKAGE_OP => {
            let (end, _) = package_bounds(bytes, 1)?;
            Ok(end)
        }
        _ => {
            let (_, name_len, _) = parse_name_string(bytes)?;
            Ok(name_len)
        }
    }
}

/// An integer literal, a name, or a sum and the like of these, as firmware of physical PCs has
/// for the address of an OperationRegion. In AML the operator comes first, so this only counts
/// what must still follow. A name counts as one term: for a method that takes arguments the
/// walk loses its place, and then has to end in an error or at the only `_S5_` of the table.
fn skip_term_arg(bytes: &[u8]) -> Result<usize, Error> {
    let (mut cursor, mut left) = (0usize, 1usize);
    while left > 0 {
        let rest = bytes.get(cursor..).ok_or(Error::MalformedAml)?;
        match rest.first() {
            // Add, Subtract, Multiply, ShiftLeft, ShiftRight, And, Or, Xor: two operands and
            // a target.
            Some(0x72 | 0x74 | 0x77 | 0x79 | 0x7a | 0x7b | 0x7d | 0x7f) => {
                cursor += 1;
                left += 2;
            }
            _ => {
                cursor += skip_data_object(rest)?;
                left -= 1;
            }
        }
    }
    Ok(cursor)
}

#[derive(Clone, Copy)]
enum PackageHeader {
    Name,
    NameAndFlags,
    NameAndFixedBytes(usize),
    TwoNamesAndFlags,
    TwoNamesTermArgAndFlags,
}

fn skip_namespace_package(
    bytes: &[u8],
    pkg_length_offset: usize,
    header: PackageHeader,
) -> Result<usize, Error> {
    let (end, mut cursor) = package_bounds(bytes, pkg_length_offset)?;
    let (_, first_len, _) = parse_name_string(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
    if first_len == 1 && bytes[cursor] == 0 {
        return Err(Error::MalformedAml);
    }
    cursor = cursor.checked_add(first_len).ok_or(Error::MalformedAml)?;
    match header {
        PackageHeader::Name => {}
        PackageHeader::NameAndFlags => {
            cursor = cursor.checked_add(1).ok_or(Error::MalformedAml)?;
        }
        PackageHeader::NameAndFixedBytes(count) => {
            cursor = cursor.checked_add(count).ok_or(Error::MalformedAml)?;
        }
        PackageHeader::TwoNamesAndFlags => {
            cursor = skip_nonempty_name(bytes, cursor, end)?;
            cursor = cursor.checked_add(1).ok_or(Error::MalformedAml)?;
        }
        PackageHeader::TwoNamesTermArgAndFlags => {
            cursor = skip_nonempty_name(bytes, cursor, end)?;
            let term_len = skip_term_arg(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
            cursor = cursor
                .checked_add(term_len)
                .and_then(|value| value.checked_add(1))
                .ok_or(Error::MalformedAml)?;
        }
    }
    if cursor > end {
        return Err(Error::MalformedAml);
    }
    Ok(end)
}

fn skip_nonempty_name(bytes: &[u8], cursor: usize, end: usize) -> Result<usize, Error> {
    let (name, name_len, _) =
        parse_name_string(bytes.get(cursor..end).ok_or(Error::MalformedAml)?)?;
    if name.is_empty() {
        return Err(Error::MalformedAml);
    }
    cursor.checked_add(name_len).ok_or(Error::MalformedAml)
}

fn package_bounds(bytes: &[u8], pkg_length_offset: usize) -> Result<(usize, usize), Error> {
    let lead = *bytes.get(pkg_length_offset).ok_or(Error::MalformedAml)?;
    let follow = usize::from((lead >> 6) & 0x03);
    if follow != 0 && lead & 0x30 != 0 {
        return Err(Error::MalformedAml);
    }
    let encoded_len = 1usize + follow;
    let mut package_len = if follow == 0 {
        usize::from(lead & 0x3f)
    } else {
        usize::from(lead & 0x0f)
    };
    for index in 0..follow {
        let byte = usize::from(
            *bytes
                .get(pkg_length_offset + 1 + index)
                .ok_or(Error::MalformedAml)?,
        );
        package_len |= byte << (4 + 8 * index);
    }
    if package_len < encoded_len {
        return Err(Error::MalformedAml);
    }
    let end = pkg_length_offset
        .checked_add(package_len)
        .ok_or(Error::MalformedAml)?;
    let body_start = pkg_length_offset
        .checked_add(encoded_len)
        .ok_or(Error::MalformedAml)?;
    if end > bytes.len() || body_start > end {
        return Err(Error::MalformedAml);
    }
    Ok((end, body_start))
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::{
        fadt_facs_address, parse_acpi_enable, parse_reset, parse_s3, parse_s5, AcpiTableSnapshot,
        Error, Pm1Setting, S5Plan, TableSnapshot,
    };
    use std::vec;
    use std::vec::Vec;

    const DSDT_ADDRESS: u64 = 0x1234_5000;

    fn finish_table(mut bytes: Vec<u8>, signature: &[u8; 4]) -> Vec<u8> {
        bytes[..4].copy_from_slice(signature);
        let len = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&len.to_le_bytes());
        bytes[9] = 0;
        let checksum = bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        bytes[9] = 0u8.wrapping_sub(checksum);
        bytes
    }

    fn dsdt(aml: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 36];
        bytes.extend_from_slice(aml);
        finish_table(bytes, b"DSDT")
    }

    fn fadt(pm1a: u32, pm1b: u32) -> Vec<u8> {
        let mut bytes = vec![0; 116];
        bytes[40..44].copy_from_slice(&(DSDT_ADDRESS as u32).to_le_bytes());
        bytes[64..68].copy_from_slice(&pm1a.to_le_bytes());
        bytes[68..72].copy_from_slice(&pm1b.to_le_bytes());
        bytes[89] = 2;
        finish_table(bytes, b"FACP")
    }

    fn package(bytes: &[u8]) -> Vec<u8> {
        assert!(bytes.len() < 0x3f);
        let mut out = vec![0x12, (bytes.len() + 1) as u8];
        out.extend_from_slice(bytes);
        out
    }

    fn integer(value: u8) -> Vec<u8> {
        match value {
            0 => vec![0x00],
            1 => vec![0x01],
            value => vec![0x0a, value],
        }
    }

    fn root_s5(first: u8, second: u8) -> Vec<u8> {
        let first = integer(first);
        let second = integer(second);
        let mut package_body = vec![2];
        package_body.extend_from_slice(&first);
        package_body.extend_from_slice(&second);
        let mut aml = vec![0x08];
        aml.extend_from_slice(b"_S5_");
        aml.extend_from_slice(&package(&package_body));
        aml
    }

    fn parse(fadt_bytes: &[u8], dsdt_bytes: &[u8]) -> Result<S5Plan, Error> {
        parse_s5(AcpiTableSnapshot::new(
            TableSnapshot::new(fadt_bytes, 0x1234_4000),
            TableSnapshot::new(dsdt_bytes, DSDT_ADDRESS),
        ))
    }

    #[test]
    #[ignore = "requires explicit QEMU/OVMF firmware snapshots; see verification/README.md"]
    fn validates_external_qemu_tables_and_rejects_mutations() {
        let fadt = std::fs::read(std::env::var("NOS_ACPI_FADT").expect("NOS_ACPI_FADT"))
            .expect("read external FADT");
        let dsdt = std::fs::read(std::env::var("NOS_ACPI_DSDT").expect("NOS_ACPI_DSDT"))
            .expect("read external DSDT");
        let fadt_address = std::env::var("NOS_ACPI_FADT_ADDRESS")
            .expect("NOS_ACPI_FADT_ADDRESS")
            .parse::<u64>()
            .expect("decimal FADT source address");
        let dsdt_address = std::env::var("NOS_ACPI_DSDT_ADDRESS")
            .expect("NOS_ACPI_DSDT_ADDRESS")
            .parse::<u64>()
            .expect("decimal DSDT source address");
        let parse = |fadt: &[u8], dsdt: &[u8]| {
            parse_s5(AcpiTableSnapshot::new(
                TableSnapshot::new(fadt, fadt_address),
                TableSnapshot::new(dsdt, dsdt_address),
            ))
        };
        let plan = parse(&fadt, &dsdt).expect("complete QEMU firmware tables");
        assert_eq!(plan.pm1a().address(), 0x604);
        assert_eq!(plan.pm1a().sleep_type(), 0);
        assert_eq!(plan.pm1b(), None);

        for prefix in 0..fadt.len() {
            assert!(parse(&fadt[..prefix], &dsdt).is_err());
        }
        for prefix in 0..dsdt.len() {
            assert!(parse(&fadt, &dsdt[..prefix]).is_err());
        }
        for is_fadt in [true, false] {
            let original = if is_fadt { &fadt } else { &dsdt };
            for (offset, value, expected) in [
                (0, b'?', Error::InvalidSignature),
                (9, original[9] ^ 1, Error::InvalidChecksum),
            ] {
                let mut bad = original.clone();
                bad[offset] = value;
                let result = if is_fadt {
                    parse(&bad, &dsdt)
                } else {
                    parse(&fadt, &bad)
                };
                assert_eq!(result, Err(expected));
            }
            let mut bad = original.clone();
            bad[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
            let result = if is_fadt {
                parse(&bad, &dsdt)
            } else {
                parse(&fadt, &bad)
            };
            assert_eq!(result, Err(Error::TableLengthMismatch));
        }

        let mut bad_fadt = fadt.clone();
        assert!(bad_fadt.len() >= 184, "fixture must include PM1a GAS");
        bad_fadt[172..176].copy_from_slice(&[1, 16, 0, 2]);
        bad_fadt[176..184].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            parse(&finish_table(bad_fadt, b"FACP"), &dsdt),
            Err(Error::InvalidRegisterAddress)
        );
        assert_eq!(
            parse_s5(AcpiTableSnapshot::new(
                TableSnapshot::new(&fadt, fadt_address),
                TableSnapshot::new(&dsdt, dsdt_address.checked_add(1).unwrap()),
            )),
            Err(Error::DsdtAddressMismatch)
        );
        for (suffix, expected) in [
            (vec![0xfe], Error::UnsupportedAml),
            (vec![0x10, 0x3f], Error::MalformedAml),
            (root_s5(0, 0), Error::DuplicateS5Object),
        ] {
            let mut bad_dsdt = dsdt.clone();
            bad_dsdt.extend_from_slice(&suffix);
            assert_eq!(
                parse(&fadt, &finish_table(bad_dsdt, b"DSDT")),
                Err(expected)
            );
        }

        // Optional S3 extension: the FACS captured from the same guest.
        let Ok(facs_path) = std::env::var("NOS_ACPI_FACS") else {
            return;
        };
        let facs = std::fs::read(facs_path).expect("read external FACS");
        let facs_address = fadt_facs_address(&fadt).expect("FADT FACS pointer");
        let s3 = |facs_bytes: &[u8], address: u64| {
            parse_s3(
                AcpiTableSnapshot::new(
                    TableSnapshot::new(&fadt, fadt_address),
                    TableSnapshot::new(&dsdt, dsdt_address),
                ),
                TableSnapshot::new(facs_bytes, address),
            )
        };
        let plan = s3(&facs, facs_address).expect("complete QEMU S3 tables");
        assert_eq!(plan.pm1a().address(), 0x604);
        assert_eq!(plan.pm1a().sleep_type(), 1);
        assert_eq!(plan.pm1a_event().status(), 0x600);
        assert_eq!(plan.facs().version(), 0);
        assert!(plan
            .facs()
            .wake_plan(0x8000, None, super::ExtendedVectorPolicy::Specification)
            .is_ok());
        assert_eq!(
            s3(&facs, facs_address + 64),
            Err(Error::FacsAddressMismatch)
        );
        for prefix in 0..facs.len() {
            assert!(s3(&facs[..prefix], facs_address).is_err());
        }
        let mut bad = facs.clone();
        bad[0] = b'?';
        assert_eq!(s3(&bad, facs_address), Err(Error::InvalidSignature));
    }

    fn reset_fadt(flags: u32, gas: [u8; 4], address: u64, value: u8) -> Vec<u8> {
        let mut bytes = fadt(0x404, 0);
        bytes.resize(129, 0);
        bytes[112..116].copy_from_slice(&flags.to_le_bytes());
        bytes[116..120].copy_from_slice(&gas);
        bytes[120..128].copy_from_slice(&address.to_le_bytes());
        bytes[128] = value;
        finish_table(bytes, b"FACP")
    }

    #[test]
    fn finds_the_command_that_asks_for_acpi_mode() {
        let tables = extended_fadt();
        let plan = S5Plan {
            pm1a: Pm1Setting {
                address: 0x404,
                sleep_type: 0,
            },
            pm1b: Some(Pm1Setting {
                address: 0x504,
                sleep_type: 0,
            }),
        };
        let ask = |port: u32, value, change: &dyn Fn(&mut [u8])| {
            let mut bytes = tables.clone();
            bytes[48..52].copy_from_slice(&port.to_le_bytes());
            bytes[52] = value;
            change(&mut bytes);
            parse_acpi_enable(&finish_table(bytes, b"FACP"), plan)
        };
        let same = |_: &mut [u8]| {};
        assert_eq!(ask(0xb2, 0xf0, &same), Ok(Some((0xb2, 0xf0))));
        assert_eq!(ask(0, 0xf0, &same), Ok(None));
        assert_eq!(ask(0xb2, 0, &same), Ok(None));
        assert_eq!(
            ask(0x1_00b2, 0xf0, &same),
            Err(Error::InvalidRegisterAddress)
        );
        for port in [0x404, 0x405, 0x504, 0x505] {
            assert_eq!(ask(port, 0xf0, &same), Err(Error::AliasedRegisters));
        }
        for (at, length) in [(56, 88), (60, 88), (64, 89), (68, 89)] {
            let block = |bytes: &mut [u8]| {
                bytes[at..at + 4].copy_from_slice(&0xb0u32.to_le_bytes());
                bytes[length] = 4;
            };
            assert_eq!(ask(0xb3, 0xf0, &block), Err(Error::AliasedRegisters));
            assert_eq!(ask(0xb4, 0xf0, &block), Ok(Some((0xb4, 0xf0))));
        }
        for (at, length) in [(148, 88), (160, 88), (172, 89), (184, 89)] {
            let block = |bytes: &mut [u8]| {
                bytes[at + 4..at + 12].copy_from_slice(&0xb0u64.to_le_bytes());
                bytes[length] = 4;
            };
            assert_eq!(ask(0xb3, 0xf0, &block), Err(Error::AliasedRegisters));
        }
        let mut bad = tables.clone();
        bad[52] ^= 1;
        assert_eq!(parse_acpi_enable(&bad, plan), Err(Error::InvalidChecksum));
        assert_eq!(
            parse_acpi_enable(&finish_table(vec![0; 50], b"FACP"), plan),
            Err(Error::InvalidFadtLength)
        );
    }

    #[test]
    fn extracts_only_a_supported_system_io_byte_reset_register() {
        const SUP: u32 = 1 << 10;
        let io = [1, 8, 0, 1];
        let reset = parse_reset(&reset_fadt(SUP, io, 0xcf9, 0x0f)).unwrap();
        assert_eq!((reset.port(), reset.value()), (0xcf9, 0x0f));
        assert!(parse_reset(&reset_fadt(SUP, [1, 8, 0, 0], 0xcf9, 6)).is_ok());
        assert_eq!(parse_reset(&fadt(0x404, 0)), Err(Error::ResetUnsupported));
        assert_eq!(
            parse_reset(&reset_fadt(0, io, 0xcf9, 6)),
            Err(Error::ResetUnsupported)
        );
        for gas in [
            [0, 8, 0, 1],
            [2, 8, 0, 1],
            [1, 16, 0, 1],
            [1, 8, 1, 1],
            [1, 8, 0, 2],
        ] {
            assert_eq!(
                parse_reset(&reset_fadt(SUP, gas, 0xcf9, 6)),
                Err(Error::InvalidGas)
            );
        }
        for address in [0, 0x1_0000] {
            assert_eq!(
                parse_reset(&reset_fadt(SUP, io, address, 6)),
                Err(Error::InvalidRegisterAddress)
            );
        }
        let mut bad = reset_fadt(SUP, io, 0xcf9, 6);
        bad[9] ^= 1;
        assert_eq!(parse_reset(&bad), Err(Error::InvalidChecksum));
        bad[9] ^= 1;
        bad[0] = b'?';
        assert_eq!(parse_reset(&bad), Err(Error::InvalidSignature));
    }

    #[test]
    fn extracts_root_s5_and_creates_read_only_register_settings() {
        let plan = parse(&fadt(0x404, 0x408), &dsdt(&root_s5(0, 1))).unwrap();
        assert_eq!(plan.pm1a().address(), 0x404);
        assert_eq!(plan.pm1a().sleep_type(), 0);
        assert_eq!(plan.pm1a().apply_to(0xffff), 0xe3ff);
        let pm1b = plan.pm1b().unwrap();
        assert_eq!(pm1b.address(), 0x408);
        assert_eq!(pm1b.sleep_type(), 1);
    }

    #[test]
    fn accepts_the_legacy_pm1a_register_without_pm1b() {
        let plan = parse(&fadt(0x404, 0), &dsdt(&root_s5(5, 6))).unwrap();
        assert_eq!(plan.pm1a().sleep_type(), 5);
        assert_eq!(plan.pm1b(), None);
    }

    #[test]
    fn validates_sdt_signatures_lengths_and_checksums() {
        let valid_fadt = fadt(0x404, 0);
        let valid_dsdt = dsdt(&root_s5(0, 0));
        let mut bad = valid_fadt.clone();
        bad[0] = b'X';
        assert_eq!(parse(&bad, &valid_dsdt), Err(Error::InvalidSignature));
        let mut bad = valid_dsdt.clone();
        bad[20] ^= 1;
        assert_eq!(parse(&valid_fadt, &bad), Err(Error::InvalidChecksum));
        let mut bad = valid_fadt.clone();
        let declared_len = bad.len() as u32 + 1;
        bad[4..8].copy_from_slice(&declared_len.to_le_bytes());
        assert_eq!(parse(&bad, &valid_dsdt), Err(Error::TableLengthMismatch));
        let mut bad = valid_dsdt.clone();
        bad.push(0);
        assert_eq!(parse(&valid_fadt, &bad), Err(Error::TableLengthMismatch));
    }

    #[test]
    fn rejects_wrong_dsdt_address_and_missing_aml_s5() {
        assert_eq!(
            parse_s5(AcpiTableSnapshot::new(
                TableSnapshot::new(&fadt(0x404, 0), 0x1234_4000),
                TableSnapshot::new(&dsdt(&root_s5(0, 0)), DSDT_ADDRESS + 1),
            )),
            Err(Error::DsdtAddressMismatch)
        );
        assert_eq!(
            parse_s5(AcpiTableSnapshot::new(
                TableSnapshot::new(&fadt(0x404, 0), 0),
                TableSnapshot::new(&dsdt(&root_s5(0, 0)), DSDT_ADDRESS),
            )),
            Err(Error::InvalidTableSourceAddress)
        );
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&[])),
            Err(Error::MissingS5Object)
        );
    }

    #[test]
    fn skips_root_conditions_that_do_not_name_the_object() {
        // If (Zero) { Name (ABCD, Zero) } Else { Name (ABCD, One) }
        let other = |name: &[u8; 4]| {
            let mut aml = vec![0xa0, 8, 0x00, 0x08];
            aml.extend_from_slice(name);
            aml.extend_from_slice(&[0x00, 0xa1, 7, 0x08]);
            aml.extend_from_slice(name);
            aml.push(0x01);
            aml
        };
        for before in [true, false] {
            let (first, second) = (other(b"ABCD"), root_s5(5, 0));
            let aml = if before {
                [first, second]
            } else {
                [second, first]
            }
            .concat();
            let plan = parse(&fadt(0x604, 0), &dsdt(&aml)).unwrap();
            assert_eq!(plan.pm1a().sleep_type(), 5);
        }
        // Which branch the firmware takes is unknown, also beside a definition at the root.
        for aml in [other(b"_S5_"), [root_s5(5, 0), other(b"_S5_")].concat()] {
            assert_eq!(
                parse(&fadt(0x604, 0), &dsdt(&aml)),
                Err(Error::UnsupportedAml)
            );
        }
        // The same inside a root scope, and for an Else alone.
        let inside = [other(b"ABCD"), root_s5(5, 0)].concat();
        let plan = parse(&fadt(0x604, 0), &dsdt(&root_scope(&inside))).unwrap();
        assert_eq!(plan.pm1a().sleep_type(), 5);
        let named = other(b"_S5_").split_off(9);
        let aml = [root_s5(5, 0), vec![0xa0, 2, 0x01], named].concat();
        assert_eq!(
            parse(&fadt(0x604, 0), &dsdt(&aml)),
            Err(Error::UnsupportedAml)
        );
        // Method (MUTA) { Store (7, Index (_S5_, 0)) } and If (MUTA ()) {}: firmware uses 7, not 5.
        let mut method = vec![0x14, 16];
        method.extend_from_slice(b"MUTA\x00\x70\x0a\x07\x88_S5_\x00\x00");
        let call = [&[0xa0, 5][..], b"MUTA"].concat();
        let aml = [root_s5(5, 0), method.clone(), call].concat();
        assert_eq!(
            parse(&fadt(0x604, 0), &dsdt(&aml)),
            Err(Error::UnsupportedAml)
        );
        // OperationRegion (REGN, SystemIO, MUTA, One) and Device (DEV0) { If (MUTA ()) {} }.
        for term in [
            &b"\x5b\x80REGN\x01MUTA\x01"[..],
            b"\x5b\x82\x0bDEV0\xa0\x05MUTA",
        ] {
            let aml = [root_s5(5, 0), method.clone(), term.to_vec()].concat();
            assert_eq!(
                parse(&fadt(0x604, 0), &dsdt(&aml)),
                Err(Error::UnsupportedAml)
            );
            let harmless = [root_s5(5, 0), term.to_vec()].concat();
            assert!(parse(&fadt(0x604, 0), &dsdt(&harmless)).is_ok());
        }
        // An If without a condition, and an Else that does not directly follow an If.
        let (yes, no) = (vec![0xa0, 2, 0x01], vec![0xa1, 1]);
        for (blocks, ok) in [
            ([yes.clone(), no.clone()].concat(), true),
            (vec![0xa0, 1], false),
            (no.clone(), false),
            (vec![0xa1, 2, 0x01], false),
            ([yes.clone(), vec![0xa3], no.clone()].concat(), false),
            ([yes.clone(), no.clone(), no.clone()].concat(), false),
            ([root_scope(&yes), no].concat(), false),
        ] {
            let aml = [root_s5(5, 0), blocks].concat();
            let result = parse(&fadt(0x604, 0), &dsdt(&aml)).map(|plan| plan.pm1a().sleep_type());
            let expected = if ok { Ok(5) } else { Err(Error::MalformedAml) };
            assert_eq!(result, expected);
        }
        // A block that ends behind the table.
        let aml = [root_s5(5, 0), vec![0xa0, 9, 0x00]].concat();
        assert_eq!(
            parse(&fadt(0x604, 0), &dsdt(&aml)),
            Err(Error::MalformedAml)
        );
    }

    #[test]
    fn passes_a_region_whose_address_is_a_sum() {
        let fadt = fadt(0x1804, 0);
        let region = |address: &[u8]| {
            let mut aml = [b"\x5b\x80RGN0\x00", address, b"\x0b\x00\x10"].concat();
            aml.extend(four_element_s5(7, 0, [0, 0]));
            parse(&fadt, &dsdt(&aml)).map(|plan| plan.pm1a().sleep_type())
        };
        // Add (\\_SB_.PCI0.BASE, 0x5000), and Or (Add (BASE, 1), 2).
        assert_eq!(region(b"\x72\\\x2f\x03_SB_PCI0BASE\x0b\x00\x50\x00"), Ok(7));
        assert_eq!(region(b"\x7d\x72BASE\x01\x00\x0a\x02\x00"), Ok(7));
        for operator in [0x74, 0x77, 0x79, 0x7a, 0x7b, 0x7d, 0x7f] {
            assert_eq!(region(&[&[operator][..], b"BASE\x01\x00"].concat()), Ok(7));
        }
        // Not an operator that this parser knows.
        assert_eq!(region(b"\x78BASE\x01\x00\x00"), Err(Error::MalformedAml));
        // Only operators, up to the end of the table.
        let endless = [&b"\x5b\x80RGN0\x00"[..], &[0x72; 4096]].concat();
        assert_eq!(parse(&fadt, &dsdt(&endless)), Err(Error::MalformedAml));
    }

    #[test]
    fn refuses_a_second_name_for_the_sleep_object() {
        // Alias (_S5_, XXXX) and If (One) { Store (7, Index (XXXX, 0)) }: firmware uses 7, not 5.
        let store = [
            0xa0, 12, 0x01, 0x70, 0x0a, 7, 0x88, b'X', b'X', b'X', b'X', 0x00, 0x00,
        ];
        for (names, expected) in [
            (&b"_S5_XXXX"[..], Err(Error::UnsupportedAml)),
            (b"\\_S5_XXXX", Err(Error::UnsupportedAml)),
            (b"XXXX_S5_", Err(Error::UnsupportedAml)),
            (b"YYYYXXXX", Ok(5)),
        ] {
            let aml = [root_s5(5, 0), vec![0x06], names.to_vec(), store.to_vec()].concat();
            let result = parse(&fadt(0x604, 0), &dsdt(&aml)).map(|plan| plan.pm1a().sleep_type());
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn finds_s5_behind_hundreds_of_kilobytes() {
        // Name (ABCD, Buffer (4096) {}) as often as fits in the largest table.
        let mut block = vec![0x08];
        block.extend_from_slice(b"ABCD");
        block.extend_from_slice(&[0x11, 0x86, 0x00, 0x01, 0x0b, 0x00, 0x10]);
        block.resize(block.len() + 4096, 0);
        let mut aml = block.repeat((super::MAX_TABLE_LEN - 64) / block.len());
        aml.extend(root_s5(5, 0));
        let table = dsdt(&aml);
        assert!(table.len() > 1_000_000);
        assert_eq!(
            parse(&fadt(0x604, 0), &table).unwrap().pm1a().sleep_type(),
            5
        );
    }

    #[test]
    fn rejects_duplicate_or_non_root_s5_declarations() {
        let mut duplicate = root_s5(0, 0);
        duplicate.extend_from_slice(&root_s5(1, 1));
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&duplicate)),
            Err(Error::DuplicateS5Object)
        );

        // A bounded Scope package containing bytes that look like _S5 is not a
        // root NameOp and must not be discovered by searching for byte strings.
        let nested = root_s5(0, 0);
        let mut scoped = vec![0x10, (nested.len() + 5) as u8];
        scoped.extend_from_slice(b"_SB_");
        scoped.extend_from_slice(&nested);
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&scoped)),
            Err(Error::MissingS5Object)
        );
    }

    #[test]
    fn rejects_malformed_and_ambiguous_s5_packages() {
        let mut wrong_count = vec![0x08];
        wrong_count.extend_from_slice(b"_S5_");
        wrong_count.extend_from_slice(&package(&[3, 0, 0, 0]));
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&wrong_count)),
            Err(Error::InvalidS5Package)
        );

        let mut truncated = vec![0x08];
        truncated.extend_from_slice(b"_S5_");
        truncated.extend_from_slice(&[0x12, 0x3f, 2, 0, 0]);
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&truncated)),
            Err(Error::MalformedAml)
        );

        let mut extra = vec![0x08];
        extra.extend_from_slice(b"_S5_");
        extra.extend_from_slice(&package(&[2, 0, 0, 0]));
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&extra)),
            Err(Error::InvalidS5Package)
        );
    }

    #[test]
    fn rejects_unsupported_aml_and_sleep_types_outside_three_bits() {
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&[0x99])),
            Err(Error::UnsupportedAml)
        );
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&root_s5(0x0a, 0))),
            Err(Error::SleepTypeOutOfRange)
        );
    }

    #[test]
    fn rejects_bad_pm1_ranges_lengths_aliases_and_hw_reduced_mode() {
        assert_eq!(
            parse(&fadt(0, 0), &dsdt(&root_s5(0, 0))),
            Err(Error::MissingPm1aRegister)
        );
        assert_eq!(
            parse(&fadt(0xffff, 0), &dsdt(&root_s5(0, 0))),
            Err(Error::InvalidRegisterAddress)
        );
        assert_eq!(
            parse(&fadt(0x404, 0x405), &dsdt(&root_s5(0, 0))),
            Err(Error::AliasedRegisters)
        );
        let mut short = fadt(0x404, 0);
        short[89] = 1;
        let short = finish_table(short, b"FACP");
        assert_eq!(
            parse(&short, &dsdt(&root_s5(0, 0))),
            Err(Error::InvalidPm1Length)
        );
        let mut reduced = fadt(0x404, 0);
        reduced[112..116].copy_from_slice(&(1u32 << 20).to_le_bytes());
        let reduced = finish_table(reduced, b"FACP");
        assert_eq!(
            parse(&reduced, &dsdt(&root_s5(0, 0))),
            Err(Error::UnsupportedHardwareReducedAcpi)
        );
    }

    #[test]
    fn prefers_valid_extended_pm1_gas_and_dsdt_address() {
        let mut fadt = vec![0; 196];
        fadt[40..44].copy_from_slice(&1u32.to_le_bytes());
        fadt[64..68].copy_from_slice(&0x404u32.to_le_bytes());
        fadt[89] = 2;
        fadt[140..148].copy_from_slice(&DSDT_ADDRESS.to_le_bytes());
        fadt[172] = 1;
        fadt[173] = 16;
        fadt[176..184].copy_from_slice(&0x504u64.to_le_bytes());
        fadt[184] = 1;
        fadt[185] = 16;
        fadt[188..196].copy_from_slice(&0x508u64.to_le_bytes());
        let fadt = finish_table(fadt, b"FACP");
        let plan = parse(&fadt, &dsdt(&root_s5(3, 4))).unwrap();
        assert_eq!(plan.pm1a().address(), 0x504);
        assert_eq!(plan.pm1b().unwrap().address(), 0x508);
    }

    #[test]
    fn rejects_invalid_extended_gas_and_partial_fadt_extensions() {
        let mut fadt = vec![0; 184];
        fadt[40..44].copy_from_slice(&(DSDT_ADDRESS as u32).to_le_bytes());
        fadt[64..68].copy_from_slice(&0x404u32.to_le_bytes());
        fadt[89] = 2;
        fadt[172] = 0; // System Memory is not accepted for legacy PM1 I/O.
        fadt[173] = 16;
        fadt[176..184].copy_from_slice(&0x504u64.to_le_bytes());
        let fadt = finish_table(fadt, b"FACP");
        assert_eq!(parse(&fadt, &dsdt(&root_s5(0, 0))), Err(Error::InvalidGas));

        let mut partial = vec![0; 180];
        partial[40..44].copy_from_slice(&(DSDT_ADDRESS as u32).to_le_bytes());
        partial[64..68].copy_from_slice(&0x404u32.to_le_bytes());
        partial[89] = 2;
        let partial = finish_table(partial, b"FACP");
        assert_eq!(
            parse(&partial, &dsdt(&root_s5(0, 0))),
            Err(Error::InvalidFadtLength)
        );
    }

    #[test]
    fn rejects_non_package_s5_and_malformed_pkg_length() {
        let mut non_package = vec![0x08];
        non_package.extend_from_slice(b"_S5_");
        non_package.extend_from_slice(&[0x01]);
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&non_package)),
            Err(Error::InvalidS5Package)
        );

        let mut bad_length = vec![0x08];
        bad_length.extend_from_slice(b"_S5_");
        bad_length.extend_from_slice(&[0x12, 0x01]);
        assert_eq!(
            parse(&fadt(0x404, 0), &dsdt(&bad_length)),
            Err(Error::MalformedAml)
        );
    }

    #[test]
    fn validates_all_pkg_length_widths_and_rejects_reserved_lead_bits() {
        let firmware = fadt(0x404, 0);
        for follow in 1..=3u8 {
            let mut aml = vec![0x08];
            aml.extend_from_slice(b"_S5_");
            aml.push(0x12);
            let length_offset = aml.len();
            aml.push((follow << 6) | (follow + 4));
            aml.extend_from_slice(&[0; 3][..usize::from(follow)]);
            aml.extend_from_slice(&[2, 0, 1]);
            let plan = parse(&firmware, &dsdt(&aml)).unwrap();
            assert_eq!(plan.pm1a().sleep_type(), 0);

            for reserved in [0x10, 0x20, 0x30] {
                let mut malformed = aml.clone();
                malformed[length_offset] |= reserved;
                assert_eq!(
                    parse(&firmware, &dsdt(&malformed)),
                    Err(Error::MalformedAml),
                    "follow={follow}, reserved={reserved:#x}"
                );
            }
        }
    }

    #[test]
    fn rejects_all_truncated_length_encodings_and_out_of_bounds_packages() {
        let firmware = fadt(0x404, 0);
        for follow in 1..=3u8 {
            for available in 0..usize::from(follow) {
                let mut aml = vec![0x08];
                aml.extend_from_slice(b"_S5_");
                aml.extend_from_slice(&[0x12, follow << 6]);
                aml.extend_from_slice(&[0xff; 3][..available]);
                assert_eq!(parse(&firmware, &dsdt(&aml)), Err(Error::MalformedAml));
            }
        }
        for length in [
            &[0x00][..],
            &[0x40, 0x00],
            &[0x81, 0x00, 0x00],
            &[0xc2, 0x00, 0x00, 0x00],
            &[0x3f],
            &[0x4f, 0xff],
            &[0x8f, 0xff, 0xff],
            &[0xcf, 0xff, 0xff, 0xff],
        ] {
            let mut aml = vec![0x08];
            aml.extend_from_slice(b"_S5_");
            aml.push(0x12);
            aml.extend_from_slice(length);
            aml.extend_from_slice(&[2, 0, 0]);
            assert_eq!(parse(&firmware, &dsdt(&aml)), Err(Error::MalformedAml));
        }
    }

    #[test]
    fn rejects_truncated_objects_even_after_a_valid_s5() {
        let firmware = fadt(0x404, 0);
        let mut named_string = vec![0x08];
        named_string.extend_from_slice(b"TEXT");
        named_string.extend_from_slice(&[0x0d, b'x', 0]);
        let objects = [
            root_s5(5, 6),
            named_string,
            vec![0x10, 5, b'_', b'S', b'B', b'_'],
            vec![0x14, 6, b'T', b'E', b'S', b'T', 0],
            vec![0x5b, 0x82, 5, b'D', b'E', b'V', b'0'],
            vec![0x5b, 0x01, b'M', b'T', b'X', b'0', 0],
            vec![0x5b, 0x02, b'E', b'V', b'T', b'0'],
            vec![0x15, b'E', b'X', b'T', b'0', 1, 0],
        ];
        for object in objects {
            for cut in 1..object.len() {
                let truncated = &object[..cut];
                assert!(parse(&firmware, &dsdt(truncated)).is_err());
                let mut after_s5 = root_s5(0, 0);
                after_s5.extend_from_slice(truncated);
                assert!(
                    parse(&firmware, &dsdt(&after_s5)).is_err(),
                    "object={object:02x?}, cut={cut}"
                );
            }
        }
    }

    #[test]
    fn rejects_every_truncated_table_slice_without_panicking() {
        let firmware = fadt(0x404, 0);
        let definition = dsdt(&root_s5(0, 0));
        for cut in 0..firmware.len() {
            assert!(parse(&firmware[..cut], &definition).is_err());
        }
        for cut in 0..definition.len() {
            assert!(parse(&firmware, &definition[..cut]).is_err());
        }
    }

    fn extended_fadt() -> Vec<u8> {
        let mut bytes = fadt(0x404, 0x408);
        bytes.resize(196, 0);
        bytes[140..148].copy_from_slice(&DSDT_ADDRESS.to_le_bytes());
        for (offset, address) in [(172, 0x504u64), (184, 0x508u64)] {
            bytes[offset] = 1;
            bytes[offset + 1] = 16;
            bytes[offset + 3] = 2;
            bytes[offset + 4..offset + 12].copy_from_slice(&address.to_le_bytes());
        }
        finish_table(bytes, b"FACP")
    }

    #[test]
    fn rejects_each_invalid_pm1_gas_field_without_legacy_fallback() {
        let definition = dsdt(&root_s5(0, 0));
        for gas_offset in [172, 184] {
            for (field, invalid_values) in [
                (0, &[0, 2, 0x7f, 0xff][..]),
                (1, &[0, 8, 15, 17, 32, 0xff][..]),
                (2, &[1, 8, 16, 0xff][..]),
                (3, &[1, 3, 4, 0xff][..]),
            ] {
                for value in invalid_values {
                    let mut firmware = extended_fadt();
                    firmware[gas_offset + field] = *value;
                    let firmware = finish_table(firmware, b"FACP");
                    assert_eq!(
                        parse(&firmware, &definition),
                        Err(Error::InvalidGas),
                        "GAS={gas_offset}, field={field}, value={value}"
                    );
                }
            }
            for address in [0xffffu64, 0x1_0000, u64::MAX] {
                let mut firmware = extended_fadt();
                firmware[gas_offset + 4..gas_offset + 12].copy_from_slice(&address.to_le_bytes());
                let firmware = finish_table(firmware, b"FACP");
                assert_eq!(
                    parse(&firmware, &definition),
                    Err(Error::InvalidRegisterAddress)
                );
            }
        }
    }

    #[test]
    fn rejects_extended_pm1_overlap_and_wrong_extended_dsdt_binding() {
        let definition = dsdt(&root_s5(0, 0));
        for pm1b in [0x503u64, 0x504, 0x505] {
            let mut firmware = extended_fadt();
            firmware[188..196].copy_from_slice(&pm1b.to_le_bytes());
            let firmware = finish_table(firmware, b"FACP");
            assert_eq!(parse(&firmware, &definition), Err(Error::AliasedRegisters));
        }
        let mut firmware = extended_fadt();
        firmware[140..148].copy_from_slice(&(DSDT_ADDRESS + 1).to_le_bytes());
        let firmware = finish_table(firmware, b"FACP");
        assert_eq!(
            parse(&firmware, &definition),
            Err(Error::DsdtAddressMismatch)
        );
    }

    fn root_scope(body: &[u8]) -> Vec<u8> {
        let body_len = body.len() + 2;
        let mut bytes = vec![0x10];
        if body_len + 1 < 64 {
            bytes.push((body_len + 1) as u8);
        } else {
            let length = body_len + 2;
            assert!(length < 4096);
            bytes.push(0x40 | (length & 0x0f) as u8);
            bytes.push((length >> 4) as u8);
        }
        bytes.extend_from_slice(&[0x5c, 0x00]);
        bytes.extend_from_slice(body);
        bytes
    }

    fn four_element_s5(first: u8, second: u8, reserved: [u8; 2]) -> Vec<u8> {
        let mut body = vec![4];
        for value in [first, second, reserved[0], reserved[1]] {
            body.extend_from_slice(&integer(value));
        }
        let mut bytes = vec![0x08];
        bytes.extend_from_slice(b"_S5_");
        bytes.extend_from_slice(&package(&body));
        bytes
    }

    #[test]
    fn accepts_qemu_root_scope_and_four_element_sleep_package() {
        let firmware = fadt(0x604, 0);
        let aml = root_scope(&four_element_s5(0, 0, [0, 0]));
        let plan = parse(&firmware, &dsdt(&aml)).unwrap();
        assert_eq!(plan.pm1a().address(), 0x604);
        assert_eq!(plan.pm1a().sleep_type(), 0);
        assert_eq!(plan.pm1b(), None);
        assert_eq!(plan.pm1a().apply_to(1), 0x2001);
    }

    #[test]
    fn resumes_after_root_scopes_and_rejects_duplicate_s5() {
        let firmware = fadt(0x604, 0);
        let mut aml = root_scope(&[]);
        aml.extend_from_slice(&root_scope(&four_element_s5(5, 6, [0, 0])));
        aml.extend_from_slice(&[0xa3]);
        let plan = parse(&firmware, &dsdt(&aml)).unwrap();
        assert_eq!(plan.pm1a().sleep_type(), 5);

        for duplicate in [root_s5(0, 0), root_scope(&four_element_s5(0, 0, [0, 0]))] {
            let mut ambiguous = aml.clone();
            ambiguous.extend_from_slice(&duplicate);
            assert_eq!(
                parse(&firmware, &dsdt(&ambiguous)),
                Err(Error::DuplicateS5Object)
            );
        }
    }

    #[test]
    fn bounds_nested_root_scopes_without_recursive_stack_growth() {
        let firmware = fadt(0x604, 0);
        let mut aml = four_element_s5(0, 0, [0, 0]);
        for _ in 0..super::MAX_ROOT_SCOPE_DEPTH {
            aml = root_scope(&aml);
        }
        assert!(parse(&firmware, &dsdt(&aml)).is_ok());
        aml = root_scope(&aml);
        assert_eq!(parse(&firmware, &dsdt(&aml)), Err(Error::MalformedAml));
    }

    #[test]
    fn rejects_s5_package_that_escapes_its_root_scope() {
        let firmware = fadt(0x604, 0);
        let aml = root_scope(&four_element_s5(0, 0, [0, 0]));
        for removed_from_scope in 1..=4 {
            let mut malformed = aml.clone();
            malformed[1] -= removed_from_scope;
            assert!(parse(&firmware, &dsdt(&malformed)).is_err());
        }
        let mut unsupported = aml;
        unsupported.extend_from_slice(&[0x99]);
        assert_eq!(
            parse(&firmware, &dsdt(&unsupported)),
            Err(Error::UnsupportedAml)
        );
    }

    #[test]
    fn rejects_nonzero_or_truncated_reserved_s5_elements() {
        let firmware = fadt(0x604, 0);
        for reserved in [[1, 0], [0, 1], [1, 1], [0xff, 0]] {
            assert_eq!(
                parse(
                    &firmware,
                    &dsdt(&root_scope(&four_element_s5(0, 0, reserved)))
                ),
                Err(Error::InvalidS5Package)
            );
        }
        for body in [&[4, 0, 0][..], &[4, 0, 0, 0][..], &[4, 0, 0, 0x0a][..]] {
            let mut aml = vec![0x08];
            aml.extend_from_slice(b"_S5_");
            aml.extend_from_slice(&package(body));
            assert_eq!(
                parse(&firmware, &dsdt(&root_scope(&aml))),
                Err(Error::MalformedAml)
            );
        }
    }
}
