#![forbid(unsafe_code)]

//! Finds the interface of a FIDO2 security key in one configuration snapshot (CTAP 2.3, section 11.2.8).
//! Metadata only. Whether it is a key shows the start of its report descriptor, which the caller reads.

use crate::boot_interface::{endpoint_mask, Speed};
use crate::DescriptorIter;

/// Every packet of the protocol that this system speaks.
pub const PACKET: u16 = 64;
/// Usage page 0xF1D0, usage 1, application collection. A key that writes this in another way is refused.
pub const REPORT_START: [u8; 7] = [0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub address: u8,
    /// As in [`BootInterface`](crate::boot_interface::BootInterface).
    pub interval: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecurityKey {
    pub configuration_value: u8,
    pub interface_number: u8,
    pub input: Endpoint,
    pub output: Endpoint,
}

#[derive(Default)]
struct Candidate {
    number: u8,
    report: bool,
    seen: u8,
    input: Option<Endpoint>,
    output: Option<Endpoint>,
    wrong: bool,
}

impl Candidate {
    fn hid(&mut self, raw: &[u8]) {
        let length = match raw {
            [9, _, _, _, _, 1, 0x22, low, high] => u16::from_le_bytes([*low, *high]),
            _ => 0,
        };
        self.wrong |= self.report || self.seen != 0 || !(7..=1024).contains(&length);
        self.report = true;
    }

    fn endpoint(&mut self, raw: &[u8], speed: Speed) {
        let &[7, _, address, 3, low, high, interval] = raw else {
            self.wrong = true;
            return;
        };
        self.seen += 1;
        let endpoint = Endpoint {
            address,
            interval: match speed {
                Speed::High if interval > 16 => 7, // 8 ms
                _ => interval,
            },
        };
        let place = if address & 0x80 != 0 {
            &mut self.input
        } else {
            &mut self.output
        };
        self.wrong |= !self.report
            || place.is_some()
            || interval == 0
            || address & 0x70 != 0
            || address & 15 == 0
            || u16::from_le_bytes([low, high]) != PACKET;
        *place = Some(endpoint);
    }

    fn finish(self, configuration_value: u8) -> Option<SecurityKey> {
        if self.wrong {
            return None;
        }
        Some(SecurityKey {
            configuration_value,
            interface_number: self.number,
            input: self.input?,
            output: self.output?,
        })
    }
}

/// The only interface in alternate setting zero with the form of a key. Nothing when there is none, when there are
/// two, or when a descriptor is cut off. An interface with a wrong part has not the form of a key.
pub fn select(bytes: &[u8], speed: Speed) -> Option<SecurityKey> {
    let (head, rest) = bytes.split_first_chunk::<9>()?;
    let &[9, 2, low, high, interfaces, configuration, _, _, _] = head else {
        return None;
    };
    if usize::from(u16::from_le_bytes([low, high])) != bytes.len()
        || interfaces == 0
        || configuration == 0
        || speed == Speed::Low
    {
        return None;
    }
    let mut current: Option<Candidate> = None;
    let mut found = None;
    let mut default = false;
    let mut known = [0_u64; 4];
    let mut addresses = 0;
    let mut end = |candidate: Option<Candidate>| {
        let key = candidate.and_then(|candidate| candidate.finish(configuration));
        if key.is_some() && found.is_some() {
            return None;
        }
        found = found.or(key);
        Some(found)
    };
    for descriptor in DescriptorIter::new(rest) {
        let raw = descriptor.ok()?.raw_bytes();
        match raw[1] {
            2 => return None,
            4 => {
                end(current.take())?;
                let &[9, _, number, alternate, endpoints, class, subclass, protocol, _] = raw
                else {
                    return None;
                };
                default = alternate == 0;
                if !default {
                    continue;
                }
                let (word, bit) = (usize::from(number / 64), 1 << (number % 64));
                if known[word] & bit != 0 {
                    return None;
                }
                known[word] |= bit;
                if (endpoints, class, subclass, protocol) == (2, 3, 0, 0) {
                    current = Some(Candidate {
                        number,
                        ..Candidate::default()
                    });
                }
            }
            5 if default => {
                if raw.len() < 7 {
                    return None;
                }
                let mask = endpoint_mask(raw[2], raw[3]);
                if addresses & mask != 0 {
                    return None;
                }
                addresses |= mask;
                if let Some(candidate) = &mut current {
                    candidate.endpoint(raw, speed);
                }
            }
            0x21 => {
                if let Some(candidate) = &mut current {
                    candidate.hid(raw);
                }
            }
            _ => {}
        }
    }
    end(current)?
}
