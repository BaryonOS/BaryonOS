//! N03-T2 host loopback handshake: HOST EVIDENCE ONLY, not a native TLS port.
//!
//! Both peers are the pinned rustls release with the aws-lc-rs provider as a host-only test
//! oracle (dev-dependency; owner decision 2026-11-23). The project's own
//! `KeyServiceRandom` (over a synthetic Key-Service transport) is the rustls
//! `SecureRandom` of the profile side, and `CertificateClock` is exercised as the
//! rustls `TimeProvider` negative. aws-lc's own KEM/signing randomness does NOT
//! pass through `KeyServiceRandom`; that route stays an open N03 blocker.
//!
//! Profile (ADR-028): TLS 1.3 only, X25519MLKEM768 only, TLS13_AES_256_GCM_SHA384
//! only, fixed ALPN, mutual exact certificate + SPKI pinning, no resumption,
//! tickets, 0-RTT or half-RTT data, no classical fallback. Profile sides are built
//! by the library (`nieuw_os_net_tls::profile`) from the full aws-lc-rs provider;
//! deviating oracle peers use raw rustls configs because the library refuses them.
//!
//! H2 (ADR-N03-PROVIDER-20261125, H3): the `h2_*` tests repeat the positive and
//! classical-only cases over loopback TCP against Node.js's OpenSSL
//! (tests/openssl_peer.mjs).
//!
//! Credentials: TEST-ONLY Ed25519 keys and self-signed certificates generated at
//! runtime by rcgen; nothing is committed, no trust root is created. Certificate
//! validity periods are NOT checked: no trusted certificate-time authority exists,
//! so positive runs use a fixed test `TimeProvider` (harness assumption).

use core::num::NonZeroU64;
use nieuw_os_keyring_random_client::{Session, Transport};
use nieuw_os_net_tls::profile::{self, PinnedPeer, Refusal};
use nieuw_os_net_tls::random::{KeyServiceRandom, MonotonicClock};
use nieuw_os_net_tls::time::CertificateClock;
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use rcgen::{CertificateParams, KeyPair, PublicKeyData, PKCS_ED25519};
use rustls::crypto::aws_lc_rs::{cipher_suite, default_provider, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::NoServerSessionStorage;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::time_provider::TimeProvider;
use rustls::{
    AlertDescription, CertificateError, ClientConfig, ClientConnection, Connection, Error,
    PeerIncompatible, ServerConfig, ServerConnection, SignatureScheme, SupportedCipherSuite,
    SupportedProtocolVersion,
};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const ALPN: &[u8] = b"baryon-n03-host-loopback/1";
const SERVER_NAME: &str = "nas.peer.test";
static TLS13_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];
static TLS12_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS12];

// ---------------------------------------------------------------- RNG fixture

/// Synthetic Key-Service RANDOM peer, same wire shape as tests/random.rs.
struct KeyService {
    sends: Arc<AtomicUsize>,
    deny: bool,
    id: u64,
    length: usize,
}

impl Transport for KeyService {
    fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let payload = &message.as_bytes()[64..320];
        self.id = u64::from_le_bytes(payload[4..12].try_into().unwrap());
        self.length = usize::from(u16::from_le_bytes(payload[22..24].try_into().unwrap()));
        self.sends.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut payload = [0; 256];
        payload[0] = 0x8a;
        payload[4..12].copy_from_slice(&self.id.to_le_bytes());
        if self.deny {
            payload[12..16].copy_from_slice(&(-1i32).to_le_bytes());
        } else {
            payload[2..4].copy_from_slice(&((16 + self.length) as u16).to_le_bytes());
            payload[16..20].copy_from_slice(b"RND1");
            payload[20..22].copy_from_slice(&1u16.to_le_bytes());
            payload[22..24].copy_from_slice(&(self.length as u16).to_le_bytes());
            payload[32..32 + self.length].fill(0xa5 ^ self.id as u8);
        }
        let mut envelope = *Outgoing::new(0x4b45_5931, &payload).unwrap().as_bytes();
        envelope[..8].copy_from_slice(&7u64.to_le_bytes());
        Received::from_bytes(envelope, 256)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}

struct Ticks(u64);
impl MonotonicClock for Ticks {
    fn ticks(&mut self) -> Result<u64, RuntimeError> {
        self.0 += 1;
        Ok(self.0)
    }
}

/// rustls takes `&'static dyn SecureRandom`; one leaked lease per config.
fn key_service_random(
    deny: bool,
) -> (
    &'static KeyServiceRandom<KeyService, Ticks>,
    Arc<AtomicUsize>,
) {
    let sends = Arc::new(AtomicUsize::new(0));
    let handle = |slot: u64| Handle::from_raw((1u64 << 32) | slot).unwrap();
    let session = Session::new(
        KeyService {
            sends: sends.clone(),
            deny,
            id: 0,
            length: 0,
        },
        SendEndpoint::from_handle(handle(1)),
        ReceiveEndpoint::from_handle(handle(2)),
        7,
        8,
    )
    .unwrap();
    let rng = KeyServiceRandom::new(session, Ticks(0), NonZeroU64::new(1_000).unwrap());
    (Box::leak(Box::new(rng)), sends)
}

// ------------------------------------------------------- profile and pinning

/// Fixed test-only instant: harness assumption, never a trusted calendar.
#[derive(Debug)]
struct FixedTestTime;
impl TimeProvider for FixedTestTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(core::time::Duration::from_secs(
            1_793_361_600,
        )))
    }
}

struct Identity {
    cert: CertificateDer<'static>,
    spki: Vec<u8>,
    key: Vec<u8>,
    /// Extra chain certificates presented after `cert` (negatives only).
    extra: Vec<CertificateDer<'static>>,
}

