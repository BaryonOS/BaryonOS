//! IPv6 stateless address autoconfiguration state for one interface on one
//! attached network: RFC 4862 address lifetimes, RFC 7217 stable-privacy
//! interface identifiers and RFC 8106 RDNSS lifetimes. Pure state only: no
//! frame I/O, NIC, clock source, key bytes or grant lives here.
//!
//! Interface identifiers are never derived from the MAC address (no EUI-64,
//! RFC 8064). The RFC 7217 function F() is a caller-supplied keyed PRF; its
//! secret key stays inside that implementation and never enters this module.
//! Router advertisements are unauthenticated on-link input: an address,
//! router or DNS server learned here grants no destination or process right.
//! Time is monotonic seconds (`time::seconds`); rounding never extends expiry.

use nieuw_os_net_protocol::ndisc::{
    INFINITE_LIFETIME, PrefixInformation, RouterAdvertisement, is_link_local_unicast, is_multicast,
    is_unusable_unicast,
};

/// RFC 7217 section 6: attempts after the first DAD conflict.
pub const IDGEN_RETRIES: u8 = 3;
pub const MAX_NET_IFACE_BYTES: usize = 16;
pub const MAX_NETWORK_ID_BYTES: usize = 32;
pub const MAX_DNS_SERVERS: usize = 3;
/// RFC 4862 section 5.5.3 (e): the two-hour floor on unauthenticated shortening.
pub const TWO_HOURS: u64 = 2 * 60 * 60;
/// Interface identifier length for Ethernet (RFC 2464 / RFC 4291).
pub const IID_PREFIX_LEN: u8 = 64;
const LINK_LOCAL_PREFIX: [u8; 8] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0];
const PRF_INPUT_BYTES: usize = 8 + 1 + MAX_NET_IFACE_BYTES + 1 + MAX_NETWORK_ID_BYTES + 1;

