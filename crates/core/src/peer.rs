//! Connections between paired computers: TLS 1.3 where both sides show a
//! certificate, accepted only if its fingerprint was saved while pairing.

use std::fmt;
use std::io;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::version::TLS13;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig,
    SignatureScheme,
};
use serde_json::json;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::identity::fingerprint;
use crate::wire::{PROTOCOL, Result, Wire, check_protocol, text};
use crate::{Computer, Devices, Peer};

const HELLO_LIMIT: Duration = Duration::from_secs(10);

impl Computer {
    /// Answers paired computers until dropped. Everyone else is refused.
    pub fn serve_peers(
        &self,
        listener: TcpListener,
    ) -> io::Result<impl Future<Output = io::Result<()>> + Send + use<>> {
        listener.set_nonblocking(true)?;
        let acceptor = TlsAcceptor::from(Arc::new(self.server_config().map_err(io::Error::other)?));
        let computer = self.clone();
        Ok(async move {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let (computer, acceptor) = (computer.clone(), acceptor.clone());
                tokio::spawn(timeout(HELLO_LIMIT, async move {
                    let Ok(stream) = acceptor.accept(stream).await else {
                        return;
                    };
                    let cert = stream.get_ref().1.peer_certificates().map(<[_]>::to_vec);
                    if let Ok(mut wire) = Wire::accept(stream).await {
                        let _ = computer.hello(&mut wire, cert).await;
                    }
                }));
            }
        })
    }

    /// Connects to a paired computer and checks who answered.
    pub async fn connect(&self, address: &str) -> Result<Peer> {
        let connecting = async {
            let stream = TcpStream::connect(address)
                .await
                .map_err(|_| "Could not reach the other computer")?;
            let config = self.client_config().map_err(|e| e.to_string())?;
            // Required by TLS but not checked, since only the fingerprint counts.
            let name = ServerName::try_from("cliplilt.local").expect("a valid name");
            let stream = TlsConnector::from(Arc::new(config))
                .connect(name, stream)
                .await
                .map_err(|_| "The other computer is not paired with this one")?;
            let cert = stream.get_ref().1.peer_certificates().map(<[_]>::to_vec);
            let mut wire = Wire::connect("/peer", stream).await?;
            self.hello(&mut wire, cert).await
        };
        timeout(HELLO_LIMIT, connecting)
            .await
            .unwrap_or_else(|_| Err("The other computer did not answer in time".into()))
    }

    /// Both sides introduce themselves. The name in `hello` must fit the certificate.
    async fn hello<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        wire: &mut Wire<S>,
        cert: Option<Vec<CertificateDer<'static>>>,
    ) -> Result<Peer> {
        let result = async {
            wire.send(json!({
                "type": "hello",
                "protocol": PROTOCOL,
                "device_id": self.identity.id,
                "name": self.identity.name,
            }))
            .await?;
            let hello = wire.receive("hello").await?;
            check_protocol(&hello)?;
            let cert = cert.as_deref().and_then(<[_]>::first);
            let peer = cert.and_then(|c| known(&self.devices, c));
            match peer {
                Some(peer) if text(&hello, "device_id")? == peer.id => Ok(peer),
                _ => Err("The other computer is not paired with this one".to_string()),
            }
        }
        .await;
        match &result {
            Ok(_) => wire.close().await,
            Err(e) => wire.refuse(e).await,
        }
        result
    }

    /// Sessions are never resumed, because resuming would skip the fingerprint check
    /// and let an unpaired computer back in.
    fn server_config(&self) -> std::result::Result<ServerConfig, Error> {
        let pinned = Pinned::new(&self.devices);
        let mut config = ServerConfig::builder_with_provider(pinned.provider.clone())
            .with_protocol_versions(&[&TLS13])?
            .with_client_cert_verifier(Arc::new(pinned))
            .with_single_cert(
                vec![self.identity.cert.clone()],
                self.identity.key.clone_key().into(),
            )?;
        config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        config.send_tls13_tickets = 0;
        Ok(config)
    }

    fn client_config(&self) -> std::result::Result<ClientConfig, Error> {
        let pinned = Pinned::new(&self.devices);
        let mut config = ClientConfig::builder_with_provider(pinned.provider.clone())
            .with_protocol_versions(&[&TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pinned))
            .with_client_auth_cert(
                vec![self.identity.cert.clone()],
                self.identity.key.clone_key().into(),
            )?;
        config.resumption = rustls::client::Resumption::disabled();
        Ok(config)
    }
}

fn known(devices: &Devices, cert: &CertificateDer) -> Option<Peer> {
    devices.computer_with(&fingerprint(cert)).ok().flatten()
}