impl Identity {
    /// TEST-ONLY ephemeral Ed25519 identity; never persisted.
    fn generate() -> Self {
        let key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
        let cert = CertificateParams::new(vec![SERVER_NAME.into()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        Self {
            cert: cert.der().clone(),
            spki: key.subject_public_key_info(),
            key: key.serialize_der(),
            extra: Vec::new(),
        }
    }
    /// Presents `pinned`'s exact certificate but holds an unrelated private key.
    fn forged(pinned: &Identity) -> Self {
        Self {
            cert: pinned.cert.clone(),
            spki: pinned.spki.clone(),
            ..Self::generate()
        }
    }
    /// Presents the genuine certificate and key plus an extra chain certificate.
    fn with_intermediate(genuine: &Identity) -> Self {
        Self {
            cert: genuine.cert.clone(),
            spki: genuine.spki.clone(),
            key: genuine.key.clone(),
            extra: vec![Identity::generate().cert],
        }
    }
    /// Resolver input; unlike `with_single_cert` it does not check that the key
    /// matches the certificate, so forged identities reach the peer verifier.
    fn certified(&self) -> Arc<SingleCertAndKey> {
        let key = PrivatePkcs8KeyDer::from(self.key.clone()).into();
        let key = default_provider()
            .key_provider
            .load_private_key(key)
            .unwrap();
        let chain = core::iter::once(self.cert.clone())
            .chain(self.extra.iter().cloned())
            .collect();
        Arc::new(CertifiedKey::new(chain, key).into())
    }
}

#[cfg(feature = "b1-provider")]
fn b1_provider(random: &'static KeyServiceRandom<KeyService, Ticks>) -> CryptoProvider {
    Box::leak(Box::new(nieuw_os_net_tls::b1::Provider::new(random))).crypto_provider()
}

/// Library pin of `identity`'s exact certificate and SPKI, Ed25519 only.
fn pin_of(identity: &Identity) -> Arc<PinnedPeer> {
    #[cfg(feature = "b1-provider")]
    let algorithms = b1_provider(key_service_random(false).0).signature_verification_algorithms;
    #[cfg(not(feature = "b1-provider"))]
    let algorithms = default_provider().signature_verification_algorithms;
    Arc::new(
        PinnedPeer::new(
            identity.cert.clone(),
            identity.spki.clone().into(),
            algorithms,
            vec![SignatureScheme::ED25519],
        )
        .unwrap(),
    )
}

/// One side's crypto and version selection.
struct Side {
    suites: Vec<SupportedCipherSuite>,
    groups: Vec<&'static dyn SupportedKxGroup>,
    versions: &'static [&'static SupportedProtocolVersion],
    random: Option<&'static KeyServiceRandom<KeyService, Ticks>>,
    time: Arc<dyn TimeProvider>,
    alpn: Option<&'static [u8]>,
    /// Built by the library profile; otherwise a raw deviating oracle peer.
    profile: bool,
}

impl Side {
    /// The fixed ADR-028 profile with the project's Key-Service RNG adapter.
    fn profile(random: &'static KeyServiceRandom<KeyService, Ticks>) -> Self {
        Self {
            suites: vec![cipher_suite::TLS13_AES_256_GCM_SHA384],
            groups: vec![kx_group::X25519MLKEM768],
            versions: TLS13_ONLY,
            random: Some(random),
            time: Arc::new(FixedTestTime),
            alpn: Some(ALPN),
            profile: true,
        }
    }
    /// A deviating oracle peer (aws-lc RNG), used only by negative tests.
    fn peer() -> Self {
        Self {
            random: None,
            profile: false,
            ..Self::profile(key_service_random(false).0)
        }
    }
    fn full_provider(&self) -> CryptoProvider {
        #[cfg(feature = "b1-provider")]
        if let Some(random) = self.random.filter(|_| self.profile) {
            return b1_provider(random);
        }

        let mut provider = default_provider();
        if let Some(random) = self.random {
            provider.secure_random = random;
        }
        provider
    }
    fn provider(&self) -> Arc<CryptoProvider> {
        let mut provider = self.full_provider();
        provider.cipher_suites = self.suites.clone();
        provider.kx_groups = self.groups.clone();
        Arc::new(provider)
    }
}

fn client_config(
    side: &Side,
    server_pin: Arc<PinnedPeer>,
    identity: Option<&Identity>,
) -> Result<ClientConfig, Error> {
    if side.profile {
        let identity = identity.expect("the profile always presents a client identity");
        return Ok(profile::client_config(
            side.full_provider(),
            side.time.clone(),
            ALPN,
            server_pin,
            identity.certified(),
        )
        .unwrap());
    }
    let builder = ClientConfig::builder_with_details(side.provider(), side.time.clone())
        .with_protocol_versions(side.versions)?
        .dangerous()
        .with_custom_certificate_verifier(server_pin);
    let mut config = match identity {
        Some(id) => builder.with_client_cert_resolver(id.certified()),
        None => builder.with_no_client_auth(),
    };
    config.alpn_protocols = side.alpn.iter().map(|p| p.to_vec()).collect();
    config.resumption = rustls::client::Resumption::disabled();
    config.enable_early_data = false;
    Ok(config)
}

fn server_config(
    side: &Side,
    client_pin: Arc<PinnedPeer>,
    identity: &Identity,
) -> Result<ServerConfig, Error> {
    if side.profile {
        return Ok(profile::server_config(
            side.full_provider(),
            side.time.clone(),
            ALPN,
            client_pin,
            identity.certified(),
        )
        .unwrap());
    }
    let mut config = ServerConfig::builder_with_details(side.provider(), side.time.clone())
        .with_protocol_versions(side.versions)?
        .with_client_cert_verifier(client_pin)
        .with_cert_resolver(identity.certified());
    config.alpn_protocols = side.alpn.iter().map(|p| p.to_vec()).collect();
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    config.max_early_data_size = 0;
    config.send_half_rtt_data = false;
    Ok(config)
}

// ------------------------------------------------- in-memory transport pump

struct Outcome {
    client: Connection,
    server: Connection,
    client_error: Option<Error>,
    server_error: Option<Error>,
}

/// Move all pending records from `from` to `to`; returns whether bytes moved.
fn transfer(from: &mut Connection, to: &mut Connection, to_error: &mut Option<Error>) -> bool {
    let mut wire = Vec::new();
    while from.wants_write() {
        from.write_tls(&mut wire).unwrap();
    }
    if wire.is_empty() || to_error.is_some() {
        return !wire.is_empty();
    }
    let mut input = wire.as_slice();
    while !input.is_empty() {
        if to.read_tls(&mut input).unwrap() == 0 {
            break;
        }
        if let Err(error) = to.process_new_packets() {
            *to_error = Some(error);
            break;
        }
    }
    true
}

fn pump(outcome: &mut Outcome) {
    for _ in 0..32 {
        let a = transfer(
            &mut outcome.client,
            &mut outcome.server,
            &mut outcome.server_error,
        );
        let b = transfer(
            &mut outcome.server,
            &mut outcome.client,
            &mut outcome.client_error,
        );
        if !a && !b {
            return;
        }
    }
    panic!("handshake did not settle");
}

/// Bytes a client queues before the handshake. rustls holds them until client
/// traffic keys exist; negatives prove the server never releases them.
const QUEUED: &[u8] = b"client data queued before the handshake";

fn handshake(client: ClientConfig, server: ServerConfig) -> Outcome {
    handshake_with(client, server, QUEUED)
}

fn handshake_with(client: ClientConfig, server: ServerConfig, queued: &[u8]) -> Outcome {
    let name = ServerName::try_from(SERVER_NAME).unwrap();
    let mut outcome = Outcome {
        client: ClientConnection::new(Arc::new(client), name)
            .unwrap()
            .into(),
        server: ServerConnection::new(Arc::new(server)).unwrap().into(),
        client_error: None,
        server_error: None,
    };
    outcome.client.writer().write_all(queued).unwrap();
    pump(&mut outcome);
    outcome
}

/// Plaintext bytes this side has released to the application.
fn plaintext(connection: &mut Connection) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 256];
    while let Ok(n) = connection.reader().read(&mut chunk) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    out
}

/// Library acceptance gate. Application data may flow only after this passes.
fn accepted(connection: &Connection, peer: &PinnedPeer) -> Result<(), Refusal> {
    profile::accept(connection, ALPN, peer)
}

