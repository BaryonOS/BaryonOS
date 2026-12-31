#![forbid(unsafe_code)]

//! Bounded USB HID boot-interface selection from one configuration snapshot.
//! Metadata only: no device identity, SET_PROTOCOL, transfer, or input authority.
//! The profile covers the speeds of USB 2, not a super-speed endpoint parser.

use crate::{DescriptorIter, ParseError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    Keyboard,
    Mouse,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speed {
    Low,
    Full,
    High,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Configuration,
    Framing(ParseError),
    Interface,
    NotBoot,
    MissingInterface,
    DuplicateInterface,
    HidDescriptor,
    Endpoint,
    EndpointCount,
    DuplicateEndpoint,
    AmbiguousInput,
    MissingInput,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootInterface {
    pub configuration_value: u8,
    pub interface_number: u8,
    pub protocol: Protocol,
    /// Advertised metadata only; this is not a validated Report descriptor or
    /// permission to allocate/transfer this many bytes.
    pub report_descriptor_length: u16,
    pub input_endpoint: u8,
    pub max_packet_size: u16,
    /// Within the limits of the speed: milliseconds, or at high speed the exponent plus one of a number of microframes.
    pub interval_ms: u8,
}

pub(crate) fn endpoint_mask(address: u8, attributes: u8) -> u32 {
    let bit = 1u32 << (address & 15);
    if attributes & 3 == 0 {
        // Control endpoints occupy both directions (USB 2.0, table 9-13).
        bit | (bit << 16)
    } else if address & 0x80 != 0 {
        bit << 16
    } else {
        bit
    }
}

struct Selected {
    binding: BootInterface,
    expected: u8,
    seen: u8,
    addresses: u32,
    input: bool,
}

impl Selected {
    fn hid_descriptor(&mut self, bytes: &[u8]) -> Result<(), Error> {
        // HID 1.11 sections 6.2.1 and 7.1: one HID descriptor before the
        // endpoints, with the mandatory Report descriptor entry first.
        if self.binding.report_descriptor_length != 0
            || self.seen != 0
            || bytes.len() < 9
            || bytes.len() != 6 + 3 * usize::from(bytes[5])
            || bytes[6] != 0x22
        {
            return Err(Error::HidDescriptor);
        }
        let length = u16::from_le_bytes([bytes[7], bytes[8]]);
        if length == 0 {
            return Err(Error::HidDescriptor);
        }
        self.binding.report_descriptor_length = length;
        Ok(())
    }

    fn endpoint(&mut self, bytes: &[u8], speed: Speed) -> Result<(), Error> {
        if self.binding.report_descriptor_length == 0 {
            return Err(Error::HidDescriptor);
        }
        if bytes.len() != 7 {
            return Err(Error::Endpoint);
        }
        if self.seen >= self.expected {
            return Err(Error::EndpointCount);
        }
        self.seen += 1;
        let address = bytes[2];
        let number = address & 15;
        let packet = u16::from_le_bytes([bytes[4], bytes[5]]);
        // USB 2.0 table 9-13. The limit also refuses more than one packet per microframe.
        // Devices with an interval outside the table exist, so that gets a value that works.
        let (limit, interval) = match speed {
            Speed::Low => (8, bytes[6].max(10)),
            Speed::Full => (64, bytes[6]),
            Speed::High if bytes[6] > 16 => (1024, 7), // 8 ms
            Speed::High => (1024, bytes[6]),
        };
        if number == 0
            || address & 0x70 != 0
            || bytes[3] != 3
            || packet == 0
            || packet > limit
            || bytes[6] == 0
        {
            return Err(Error::Endpoint);
        }
        let input = address & 0x80 != 0;
        let bit = endpoint_mask(address, bytes[3]);
        if self.addresses & bit != 0 {
            return Err(Error::DuplicateEndpoint);
        }
        self.addresses |= bit;
        if input {
            if self.input {
                return Err(Error::AmbiguousInput);
            }
            self.input = true;
            self.binding.input_endpoint = address;
            self.binding.max_packet_size = packet;
            self.binding.interval_ms = interval;
        }
        Ok(())
    }

    fn finish(&self) -> Result<BootInterface, Error> {
        if self.binding.report_descriptor_length == 0 {
            return Err(Error::HidDescriptor);
        }
        if self.seen != self.expected {
            return Err(Error::EndpointCount);
        }
        if !self.input {
            return Err(Error::MissingInput);
        }
        Ok(self.binding)
    }
}

/// Selects only alternate setting zero of the requested interface. The entire
/// transfer must equal wTotalLength; malformed tails cannot hide behind an
/// earlier match. A framed HID descriptor with a nonempty Report descriptor
/// entry must precede this interface's endpoints. HID version, optional class
/// descriptor semantics, Report descriptor contents and device identity still
/// need independent validation by the enumeration owner.
pub fn select(bytes: &[u8], interface_number: u8, speed: Speed) -> Result<BootInterface, Error> {
    if bytes.len() < 9
        || bytes[0] != 9
        || bytes[1] != 2
        || usize::from(u16::from_le_bytes([bytes[2], bytes[3]])) != bytes.len()
        || bytes[4] == 0
        || bytes[5] == 0
    {
        return Err(Error::Configuration);
    }
    let mut selected: Option<Selected> = None;
    let mut result = None;
    let mut active = false;
    let mut other_default = false;
    let mut other_addresses = 0;
    for descriptor in DescriptorIter::new(&bytes[9..]) {
        let descriptor = descriptor.map_err(Error::Framing)?;
        let raw = descriptor.raw_bytes();
        match descriptor.descriptor_type() {
            2 => return Err(Error::Configuration),
            4 => {
                if active {
                    result = Some(selected.as_ref().ok_or(Error::Interface)?.finish()?);
                    active = false;
                }
                if raw.len() != 9 {
                    return Err(Error::Interface);
                }
                other_default = raw[2] != interface_number && raw[3] == 0;
                if raw[2] != interface_number || raw[3] != 0 {
                    continue;
                }
                if selected.is_some() {
                    return Err(Error::DuplicateInterface);
                }
                if raw[5] != 3 || raw[6] != 1 {
                    return Err(Error::NotBoot);
                }
                let protocol = match raw[7] {
                    1 => Protocol::Keyboard,
                    2 => Protocol::Mouse,
                    _ => return Err(Error::NotBoot),
                };
                selected = Some(Selected {
                    binding: BootInterface {
                        configuration_value: bytes[5],
                        interface_number,
                        protocol,
                        report_descriptor_length: 0,
                        input_endpoint: 0,
                        max_packet_size: 0,
                        interval_ms: 0,
                    },
                    expected: raw[4],
                    seen: 0,
                    addresses: 0,
                    input: false,
                });
                active = true;
            }
            5 if active => selected
                .as_mut()
                .ok_or(Error::Interface)?
                .endpoint(raw, speed)?,
            5 if other_default => {
                if raw.len() < 7 {
                    return Err(Error::Endpoint);
                }
                other_addresses |= endpoint_mask(raw[2], raw[3]);
            }
            0x21 if active => selected
                .as_mut()
                .ok_or(Error::Interface)?
                .hid_descriptor(raw)?,
            _ => {}
        }
    }
    if active {
        result = Some(selected.as_ref().ok_or(Error::Interface)?.finish()?);
    }
    if selected.is_some_and(|s| s.addresses & other_addresses != 0) {
        return Err(Error::DuplicateEndpoint);
    }
    result.ok_or(Error::MissingInterface)
}
