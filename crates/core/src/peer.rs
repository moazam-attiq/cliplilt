//! Connections between paired computers: TLS 1.3 where both sides show a
//! certificate, accepted only if its fingerprint was saved while pairing.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use futures_util::{SinkExt, StreamExt, stream};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::version::TLS13;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig,
    SignatureScheme,
};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tokio_tungstenite::tungstenite::Message;

use crate::identity::fingerprint;
use crate::nearby::{hosts, networks};
use crate::sync::{Link, LocalClip};
use crate::wire::{
    CLIP, PROTOCOL, Result, Wire, address_of, check_protocol, counter, decode, ping, pinged, text,
};
use crate::{Computer, Devices, MAX_BYTES, Peer};

const HELLO_LIMIT: Duration = Duration::from_secs(10);

/// Computers on the same network answer much faster. An old address may never answer.
const CONNECT_LIMIT: Duration = Duration::from_secs(2);

/// Each side pings this often, and hangs up after hearing nothing for `SILENCE`.
/// That is how a computer that fell asleep or changed networks is noticed. Tests
/// cannot wait that long.
const BEAT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 3_000 });
const SILENCE: Duration = Duration::from_millis(if cfg!(test) { 1_000 } else { 10_000 });
const RETRY: Duration = Duration::from_secs(3);

/// Trying every nearby address is the last resort, so it slows down after a while
/// on the same network.
const SEARCH_OFTEN: Duration = Duration::from_secs(20);
const SEARCH_RARELY: Duration = Duration::from_secs(2 * 60);
const SETTLED: Duration = Duration::from_secs(5 * 60);
/// Few enough to leave room under the 256 files a Mac app may have open.
const SEARCH_AT_ONCE: usize = 64;
const SEARCH_LIMIT: Duration = Duration::from_millis(800);