/// Negative cases: the server gate refuses, the client gate gives `client_gate`,
/// and neither side released application plaintext (including `QUEUED`).
fn assert_refused(
    outcome: &mut Outcome,
    server_pin: &PinnedPeer,
    client_pin: &PinnedPeer,
    client_gate: Result<(), Refusal>,
) {
    assert!(accepted(&outcome.server, client_pin).is_err());
    assert_eq!(accepted(&outcome.client, server_pin), client_gate);
    assert!(plaintext(&mut outcome.client).is_empty());
    assert!(plaintext(&mut outcome.server).is_empty());
}

fn alert(error: &Option<Error>) -> Option<AlertDescription> {
    match error {
        Some(Error::AlertReceived(description)) => Some(*description),
        _ => None,
    }
}

struct Peers {
    server: Identity,
    client: Identity,
}
impl Peers {
    fn new() -> Self {
        Self {
            server: Identity::generate(),
            client: Identity::generate(),
        }
    }
}

// ----------------------------------------------------------------- positive

#[test]
fn profile_handshake_is_mutually_pinned_hybrid_tls13_and_uses_key_service_random() {
    let peers = Peers::new();
    let (client_rng, client_sends) = key_service_random(false);
    let (server_rng, server_sends) = key_service_random(false);
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(client_rng),
        server_pin.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let server = server_config(
        &Side::profile(server_rng),
        client_pin.clone(),
        &peers.server,
    )
    .unwrap();
    let mut outcome = handshake_with(client, server, b"");

    assert!(outcome.client_error.is_none(), "{:?}", outcome.client_error);
    assert!(outcome.server_error.is_none(), "{:?}", outcome.server_error);
    assert_eq!(accepted(&outcome.client, &server_pin), Ok(()));
    assert_eq!(accepted(&outcome.server, &client_pin), Ok(()));
    // The gate binds the peer: each side's own pin is not its peer's pin.
    assert_eq!(accepted(&outcome.client, &client_pin), Err(Refusal::Peer));
    assert_eq!(accepted(&outcome.server, &server_pin), Err(Refusal::Peer));
    // The rustls SecureRandom route reached the project's Key-Service adapter.
    assert!(client_sends.load(Ordering::SeqCst) > 0);
    assert!(server_sends.load(Ordering::SeqCst) > 0);

    outcome
        .client
        .writer()
        .write_all(b"client after acceptance")
        .unwrap();
    outcome
        .server
        .writer()
        .write_all(b"server after acceptance")
        .unwrap();
    pump(&mut outcome);
    assert_eq!(plaintext(&mut outcome.server), b"client after acceptance");
    assert_eq!(plaintext(&mut outcome.client), b"server after acceptance");
}

#[test]
fn queued_client_data_is_released_only_after_a_completed_handshake() {
    // Control for the negatives: the same QUEUED bytes do arrive when both
    // sides accept, so an empty server read in a negative is not vacuous.
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(key_service_random(false).0),
        server_pin.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let server = server_config(
        &Side::profile(key_service_random(false).0),
        client_pin.clone(),
        &peers.server,
    )
    .unwrap();
    let mut outcome = handshake(client, server);
    assert_eq!(accepted(&outcome.server, &client_pin), Ok(()));
    assert_eq!(plaintext(&mut outcome.server), QUEUED);
}

// ---------------------------------------------------------------- negatives

/// Profile client against a deviating server.
fn against_server(peer: Side) -> (Outcome, Arc<PinnedPeer>, Arc<PinnedPeer>) {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(key_service_random(false).0),
        server_pin.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let server = server_config(&peer, client_pin.clone(), &peers.server).unwrap();
    (handshake(client, server), server_pin, client_pin)
}

/// Deviating client against the profile server.
fn against_client(peer: Side) -> (Outcome, Arc<PinnedPeer>, Arc<PinnedPeer>) {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(&peer, server_pin.clone(), Some(&peers.client)).unwrap();
    let server = server_config(
        &Side::profile(key_service_random(false).0),
        client_pin.clone(),
        &peers.server,
    )
    .unwrap();
    (handshake(client, server), server_pin, client_pin)
}

#[test]
fn classical_only_x25519_server_gets_no_fallback() {
    let (mut o, sp, cp) = against_server(Side {
        groups: vec![kx_group::X25519],
        ..Side::peer()
    });
    assert_eq!(
        o.server_error,
        Some(Error::PeerIncompatible(
            PeerIncompatible::NoKxGroupsInCommon
        ))
    );
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::HandshakeFailure)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn classical_only_x25519_client_gets_no_fallback() {
    let (mut o, sp, cp) = against_client(Side {
        groups: vec![kx_group::X25519],
        ..Side::peer()
    });
    assert_eq!(
        o.server_error,
        Some(Error::PeerIncompatible(
            PeerIncompatible::NoKxGroupsInCommon
        ))
    );
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::HandshakeFailure)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn other_cipher_suite_server_is_refused() {
    let (mut o, sp, cp) = against_server(Side {
        suites: vec![cipher_suite::TLS13_AES_128_GCM_SHA256],
        ..Side::peer()
    });
    assert_eq!(
        o.server_error,
        Some(Error::PeerIncompatible(
            PeerIncompatible::NoCipherSuitesInCommon
        ))
    );
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::HandshakeFailure)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn tls12_only_server_is_refused() {
    let (mut o, sp, cp) = against_server(Side {
        suites: vec![cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384],
        groups: vec![kx_group::X25519],
        versions: TLS12_ONLY,
        ..Side::peer()
    });
    assert_eq!(
        o.server_error,
        Some(Error::PeerIncompatible(
            PeerIncompatible::Tls12NotOfferedOrEnabled
        ))
    );
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::ProtocolVersion)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn tls12_only_client_is_refused() {
    let (mut o, sp, cp) = against_client(Side {
        suites: vec![cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384],
        groups: vec![kx_group::X25519],
        versions: TLS12_ONLY,
        ..Side::peer()
    });
    assert_eq!(
        o.server_error,
        Some(Error::PeerIncompatible(
            PeerIncompatible::Tls12NotOfferedOrEnabled
        ))
    );
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::ProtocolVersion)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn wrong_server_pin_is_refused_before_any_plaintext() {
    let peers = Peers::new();
    let impostor = Identity::generate();
    let (expected_server, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(key_service_random(false).0),
        expected_server.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let server = server_config(&Side::peer(), client_pin.clone(), &impostor).unwrap();
    let mut o = handshake(client, server);
    assert_eq!(
        o.client_error,
        Some(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure
        ))
    );
    assert_eq!(alert(&o.server_error), Some(AlertDescription::AccessDenied));
    assert_refused(
        &mut o,
        &expected_server,
        &client_pin,
        Err(Refusal::Handshaking),
    );
}

