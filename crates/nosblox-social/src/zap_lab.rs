//! The regtest lab's parts of the LNURL client
//! (docs/design/verification-and-tips.md 3.15, ADR 0013).
//!
//! Compiled only with the cargo feature `zap-lab`, which is off by default.
//! A lab build is for testing tips against the Lightning nodes of
//! `lab/lightning` on this PC, with regtest coins that have no value. It
//! replaces the production client; it never adds to it:
//!
//! - the only name it resolves is `LAB_HOST`, and only to `127.0.0.1`;
//! - the only address it dials is `127.0.0.1`, on `LAB_HTTPS_PORT` (443 on
//!   Windows; 8443 elsewhere, see there);
//! - the only trust anchor is the lab's own CA, read from one file;
//! - the only invoice network it accepts is regtest.
//!
//! So a lab build cannot contact a real provider or show a real invoice, and
//! a normal build cannot reach the lab. Everything else is the production
//! code: URL and host policy, TLS 1.3, the deadline, the caps, the invoice
//! and receipt checks.

use crate::zap_http::ZapResolver;
use crate::{ErrorCode, Result, SocialError};
use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use std::future::Future;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::pin::Pin;

/// The lab provider's name. `.test` is reserved (RFC 2606) and never
/// resolves on the internet.
pub const LAB_HOST: &str = "pay.nosblox-lab.test";
/// Names the lab folder (made by `lab/lightning/setup.ps1`). Read only by a
/// lab build.
pub const LAB_DIR_VAR: &str = "NOSBLOX_ZAP_LAB_DIR";
/// The lab CA certificate in that folder, DER.
pub const LAB_CA_FILE: &str = "ca.der";
/// A certificate is a few hundred bytes; anything larger is not read.
const MAX_CA_BYTES: u64 = 16 * 1024;

const LAB_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// The lab provider's HTTPS port. 443 on Windows, like every provider. macOS
/// lets a program that is not root listen below port 1024 only on the
/// wildcard address, and the lab must listen on loopback alone, so elsewhere
/// the lab uses 8443. The URL, the Host header and TLS name stay
/// `LAB_HOST` with no port; only the port dialled on `127.0.0.1` differs.
pub const LAB_HTTPS_PORT: u16 = if cfg!(windows) { 443 } else { 8443 };

/// Resolves `LAB_HOST` to this PC and nothing else. It never asks DNS.
pub struct LabResolver;

impl ZapResolver for LabResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
    ) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<IpAddr>>> + Send + 'a>> {
        Box::pin(async move {
            if host == LAB_HOST {
                Ok(vec![LAB_ADDRESS])
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "not the lab provider",
                ))
            }
        })
    }
}

/// The lab's address rule: exactly the one loopback address. A public
/// address is refused here, as loopback is refused in production.
pub fn lab_addresses(addresses: &[IpAddr]) -> Result<()> {
    if addresses == [LAB_ADDRESS] {
        Ok(())
    } else {
        Err(SocialError::new(
            ErrorCode::ZapHostRefused,
            "nosblox will not contact that Lightning provider address.",
        ))
    }
}

/// The lab CA from `<dir>/ca.der` as the only root. Any failure gives an
/// empty store, which fails every TLS handshake: the lab build then reaches
/// nothing at all. It never falls back to the bundled web roots.
pub fn roots_from_dir(dir: &Path) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    let Ok(file) = std::fs::File::open(dir.join(LAB_CA_FILE)) else {
        return roots;
    };
    let mut der = Vec::new();
    if file.take(MAX_CA_BYTES + 1).read_to_end(&mut der).is_err() || der.len() as u64 > MAX_CA_BYTES
    {
        return roots;
    }
    if roots.add(CertificateDer::from(der)).is_err() {
        return RootCertStore::empty();
    }
    roots
}

/// The roots of this lab build: `roots_from_dir` of the folder `LAB_DIR_VAR`
/// names, or an empty store when the variable is unset or not absolute.
pub fn roots() -> RootCertStore {
    match std::env::var_os(LAB_DIR_VAR) {
        Some(dir) if Path::new(&dir).is_absolute() => roots_from_dir(Path::new(&dir)),
        _ => RootCertStore::empty(),
    }
}
