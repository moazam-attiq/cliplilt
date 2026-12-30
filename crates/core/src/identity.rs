//! Who this computer is: its ID, name, private key and certificate.

use std::sync::Arc;

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

use crate::Devices;

pub(crate) const MAX_NAME: usize = 64;

pub struct Identity {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) cert: CertificateDer<'static>,
    pub(crate) key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    pub fn generate(name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let key = KeyPair::generate()?; // P-256
        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "ClipLilt Computer");
        Ok(Self {
            id: crate::random_secret()?,
            name: name.chars().take(MAX_NAME).collect(),
            cert: params.self_signed(&key)?.der().clone(),
            key: key.serialize_der().into(),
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
}

impl Computer {
    pub fn new(identity: Identity, devices: Arc<Devices>) -> Self {
        Self {
            identity: identity.into(),
            devices,
        }
    }
}