#[test]
fn wrong_client_pin_is_refused_by_the_server_before_any_plaintext() {
    let peers = Peers::new();
    let impostor = Identity::generate();
    let (server_pin, expected_client) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(&Side::peer(), server_pin.clone(), Some(&impostor)).unwrap();
    let server = server_config(
        &Side::profile(key_service_random(false).0),
        expected_client.clone(),
        &peers.server,
    )
    .unwrap();
    let mut o = handshake(client, server);
    assert_eq!(
        o.server_error,
        Some(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure
        ))
    );
    assert_eq!(alert(&o.client_error), Some(AlertDescription::AccessDenied));
    // TLS 1.3: the client completes before the server rejects its certificate,
    // so its own gate passes; only the later alert (asserted above) and the
    // server's refusal to release QUEUED stop the exchange.
    assert_refused(&mut o, &server_pin, &expected_client, Ok(()));
}

#[test]
fn missing_client_certificate_is_refused() {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(&Side::peer(), server_pin.clone(), None).unwrap();
    let server = server_config(
        &Side::profile(key_service_random(false).0),
        client_pin.clone(),
        &peers.server,
    )
    .unwrap();
    let mut o = handshake(client, server);
    assert_eq!(o.server_error, Some(Error::NoCertificatesPresented));
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::CertificateRequired)
    );
    // TLS 1.3: the client completes before the server rejects its certificate,
    // so its own gate passes; only the later alert (asserted above) and the
    // server's refusal to release QUEUED stop the exchange.
    assert_refused(&mut o, &server_pin, &client_pin, Ok(()));
}

#[test]
fn wrong_alpn_client_is_refused() {
    let (mut o, sp, cp) = against_client(Side {
        alpn: Some(b"http/1.1"),
        ..Side::peer()
    });
    assert_eq!(o.server_error, Some(Error::NoApplicationProtocol));
    assert_eq!(
        alert(&o.client_error),
        Some(AlertDescription::NoApplicationProtocol)
    );
    assert_refused(&mut o, &sp, &cp, Err(Refusal::Handshaking));
}

#[test]
fn server_without_alpn_is_refused_by_the_acceptance_gate() {
    let (mut o, sp, cp) = against_server(Side {
        alpn: None,
        ..Side::peer()
    });
    // rustls itself tolerates a server that selects no ALPN; only the gate
    // refuses it. Data queued before the gate already reached that server, so
    // a profile consumer must run the gate before its first write or read.
    assert!(o.client_error.is_none() && o.server_error.is_none());
    assert_eq!(accepted(&o.client, &sp), Err(Refusal::Alpn));
    assert_eq!(accepted(&o.server, &cp), Err(Refusal::Alpn));
    assert!(plaintext(&mut o.client).is_empty());
    assert_eq!(plaintext(&mut o.server), QUEUED);
}

#[test]
fn key_service_rng_denial_fails_closed_without_fallback() {
    let peers = Peers::new();
    let (denying, sends) = key_service_random(true);
    let client = client_config(
        &Side::profile(denying),
        pin_of(&peers.server),
        Some(&peers.client),
    )
    .unwrap();
    let name = ServerName::try_from(SERVER_NAME).unwrap();
    let error = ClientConnection::new(Arc::new(client), name).unwrap_err();
    assert_eq!(error, Error::FailedToGetRandomBytes);
    assert_eq!(sends.load(Ordering::SeqCst), 1);
}

#[test]
fn unavailable_certificate_time_fails_closed() {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let side = Side {
        time: Arc::new(CertificateClock::new(|| Ok(None))),
        ..Side::profile(key_service_random(false).0)
    };
    let client = client_config(&side, server_pin.clone(), Some(&peers.client)).unwrap();
    let server = server_config(&Side::peer(), client_pin.clone(), &peers.server).unwrap();
    let mut o = handshake(client, server);
    assert_eq!(o.client_error, Some(Error::FailedToGetCurrentTime));
    assert_refused(&mut o, &server_pin, &client_pin, Err(Refusal::Handshaking));
}

#[test]
fn server_with_pinned_certificate_but_impostor_key_is_refused() {
    // Proves CertificateVerify is checked: the pin alone authenticates nothing.
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(key_service_random(false).0),
        server_pin.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let forged = Identity::forged(&peers.server);
    let server = server_config(&Side::peer(), client_pin.clone(), &forged).unwrap();
    let mut o = handshake(client, server);
    assert_eq!(
        o.client_error,
        Some(Error::InvalidCertificate(CertificateError::BadSignature))
    );
    assert_eq!(alert(&o.server_error), Some(AlertDescription::DecryptError));
    assert_refused(&mut o, &server_pin, &client_pin, Err(Refusal::Handshaking));
}

#[test]
fn client_with_pinned_certificate_but_impostor_key_is_refused() {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let forged = Identity::forged(&peers.client);
    let client = client_config(&Side::peer(), server_pin.clone(), Some(&forged)).unwrap();
    let server = server_config(
        &Side::profile(key_service_random(false).0),
        client_pin.clone(),
        &peers.server,
    )
    .unwrap();
    let mut o = handshake(client, server);
    assert_eq!(
        o.server_error,
        Some(Error::InvalidCertificate(CertificateError::BadSignature))
    );
    assert_eq!(alert(&o.client_error), Some(AlertDescription::DecryptError));
    // TLS 1.3 client completes before the server checks its CertificateVerify.
    assert_refused(&mut o, &server_pin, &client_pin, Ok(()));
}

#[test]
fn pinned_server_certificate_with_an_intermediate_is_refused() {
    let peers = Peers::new();
    let (server_pin, client_pin) = (pin_of(&peers.server), pin_of(&peers.client));
    let client = client_config(
        &Side::profile(key_service_random(false).0),
        server_pin.clone(),
        Some(&peers.client),
    )
    .unwrap();
    let chained = Identity::with_intermediate(&peers.server);
    let server = server_config(&Side::peer(), client_pin.clone(), &chained).unwrap();
    let mut o = handshake(client, server);
    assert_eq!(
        o.client_error,
        Some(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure
        ))
    );
    assert_refused(&mut o, &server_pin, &client_pin, Err(Refusal::Handshaking));
}

// ------------------------------------------- H2: Node.js/OpenSSL test peer
//
// ADR-N03-PROVIDER-20261125 (H3): besides the rustls oracle above, the profile
// sides handshake over real loopback TCP with an independent peer, Node.js's
// bundled OpenSSL (>= 3.5 for X25519MLKEM768), via tests/openssl_peer.mjs.
// The peer validates the profile's certificate against the pinned self-signed
// leaf and compares the exact certificate bytes. `NOS_NODE` selects the node
// binary (default `node`); a missing or too-old peer fails the test.

use rustls::{NamedGroup, StreamOwned};
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};

struct NodePeer {
    child: Child,
    lines: std::io::Lines<BufReader<ChildStdout>>,
}