impl Computer {
    /// Accepts paired computers until dropped, and syncs with them. Everyone else
    /// is refused.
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
                tokio::spawn(async move {
                    let opening = async {
                        let ip = address_of(&stream)?;
                        let stream = acceptor.accept(stream).await.map_err(|e| e.to_string())?;
                        let cert = certificate(stream.get_ref().1.peer_certificates())?;
                        let wire = Wire::accept(stream, CLIP).await?;
                        Session::start(computer, wire, cert, ip).await
                    };
                    if let Ok(Ok(session)) = timeout(HELLO_LIMIT, opening).await {
                        session.run().await;
                    }
                });
            }
        })
    }

    /// Connects to a paired computer, checks who answered and starts syncing.
    pub async fn connect(&self, address: &str) -> Result<Peer> {
        let session = self.dial(address).await?;
        let peer = session.peer.clone();
        tokio::spawn(session.run());
        Ok(peer)
    }

    async fn dial(&self, address: &str) -> Result<Session<TlsStream<TcpStream>>> {
        let connecting = async {
            let stream = timeout(CONNECT_LIMIT, TcpStream::connect(address))
                .await
                .ok()
                .and_then(io::Result::ok)
                .ok_or("Could not reach the other computer")?;
            let ip = address_of(&stream)?;
            let config = self.client_config().map_err(|e| e.to_string())?;
            // Required by TLS but not checked, since only the fingerprint counts.
            let name = ServerName::try_from("cliplilt.local").expect("a valid name");
            let stream = TlsConnector::from(Arc::new(config))
                .connect(name, stream)
                .await
                .map_err(|_| "The other computer is not paired with this one")?;
            let cert = certificate(stream.get_ref().1.peer_certificates())?;
            let wire = Wire::connect("/peer", stream, CLIP).await?;
            Session::start(self.clone(), wire, cert, ip).await
        };
        timeout(HELLO_LIMIT, connecting)
            .await
            .unwrap_or_else(|_| Err("The other computer did not answer in time".into()))
    }

    /// Connects to every paired computer, and again whenever a connection is lost.
    /// `find` turns a device ID into `ip:port`. If neither that address nor the last
    /// known one works, nearby addresses are tried on `port`. Never returns.
    pub async fn stay_connected(&self, port: u16, find: impl Fn(&str) -> Option<String>) {
        self.keep_connecting(port, find, || hosts(&networks()))
            .await;
    }

    async fn keep_connecting(
        &self,
        port: u16,
        find: impl Fn(&str) -> Option<String>,
        nearby: impl Fn() -> Vec<Ipv4Addr>,
    ) {
        let mut changes = self.devices.changes();
        let mut network = nearby();
        let mut arrived = Instant::now();
        let mut searched: Option<Instant> = None;
        loop {
            let now = nearby();
            if now != network {
                (network, arrived, searched) = (now, Instant::now(), None);
            }
            join_all(self.missing().into_iter().map(|peer| {
                let last_known = || {
                    let ip: IpAddr = self.devices.address(&peer.id).ok()??.parse().ok()?;
                    Some(SocketAddr::new(ip, port).to_string())
                };
                let mut addresses = vec![find(&peer.id), last_known()];
                addresses.dedup();
                async move {
                    for address in addresses.into_iter().flatten() {
                        // An address can move to another paired computer.
                        if let Ok(session) = self.dial(&address).await
                            && session.peer.id == peer.id
                        {
                            tokio::spawn(session.run());
                            return;
                        }
                    }
                }
            }))
            .await;

            let wait = if arrived.elapsed() < SETTLED {
                SEARCH_OFTEN
            } else {
                SEARCH_RARELY
            };
            // Not worth it for a computer that is switched off here.
            let wanted = self.missing().iter().any(|p| self.devices.enabled(&p.id));
            if wanted && searched.is_none_or(|at| at.elapsed() >= wait) {
                searched = Some(Instant::now());
                self.search(network.clone(), port).await;
            }
            // A new or switched device should not have to wait.
            let _ = timeout(RETRY, changes.changed()).await;
        }
    }

    fn missing(&self) -> Vec<Peer> {
        let mut paired = self.devices.computers().unwrap_or_default();
        paired.retain(|p| !self.sync.connected(&p.id));
        paired
    }

    /// Connects to every missing computer that answers at one of these addresses.
    /// Others learn nothing, because they fail the check before our certificate is sent.
    async fn search(&self, hosts: Vec<Ipv4Addr>, port: u16) {
        let missing = &self.missing();
        let open: Vec<_> = stream::iter(hosts)
            .map(|host| async move {
                let address = SocketAddr::from((host, port));
                let answer = timeout(SEARCH_LIMIT, TcpStream::connect(address)).await;
                matches!(answer, Ok(Ok(_))).then(|| address.to_string())
            })
            .buffer_unordered(SEARCH_AT_ONCE)
            .filter_map(|address| async { address })
            .collect()
            .await;
        join_all(open.iter().map(|address| async move {
            if let Ok(session) = self.dial(address).await
                && missing.contains(&session.peer)
            {
                tokio::spawn(session.run());
            }
        }))
        .await;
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

fn certificate(chain: Option<&[CertificateDer<'static>]>) -> Result<CertificateDer<'static>> {
    let cert = chain.and_then(<[_]>::first).cloned();
    cert.ok_or_else(|| "The other computer is not paired with this one".into())
}

/// A connection to a paired computer that has introduced itself.
struct Session<S> {
    computer: Computer,
    wire: Wire<S>,
    cert: CertificateDer<'static>,
    peer: Peer,
    local: watch::Receiver<Option<Arc<LocalClip>>>,
    changes: watch::Receiver<()>,
    /// This computer's switch for the other one, as told in `hello`.
    on_here: bool,
    /// The other one's switch for this computer.
    on_there: bool,
    _link: Link,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Session<S> {
    /// Both sides introduce themselves. The ID in `hello` must fit the certificate.
    async fn start(
        computer: Computer,
        mut wire: Wire<S>,
        cert: CertificateDer<'static>,
        ip: IpAddr,
    ) -> Result<Self> {
        // Before reading the counter, so no copy falls in between.
        let local = computer.sync.local();
        let changes = computer.devices.changes();
        let on_here =
            known(&computer.devices, &cert).is_some_and(|peer| computer.devices.enabled(&peer.id));
        let hello = async {
            wire.send(json!({
                "type": "hello",
                "protocol": PROTOCOL,
                "device_id": computer.identity.id,
                "name": computer.identity.name,
                "counter": computer.sync.counter(),
                "on": on_here,
            }))
            .await?;
            let hello = wire.receive("hello").await?;
            check_protocol(&hello)?;
            match known(&computer.devices, &cert) {
                Some(peer) if text(&hello, "device_id")? == peer.id => {
                    computer.sync.catch_up(counter(&hello)?);
                    // Version 0.1.0 has no switches.
                    Ok((peer, hello["on"] != false))
                }
                _ => Err("The other computer is not paired with this one".to_string()),
            }
        }
        .await;
        match hello {
            Ok((peer, on_there)) => {
                // Only a fallback for discovery, so it may fail.
                let _ = computer.devices.set_address(&peer.id, ip);
                Ok(Self {
                    _link: computer.sync.link(&peer.id, on_there),
                    computer,
                    wire,
                    cert,
                    peer,
                    local,
                    changes,
                    on_here,
                    on_there,
                })
            }
            Err(e) => {
                wire.refuse(&e).await;
                Err(e)
            }
        }
    }

    /// Passes clips both ways until the connection or the pairing ends. A changed
    /// switch ends it too. The next `hello` then tells the other side, and brings
    /// both counters up to date.
    async fn run(self) {
        let Self {
            computer,
            wire,
            cert,
            peer,
            mut local,
            mut changes,
            on_here,
            on_there,
            _link,
        } = self;
        // Checked for every message too, in case a change was missed.
        let valid = || {
            known(&computer.devices, &cert).is_some_and(|p| p.id == peer.id)
                && computer.devices.enabled(&peer.id) == on_here
        };
        let syncing = on_here && on_there;
        let mut counters = computer.sync.counters();
        let (mut sink, mut stream) = wire.split();

        let sending = async {
            let mut beat = tokio::time::interval(BEAT);
            loop {
                let message = tokio::select! {
                    changed = local.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        let clip = local.borrow_and_update().clone();
                        let Some(clip) = clip.filter(|_| syncing) else {
                            continue;
                        };
                        let clip = json!({
                            "type": "clip", "counter": clip.counter, "text": clip.text,
                        });
                        Message::text(clip.to_string())
                    }
                    // Someone else's copy counts too, or the next one made on the
                    // other side would look old to computers that did get it.
                    _ = counters.changed(), if syncing => ping(*counters.borrow_and_update()),
                    _ = beat.tick() => ping(if syncing { *counters.borrow() } else { 0 }),
                };
                if !valid() || sink.send(message).await.is_err() {
                    return;
                }
            }
        };
        let receiving = async {
            while let Ok(Some(Ok(message))) = timeout(SILENCE, stream.next()).await {
                let counter = pinged(&message).filter(|_| syncing);
                let clip = match decode(message) {
                    Ok(None) => {
                        if let Some(counter) = counter {
                            let sync = computer.sync.clone();
                            let _ =
                                tokio::task::spawn_blocking(move || sync.catch_up(counter)).await;
                        }
                        continue;
                    }
                    Ok(Some(message)) => clip(&message),
                    Err(_) => return,
                };
                let Some((counter, text)) = clip else {
                    return;
                };
                if !valid() {
                    return;
                }
                if !on_here {
                    continue;
                }
                let (sync, peer) = (computer.sync.clone(), peer.clone());
                // Clipboard calls can block on another app.
                let _ =
                    tokio::task::spawn_blocking(move || sync.receive(&peer, counter, text)).await;
            }
        };
        let changing = async { while changes.changed().await.is_ok() && valid() {} };
        tokio::select! {
            _ = sending => {}
            _ = receiving => {}
            _ = changing => {}
        }
    }
}

fn clip(message: &Value) -> Option<(u64, String)> {
    let text = text(message, "text").ok()?;
    let valid = message["type"] == "clip" && !text.is_empty() && text.len() <= MAX_BYTES;
    valid.then_some((counter(message).ok()?, text.into()))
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
    use crate::sync::tests::TestClipboard;
    use crate::wire::SMALL;
    use crate::{ClipSync, History, Identity};
    use rustls::sign::{CertifiedKey, SingleCertAndKey};
    use std::sync::Mutex;

    fn computer(name: &str) -> Computer {
        let devices = Arc::new(Devices::open(":memory:".as_ref()).unwrap());
        let history = Arc::new(History::open(":memory:".as_ref()).unwrap());
        let sync = ClipSync::new(
            name,
            Arc::new(TestClipboard::default()),
            devices.clone(),
            history,
        )
        .unwrap();
        let identity = Identity::generate(&devices.own_id().unwrap(), name).unwrap();
        Computer::new(identity, devices, sync)
    }

    async fn eventually(check: impl Fn() -> bool) -> bool {
        for _ in 0..300 {
            if check() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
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
            Ok(stream) => Wire::connect("/peer", stream, SMALL).await.is_ok(),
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
            (1, pc.identity.id.as_str(), "different ClipLilt versions"),
            (PROTOCOL, "someone-else", "not paired"),
        ] {
            let stream = TcpStream::connect(&address).await.unwrap();
            let name = ServerName::try_from("cliplilt.local").unwrap();
            let config = Arc::new(pc.client_config().unwrap());
            let stream = TlsConnector::from(config)
                .connect(name, stream)
                .await
                .unwrap();
            let mut wire = Wire::connect("/peer", stream, SMALL).await.unwrap();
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
    #[tokio::test(flavor = "multi_thread")]
    async fn removing_a_computer_ends_its_connection() {
        let (mac, pc) = (computer("Mac"), computer("PC"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        let (listener, address) = listen();
        tokio::spawn(mac.serve_peers(listener).unwrap());
        pc.connect(&address).await.unwrap();
        assert!(eventually(|| mac.sync.connected(&pc.identity.id)).await);
        // It lasts longer than the silence limit, because both sides keep pinging.
        tokio::time::sleep(SILENCE + BEAT).await;
        assert!(mac.sync.connected(&pc.identity.id) && pc.sync.connected(&mac.identity.id));

        mac.devices.remove(&pc.identity.id).unwrap();
        assert!(eventually(|| !mac.sync.connected(&pc.identity.id)).await);
        assert!(eventually(|| !pc.sync.connected(&mac.identity.id)).await);
        assert!(pc.connect(&address).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_computer_that_goes_silent_is_dropped() {
        let (mac, pc) = (computer("Mac"), computer("PC"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        let (listener, address) = listen();
        tokio::spawn(mac.serve_peers(listener).unwrap());
        // Connected, but never running: like a computer that fell asleep.
        let asleep = pc.dial(&address).await.unwrap();
        assert!(eventually(|| mac.sync.connected(&pc.identity.id)).await);
        assert!(eventually(|| !mac.sync.connected(&pc.identity.id)).await);
        drop(asleep);
    }

    /// Discovery is blocked and the saved address is old, as after moving both
    /// computers to another Wi-Fi.
    #[tokio::test(flavor = "multi_thread")]
    async fn finds_a_computer_on_a_new_network_without_discovery() {
        let (mac, pc) = (computer("Mac"), computer("PC"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        let (pc_id, mac_id) = (pc.identity.id.clone(), mac.identity.id.clone());
        // Nobody answers at this address, which is reserved for examples.
        let old = "192.0.2.1".parse().unwrap();
        mac.devices.set_address(&pc_id, old).unwrap();
        let (listener, address) = listen();
        let port = address.parse::<SocketAddr>().unwrap().port();
        tokio::spawn(pc.serve_peers(listener).unwrap());

        let network = Arc::new(Mutex::new(vec![]));
        let (dialer, nearby) = (mac.clone(), network.clone());
        tokio::spawn(async move {
            let nearby = || nearby.lock().unwrap().clone();
            dialer.keep_connecting(port, |_| None, nearby).await;
        });
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!mac.sync.connected(&pc_id));

        *network.lock().unwrap() = vec![Ipv4Addr::LOCALHOST];
        let start = Instant::now();
        while !(mac.sync.connected(&pc_id) && pc.sync.connected(&mac_id)) {
            assert!(start.elapsed() < Duration::from_secs(12));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let saved = mac.devices.address(&pc_id).unwrap();
        assert_eq!(saved.as_deref(), Some("127.0.0.1"), "kept for next time");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn searching_connects_only_to_missing_paired_computers() {
        let (mac, pc, stranger) = (computer("Mac"), computer("PC"), computer("Stranger"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        // The stranger trusts the Mac, but not the other way round.
        trust(&stranger, &mac);
        for (other, found) in [(&stranger, false), (&pc, true), (&pc, true)] {
            let (listener, address) = listen();
            let port = address.parse::<SocketAddr>().unwrap().port();
            tokio::spawn(other.serve_peers(listener).unwrap());
            mac.search(vec![Ipv4Addr::LOCALHOST], port).await;
            assert_eq!(mac.sync.connected(&other.identity.id), found);
            assert_eq!(mac.devices.address(&stranger.identity.id).unwrap(), None);
            assert!(!stranger.sync.connected(&mac.identity.id));
        }
    }

    /// Like version 0.1.0, which has no switches and keeps sending.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_version_cannot_ignore_the_switch() {
        let (mac, pc) = (computer("Mac"), computer("PC"));
        trust(&mac, &pc);
        trust(&pc, &mac);
        let (listener, address) = listen();
        tokio::spawn(mac.serve_peers(listener).unwrap());
        for (on, counter, arrives) in [(true, 1, true), (false, 2, false), (true, 3, true)] {
            mac.devices.set_enabled(&pc.identity.id, on).unwrap();
            let stream = TcpStream::connect(&address).await.unwrap();
            let name = ServerName::try_from("cliplilt.local").unwrap();
            let config = Arc::new(pc.client_config().unwrap());
            let connecting = TlsConnector::from(config).connect(name, stream);
            let mut wire = Wire::connect("/peer", connecting.await.unwrap(), SMALL)
                .await
                .unwrap();
            assert_eq!(wire.receive("hello").await.unwrap()["on"], on);
            wire.send(json!({
                "type": "hello", "protocol": 2, "device_id": pc.identity.id,
                "name": "PC", "counter": 0,
            }))
            .await
            .unwrap();
            let text = format!("clip {counter}");
            wire.send(json!({"type": "clip", "counter": counter, "text": text}))
                .await
                .unwrap();
            let arrived = || mac.sync.read().unwrap().as_deref() == Some(&text);
            assert_eq!(eventually(arrived).await, arrives, "{text}");
            assert!(!mac.sync.off_there(&pc.identity.id));
        }
    }
}
