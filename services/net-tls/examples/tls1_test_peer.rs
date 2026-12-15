//! Host-loopback TEST peer for the N03 TLS1 QEMU roster (B decision on #1017).
//! It uses only the public TEST fixture from tls1_test_fixture.rs and the
//! recorded host oracle provider (rustls with aws-lc-rs, ADR-N03-PROVIDER):
//! TLS 1.3, TLS13_AES_256_GCM_SHA384, X25519MLKEM768, mutual authentication
//! against the TEST CA at the fixed TEST time, and the exact principal leaf.
//! It serves one connection, echoes one fixed response and writes a JSON log.
//! A second listener on the probe port records any connection that the
//! network service should have refused. Never a product component.
//!
//! Usage: tls1_test_peer FIXTURES PORT PROBE_PORT (genuine|other-ca) SECONDS LOG

use rustls::{
    crypto::{aws_lc_rs, CryptoProvider},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime},
    server::WebPkiClientVerifier,
    time_provider::TimeProvider,
    RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    io::{ErrorKind, Read, Write},
    net::TcpListener,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const FIXTURE_TIME: u64 = 1_796_126_400;
const ALPN: &[u8] = b"baryon-tls1-test/1";
const REQUEST: &[u8] = b"BARYON-OS TEST TLS1 PING (QEMU only)";
const RESPONSE: &[u8] = b"BARYON-OS TEST TLS1 PONG (QEMU only)";
/// RFC 8410 PKCS#8 prefix of an Ed25519 private key; the seed follows.
const PKCS8_ED25519: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

#[derive(Debug)]
struct FixedTime;

impl TimeProvider for FixedTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(
            FIXTURE_TIME,
        )))
    }
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn config(dir: &Path, leaf: &str) -> ServerConfig {
    let base = aws_lc_rs::default_provider();
    let provider = Arc::new(CryptoProvider {
        cipher_suites: vec![aws_lc_rs::cipher_suite::TLS13_AES_256_GCM_SHA384],
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..base
    });
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(read(dir, "TEST-tls1-ca.crt")))
        .unwrap();
    let client = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    let mut pkcs8 = PKCS8_ED25519.to_vec();
    pkcs8.extend_from_slice(&read(dir, "TEST-tls1-peer-ed25519.seed"));
    let mut config = ServerConfig::builder_with_details(provider, Arc::new(FixedTime))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_client_cert_verifier(client)
        .with_single_cert(
            vec![CertificateDer::from(read(dir, leaf))],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8)),
        )
        .unwrap();
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.max_early_data_size = 0;
    config.send_tls13_tickets = 0;
    config
}