impl NodePeer {
    fn spawn(role: &str, own: &Identity, peer: &Identity, group: &str, port: Option<u16>) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "n03-openssl-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/openssl_peer.mjs");
        let mut command = Command::new(std::env::var("NOS_NODE").unwrap_or_else(|_| "node".into()));
        command
            .arg(script)
            .arg(role)
            .arg(file("cert.der", own.cert.as_ref()))
            .arg(file("key.der", &own.key))
            .arg(file("peer.der", peer.cert.as_ref()))
            .args([group, core::str::from_utf8(ALPN).unwrap(), SERVER_NAME]);
        if let Some(port) = port {
            command.arg(port.to_string());
        }
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .expect("N03 H2 needs Node.js with OpenSSL >= 3.5 (set NOS_NODE)");
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, lines }
    }
    /// Waits for the client-role peer to connect; fails instead of hanging
    /// when the peer exits first or does not connect within 10 s.
    fn accept(&mut self, listener: &TcpListener) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    socket.set_nonblocking(false).unwrap();
                    return socket;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if let Some(status) = self.child.try_wait().unwrap() {
                        panic!("node client peer exited before connecting: {status}");
                    }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "node client peer did not connect within 10 s"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(error) => panic!("accept failed: {error}"),
            }
        }
    }
    fn event(&mut self) -> serde_like::Event {
        let line = self.lines.next().expect("node peer closed stdout").unwrap();
        serde_like::Event(line)
    }
    fn finish(mut self) -> (Vec<serde_like::Event>, i32) {
        let rest = self
            .lines
            .by_ref()
            .map(|l| serde_like::Event(l.unwrap()))
            .collect();
        (rest, self.child.wait().unwrap().code().unwrap_or(-1))
    }
}

/// A failed assertion must not leave the peer holding the test's output pipes.
impl Drop for NodePeer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Minimal field access on the peer's flat JSON lines (no serde dependency).
mod serde_like {
    #[derive(Debug)]
    pub struct Event(pub String);
    impl Event {
        pub fn field(&self, name: &str) -> Option<&str> {
            let key = format!("\"{name}\":");
            let rest = &self.0[self.0.find(&key)? + key.len()..];
            Some(match rest.strip_prefix('"') {
                Some(text) => &text[..text.find('"')?],
                None => &rest[..rest.find([',', '}'])?],
            })
        }
    }
}

/// A stalled peer fails the test instead of hanging it.
fn bounded(socket: TcpStream) -> TcpStream {
    let limit = Some(std::time::Duration::from_secs(10));
    socket.set_read_timeout(limit).unwrap();
    socket.set_write_timeout(limit).unwrap();
    socket
}

fn assert_modern_openssl(event: &serde_like::Event) {
    let version = event.field("openssl").expect("peer reports its OpenSSL");
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap(), parts.next().unwrap_or(0));
    assert!(
        (major, minor) >= (3, 5),
        "OpenSSL {version} lacks X25519MLKEM768"
    );
}

fn assert_peer_secure(event: &serde_like::Event) {
    assert_eq!(event.field("event"), Some("secure"), "{event:?}");
    assert_modern_openssl(event);
    assert_eq!(event.field("protocol"), Some("TLSv1.3"));
    assert_eq!(event.field("cipher"), Some("TLS_AES_256_GCM_SHA384"));
    assert_eq!(event.field("alpn"), core::str::from_utf8(ALPN).ok());
    assert_eq!(event.field("authorized"), Some("true"));
    assert_eq!(event.field("pinned"), Some("true"));
}

fn assert_profile_hybrid(connection: &rustls::CommonState) {
    assert_eq!(
        connection.negotiated_key_exchange_group().map(|g| g.name()),
        Some(NamedGroup::X25519MLKEM768)
    );
    assert_eq!(
        connection.negotiated_cipher_suite().map(|s| s.suite()),
        Some(rustls::CipherSuite::TLS13_AES_256_GCM_SHA384)
    );
}

#[test]
fn h2_profile_client_with_openssl_server_is_pinned_hybrid_tls13() {
    let peers = Peers::new();
    let (rng, sends) = key_service_random(false);
    let server_pin = pin_of(&peers.server);
    let config =
        client_config(&Side::profile(rng), server_pin.clone(), Some(&peers.client)).unwrap();
    let mut node = NodePeer::spawn(
        "server",
        &peers.server,
        &peers.client,
        "X25519MLKEM768",
        None,
    );
    let ready = node.event();
    assert_modern_openssl(&ready);
    let port: u16 = ready.field("port").unwrap().parse().unwrap();

    let connection =
        ClientConnection::new(Arc::new(config), SERVER_NAME.try_into().unwrap()).unwrap();
    let mut tls = StreamOwned::new(
        connection,
        bounded(TcpStream::connect(("127.0.0.1", port)).unwrap()),
    );
    while tls.conn.is_handshaking() {
        tls.conn.complete_io(&mut tls.sock).unwrap();
    }
    assert_eq!(profile::accept(&tls.conn, ALPN, &server_pin), Ok(()));
    assert_profile_hybrid(&tls.conn);
    assert!(sends.load(Ordering::SeqCst) > 0);
    tls.write_all(b"profile client").unwrap();
    let mut reply = Vec::new();
    let _ = tls.read_to_end(&mut reply);
    assert_eq!(reply, b"openssl:profile client");
    tls.conn.send_close_notify();
    let _ = tls.conn.complete_io(&mut tls.sock);
    drop(tls);

    assert_peer_secure(&node.event());
    let (rest, code) = node.finish();
    assert_eq!(rest[0].field("text"), Some("profile client"));
    assert_eq!(code, 0);
}

#[test]
fn h2_openssl_client_with_profile_server_is_pinned_hybrid_tls13() {
    let peers = Peers::new();
    let (rng, sends) = key_service_random(false);
    let client_pin = pin_of(&peers.client);
    let config = server_config(&Side::profile(rng), client_pin.clone(), &peers.server).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut node = NodePeer::spawn(
        "client",
        &peers.client,
        &peers.server,
        "X25519MLKEM768",
        Some(port),
    );

    let socket = node.accept(&listener);
    let mut tls = StreamOwned::new(
        ServerConnection::new(Arc::new(config)).unwrap(),
        bounded(socket),
    );
    while tls.conn.is_handshaking() {
        tls.conn.complete_io(&mut tls.sock).unwrap();
    }
    assert_eq!(profile::accept(&tls.conn, ALPN, &client_pin), Ok(()));
    assert_profile_hybrid(&tls.conn);
    assert!(sends.load(Ordering::SeqCst) > 0);
    let mut request = [0; 14];
    tls.read_exact(&mut request).unwrap();
    assert_eq!(&request, b"openssl client");
    tls.write_all(b"profile server").unwrap();
    tls.conn.send_close_notify();
    let _ = tls.conn.complete_io(&mut tls.sock);

    let (events, code) = node.finish();
    assert_peer_secure(&events[0]);
    assert_eq!(events[1].field("text"), Some("profile server"));
    assert_eq!(code, 0);
}

