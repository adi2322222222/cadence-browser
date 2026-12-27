//! Notices certificates that an authority made in secret.
//!
//! Dozens of authorities can make a certificate for any website. If one of them is broken into
//! or forced, someone else can pretend to be your bank, and nothing looks wrong. So every certificate
//! has to be in public logs, where the owner of the website can see it. The logs give receipts, and
//! this crate checks them: without enough of them, a certificate doesn't count.
//!
//! This goes only for the authorities that everyone trusts. The ones that a company or a virus scanner
//! added to this computer make certificates that nobody else ever sees.

mod der;
mod logs;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::sync::{LazyLock, PoisonError, RwLock};

use rustls_pki_types::{CertificateDer, UnixTime};
use webpki::{ALL_VERIFICATION_ALGS, EndEntityCert, KeyUsage};
use webpki_roots::TLS_SERVER_ROOTS;

pub use logs::Logs;

/// The list of the logs that Chrome knows, unchanged. It came with the browser, and newer ones come
/// with the block lists. docs/LISTS.md says more.
static LOGS: LazyLock<RwLock<Logs>> = LazyLock::new(|| {
    RwLock::new(Logs::read(include_str!("../log_list.json")).expect("a test reads it"))
});

/// Uses another list of logs from now on, if it is newer and complete.
pub fn use_list(json: &str) -> bool {
    let Some(new) = Logs::read(json).filter(Logs::is_complete) else { return false };
    let mut logs = LOGS.write().unwrap_or_else(PoisonError::into_inner);
    let is_newer = new.is_newer_than(&logs);
    if is_newer {
        *logs = new;
    }
    is_newer
}

/// Why a certificate doesn't count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    TooFew {
        logs: usize,
        needed: usize,
    },
    /// Nobody knows which authority made it.
    NoIssuer,
    Unreadable,
}

impl fmt::Display for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::TooFew { logs, needed } => {
                write!(formatter, "the certificate is in {logs} public logs, and needs {needed}")
            }
            Self::NoIssuer => formatter.write_str("nobody knows who made the certificate"),
            Self::Unreadable => formatter.write_str("the certificate can't be read"),
        }
    }
}

impl std::error::Error for Secret {}

/// Checks a certificate that is fine otherwise. `others` are the ones that the website sent with it.
/// If `may_ask` is false, Windows doesn't look for missing ones in the internet.
pub fn check(
    certificate: &CertificateDer,
    others: &[CertificateDer],
    now: UnixTime,
    may_ask: bool,
) -> Result<(), Secret> {
    match issuer_key(certificate, others, now, may_ask)? {
        Some(key) => {
            let logs = LOGS.read().unwrap_or_else(PoisonError::into_inner);
            logs.check(certificate, &key, now.as_secs())
        }
        None => Ok(()),
    }
}

/// The key of the authority that signed the certificate, or nothing if only this computer trusts it.
fn issuer_key(
    certificate: &CertificateDer,
    others: &[CertificateDer],
    now: UnixTime,
    may_ask: bool,
) -> Result<Option<Vec<u8>>, Secret> {
    let certificate = EndEntityCert::try_from(certificate).map_err(|_| Secret::Unreadable)?;
    let path = certificate.verify_for_usage(
        ALL_VERIFICATION_ALGS,
        TLS_SERVER_ROOTS,
        others,
        now,
        KeyUsage::server_auth(),
        None,
        None,
    );
    if let Ok(path) = path {
        return Ok(Some(path.issuer_spki().to_vec()));
    }
    // Windows trusts more authorities, and finds certificates that the website forgot.
    #[cfg(windows)]
    return windows::issuer_key(&certificate.der(), others, may_ask);
    #[cfg(not(windows))]
    {
        let _ = may_ask;
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
