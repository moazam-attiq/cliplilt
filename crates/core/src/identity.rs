//! Who this computer is: its ID, name, private key and certificate.

use std::error::Error;
use std::sync::Arc;

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

use crate::{ClipSync, Devices};

pub(crate) const MAX_NAME: usize = 64;

pub struct Identity {
    secret_pem: String,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) cert: CertificateDer<'static>,
    pub(crate) key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    /// Makes a new key and certificate. `id` comes from `Devices::own_id`.
    pub fn generate(id: &str, name: &str) -> Result<Self, Box<dyn Error>> {
        let key = KeyPair::generate()?; // P-256
        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "ClipLilt Computer");
        let cert = params.self_signed(&key)?;
        Self::from_secret_pem(&(key.serialize_pem() + &cert.pem()), id, name)
    }

    /// The private key and certificate. Store it only in the system's keychain.
    pub fn secret_pem(&self) -> &str {
        &self.secret_pem
    }

    pub fn from_secret_pem(pem: &str, id: &str, name: &str) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            secret_pem: pem.into(),
            id: id.into(),
            name: name.chars().take(MAX_NAME).collect(),
            cert: CertificateDer::from_pem_slice(pem.as_bytes())?,
            key: PrivatePkcs8KeyDer::from_pem_slice(pem.as_bytes())?,
        })
    }
}

/// SHA-256 of a certificate. Computers trust each other by this value alone.
pub(crate) fn fingerprint(cert: &[u8]) -> String {
    crate::to_hex(&Sha256::digest(cert))
}

/// This computer, able to pair with others and connect to them.
#[derive(Clone)]
pub struct Computer {
    pub(crate) identity: Arc<Identity>,
    pub(crate) devices: Arc<Devices>,
    pub(crate) sync: ClipSync,
}

impl Computer {
    pub fn new(identity: Identity, devices: Arc<Devices>, sync: ClipSync) -> Self {
        Self {
            identity: identity.into(),
            devices,
            sync,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_identity_is_the_same_and_fits_windows_credential_manager() {
        let made = Identity::generate("id", "PC").unwrap();
        let loaded = Identity::from_secret_pem(made.secret_pem(), "id", "PC").unwrap();
        assert_eq!(fingerprint(&loaded.cert), fingerprint(&made.cert));
        assert_eq!(loaded.key, made.key);
        assert!(Identity::from_secret_pem("nonsense", "id", "PC").is_err());
        // Credential Manager holds 2,560 bytes and stores text as UTF-16.
        assert!(made.secret_pem().encode_utf16().count() * 2 <= 2560);
    }
}