#[test]
fn h2_classical_only_openssl_server_gets_no_fallback() {
    let peers = Peers::new();
    let (rng, _) = key_service_random(false);
    let config = client_config(
        &Side::profile(rng),
        pin_of(&peers.server),
        Some(&peers.client),
    )
    .unwrap();
    let mut node = NodePeer::spawn("server", &peers.server, &peers.client, "X25519", None);
    let port: u16 = node.event().field("port").unwrap().parse().unwrap();

    let connection =
        ClientConnection::new(Arc::new(config), SERVER_NAME.try_into().unwrap()).unwrap();
    let mut tls = StreamOwned::new(
        connection,
        bounded(TcpStream::connect(("127.0.0.1", port)).unwrap()),
    );
    let mut result = Ok((0, 0));
    while tls.conn.is_handshaking() && result.is_ok() {
        result = tls.conn.complete_io(&mut tls.sock);
    }
    // The refusal must be the missing shared group on both sides, not any failure.
    let error = result.expect_err("a classical-only peer must not complete a handshake");
    assert!(
        matches!(
            error.get_ref().and_then(|e| e.downcast_ref::<Error>()),
            Some(Error::AlertReceived(AlertDescription::HandshakeFailure))
        ),
        "{error:?}"
    );
    assert!(tls.conn.negotiated_key_exchange_group().is_none());
    let (events, code) = node.finish();
    assert_eq!(events[0].field("event"), Some("error"), "{events:?}");
    assert_eq!(
        events[0].field("code"),
        Some("ERR_SSL_NO_SUITABLE_KEY_SHARE"),
        "{events:?}"
    );
    assert_ne!(code, 0);
}

#[cfg(feature = "b1-provider")]
#[test]
fn b1_uses_one_lease_for_rustls_and_key_exchange_and_refuses_key_import() {
    let (rng, sends) = key_service_random(false);
    let provider = b1_provider(rng);
    let mut random = [0; 32];
    provider.secure_random.fill(&mut random).unwrap();
    assert_eq!(sends.load(Ordering::SeqCst), 1);
    assert_eq!(provider.kx_groups.len(), 1);
    let group = provider.kx_groups[0];
    assert_eq!(group.name(), NamedGroup::X25519MLKEM768);
    assert_eq!(group.start().unwrap().pub_key().len(), 1216);
    assert_eq!(sends.load(Ordering::SeqCst), 3);
    assert!(provider
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(Identity::generate().key).into(),)
        .is_err());
}

#[cfg(feature = "b1-provider")]
fn webpki_test_ca(name: &str) -> (rcgen::Certificate, rcgen::Issuer<'static, KeyPair>) {
    use rcgen::{BasicConstraints, DistinguishedName, DnType, IsCa, Issuer, KeyUsagePurpose};

    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    let key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
    let cert = params.self_signed(&key).unwrap();
    (cert, Issuer::new(params, key))
}

#[cfg(feature = "b1-provider")]
#[test]
fn webpki_preflight_uses_b1_for_ed25519_ca_name_and_time() {
    use rcgen::{date_time_ymd, ExtendedKeyUsagePurpose, KeyUsagePurpose};
    use rustls::{
        client::{danger::ServerCertVerifier, WebPkiServerVerifier},
        server::WebPkiClientVerifier,
        RootCertStore,
    };
    use std::time::Duration;

    let (root, issuer) = webpki_test_ca("BaryonOS disposable trusted CA");
    let (_, other_issuer) = webpki_test_ca("BaryonOS disposable untrusted CA");
    let leaf_key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
    let mut params = CertificateParams::new(vec![SERVER_NAME.into()]).unwrap();
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ServerAuth,
        ExtendedKeyUsagePurpose::ClientAuth,
    ];
    let leaf = params.signed_by(&leaf_key, &issuer).unwrap();
    let other_leaf = params.signed_by(&leaf_key, &other_issuer).unwrap();
    params.not_before = date_time_ymd(2020, 1, 1);
    params.not_after = date_time_ymd(2021, 1, 1);
    let expired = params.signed_by(&leaf_key, &issuer).unwrap();

    let mut roots = RootCertStore::empty();
    roots.add(root.der().clone()).unwrap();
    let roots = Arc::new(roots);
    let (random, _) = key_service_random(false);
    let provider = Arc::new(
        Box::leak(Box::new(nieuw_os_net_tls::b1::Provider::new(random))).crypto_provider(),
    );
    let server = WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
        .build()
        .unwrap();
    let client = WebPkiClientVerifier::builder_with_provider(roots, provider)
        .build()
        .unwrap();
    let now = UnixTime::since_unix_epoch(Duration::from_secs(
        date_time_ymd(2026, 12, 4)
            .unix_timestamp()
            .try_into()
            .unwrap(),
    ));
    let name = ServerName::try_from(SERVER_NAME).unwrap();
    let other_name = ServerName::try_from("other.peer.test").unwrap();

    assert!(server
        .verify_server_cert(leaf.der(), &[], &name, &[], now)
        .is_ok());
    assert!(client.verify_client_cert(leaf.der(), &[], now).is_ok());
    assert!(matches!(
        server.verify_server_cert(leaf.der(), &[], &other_name, &[], now),
        Err(Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }
        ))
    ));
    assert!(matches!(
        server.verify_server_cert(other_leaf.der(), &[], &name, &[], now),
        Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
    ));
    assert!(matches!(
        client.verify_client_cert(other_leaf.der(), &[], now),
        Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
    ));
    assert!(matches!(
        server.verify_server_cert(expired.der(), &[], &name, &[], now),
        Err(Error::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. }
        ))
    ));
    assert!(matches!(
        client.verify_client_cert(expired.der(), &[], now),
        Err(Error::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. }
        ))
    ));
}

