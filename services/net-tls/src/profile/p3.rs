//! ADR-N03 P3 test-certificate profile. The TLS principal receives its single
//! test CA, fixed peer name and pin from trusted fixture policy.

use super::{
    alpn_list, build_client, build_server, check_negotiated, tls12_refused, ProfileError, Refusal,
};
use crate::b1::Provider;
use alloc::{sync::Arc, vec::Vec};
use core::num::NonZeroU64;
use rustls::{
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        ResolvesClientCert, VerifierBuilderError, WebPkiServerVerifier,
    },
    pki_types::{CertificateDer, DnsName, ServerName, UnixTime},
    server::{
        danger::{ClientCertVerified, ClientCertVerifier},
        ParsedCertificate, ResolvesServerCert, WebPkiClientVerifier,
    },
    time_provider::TimeProvider,
    CertificateError, ClientConfig, CommonState, DigitallySignedStruct, DistinguishedName, Error,
    RootCertStore, ServerConfig, SignatureScheme,
};
use sha2::{Digest, Sha256};

/// Fixed leaf SPKI hash with the generation of the peer policy that issued it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerPin {
    generation: NonZeroU64,
    sha256: [u8; 32],
}

impl PeerPin {
    pub const fn new(generation: NonZeroU64, sha256: [u8; 32]) -> Self {
        Self { generation, sha256 }
    }

    pub const fn generation(&self) -> NonZeroU64 {
        self.generation
    }

    pub const fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    fn verify(&self, leaf: &CertificateDer<'_>) -> Result<(), Error> {
        let cert = ParsedCertificate::try_from(leaf)?;
        let spki = cert.subject_public_key_info();
        let actual: [u8; 32] = Sha256::digest(spki.as_ref()).into();
        if actual == self.sha256 {
            Ok(())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }
}

#[derive(Debug)]
pub enum BuildError {
    Profile(ProfileError),
    Verifier(VerifierBuilderError),
}

impl From<ProfileError> for BuildError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}

fn roots(test_ca: CertificateDer<'static>) -> Result<Arc<RootCertStore>, ProfileError> {
    let mut roots = RootCertStore::empty();
    roots.add(test_ca)?;
    Ok(Arc::new(roots))
}

/// Build the B1 client for one test CA, server DNS name and leaf pin.
pub fn client_config(
    provider: &'static Provider,
    time: Arc<dyn TimeProvider>,
    alpn: &[u8],
    test_ca: CertificateDer<'static>,
    name: DnsName<'static>,
    pin: PeerPin,
    identity: Arc<dyn ResolvesClientCert>,
) -> Result<(ClientConfig, PeerGate), BuildError> {
    let protocols = alpn_list(alpn)?;
    let gate = PeerGate {
        alpn: alpn.to_vec(),
        pin,
    };
    let provider = Arc::new(provider.crypto_provider());
    let chain = WebPkiServerVerifier::builder_with_provider(roots(test_ca)?, provider.clone())
        .build()
        .map_err(BuildError::Verifier)?;
    let verifier = ServerPeer {
        chain,
        name: name.into(),
        pin,
    };
    let config = build_client(provider, time, protocols, Arc::new(verifier), identity)?;
    Ok((config, gate))
}

/// Build the B1 server requiring a client certificate from the test CA and pin.
pub fn server_config(
    provider: &'static Provider,
    time: Arc<dyn TimeProvider>,
    alpn: &[u8],
    test_ca: CertificateDer<'static>,
    pin: PeerPin,
    identity: Arc<dyn ResolvesServerCert>,
) -> Result<(ServerConfig, PeerGate), BuildError> {
    let protocols = alpn_list(alpn)?;
    let gate = PeerGate {
        alpn: alpn.to_vec(),
        pin,
    };
    let provider = Arc::new(provider.crypto_provider());
    let chain = WebPkiClientVerifier::builder_with_provider(roots(test_ca)?, provider.clone())
        .build()
        .map_err(BuildError::Verifier)?;
    let verifier = ClientPeer { chain, pin };
    let config = build_server(provider, time, protocols, Arc::new(verifier), identity)?;
    Ok((config, gate))
}

/// Keep this gate with the connection created from its paired configuration.
pub struct PeerGate {
    alpn: Vec<u8>,
    pin: PeerPin,
}

impl PeerGate {
    /// Check the negotiated profile and the latest authorized peer record
    /// before every application read/write. Obtain `current_pin` from trusted
    /// policy. Close on refusal or fatal alert.
    pub fn accept(&self, state: &CommonState, current_pin: PeerPin) -> Result<(), Refusal> {
        check_negotiated(state, &self.alpn)?;
        if self.pin != current_pin {
            return Err(Refusal::Peer);
        }
        let leaf = state
            .peer_certificates()
            .and_then(|chain| chain.first())
            .ok_or(Refusal::Peer)?;
        current_pin.verify(leaf).map_err(|_| Refusal::Peer)
    }
}

#[derive(Debug)]
struct ServerPeer {
    chain: Arc<WebPkiServerVerifier>,
    name: ServerName<'static>,
    pin: PeerPin,
}

impl ServerCertVerifier for ServerPeer {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if *name != self.name {
            return Err(CertificateError::NotValidForName.into());
        }
        let verified = self
            .chain
            .verify_server_cert(leaf, intermediates, name, ocsp, now)?;
        self.pin.verify(leaf)?;
        Ok(verified)
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        tls12_refused()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        leaf: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.chain.verify_tls13_signature(message, leaf, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.chain.supported_verify_schemes()
    }
}

#[derive(Debug)]
struct ClientPeer {
    chain: Arc<dyn ClientCertVerifier>,
    pin: PeerPin,
}

impl ClientCertVerifier for ClientPeer {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        self.chain.root_hint_subjects()
    }

    fn verify_client_cert(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        let verified = self.chain.verify_client_cert(leaf, intermediates, now)?;
        self.pin.verify(leaf)?;
        Ok(verified)
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        tls12_refused()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        leaf: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.chain.verify_tls13_signature(message, leaf, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.chain.supported_verify_schemes()
    }
}