/// RFC 7217 section 5 function F(Prefix, Net_Iface, Network_ID, DAD_Counter,
/// secret_key). The implementation holds the secret key (at least 128 bits,
/// from an authorized entropy source) and must be a pseudorandom function such
/// as HMAC-SHA-256. `input` never contains key material.
pub trait StablePrf {
    fn derive(&self, input: &[u8]) -> [u8; 32];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidNetIface,
    InvalidNetworkId,
    ClockWentBackwards,
    /// The address is not the current tentative address for its scope.
    NotTentative,
    /// Link-local DAD failed beyond `IDGEN_RETRIES`; IPv6 is disabled on this
    /// interface (RFC 4862 section 5.4.5) until a new attachment.
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressState {
    /// Awaiting duplicate address detection; not usable as a source.
    Tentative,
    Preferred,
    /// Valid but past its preferred lifetime: existing flows only.
    Deprecated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    pub address: [u8; 16],
    pub state: AddressState,
    pub dad_counter: u8,
    /// `None` means infinite.
    pub preferred_until: Option<u64>,
    pub valid_until: Option<u64>,
}

impl Address {
    pub fn usable(&self) -> bool {
        self.state != AddressState::Tentative
    }
    fn prefix(&self) -> [u8; 8] {
        let mut prefix = [0; 8];
        prefix.copy_from_slice(&self.address[..8]);
        prefix
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Router {
    pub address: [u8; 16],
    pub link_layer: Option<[u8; 6]>,
    pub valid_until: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DnsServer {
    pub address: [u8; 16],
    pub valid_until: Option<u64>,
}

/// Effects of one advertisement that the caller must act on or may report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// A new tentative global address that now needs DAD.
    pub new_tentative: Option<[u8; 16]>,
    /// Prefix options ignored by RFC 4862 section 5.5.3 rules or capacity.
    pub ignored_prefixes: u16,
    /// RDNSS addresses that did not fit and were not newer than any entry.
    pub ignored_dns_servers: u16,
}

/// RFC 5453 / RFC 7136 reserved interface identifiers that must not be used.
pub fn is_reserved_interface_identifier(iid: &[u8; 8]) -> bool {
    // Subnet-Router anycast (RFC 4291 section 2.6.1).
    *iid == [0; 8]
        // 0200:5EFF:FE00:0000 - 0200:5EFF:FEFF:FFFF (RFC 5453 section 3).
        || iid[..5] == [0x02, 0x00, 0x5e, 0xff, 0xfe]
        // Subnet anycast FDFF:FFFF:FFFF:FF80 - FDFF:FFFF:FFFF:FFFF (RFC 2526).
        || (iid[..7] == [0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff] && iid[7] >= 0x80)
}

/// One RFC 7217 evaluation. Fields are length-prefixed so that distinct
/// (Net_Iface, Network_ID) pairs never share a PRF input. Returns `None`
/// for a reserved identifier; the caller then increments DAD_Counter.
pub fn stable_interface_identifier(
    prf: &impl StablePrf,
    prefix: &[u8; 8],
    net_iface: &[u8],
    network_id: &[u8],
    dad_counter: u8,
) -> Result<Option<[u8; 8]>, Error> {
    if net_iface.is_empty() || net_iface.len() > MAX_NET_IFACE_BYTES {
        return Err(Error::InvalidNetIface);
    }
    if network_id.len() > MAX_NETWORK_ID_BYTES {
        return Err(Error::InvalidNetworkId);
    }
    let mut input = [0u8; PRF_INPUT_BYTES];
    let mut used = 0;
    let mut put = |bytes: &[u8]| {
        input[used..used + bytes.len()].copy_from_slice(bytes);
        used += bytes.len();
    };
    put(prefix);
    put(&[net_iface.len() as u8]);
    put(net_iface);
    put(&[network_id.len() as u8]);
    put(network_id);
    put(&[dad_counter]);
    let rid = prf.derive(&input[..used]);
    // RFC 7217 section 5: take the identifier from the least significant bits.
    let mut iid = [0; 8];
    iid.copy_from_slice(&rid[24..]);
    Ok((!is_reserved_interface_identifier(&iid)).then_some(iid))
}

fn expiry(now: u64, lifetime: u32) -> Option<u64> {
    (lifetime != INFINITE_LIFETIME).then(|| now.saturating_add(u64::from(lifetime)))
}

fn alive(until: Option<u64>, now: u64) -> bool {
    until.is_none_or(|until| until > now)
}

pub struct Autoconfig<P: StablePrf> {
    prf: P,
    net_iface: [u8; MAX_NET_IFACE_BYTES],
    net_iface_len: usize,
    network_id: [u8; MAX_NETWORK_ID_BYTES],
    network_id_len: usize,
    last_seconds: u64,
    disabled: bool,
    link_local: Option<Address>,
    global: Option<Address>,
    /// Prefix whose identifiers ran out of DAD retries on this attachment.
    exhausted_prefix: Option<[u8; 8]>,
    router: Option<Router>,
    dns: [Option<DnsServer>; MAX_DNS_SERVERS],
}

impl<P: StablePrf> Autoconfig<P> {
    /// Start one attachment. `net_iface` is a stable local interface name;
    /// `network_id` optionally names the network (for example an SSID) and
    /// may be empty. A new attachment starts with no inherited state.
    pub fn new(prf: P, net_iface: &[u8], network_id: &[u8], now: u64) -> Result<Self, Error> {
        if net_iface.is_empty() || net_iface.len() > MAX_NET_IFACE_BYTES {
            return Err(Error::InvalidNetIface);
        }
        if network_id.len() > MAX_NETWORK_ID_BYTES {
            return Err(Error::InvalidNetworkId);
        }
        let mut state = Self {
            prf,
            net_iface: [0; MAX_NET_IFACE_BYTES],
            net_iface_len: net_iface.len(),
            network_id: [0; MAX_NETWORK_ID_BYTES],
            network_id_len: network_id.len(),
            last_seconds: now,
            disabled: false,
            link_local: None,
            global: None,
            exhausted_prefix: None,
            router: None,
            dns: [None; MAX_DNS_SERVERS],
        };
        state.net_iface[..net_iface.len()].copy_from_slice(net_iface);
        state.network_id[..network_id.len()].copy_from_slice(network_id);
        state.link_local = state.form(&LINK_LOCAL_PREFIX, 0, None, None)?;
        if state.link_local.is_none() {
            state.disabled = true;
        }
        Ok(state)
    }

    pub fn link_local(&self) -> Option<Address> {
        self.link_local
    }
    pub fn global(&self) -> Option<Address> {
        self.global
    }
    pub fn router(&self) -> Option<Router> {
        self.router
    }
    pub fn dns_servers(&self) -> [Option<DnsServer>; MAX_DNS_SERVERS] {
        self.dns
    }
    pub fn disabled(&self) -> bool {
        self.disabled
    }

    /// Form a tentative address for `prefix`, starting at `dad_counter` and
    /// skipping reserved identifiers. `None` when the retries are used up.
    fn form(
        &self,
        prefix: &[u8; 8],
        mut dad_counter: u8,
        preferred_until: Option<u64>,
        valid_until: Option<u64>,
    ) -> Result<Option<Address>, Error> {
        while dad_counter <= IDGEN_RETRIES {
            let identifier = stable_interface_identifier(
                &self.prf,
                prefix,
                &self.net_iface[..self.net_iface_len],
                &self.network_id[..self.network_id_len],
                dad_counter,
            )?;
            if let Some(iid) = identifier {
                let mut address = [0; 16];
                address[..8].copy_from_slice(prefix);
                address[8..].copy_from_slice(&iid);
                return Ok(Some(Address {
                    address,
                    state: AddressState::Tentative,
                    dad_counter,
                    preferred_until,
                    valid_until,
                }));
            }
            dad_counter += 1;
        }
        Ok(None)
    }

    fn observe(&mut self, now: u64) -> Result<(), Error> {
        if now < self.last_seconds {
            return Err(Error::ClockWentBackwards);
        }
        self.last_seconds = now;
        Ok(())
    }

    /// Remove expired state and deprecate addresses past their preferred time.
    pub fn expire(&mut self, now: u64) -> Result<(), Error> {
        self.observe(now)?;
        if let Some(global) = self.global.as_mut() {
            if !alive(global.valid_until, now) {
                self.global = None;
            } else if global.state == AddressState::Preferred && !alive(global.preferred_until, now)
            {
                global.state = AddressState::Deprecated;
            }
        }
        if self.router.is_some_and(|router| router.valid_until <= now) {
            self.router = None;
        }
        for entry in self.dns.iter_mut() {
            if entry.is_some_and(|server| !alive(server.valid_until, now)) {
                *entry = None;
            }
        }
        Ok(())
    }

    /// Apply one parsed advertisement. The caller has already checked that its
    /// Ethernet destination is this interface; it is not otherwise trusted.
    pub fn apply_advertisement(
        &mut self,
        advertisement: &RouterAdvertisement,
        now: u64,
    ) -> Result<Applied, Error> {
        self.expire(now)?;
        if self.disabled {
            return Err(Error::Disabled);
        }
        let mut applied = Applied::default();
        for prefix in advertisement.prefixes() {
            if !self.apply_prefix(prefix, now, &mut applied)? {
                applied.ignored_prefixes = applied.ignored_prefixes.saturating_add(1);
            }
        }
        self.apply_router(advertisement, now);
        for server in advertisement.dns_servers() {
            if !self.apply_dns(server.address, server.lifetime, now) {
                applied.ignored_dns_servers = applied.ignored_dns_servers.saturating_add(1);
            }
        }
        Ok(applied)
    }

    /// RFC 4862 section 5.5.3. Returns whether the option was used.
    fn apply_prefix(
        &mut self,
        option: &PrefixInformation,
        now: u64,
        applied: &mut Applied,
    ) -> Result<bool, Error> {
        // (a) autonomous flag; (b) link-local; (c) preferred > valid.
        if !option.autonomous
            || is_link_local_unicast(&option.prefix)
            || is_multicast(&option.prefix)
            || option.preferred_lifetime > option.valid_lifetime
            // (d) the prefix and the 64-bit identifier must make 128 bits.
            || option.prefix_len != IID_PREFIX_LEN
        {
            return Ok(false);
        }
        let mut prefix = [0; 8];
        prefix.copy_from_slice(&option.prefix[..8]);
        let preferred_until = expiry(now, option.preferred_lifetime);
        if let Some(global) = self
            .global
            .as_mut()
            .filter(|global| global.prefix() == prefix)
        {
            // (e) An unauthenticated advertisement cannot cut the valid
            // lifetime below two hours (or below what remains, if less).
            let received = option.valid_lifetime;
            let longer_than_remaining = match global.valid_until {
                None => false,
                Some(until) => {
                    received == INFINITE_LIFETIME || now.saturating_add(u64::from(received)) > until
                }
            };
            if u64::from(received) > TWO_HOURS || longer_than_remaining {
                global.valid_until = expiry(now, received);
            } else if global
                .valid_until
                .is_none_or(|until| until.saturating_sub(now) > TWO_HOURS)
            {
                global.valid_until = Some(now + TWO_HOURS);
            }
            global.preferred_until = preferred_until;
            if global.state != AddressState::Tentative {
                global.state = if alive(preferred_until, now) {
                    AddressState::Preferred
                } else {
                    AddressState::Deprecated
                };
            }
            return Ok(true);
        }
        // (d) A new prefix needs a nonzero valid lifetime, a free slot and
        // identifiers left on this attachment.
        if option.valid_lifetime == 0
            || self.global.is_some()
            || self.exhausted_prefix == Some(prefix)
        {
            return Ok(false);
        }
        let formed = self.form(
            &prefix,
            0,
            preferred_until,
            expiry(now, option.valid_lifetime),
        )?;
        match formed {
            Some(address) => {
                applied.new_tentative = Some(address.address);
                self.global = Some(address);
                Ok(true)
            }
            None => {
                self.exhausted_prefix = Some(prefix);
                Ok(false)
            }
        }
    }

    fn apply_router(&mut self, advertisement: &RouterAdvertisement, now: u64) {
        let same = self
            .router
            .is_some_and(|router| router.address == advertisement.source);
        if advertisement.router_lifetime == 0 {
            if same {
                self.router = None;
            }
            return;
        }
        // One default router: a second router waits until the first expires.
        if self.router.is_none() || same {
            self.router = Some(Router {
                address: advertisement.source,
                link_layer: advertisement.source_link_layer,
                valid_until: now + u64::from(advertisement.router_lifetime),
            });
        }
    }

    /// RFC 8106 section 5.3.1. Returns whether the address was used.
    fn apply_dns(&mut self, address: [u8; 16], lifetime: u32, now: u64) -> bool {
        if is_unusable_unicast(&address) {
            return false;
        }
        let existing = self
            .dns
            .iter()
            .position(|entry| entry.is_some_and(|server| server.address == address));
        if lifetime == 0 {
            if let Some(index) = existing {
                self.dns[index] = None;
            }
            return true;
        }
        let entry = DnsServer {
            address,
            valid_until: expiry(now, lifetime),
        };
        if let Some(index) = existing.or_else(|| self.dns.iter().position(Option::is_none)) {
            self.dns[index] = Some(entry);
            return true;
        }
        // Full list: the newest information replaces the entry that expires
        // first, but only when it outlives that entry.
        let Some((index, soonest)) = self
            .dns
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                entry
                    .and_then(|server| server.valid_until)
                    .map(|until| (index, until))
            })
            .min_by_key(|(_, until)| *until)
        else {
            return false;
        };
        if entry.valid_until.is_none_or(|until| until > soonest) {
            self.dns[index] = Some(entry);
            return true;
        }
        false
    }