fn quote(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '"' || c == '\\' { '\'' } else { c })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, port, probe, case, seconds, log] = args.as_slice() else {
        eprintln!("usage: tls1_test_peer FIXTURES PORT PROBE_PORT (genuine|other-ca) SECONDS LOG");
        std::process::exit(2);
    };
    let dir = Path::new(dir);
    let leaf = match case.as_str() {
        "genuine" => "TEST-tls1-peer.crt",
        "other-ca" => "TEST-tls1-other-peer.crt",
        _ => panic!("case"),
    };
    let deadline = Instant::now() + Duration::from_secs(seconds.parse().unwrap());
    let listener = TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
    let prober = TcpListener::bind(("127.0.0.1", probe.parse::<u16>().unwrap())).unwrap();
    for l in [&listener, &prober] {
        l.set_nonblocking(true).unwrap();
    }
    println!("{{\"ready\":true}}");
    let (mut probe_connections, mut accepted) = (0u32, None);
    // The supervisor creates LOG.stop only once QEMU has ended.
    let stop = Path::new(log.as_str()).with_extension("stop");
    while accepted.is_none() && Instant::now() < deadline && !stop.exists() {
        match prober.accept() {
            Ok(_) => probe_connections += 1,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("probe accept: {e}"),
        }
        match listener.accept() {
            Ok((stream, _)) => accepted = Some(stream),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(e) => panic!("accept: {e}"),
        }
    }
    let mut fields = vec![
        format!("\"case\":\"{case}\""),
        "\"connections\":".to_string(),
    ];
    let outcome = match accepted {
        None => {
            fields[1].push('0');
            Err("no connection".to_string())
        }
        Some(stream) => {
            fields[1].push('1');
            // A zero read timeout is an error in std: an accept at the deadline is a timeout.
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                Err("deadline reached before the exchange".to_string())
            } else {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(remaining)).unwrap();
                let connection = ServerConnection::new(Arc::new(config(dir, leaf))).unwrap();
                let mut tls = StreamOwned::new(connection, stream);
                serve(&mut tls, &read(dir, "TEST-tls1-principal.crt"), &mut fields)
            }
        }
    };
    // Count probes for QEMU's whole run: keep observing until the supervisor
    // creates LOG.stop, even past the accept deadline, bounded at deadline + 30 s.
    // Expiry without the stop marker exits nonzero and writes no log.
    let hard_deadline = deadline + Duration::from_secs(30);
    while !stop.exists() {
        if Instant::now() >= hard_deadline {
            eprintln!("hard deadline passed without {}", stop.display());
            std::process::exit(3);
        }
        match prober.accept() {
            Ok(_) => probe_connections += 1,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("probe accept: {e}"),
        }
    }
    // Final drain of probes queued before QEMU ended, bounded in time so endless
    // arrivals cannot spin forever.
    loop {
        if Instant::now() >= hard_deadline {
            eprintln!("probe drain exceeded the hard deadline");
            std::process::exit(3);
        }
        match prober.accept() {
            Ok(_) => probe_connections += 1,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("probe drain: {e}"),
        }
    }
    fields.push(format!("\"probe_connections\":{probe_connections}"));
    match &outcome {
        Ok(()) => fields.push("\"exchange\":true".into()),
        Err(error) => {
            fields.push("\"exchange\":false".into());
            fields.push(format!("\"error\":\"{}\"", quote(error)));
        }
    }
    fields.push("\"test_only\":\"TEST time and TEST CA, QEMU only\"".into());
    std::fs::write(log, format!("{{{}}}\n", fields.join(","))).unwrap();
}

fn serve(
    tls: &mut StreamOwned<ServerConnection, std::net::TcpStream>,
    principal: &[u8],
    fields: &mut Vec<String>,
) -> Result<(), String> {
    while tls.conn.is_handshaking() {
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|e| format!("handshake: {e}"))?;
    }
    let client = tls
        .conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| c.as_ref() == principal);
    fields.push(format!("\"client_leaf_exact\":{}", client == Some(true)));
    let alpn = tls.conn.alpn_protocol();
    fields.push(format!("\"alpn\":{}", alpn == Some(ALPN)));
    fields.push(format!(
        "\"suite\":\"{:?}\"",
        tls.conn.negotiated_cipher_suite().map(|s| s.suite())
    ));
    fields.push(format!(
        "\"group\":\"{:?}\"",
        tls.conn.negotiated_key_exchange_group().map(|g| g.name())
    ));
    if client != Some(true) {
        return Err("client leaf differs".into());
    }
    // Enforce the exact ALPN before reading the request.
    if alpn != Some(ALPN) {
        return Err("alpn differs".into());
    }
    let mut request = vec![0; REQUEST.len()];
    tls.read_exact(&mut request)
        .map_err(|e| format!("request: {e}"))?;
    fields.push(format!("\"request_exact\":{}", request == REQUEST));
    if request != REQUEST {
        return Err("request differs".into());
    }
    tls.write_all(RESPONSE)
        .and_then(|()| tls.flush())
        .map_err(|e| format!("response: {e}"))?;
    // The principal ends with close_notify; a clean EOF proves it arrived.
    let mut rest = Vec::new();
    let closed = tls.read_to_end(&mut rest).is_ok() && rest.is_empty();
    fields.push(format!("\"close_notify\":{closed}"));
    tls.conn.send_close_notify();
    let _ = tls.conn.complete_io(&mut tls.sock);
    Ok(())
}