#[cfg(feature = "p3-test")]
#[test]
fn p3_requires_chain_name_pin_and_current_generation_before_data() {
    use nieuw_os_net_tls::{b1::Provider, profile::p3};
    use rcgen::{date_time_ymd, ExtendedKeyUsagePurpose, Issuer, KeyUsagePurpose};
    use rustls::pki_types::DnsName;
    use sha2::{Digest, Sha256};

    let (root, issuer) = webpki_test_ca("BaryonOS disposable P3 CA");
    let (_, other_issuer) = webpki_test_ca("BaryonOS unrelated P3 CA");
    let make_identity = |issuer: &Issuer<'_, KeyPair>, key: &KeyPair, expired: bool| {
        let mut params = CertificateParams::new(vec![SERVER_NAME.into()]).unwrap();
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        if expired {
            params.not_before = date_time_ymd(2020, 1, 1);
            params.not_after = date_time_ymd(2021, 1, 1);
        }
        let cert = params.signed_by(key, issuer).unwrap();
        Identity {
            cert: cert.der().clone(),
            spki: key.subject_public_key_info(),
            key: key.serialize_der(),
            extra: Vec::new(),
        }
    };
    let server_key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
    let client_key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
    let server = make_identity(&issuer, &server_key, false);
    let client = make_identity(&issuer, &client_key, false);
    let pin = |peer: &Identity, generation| {
        p3::PeerPin::new(
            NonZeroU64::new(generation).unwrap(),
            Sha256::digest(&peer.spki).into(),
        )
    };
    let server_pin = pin(&server, 1);
    let client_pin = pin(&client, 1);
    let wrong_pin = p3::PeerPin::new(NonZeroU64::MIN, [0; 32]);
    let configs = |name: &'static str, server_pin, client_pin, server_identity: &Identity| {
        let (client_config, client_gate) = p3::client_config(
            Box::leak(Box::new(Provider::new(key_service_random(false).0))),
            Arc::new(FixedTestTime),
            ALPN,
            root.der().clone(),
            DnsName::try_from(name).unwrap(),
            server_pin,
            client.certified(),
        )
        .unwrap();
        let (server_config, server_gate) = p3::server_config(
            Box::leak(Box::new(Provider::new(key_service_random(false).0))),
            Arc::new(FixedTestTime),
            ALPN,
            root.der().clone(),
            client_pin,
            server_identity.certified(),
        )
        .unwrap();
        ((client_config, client_gate), (server_config, server_gate))
    };
    let build = |name, server_pin, client_pin, server_identity: &Identity| {
        let ((client, client_gate), (server, server_gate)) =
            configs(name, server_pin, client_pin, server_identity);
        (
            handshake_with(client, server, &[]),
            client_gate,
            server_gate,
        )
    };

    let ((client_config, client_gate), (server_config, server_gate)) =
        configs(SERVER_NAME, server_pin, client_pin, &server);
    p3_unbuffered_exchange(
        (client_config.clone(), &client_gate, server_pin),
        (server_config.clone(), &server_gate, client_pin),
        pin(&server, 2),
    );
    let mut positive = handshake_with(client_config, server_config, &[]);
    assert_eq!(positive.client_error, None);
    assert_eq!(positive.server_error, None);
    assert_eq!(client_gate.accept(&positive.client, server_pin), Ok(()));
    assert_eq!(server_gate.accept(&positive.server, client_pin), Ok(()));
    positive
        .client
        .writer()
        .write_all(b"verified peer")
        .unwrap();
    pump(&mut positive);
    assert_eq!(plaintext(&mut positive.server), b"verified peer");
    assert_eq!(
        client_gate.accept(&positive.client, pin(&server, 2)),
        Err(Refusal::Peer)
    );
    assert_eq!(
        server_gate.accept(&positive.server, pin(&client, 2)),
        Err(Refusal::Peer)
    );

    let other_server = make_identity(&other_issuer, &server_key, false);
    let expired = make_identity(&issuer, &server_key, true);
    let malformed = Identity {
        cert: CertificateDer::from(vec![0]),
        ..make_identity(&issuer, &server_key, false)
    };
    let cases = [
        (
            "wrong CA with the same leaf key",
            SERVER_NAME,
            &other_server,
            server_pin,
            CertificateError::UnknownIssuer,
        ),
        (
            "malformed leaf",
            SERVER_NAME,
            &malformed,
            server_pin,
            CertificateError::BadEncoding,
        ),
        (
            "wrong fixed DNS name",
            "other.peer.test",
            &server,
            server_pin,
            CertificateError::NotValidForName,
        ),
        (
            "wrong server pin",
            SERVER_NAME,
            &server,
            wrong_pin,
            CertificateError::ApplicationVerificationFailure,
        ),
    ];
    for (case, name, server_identity, selected_pin, expected) in cases {
        let (mut refused, _, _) = build(name, selected_pin, client_pin, server_identity);
        assert_eq!(
            refused.client_error,
            Some(Error::InvalidCertificate(expected)),
            "{case}"
        );
        assert!(plaintext(&mut refused.client).is_empty(), "{case}");
        assert!(plaintext(&mut refused.server).is_empty(), "{case}");
    }

    let (mut expired_peer, _, _) = build(SERVER_NAME, server_pin, client_pin, &expired);
    assert!(matches!(
        expired_peer.client_error,
        Some(Error::InvalidCertificate(
            CertificateError::ExpiredContext { .. }
        ))
    ));
    assert!(plaintext(&mut expired_peer.client).is_empty());
    assert!(plaintext(&mut expired_peer.server).is_empty());

    let (mut unpinned_client, _, _) = build(SERVER_NAME, server_pin, wrong_pin, &server);
    assert_eq!(
        unpinned_client.server_error,
        Some(Error::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure
        ))
    );
    assert!(plaintext(&mut unpinned_client.client).is_empty());
    assert!(plaintext(&mut unpinned_client.server).is_empty());
}

#[cfg(feature = "p3-test")]
fn p3_unbuffered_exchange(
    client_fixture: (ClientConfig, &profile::p3::PeerGate, profile::p3::PeerPin),
    server_fixture: (ServerConfig, &profile::p3::PeerGate, profile::p3::PeerPin),
    newer_server_pin: profile::p3::PeerPin,
) {
    use rustls::client::UnbufferedClientConnection;
    use rustls::unbuffered::ConnectionState;

    // NET1's 256-byte envelope has a 48-byte header.
    const NET1_DATA: usize = 208;
    let (client_config, client_gate, server_pin) = client_fixture;
    let (server_config, server_gate, client_pin) = server_fixture;
    let mut client = UnbufferedClientConnection::new(
        Arc::new(client_config),
        ServerName::try_from(SERVER_NAME).unwrap(),
    )
    .unwrap();
    let mut server = ServerConnection::new(Arc::new(server_config)).unwrap();
    let feed_server = |server: &mut ServerConnection, bytes: &[u8]| {
        for mut fragment in bytes.chunks(NET1_DATA) {
            let length = fragment.len();
            assert_eq!(server.read_tls(&mut fragment).unwrap(), length);
            server.process_new_packets().unwrap();
        }
    };
    let mut encoded = [0; 17_000];
    let mut outgoing = Vec::new();
    let mut incoming = Vec::new();
    let mut from_server = Vec::new();
    let mut fragments = 0;
    let mut fragmented_client_flight = false;

    for _ in 0..256 {
        let status = client.process_tls_records(&mut incoming);
        let discard = status.discard;
        let needs_input = match status.state.unwrap() {
            ConnectionState::EncodeTlsData(mut handshaking) => {
                let size = handshaking.encode(&mut encoded).unwrap();
                outgoing.extend_from_slice(&encoded[..size]);
                false
            }
            ConnectionState::TransmitTlsData(handshaking) => {
                assert!(!outgoing.is_empty());
                fragmented_client_flight |= outgoing.len() > NET1_DATA;
                feed_server(&mut server, &outgoing);
                outgoing.clear();
                handshaking.done();
                false
            }
            ConnectionState::BlockedHandshake | ConnectionState::WriteTraffic(_) => true,
            state => panic!("unexpected handshake state: {state:?}"),
        };
        incoming.drain(..discard);

        while server.wants_write() {
            server.write_tls(&mut from_server).unwrap();
        }
        if !client.is_handshaking() && !server.is_handshaking() && outgoing.is_empty() {
            assert!(incoming.is_empty());
            assert!(from_server.is_empty());
            break;
        }
        if needs_input {
            assert!(!from_server.is_empty());
            let end = from_server.len().min(NET1_DATA);
            incoming.extend(from_server.drain(..end));
            fragments += 1;
        }
    }

    assert!(fragmented_client_flight);
    assert!(fragments > 1);
    assert_eq!(client_gate.accept(&client, server_pin), Ok(()));
    assert_eq!(server_gate.accept(&server, client_pin), Ok(()));
    let status = client.process_tls_records(&mut incoming);
    assert_eq!(status.discard, 0);
    let ConnectionState::WriteTraffic(mut write) = status.state.unwrap() else {
        panic!("client must be ready to write after both gates accept");
    };
    let payload = [0xab; NET1_DATA * 3];
    let size = write.encrypt(&payload, &mut encoded).unwrap();
    feed_server(&mut server, &encoded[..size]);
    let mut received = [0; NET1_DATA * 3];
    server.reader().read_exact(&mut received).unwrap();
    assert_eq!(received, payload);

    assert_eq!(server_gate.accept(&server, client_pin), Ok(()));
    server.writer().write_all(&received).unwrap();
    while server.wants_write() {
        server.write_tls(&mut from_server).unwrap();
    }
    let mut reply = Vec::new();
    for fragment in from_server.chunks(NET1_DATA) {
        assert_eq!(client_gate.accept(&client, server_pin), Ok(()));
        incoming.extend_from_slice(fragment);
        let status = client.process_tls_records(&mut incoming);
        let discard = status.discard;
        match status.state.unwrap() {
            ConnectionState::ReadTraffic(mut read) => {
                while let Some(record) = read.next_record() {
                    let record = record.unwrap();
                    assert_eq!(record.discard, 0);
                    reply.extend_from_slice(record.payload);
                }
            }
            ConnectionState::WriteTraffic(_) => assert!(reply.is_empty()),
            state => panic!("unexpected application state: {state:?}"),
        }
        incoming.drain(..discard);
    }
    assert!(incoming.is_empty());
    assert_eq!(reply, payload);
    assert_eq!(
        client_gate.accept(&client, newer_server_pin),
        Err(Refusal::Peer)
    );
}

