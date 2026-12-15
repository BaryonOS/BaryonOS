use nieuw_os_network_protocol::{
    ConnectionState, Error, HeaderFields, Operation, Packet, Status, DATA, FAMILY_IPV6, SIZE,
};
fn header(op: Operation) -> HeaderFields {
    HeaderFields {
        operation: op,
        request: 7,
        epoch: 19,
        connection: 0,
        argument: 0,
        address: [0; 4],
        port: 0,
        family: 0,
    }
}
#[test]
fn payload_and_reserved_boundaries_are_checked_before_use() {
    for length in 0..=DATA {
        let mut h = header(Operation::SendTcp);
        h.connection = 257;
        h.argument = length as u32;
        let body = [0x61; DATA];
        let p = Packet::request(h, &body[..length]).unwrap();
        assert_eq!(p.data(), &body[..length]);
        let mut bytes = *p.bytes();
        if length < DATA {
            bytes[48 + length] = 1;
            assert!(matches!(
                Packet::decode_request(&bytes),
                Err(Error::Reserved)
            ));
        }
    }
    let mut h = header(Operation::SendTcp);
    h.argument = DATA as u32 + 1;
    assert!(matches!(
        Packet::request(h, &[0; DATA + 1]),
        Err(Error::Argument)
    ));
    for size in [0, 47, 255, 257] {
        assert!(matches!(
            Packet::decode_request(&[0; SIZE + 1][..size]),
            Err(Error::Length)
        ));
    }
}
#[test]
fn every_reply_is_bound_to_the_full_request() {
    let mut h = header(Operation::OpenTcp);
    h.argument = 300;
    h.address = [192, 0, 2, 1];
    h.port = 8080;
    let mut granted = h;
    granted.connection = 257;
    let p = Packet::response(granted, Status::Ok, ConnectionState::Connecting as u32, &[]);
    assert!(Packet::decode_response(p.bytes(), h).is_ok());
    for at in [6, 8, 16, 40, 44] {
        let mut bytes = *p.bytes();
        bytes[at] ^= 1;
        assert!(Packet::decode_response(&bytes, h).is_err());
    }
    let mut expected = header(Operation::State);
    expected.connection = 257;
    let p = Packet::response(expected, Status::Ok, 2, &[]);
    let mut bytes = *p.bytes();
    bytes[24] ^= 1;
    assert!(matches!(
        Packet::decode_response(&bytes, expected),
        Err(Error::Binding)
    ));
}
#[test]
fn negative_replies_cannot_smuggle_data_or_unknown_state() {
    let h = header(Operation::ReceiveUdp);
    let p = Packet::response(h, Status::Again, 0, &[]);
    assert!(Packet::decode_response(p.bytes(), h).is_ok());
    let mut b = *p.bytes();
    b[48] = 1;
    assert!(Packet::decode_response(&b, h).is_err());
    let h = header(Operation::State);
    let p = Packet::response(h, Status::Ok, 6, &[]);
    assert!(Packet::decode_response(p.bytes(), h).is_err());
    let mut b = *p.bytes();
    b[32..36].copy_from_slice(&100u32.to_le_bytes());
    assert!(Packet::decode_response(&b, h).is_err());
}
#[test]
fn requests_cannot_set_result_status_or_open_with_a_token() {
    let mut h = header(Operation::OpenTcp);
    h.argument = 300;
    h.address = [192, 0, 2, 1];
    h.port = 8080;
    h.connection = 257;
    assert!(Packet::request(h, &[]).is_err());
    h.connection = 0;
    let p = Packet::request(h, &[]).unwrap();
    let mut b = *p.bytes();
    b[32] = 1;
    assert!(Packet::decode_request(&b).is_err());
    b = *p.bytes();
    b[46] = 1;
    assert!(Packet::decode_request(&b).is_err());
    for timeout in [0, 6001, u32::MAX] {
        h.argument = timeout;
        assert!(Packet::request(h, &[]).is_err());
    }
}
#[test]
fn resolve_names_and_address_replies_are_strictly_bounded() {
    use nieuw_os_network_protocol::{MAX_NAME, MAX_RESOLVED};
    let resolve = |name: &[u8]| {
        let mut h = header(Operation::Resolve);
        h.argument = name.len() as u32;
        (h, Packet::request(h, name))
    };
    let (h, p) = resolve(b"Example-1.org.");
    assert_eq!(p.unwrap().data(), b"Example-1.org.");
    let long = [b'a'; MAX_NAME + 1];
    let label = [b"a".repeat(64), b".org".to_vec()].concat();
    let fit = [b"a".repeat(63), b".".to_vec()].concat().repeat(3);
    let fit = [fit, b"d".repeat(MAX_NAME - 192)].concat();
    assert_eq!(fit.len(), MAX_NAME);
    assert!(resolve(&fit).1.is_ok());
    for bad in [
        &b""[..],
        b".",
        b"a..org",
        b"-a.org",
        b"a-.org",
        b"a_b.org",
        b"a b",
        b"a.org\0",
        &label,
    ] {
        assert!(matches!(resolve(bad).1, Err(Error::Argument)), "{bad:?}");
    }
    // Oversize lengths are refused before any body byte is read.
    let mut big = header(Operation::Resolve);
    big.argument = long.len() as u32;
    assert!(Packet::request(big, &long).is_err());
    let mut bytes = *resolve(b"a.org").1.unwrap().bytes();
    bytes[36..40].copy_from_slice(&(DATA as u32 + 1).to_le_bytes());
    assert!(matches!(
        Packet::decode_request(&bytes),
        Err(Error::Argument)
    ));
    // Address, port and connection are reserved: the service picks the server.
    for at in [24, 40, 44] {
        let mut bytes = *resolve(b"a.org").1.unwrap().bytes();
        bytes[at] = 1;
        assert!(matches!(
            Packet::decode_request(&bytes),
            Err(Error::Reserved)
        ));
    }
    let addresses = [7; 4 * MAX_RESOLVED + 4];
    for n in [4, 8, 4 * MAX_RESOLVED] {
        let r = Packet::response(h, Status::Ok, n as u32, &addresses[..n]);
        assert_eq!(
            Packet::decode_response(r.bytes(), h).unwrap().data().len(),
            n
        );
    }
    for n in [0, 3, 5, 4 * MAX_RESOLVED + 4] {
        let r = Packet::response(h, Status::Ok, n as u32, &addresses[..n]);
        assert!(matches!(
            Packet::decode_response(r.bytes(), h),
            Err(Error::Argument)
        ));
    }
    for status in [Status::NotFound, Status::ServerFailure] {
        let r = Packet::response(h, status, 0, &[]);
        assert_eq!(
            Packet::decode_response(r.bytes(), h).unwrap().status(),
            status
        );
    }
}
fn v6(op: Operation) -> HeaderFields {
    let mut h = header(op);
    h.family = FAMILY_IPV6;
    h
}
fn addr(prefix: &[u8], last: u8) -> [u8; 16] {
    let mut a = [0; 16];
    a[..prefix.len()].copy_from_slice(prefix);
    a[15] = last;
    a
}
const DOC: [u8; 4] = [0x20, 0x01, 0x0d, 0xb8];
#[test]
fn family_byte_accepts_only_ipv4_and_ipv6() {
    let base = *Packet::request(header(Operation::State), &[])
        .unwrap()
        .bytes();
    for family in 0..=255u8 {
        let mut b = base;
        b[46] = family;
        let r = Packet::decode_request(&b);
        match family {
            0 => assert!(r.is_ok()),
            // 6 is defined but not for State.
            _ => assert_eq!(r.err(), Some(Error::Reserved), "family {family}"),
        }
        // A refused family is echoed as IPv4, so the old outward status holds.
        let echo = Packet::refusal_header(&b, 19).unwrap().family;
        assert_eq!(echo, if family == 6 { 6 } else { 0 });
    }
    let mut b = base;
    b[47] = 1;
    assert_eq!(Packet::decode_request(&b).err(), Some(Error::Reserved));
}
#[test]
fn family_6_carries_the_address_in_data_and_limits_udp_to_192() {
    let a = addr(&DOC, 1);
    let mut h = v6(Operation::OpenTcp);
    h.argument = 300;
    h.port = 443;
    let p = Packet::request(h, &a).unwrap();
    assert_eq!(p.ipv6(), Some(a));
    assert!(p.data().is_empty());
    assert_eq!(Packet::request(h, &[]).err(), Some(Error::Argument));
    let mut u = v6(Operation::SendUdp);
    u.port = 53;
    for length in [0, 1, DATA - 16] {
        u.argument = length as u32;
        let mut body = a.to_vec();
        body.extend(core::iter::repeat_n(7, length));
        let p = Packet::request(u, &body).unwrap();
        assert_eq!(p.data(), &body[16..]);
        assert_eq!(p.ipv6(), Some(a));
    }
    u.argument = (DATA - 15) as u32;
    let mut body = a.to_vec();
    body.extend(core::iter::repeat_n(7, DATA - 15));
    assert_eq!(Packet::request(u, &body).err(), Some(Error::Argument));
    // Nonzero IPv4 field with family 6.
    let mut bad = h;
    bad.address = [192, 0, 2, 1];
    assert_eq!(Packet::request(bad, &a).err(), Some(Error::Reserved));
    // Family 6 on operations that carry no destination.
    for op in [
        Operation::SendTcp,
        Operation::ReceiveTcp,
        Operation::CloseTcp,
        Operation::State,
        Operation::ReceiveUdp,
        Operation::Retire,
    ] {
        let mut b = *Packet::request(header(op), &[]).unwrap().bytes();
        b[46] = FAMILY_IPV6;
        assert_eq!(
            Packet::decode_request(&b).err(),
            Some(Error::Reserved),
            "{op:?}"
        );
    }
}
#[test]
fn aliasing_and_scoped_ipv6_destinations_are_malformed() {
    let mut h = v6(Operation::OpenTcp);
    h.argument = 300;
    h.port = 443;
    let mut mapped = addr(&[0; 10], 4);
    mapped[10..12].copy_from_slice(&[0xff, 0xff]);
    mapped[12..15].copy_from_slice(&[192, 0, 2]);
    for (a, ok) in [
        (addr(&[], 0), false),                   // ::
        (mapped, false),                         // ::ffff:192.0.2.4
        (addr(&[], 4), false),                   // ::4, IPv4-compatible
        (addr(&[0xff, 0x02], 1), false),         // ff02::1
        (addr(&[0xfe, 0x80], 1), false),         // link-local, lowest
        (addr(&[0xfe, 0xbf], 1), false),         // link-local, highest /10 value
        (addr(&[], 1), true),                    // ::1, loopback rule (grant level)
        (addr(&[0xfe, 0xc0], 1), true),          // fec0::1, not link-local
        (addr(&[0, 0x64, 0xff, 0x9b], 1), true), // NAT64 64:ff9b::1
        (addr(&DOC, 1), true),
    ] {
        let r = Packet::request(h, &a);
        assert_eq!(r.is_ok(), ok, "{a:02x?}");
        if !ok {
            assert_eq!(r.err(), Some(Error::Argument));
        }
    }
}
#[test]
fn replies_bind_the_family_and_aaaa_sizes() {
    let mut h = v6(Operation::OpenTcp);
    h.argument = 300;
    h.port = 443;
    let request = Packet::request(h, &addr(&DOC, 1)).unwrap().header();
    // n2: an old service refuses family 6 as Malformed with family 0. The
    // new SDK must report a binding error, never success.
    let mut old = request;
    old.family = 0;
    let reply = Packet::response(old, Status::Malformed, 0, &[]);
    assert_eq!(
        Packet::decode_response(reply.bytes(), request).err(),
        Some(Error::Binding)
    );
    let reply = Packet::response(request, Status::Access, 0, &[]);
    assert_eq!(
        Packet::decode_response(reply.bytes(), request)
            .unwrap()
            .status(),
        Status::Access
    );
    let mut r = v6(Operation::Resolve);
    r.argument = 11;
    let resolve = Packet::request(r, b"example.org").unwrap().header();
    for (length, ok) in [
        (16, true),
        (128, true),
        (4, false),
        (20, false),
        (144, false),
    ] {
        let data = vec![1; length];
        let reply = Packet::response(resolve, Status::Ok, length as u32, &data);
        assert_eq!(
            Packet::decode_response(reply.bytes(), resolve).is_ok(),
            ok,
            "length {length}"
        );
    }
}