/// Accepts exactly the certificates saved while pairing. The signature checks
/// matter just as much: they prove the other side has the private key.
struct Pinned {
    devices: Arc<Devices>,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    fn new(devices: &Arc<Devices>) -> Self {
        Self {
            devices: devices.clone(),
            provider: Arc::new(aws_lc_rs::default_provider()),
        }
    }

    fn check(&self, cert: &CertificateDer) -> std::result::Result<(), Error> {
        known(&self.devices, cert)
            .map(|_| ())
            .ok_or(CertificateError::ApplicationVerificationFailure.into())
    }

    fn signature(
        &self,
        message: &[u8],
        cert: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, signed, algorithms)
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl fmt::Debug for Pinned {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Pinned")
    }
}

fn no_tls12() -> std::result::Result<HandshakeSignatureValid, Error> {
    Err(Error::General("TLS 1.2 is not used".into()))
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        cert: &CertificateDer,
        _: &[CertificateDer],
        _: UnixTime,
    ) -> std::result::Result<ClientCertVerified, Error> {
        self.check(cert).map(|_| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        no_tls12()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        self.check(cert).map(|_| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        no_tls12()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;
    use rustls::sign::{CertifiedKey, SingleCertAndKey};

    fn computer(name: &str) -> Computer {
        let devices = Devices::open(":memory:".as_ref()).unwrap();
        let identity = Identity::generate(&devices.own_id().unwrap(), name).unwrap();
        Computer::new(identity, Arc::new(devices))
    }

    fn trust(computer: &Computer, other: &Computer) {
        let peer = Peer {
            id: other.identity.id.clone(),
            name: other.identity.name.clone(),
        };
        let cert = fingerprint(&other.identity.cert);
        computer.devices.add_computer(&peer, &cert).unwrap();
    }

    fn listen() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        (listener, address)
    }

    /// `owner`'s real certificate with a private key that isn't theirs.
    fn stolen_cert(owner: &Computer, thief: &Computer) -> Arc<SingleCertAndKey> {
        let key = thief.identity.key.clone_key().into();
        let key = aws_lc_rs::sign::any_supported_type(&key).unwrap();
        let cert = vec![owner.identity.cert.clone()];
        Arc::new(CertifiedKey::new(cert, key).into())
    }

    /// Whether a TLS client with this config gets an answer from the server.
    async fn answered(config: ClientConfig, address: &str) -> bool {
        let stream = TcpStream::connect(address).await.unwrap();
        let name = ServerName::try_from("cliplilt.local").unwrap();
        match TlsConnector::from(Arc::new(config))
            .connect(name, stream)
            .await
        {
            Ok(stream) => Wire::connect("/peer", stream).await.is_ok(),
            Err(_) => false,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copied_certificate_without_its_key_is_refused() {
        let (mac, pc, thief) = (computer("Mac"), computer("PC"), computer("Thief"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        trust(&thief, &mac);

        // As a client: the same connection works with the PC's own key.
        let (listener, address) = listen();
        tokio::spawn(mac.serve_peers(listener).unwrap());
        assert!(answered(pc.client_config().unwrap(), &address).await);
        let mut config = thief.client_config().unwrap();
        config.client_auth_cert_resolver = stolen_cert(&pc, &thief);
        assert!(!answered(config, &address).await);

        // As a server pretending to be the Mac.
        let mut config = thief.server_config().unwrap();
        config.cert_resolver = stolen_cert(&mac, &thief);
        let (listener, address) = listen();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = TlsAcceptor::from(Arc::new(config)).accept(stream).await;
        });
        let error = pc.connect(&address).await.unwrap_err();
        assert_eq!(error, "The other computer is not paired with this one");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn hello_must_fit_the_certificate_and_version() {
        let (mac, pc) = (computer("Mac"), computer("PC"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        let (listener, address) = listen();
        tokio::spawn(mac.serve_peers(listener).unwrap());

        for (protocol, id, expected) in [
            (2, pc.identity.id.as_str(), "different ClipLilt versions"),
            (1, "someone-else", "not paired"),
        ] {
            let stream = TcpStream::connect(&address).await.unwrap();
            let name = ServerName::try_from("cliplilt.local").unwrap();
            let config = Arc::new(pc.client_config().unwrap());
            let stream = TlsConnector::from(config)
                .connect(name, stream)
                .await
                .unwrap();
            let mut wire = Wire::connect("/peer", stream).await.unwrap();
            wire.receive("hello").await.unwrap();
            wire.send(json!({
                "type": "hello", "protocol": protocol, "device_id": id, "name": "PC",
            }))
            .await
            .unwrap();
            let error = wire.receive("anything").await.unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
