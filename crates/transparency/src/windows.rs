//! Asks Windows who made a certificate. It trusts authorities that Mozilla doesn't, and it finds the
//! certificates in between that a website forgot to send.

use std::mem;
use std::ptr::{null, null_mut};
use std::slice;

use rustls_pki_types::CertificateDer;
use webpki::EndEntityCert;
use webpki::anchor_from_trusted_cert;
use webpki_roots::TLS_SERVER_ROOTS;
use windows_sys::Win32::Security::Cryptography::{
    CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL, CERT_CHAIN_CONTEXT,
    CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE, CERT_CHAIN_PARA, CERT_CONTEXT, CERT_FIND_EXISTING,
    CERT_STORE_ADD_ALWAYS, CERT_STORE_PROV_MEMORY, CERT_STORE_PROV_SYSTEM_W,
    CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER, CERT_TRUST_IS_PARTIAL_CHAIN,
    CERT_TRUST_IS_UNTRUSTED_ROOT, CertAddEncodedCertificateToStore, CertCloseStore,
    CertCreateCertificateContext, CertFindCertificateInStore, CertFreeCertificateChain,
    CertFreeCertificateContext, CertGetCertificateChain, CertOpenStore, HCERTSTORE,
    X509_ASN_ENCODING,
};
use windows_sys::w;

use crate::Secret;

/// The key of the authority that signed the certificate, or nothing if only this computer trusts it.
pub fn issuer_key(
    certificate: &CertificateDer,
    others: &[CertificateDer],
    may_ask: bool,
) -> Result<Option<Vec<u8>>, Secret> {
    let chain = Chain::find(certificate, others, may_ask).ok_or(Secret::NoIssuer)?;
    let certificates = chain.certificates();
    let (Some(issuer), Some(root)) = (certificates.get(1), certificates.last()) else {
        // It signed itself, so it is one that somebody put on this computer.
        return Ok(None);
    };
    if !is_known_to_everyone(root) {
        return Ok(None);
    }
    let issuer = CertificateDer::from(issuer.bytes());
    let issuer = EndEntityCert::try_from(&issuer).map_err(|_| Secret::Unreadable)?;
    Ok(Some(issuer.subject_public_key_info().to_vec()))
}

/// Whether Mozilla or Microsoft trusts this authority. Windows keeps the ones that it gets from
/// Microsoft in a place of their own.
fn is_known_to_everyone(root: &Context) -> bool {
    let certificate = CertificateDer::from(root.bytes());
    let is_known_to_mozilla = anchor_from_trusted_cert(&certificate).is_ok_and(|root| {
        TLS_SERVER_ROOTS.iter().any(|known| {
            known.subject == root.subject
                && known.subject_public_key_info == root.subject_public_key_info
        })
    });
    is_known_to_mozilla || Store::from_microsoft().is_some_and(|store| store.has(root))
}

/// A place for certificates.
struct Store(HCERTSTORE);

impl Store {
    /// An empty one in memory.
    fn new() -> Option<Self> {
        // SAFETY: a store in memory needs no name, and everything else may be zero.
        Self::from_handle(unsafe { CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, null()) })
    }

    /// The authorities that Windows gets from Microsoft.
    fn from_microsoft() -> Option<Self> {
        let flags = CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_READONLY_FLAG;
        // SAFETY: a store of the system has a name, and this one ends with a zero.
        Self::from_handle(unsafe {
            CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, flags, w!("AuthRoot").cast())
        })
    }

    fn from_handle(store: HCERTSTORE) -> Option<Self> {
        (!store.is_null()).then_some(Self(store))
    }

    fn add(&self, certificate: &[u8]) {
        let Ok(length) = u32::try_from(certificate.len()) else { return };
        // SAFETY: the store is open, the length belongs to the certificate, and nobody wants to know
        // where it ends up. If it is broken, Windows leaves it out.
        unsafe {
            CertAddEncodedCertificateToStore(
                self.0,
                X509_ASN_ENCODING,
                certificate.as_ptr(),
                length,
                CERT_STORE_ADD_ALWAYS,
                null_mut(),
            );
        }
    }

    fn has(&self, certificate: &Context) -> bool {
        // SAFETY: the store is open, and this way of searching wants another certificate.
        let found = unsafe {
            CertFindCertificateInStore(
                self.0,
                X509_ASN_ENCODING,
                0,
                CERT_FIND_EXISTING,
                (&raw const *certificate.0).cast(),
                null(),
            )
        };
        if found.is_null() {
            return false;
        }
        // SAFETY: the function gave this one to us.
        unsafe { CertFreeCertificateContext(found) };
        true
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: the store is open, and nobody uses it any more.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

/// A certificate that Windows keeps.
struct Context<'a>(&'a CERT_CONTEXT);

impl Context<'_> {
    fn bytes(&self) -> &[u8] {
        // SAFETY: Windows made this, so the length belongs to the certificate. Both live as long as the
        // chain that they are in.
        unsafe { slice::from_raw_parts(self.0.pbCertEncoded, self.0.cbCertEncoded as usize) }
    }
}

/// The way from a certificate to the authority that this computer trusts.
struct Chain(*mut CERT_CHAIN_CONTEXT);

impl Chain {
    fn find(certificate: &[u8], others: &[CertificateDer], may_ask: bool) -> Option<Self> {
        let store = Store::new()?;
        for other in others {
            store.add(other);
        }
        let length = u32::try_from(certificate.len()).ok()?;
        // SAFETY: the length belongs to the certificate. Windows keeps its own copy.
        let first = unsafe {
            CertCreateCertificateContext(X509_ASN_ENCODING, certificate.as_ptr(), length)
        };
        if first.is_null() {
            return None;
        }
        let flags = if may_ask {
            0
        } else {
            CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL | CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE
        };
        let wishes = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            // SAFETY: this has only numbers and pointers, and zeros mean that there are no wishes.
            ..unsafe { mem::zeroed() }
        };
        let mut chain = null_mut();
        // SAFETY: the certificate and the store are there until the end of this function, and `chain`
        // is a place for the answer. The other pointers may be null.
        let is_done = unsafe {
            let (engine, time, extra) = (null_mut(), null(), null());
            CertGetCertificateChain(
                engine,
                first,
                time,
                store.0,
                &wishes,
                flags,
                extra,
                &raw mut chain,
            )
        };
        // SAFETY: we made it. The chain has its own hold of it.
        unsafe { CertFreeCertificateContext(first) };
        if is_done == 0 || chain.is_null() {
            return None;
        }
        let chain = Self(chain);
        // SAFETY: Windows just gave us this chain.
        let problems = unsafe { (*chain.0).TrustStatus.dwErrorStatus };
        let has_end = problems & (CERT_TRUST_IS_PARTIAL_CHAIN | CERT_TRUST_IS_UNTRUSTED_ROOT) == 0;
        has_end.then_some(chain)
    }

    /// From the certificate of the website to the one of the authority.
    fn certificates(&self) -> Vec<Context<'_>> {
        // SAFETY: Windows made this chain, so every number says how many there are at the pointer
        // beside it, and all of it lives until we give the chain back.
        unsafe {
            let chain = &*self.0;
            if chain.cChain == 0 {
                return Vec::new();
            }
            let chain = &**chain.rgpChain;
            slice::from_raw_parts(chain.rgpElement, chain.cElement as usize)
                .iter()
                .map(|element| Context(&*(**element).pCertContext))
                .collect()
        }
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        // SAFETY: Windows gave it to us, and nobody uses it any more.
        unsafe { CertFreeCertificateChain(self.0) };
    }
}
