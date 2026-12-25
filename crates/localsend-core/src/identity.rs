//! This device's persistent TLS identity (`identity.pem`).

use crate::crypto::cert::{fingerprint_from_cert_der, generate_self_signed};
use crate::http::server::TlsConfig;
use crate::storage::write_atomic;
use anyhow::Context;
use std::path::Path;

#[derive(Clone)]
pub struct Identity {
    cert_pem: String,
    key_pem: String,
    fingerprint: String,
}

impl std::fmt::Debug for Identity {
    /// Never prints the private key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl Identity {
    const FILE_NAME: &'static str = "identity.pem";

    /// Loads the stored identity, generating one on first start. RSA key
    /// generation is slow, so call this off the UI thread.
    pub fn load_or_generate(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(Self::FILE_NAME);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::from_pem(&text)
                .with_context(|| format!("invalid identity file {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let cert = generate_self_signed()?;
                let pem = format!("{}{}", cert.certificate_pem, cert.private_key_pem);
                write_atomic(&path, pem.as_bytes())
                    .with_context(|| format!("cannot save {}", path.display()))?;
                Self::from_pem(&pem)
            }
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    fn from_pem(text: &str) -> anyhow::Result<Self> {
        let blocks = pem::parse_many(text)?;
        let cert = blocks
            .iter()
            .find(|b| b.tag() == "CERTIFICATE")
            .context("missing CERTIFICATE block")?;
        let key = blocks
            .iter()
            .find(|b| b.tag().ends_with("PRIVATE KEY"))
            .context("missing PRIVATE KEY block")?;
        let key_pem = pem::encode(key);
        rcgen::KeyPair::from_pem(&key_pem).context("unusable private key")?;
        Ok(Self {
            cert_pem: pem::encode(cert),
            key_pem,
            fingerprint: fingerprint_from_cert_der(cert.contents()),
        })
    }

    /// Uppercase hex SHA-256 of the certificate: the device's protocol identity.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn tls_config(&self) -> TlsConfig {
        TlsConfig {
            cert: self.cert_pem.clone(),
            private_key: self.key_pem.clone(),
        }
    }
}
