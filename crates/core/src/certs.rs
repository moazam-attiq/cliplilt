//! The root certificate the iPhone trusts, and the server certificates it signs.

use std::error::Error;
use std::sync::Arc;

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints,
};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

pub struct Root {
    secret_pem: String,
    key: KeyPair,
    cert: CertificateDer<'static>,
}

impl Root {
    pub fn generate() -> Result<Self, Box<dyn Error>> {
        let key = KeyPair::generate()?; // P-256
        let cert = root_params().self_signed(&key)?;
        Self::from_secret_pem(&(key.serialize_pem() + &cert.pem()))
    }

    /// The private key and certificate. Store it only in the system's keychain.
    pub fn secret_pem(&self) -> &str {
        &self.secret_pem
    }

    pub fn from_secret_pem(pem: &str) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            secret_pem: pem.into(),
            key: KeyPair::from_pem(pem)?,
            cert: CertificateDer::from_pem_slice(pem.as_bytes())?,
        })
    }

    pub(crate) fn der(&self) -> &[u8] {
        &self.cert
    }

    /// SHA-256 as spaced pairs, the way iOS shows it.
    pub fn fingerprint(&self) -> String {
        let pairs: Vec<_> = Sha256::digest(&self.cert)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        pairs.join(" ")
    }

    /// TLS settings with a new one-year certificate for `host`.
    pub(crate) fn server_config(&self, host: &str) -> Result<ServerConfig, Box<dyn Error>> {
        let (cert, key) = self.issue(host)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(
                vec![cert],
                PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
            )?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(config)
    }

    fn issue(&self, host: &str) -> Result<(CertificateDer<'static>, KeyPair), rcgen::Error> {
        let key = KeyPair::generate()?;
        let mut params = CertificateParams::new([host.to_string()])?;
        params
            .distinguished_name
            .push(DnType::CommonName, "ClipLilt Server");
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        set_validity(&mut params, 365);
        let issuer = Issuer::new(root_params(), &self.key);
        Ok((params.signed_by(&key, &issuer)?.der().clone(), key))
    }
}

/// Limited to `.local`, so a stolen key cannot impersonate other sites to the iPhone.
fn root_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "ClipLilt Root");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![GeneralSubtree::DnsName("local".into())],
        // A limit on names says nothing about addresses, so all of those are ruled out.
        excluded_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::V4([0; 4], [0; 4])),
            GeneralSubtree::IpAddress(CidrSubnet::V6([0; 16], [0; 16])),
        ],
    });
    set_validity(&mut params, 3650);
    params
}

/// Starts a day early, in case the iPhone's clock is a little behind.
fn set_validity(params: &mut CertificateParams, days: i64) {
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(days);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::RootCertStore;
    use rustls::client::WebPkiServerVerifier;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{ServerName, UnixTime};

    fn accepts(root: &Root, signed_for: &str, visited: &str) -> bool {
        let mut roots = RootCertStore::empty();
        roots.add(root.cert.clone()).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = WebPkiServerVerifier::builder_with_provider(roots.into(), provider)
            .build()
            .unwrap();
        let (cert, _) = root.issue(signed_for).unwrap();
        let name = ServerName::try_from(visited.to_string()).unwrap();
        verifier
            .verify_server_cert(&cert, &[], &name, &[], UnixTime::now())
            .is_ok()
    }

    #[test]
    fn root_vouches_only_for_local_names() {
        let root = Root::generate().unwrap();
        assert!(accepts(&root, "my-mac.local", "my-mac.local"));
        assert!(!accepts(&root, "my-mac.local", "other.local"));
        assert!(!accepts(&root, "example.com", "example.com"));
        assert!(!accepts(&root, "local.example.com", "local.example.com"));
        for address in ["1.1.1.1", "192.168.1.1", "::1", "2606:4700::1111"] {
            assert!(!accepts(&root, address, address), "{address}");
        }
    }

    #[test]
    fn saved_root_keeps_its_identity() {
        let root = Root::generate().unwrap();
        let loaded = Root::from_secret_pem(root.secret_pem()).unwrap();
        assert_eq!(loaded.fingerprint(), root.fingerprint());
        assert_eq!(root.fingerprint().len(), 32 * 3 - 1);
        // Windows Credential Manager holds 2,560 bytes of UTF-16.
        assert!(root.secret_pem().len() <= 1280);
        // A certificate signed after reloading still chains to the installed root.
        let mixed = Root {
            cert: root.cert.clone(),
            ..loaded
        };
        assert!(accepts(&mixed, "my-mac.local", "my-mac.local"));
        assert!(Root::from_secret_pem("nonsense").is_err());
    }

    /// Asks macOS itself, without changing any trust setting.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_accepts_the_chain() {
        let root = Root::generate().unwrap();
        let dir = std::env::temp_dir().join(format!("cliplilt-certs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("root.cer"), root.der()).unwrap();
        let verify = |signed_for: &str| {
            std::fs::write(dir.join("server.cer"), root.issue(signed_for).unwrap().0).unwrap();
            std::process::Command::new("/usr/bin/security")
                .args(["verify-cert", "-L", "-p", "ssl", "-n", signed_for])
                .args(["-c", "server.cer", "-r", "root.cer"])
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(verify("my-mac.local"));
        assert!(!verify("example.com"));
        assert!(!verify("1.1.1.1"));
        assert!(!verify("::1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