#[cfg(feature = "p3-test")]
mod p3_leaf_signer {
    use super::{
        handshake_with, key_service_random, plaintext, pump, webpki_test_ca, FixedTestTime,
        Identity, ALPN, SERVER_NAME,
    };
    use ed25519_dalek::{Signer as _, SigningKey as DalekKey};
    use nieuw_os_net_tls::{b1::Provider, profile::p3};
    use rcgen::{CertificateParams, ExtendedKeyUsagePurpose, PublicKeyData, PKCS_ED25519};
    use rustls::pki_types::{alg_id, DnsName, PrivatePkcs8KeyDer, SubjectPublicKeyInfoDer};
    use rustls::sign::{public_key_to_spki, CertifiedKey, Signer, SigningKey, SingleCertAndKey};
    use rustls::{Error, InconsistentKeys, SignatureAlgorithm, SignatureScheme};
    use sha2::{Digest, Sha256};
    use std::{io::Write, num::NonZeroU64, sync::Arc};
    use zeroize::Zeroizing;

    #[derive(Clone)]
    struct TestLeafSigner(Arc<DalekKey>);

    impl std::fmt::Debug for TestLeafSigner {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter
                .debug_struct("TestLeafSigner")
                .finish_non_exhaustive()
        }
    }

    impl TestLeafSigner {
        fn generate() -> Self {
            let mut secret = Zeroizing::new([0; 32]);
            aws_lc_rs::rand::fill(&mut secret[..]).unwrap();
            Self(Arc::new(DalekKey::from_bytes(&secret)))
        }
    }

    impl SigningKey for TestLeafSigner {
        fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
            if offered.contains(&SignatureScheme::ED25519) {
                Some(Box::new(self.clone()))
            } else {
                None
            }
        }

        fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
            let key = self.0.verifying_key();
            Some(public_key_to_spki(&alg_id::ED25519, key.as_bytes()))
        }

        fn algorithm(&self) -> SignatureAlgorithm {
            SignatureAlgorithm::ED25519
        }
    }

    impl Signer for TestLeafSigner {
        fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
            Ok(self.0.sign(message).to_bytes().to_vec())
        }

        fn scheme(&self) -> SignatureScheme {
            SignatureScheme::ED25519
        }
    }

    struct LeafPublicKey([u8; 32]);

    impl PublicKeyData for LeafPublicKey {
        fn der_bytes(&self) -> &[u8] {
            &self.0
        }

        fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
            &PKCS_ED25519
        }
    }

    #[test]
    fn signs_p3_through_explicit_resolvers_with_imports_refused() {
        let (root, issuer) = webpki_test_ca("BaryonOS disposable signer CA");
        let server_key = TestLeafSigner::generate();
        let client_key = TestLeafSigner::generate();
        assert!(server_key
            .choose_scheme(&[SignatureScheme::RSA_PSS_SHA256])
            .is_none());

        let make_certificate = |key: &TestLeafSigner, usage| {
            let mut params = CertificateParams::new(vec![SERVER_NAME.into()]).unwrap();
            params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
            params.extended_key_usages = vec![usage];
            let public = LeafPublicKey(key.0.verifying_key().to_bytes());
            params.signed_by(&public, &issuer).unwrap().der().clone()
        };
        let server_cert = make_certificate(&server_key, ExtendedKeyUsagePurpose::ServerAuth);
        let client_cert = make_certificate(&client_key, ExtendedKeyUsagePurpose::ClientAuth);
        let resolver = |cert, key| {
            let certified = CertifiedKey::new(vec![cert], Arc::new(key));
            certified.keys_match()?;
            Ok::<_, Error>(Arc::new(SingleCertAndKey::from(certified)))
        };
        assert!(matches!(
            resolver(server_cert.clone(), client_key.clone()),
            Err(Error::InconsistentKeys(InconsistentKeys::KeyMismatch))
        ));
        let pin = |signer: &TestLeafSigner| {
            let spki = signer.public_key().unwrap();
            p3::PeerPin::new(NonZeroU64::MIN, Sha256::digest(spki.as_ref()).into())
        };
        let server_pin = pin(&server_key);
        let client_pin = pin(&client_key);
        let client_provider = Box::leak(Box::new(Provider::new(key_service_random(false).0)));
        let server_provider = Box::leak(Box::new(Provider::new(key_service_random(false).0)));
        let unwanted_import = Identity::generate();
        assert!(client_provider
            .crypto_provider()
            .key_provider
            .load_private_key(PrivatePkcs8KeyDer::from(unwanted_import.key).into())
            .is_err());
        let (client_config, client_gate) = p3::client_config(
            client_provider,
            Arc::new(FixedTestTime),
            ALPN,
            root.der().clone(),
            DnsName::try_from(SERVER_NAME).unwrap(),
            server_pin,
            resolver(client_cert, client_key).unwrap(),
        )
        .unwrap();
        let (server_config, server_gate) = p3::server_config(
            server_provider,
            Arc::new(FixedTestTime),
            ALPN,
            root.der().clone(),
            client_pin,
            resolver(server_cert, server_key).unwrap(),
        )
        .unwrap();
        let mut outcome = handshake_with(client_config, server_config, &[]);
        assert_eq!(outcome.client_error, None);
        assert_eq!(outcome.server_error, None);
        assert_eq!(client_gate.accept(&outcome.client, server_pin), Ok(()));
        assert_eq!(server_gate.accept(&outcome.server, client_pin), Ok(()));
        outcome.client.writer().write_all(b"authenticated").unwrap();
        pump(&mut outcome);
        assert_eq!(plaintext(&mut outcome.server), b"authenticated");
    }
}