    fn tentative_slot(&mut self, address: &[u8; 16]) -> Result<&mut Option<Address>, Error> {
        if self.disabled {
            return Err(Error::Disabled);
        }
        let matches = |slot: &Option<Address>| {
            slot.is_some_and(|entry| {
                entry.address == *address && entry.state == AddressState::Tentative
            })
        };
        if matches(&self.link_local) {
            Ok(&mut self.link_local)
        } else if matches(&self.global) {
            Ok(&mut self.global)
        } else {
            Err(Error::NotTentative)
        }
    }

    /// DAD for `address` finished without a conflict.
    pub fn dad_succeeded(&mut self, address: &[u8; 16], now: u64) -> Result<(), Error> {
        self.expire(now)?;
        let slot = self.tentative_slot(address)?;
        if let Some(entry) = slot.as_mut() {
            entry.state = if alive(entry.preferred_until, now) {
                AddressState::Preferred
            } else {
                AddressState::Deprecated
            };
        }
        Ok(())
    }

    /// DAD for `address` saw a conflict. RFC 7217 section 6: form the next
    /// identifier with DAD_Counter + 1, up to `IDGEN_RETRIES`. Returns the new
    /// tentative address, or `None` when the retries are used up.
    pub fn dad_failed(&mut self, address: &[u8; 16], now: u64) -> Result<Option<[u8; 16]>, Error> {
        self.expire(now)?;
        let is_link_local = self
            .link_local
            .is_some_and(|entry| entry.address == *address);
        let old = (*self.tentative_slot(address)?).ok_or(Error::NotTentative)?;
        let next = match old.dad_counter.checked_add(1) {
            Some(counter) => {
                self.form(&old.prefix(), counter, old.preferred_until, old.valid_until)?
            }
            None => None,
        };
        if is_link_local {
            self.link_local = next;
            if next.is_none() {
                // RFC 4862 section 5.4.5: stop IPv6 on this interface.
                self.disabled = true;
                self.global = None;
                self.router = None;
                self.dns = [None; MAX_DNS_SERVERS];
            }
        } else {
            self.global = next;
            if next.is_none() {
                self.exhausted_prefix = Some(old.prefix());
            }
        }
        Ok(next.map(|entry| entry.address))
    }
}
