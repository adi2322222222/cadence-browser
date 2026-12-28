/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::convert::TryFrom;
use std::error::Error;
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::{fmt, io};

use futures::task::{Context, Poll};
use futures::{Future, TryFutureExt};
use headers::{Authorization, HeaderMapExt};
use hedgewren_gate::{Doors, Proxy, ProxyKind, WayOut};
use http::uri::{Authority, Uri as Destination};
use http_body_util::combinators::BoxBody;
use hyper::body::Bytes;
use hyper::rt::Executor;
use hyper_rustls::{HttpsConnector as HyperRustlsHttpsConnector, MaybeHttpsStream};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::proxy::{SocksV5, Tunnel};
use hyper_util::client::legacy::connect::{
    Connected, Connection, HttpConnector as HyperHttpConnector, capture_connection,
};
use hyper_util::client::legacy::connect::dns::Name;
use hyper_util::rt::{TokioIo, TokioTimer};
use log::warn;
use net_traits::request::Request;
use parking_lot::Mutex;
use rustls::client::danger::ServerCertVerifier;
use rustls::client::{
    ClientConnection, EchConfig, EchStatus, Resumption, WebPkiServerVerifier,
};
use rustls::crypto::CryptoProvider;
use rustls::crypto::aws_lc_rs::hpke::ALL_SUPPORTED_SUITES;
use rustls::internal::msgs::codec::Codec;
use rustls::{
    CertificateError, CipherSuite, ClientConfig, NamedGroup, OtherError, PeerIncompatible,
    ProtocolVersion,
};
use rustls_pki_types::{CertificateDer, EchConfigListBytes, ServerName, UnixTime};
use servo_config::pref;
use servo_url::Host;
use tokio::net::TcpStream;
use tower::Service;

use crate::async_runtime::spawn_task;
use crate::hosts::replace_host;

pub const BUF_SIZE: usize = 32768;

/// ALPN identifier for HTTP/2 (RFC 7540 §3.1).
pub const ALPN_H2: &str = "h2";

const HTTP2_MAX_HEADER_LIST_SIZE: u32 = 64 * 1024;

#[derive(Clone)]
pub struct ServoHttpConnector {
    inner: HyperHttpConnector<Lookup>,
}

/// Hedgewren patch 4: looks up names, tells the gate where they lead, and connects only to the
/// addresses that the gate leaves.
#[derive(Clone)]
struct Lookup;

impl Service<Name> for Lookup {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = std::pin::Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        Box::pin(async move { Ok(look_up(name.as_str()).await?.into_iter()) })
    }
}

pub(crate) async fn look_up(name: &str) -> io::Result<Vec<SocketAddr>> {
    // Hedgewren patch 13
    let found = crate::names::find(name).await?;
    Ok(hedgewren_gate::learn(name, found))
}

/// Hedgewren patch 4: finds out where a name leads. A name in the list of hosts for tests counts as
/// the internet.
pub(crate) async fn learn(name: Option<String>) {
    if let Some(name) = name &&
        replace_host(&name) == name
    {
        let _ = look_up(&name).await;
    }
}

/// Hedgewren patch 4: whether nobody found out where the name in the address of `request` leads. The
/// next lookup could lead it home, and by then nobody asks any more. A proxy looks up names itself,
/// but the one that the computer has in its environment isn't there for WebSockets.
pub(crate) fn leads_nowhere(request: &Request) -> bool {
    let url = request.current_url();
    let has_proxy = || {
        let address = url.as_str().parse::<Destination>();
        address.is_ok_and(|address| proxy_matcher().intercept(&address).is_some())
    };
    hedgewren_gate::unknown_name(request).is_some_and(|name| replace_host(&name) == name) &&
        (matches!(url.scheme(), "ws" | "wss") || !has_proxy())
}

impl ServoHttpConnector {
    fn new() -> ServoHttpConnector {
        let mut inner = HyperHttpConnector::new_with_resolver(Lookup);
        inner.enforce_http(false);
        inner.set_happy_eyeballs_timeout(None);
        inner.set_connect_timeout(Some(Duration::from_secs(pref!(network_connection_timeout))));
        ServoHttpConnector { inner }
    }
}

impl Service<Destination> for ServoHttpConnector {
    type Response = TokioIo<TcpStream>;
    type Error = ConnectionError;
    type Future =
        std::pin::Pin<Box<dyn Future<Output = Result<TokioIo<TcpStream>, ConnectionError>> + Send>>;

    fn call(&mut self, dest: Destination) -> Self::Future {
        // Perform host replacement when making the actual TCP connection.
        let mut new_dest = dest.clone();
        let mut parts = dest.into_parts();

        if let Some(auth) = parts.authority {
            let host = auth.host();
            let host = replace_host(host);

            let authority = if let Some(port) = auth.port() {
                format!("{}:{}", host, port.as_str())
            } else {
                (*host).to_string()
            };

            if let Ok(authority) = Authority::from_maybe_shared(authority) {
                parts.authority = Some(authority);
                if let Ok(dest) = Destination::from_parts(parts) {
                    new_dest = dest
                }
            }
        }

        // Hedgewren patch 13: whoever forgot to ask for the way finds a closed door here.
        if !hedgewren_gate::may_connect(new_dest.host().unwrap_or_default(), new_dest.port_u16()) {
            return Box::pin(async { Err(nowhere()) });
        }

        Box::pin(
            self.inner
                .call(new_dest)
                .map_err(|error| ConnectionError::HttpError(BoxError::from(error))),
        )
    }

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Ok(()).into()
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
pub struct InstrumentedConnector<T> {
    inner: HyperRustlsHttpsConnector<T>,
    /// Hedgewren patch 22: for connections that hide the name of the website, and the website in the
    /// tab.
    tls: Arc<TlsConfig>,
    tcp: T,
    tab: Option<Host>,
}

impl<T: Clone> InstrumentedConnector<T> {
    fn new(tls: TlsConfig, tcp: T, tab: Option<Host>) -> Self {
        let inner = encrypt(tls.plain.clone(), tcp.clone());
        Self { inner, tls: Arc::new(tls), tcp, tab }
    }
}

fn encrypt<T>(tls: ClientConfig, tcp: T) -> HyperRustlsHttpsConnector<T> {
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .wrap_connector(tcp)
}

pub struct InstrumentedStream<T> {
    inner: MaybeHttpsStream<T>,
    tls_info: RefCell<Option<TlsHandshakeInfo>>,
}

impl<T: Unpin> Unpin for InstrumentedStream<T> {}

impl<T> fmt::Debug for InstrumentedStream<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstrumentedStream")
            .field("tls_info", &self.tls_info)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct TlsHandshakeInfo {
    pub protocol_version: Option<ProtocolVersion>,
    pub cipher_suite: Option<CipherSuite>,
    pub kea_group_name: Option<NamedGroup>,
    pub signature_scheme_name: Option<String>,
    pub alpn_protocol: Option<String>,
    pub certificate_chain_der: Vec<Vec<u8>>,
    pub used_ech: bool,
}

impl TlsHandshakeInfo {
    fn from_connection(conn: &ClientConnection) -> Self {
        let protocol_version = conn.protocol_version();
        let cipher_suite = conn.negotiated_cipher_suite().map(|suite| suite.suite());
        let kea_group_name = conn
            .negotiated_key_exchange_group()
            .map(|group| group.name());
        let certificate_chain_der = conn
            .peer_certificates()
            .map(|certs| certs.iter().map(|cert| cert.as_ref().to_vec()).collect())
            .unwrap_or_default();
        let alpn_protocol = conn
            .alpn_protocol()
            .map(|proto| String::from_utf8_lossy(proto).into_owned());
        let used_ech = matches!(conn.ech_status(), EchStatus::Accepted);

        Self {
            protocol_version,
            cipher_suite,
            kea_group_name,
            signature_scheme_name: None,
            alpn_protocol,
            certificate_chain_der,
            used_ech,
        }
    }
}

impl<T> InstrumentedStream<T>
where
    T: Connection + hyper::rt::Read + hyper::rt::Write + Unpin,
{
    fn from_maybe_https_stream(stream: MaybeHttpsStream<T>) -> Self {
        match stream {
            MaybeHttpsStream::Http(inner) => Self {
                inner: MaybeHttpsStream::Http(inner),
                tls_info: RefCell::new(None),
            },
            MaybeHttpsStream::Https(tls_stream) => {
                let (_tcp, tls) = tls_stream.inner().get_ref();
                let tls_info = TlsHandshakeInfo::from_connection(tls);

                Self {
                    inner: MaybeHttpsStream::Https(tls_stream),
                    tls_info: RefCell::new(Some(tls_info)),
                }
            },
        }
    }
}

impl<T> Connection for InstrumentedStream<T>
where
    T: Connection + hyper::rt::Read + hyper::rt::Write + Unpin,
{
    fn connected(&self) -> Connected {
        let connected = match &self.inner {
            MaybeHttpsStream::Http(stream) => stream.connected(),
            MaybeHttpsStream::Https(stream) => {
                let (tcp, tls) = stream.inner().get_ref();
                if tls.alpn_protocol() == Some(ALPN_H2.as_bytes()) {
                    tcp.inner().connected().negotiated_h2()
                } else {
                    tcp.inner().connected()
                }
            },
        };
        if let Some(info) = self.tls_info.borrow_mut().take() {
            connected.extra(info)
        } else {
            connected
        }
    }
}

impl<T> hyper::rt::Read for InstrumentedStream<T>
where
    T: Connection + hyper::rt::Read + hyper::rt::Write + Unpin,
{
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<Result<(), io::Error>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl<T> hyper::rt::Write for InstrumentedStream<T>
where
    T: Connection + hyper::rt::Read + hyper::rt::Write + Unpin,
{
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize, io::Error>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), io::Error>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), io::Error>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_write_vectored(
        self: std::pin::Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<Result<usize, io::Error>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_write_vectored(cx, bufs)
    }
}

impl<T> Service<Destination> for InstrumentedConnector<T>
where
    T: Service<Destination> + Clone + Send + 'static,
    T::Response: Connection + hyper::rt::Read + hyper::rt::Write + Send + Unpin + 'static,
    T::Future: Send + 'static,
    T::Error: Into<BoxError>,
{
    type Response = InstrumentedStream<T::Response>;
    type Error = BoxError;
    type Future = std::pin::Pin<
        Box<dyn Future<Output = Result<InstrumentedStream<T::Response>, BoxError>> + Send>,
    >;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, dst: Destination) -> Self::Future {
        let Self { mut inner, tls, tcp, tab } = self.clone();
        Box::pin(async move {
            // Hedgewren patch 22
            let mut hidden = Hidden::new(tls, &dst, tab.as_ref()).await;
            let stream = loop {
                let result = match hidden.config() {
                    Some(tls) => encrypt(tls, tcp.clone()).call(dst.clone()).await,
                    None => break inner.call(dst).await,
                };
                match result {
                    Err(error) if hidden.may_try_again(&*error) => {},
                    result => break result,
                }
            };
            Ok(InstrumentedStream::from_maybe_https_stream(stream?))
        })
    }
}

/// How the browser speaks with encryption.
#[derive(Clone)]
pub struct TlsConfig {
    pub plain: ClientConfig,
    /// Hedgewren patch 22: the one that `plain` has, which doesn't show it.
    verifier: Arc<dyn ServerCertVerifier>,
}

/// Hedgewren patch 22: starts connections without showing the name of the website to everyone on the
/// way (Encrypted Client Hello, RFC 9849). The name service has the key of the website. There is no
/// key if the computer finds the names, because then everyone can read them anyway.
pub(crate) struct Hidden {
    tls: Arc<TlsConfig>,
    key: Vec<u8>,
    has_new_key: bool,
}

impl Hidden {
    pub(crate) async fn new(tls: Arc<TlsConfig>, to: &Destination, tab: Option<&Host>) -> Self {
        Self { tls, key: key_of(to, tab).await.unwrap_or_default(), has_new_key: false }
    }

    /// How to connect, or nothing if the name can't be hidden.
    pub(crate) fn config(&self) -> Option<ClientConfig> {
        if self.key.is_empty() {
            return None;
        }
        let key = EchConfigListBytes::from(&*self.key);
        // This fails if the key is for something newer.
        let key = EchConfig::new(key, ALL_SUPPORTED_SUITES).ok()?;
        let builder = ClientConfig::builder_with_provider(CRYPTO_PROVIDER_CACHE.clone());
        let mut config = builder
            .with_ech(key.into())
            .ok()?
            .dangerous()
            .with_custom_certificate_verifier(self.tls.verifier.clone())
            .with_no_client_auth();
        config.resumption = self.tls.plain.resumption.clone();
        Some(config)
    }

    /// Whether to connect again after `error`. The company behind the website says that the key is
    /// too old, and gives a new one, or none if it can't do this any more. Only this company can say
    /// so, because it shows its certificate. The new key counts only once, or it could be a mark to
    /// recognise someone by.
    pub(crate) fn may_try_again(&mut self, error: &(dyn Error + 'static)) -> bool {
        let mut error = Some(error);
        let refused = loop {
            let Some(current) = error else { return false };
            if let Some(rustls::Error::PeerIncompatible(
                PeerIncompatible::ServerRejectedEncryptedClientHello(keys),
            )) = current.downcast_ref()
            {
                break keys;
            }
            // `source` leaves out what is right inside of such an error.
            let inside = current.downcast_ref::<io::Error>().and_then(io::Error::get_ref);
            error = inside.map(|inside| inside as _).or_else(|| current.source());
        };
        self.key.clear();
        if let Some(keys) = refused.as_ref().filter(|keys| !keys.is_empty()) {
            if self.has_new_key {
                return false;
            }
            keys.encode(&mut self.key);
        }
        self.has_new_key = true;
        true
    }
}

/// Hedgewren patch 22: the key of the website at this address, if nothing is between it and us.
async fn key_of(to: &Destination, tab: Option<&Host>) -> Option<Vec<u8>> {
    let is_secret = matches!(to.scheme_str(), Some("https" | "wss"));
    let Host::Domain(name) = Host::parse(to.host()?).ok()? else { return None };
    let is_direct = hedgewren_gate::way_to(&Host::Domain(name.clone()), tab) == WayOut::Direct &&
        proxy_matcher().intercept(to).is_none();
    if !is_secret || !is_direct || replace_host(&name) != name {
        return None;
    }
    crate::names::key(&name, to.port_u16().unwrap_or(443)).await
}

pub type Connector = InstrumentedConnector<ServoHttpConnector>;

#[derive(Clone, Debug, Default)]
struct CertificateErrorOverrideManagerInternal {
    /// A mapping of certificates and their hosts, which have seen certificate errors.
    /// This is used to later create an override in this [CertificateErrorOverrideManager].
    certificates_failing_to_verify: HashMap<ServerName<'static>, CertificateDer<'static>>,
    /// A list of certificates that should be accepted despite encountering verification
    /// errors.
    overrides: Vec<CertificateDer<'static>>,
}

/// This data structure is used to track certificate verification errors and overrides.
/// It tracks:
///  - A list of [Certificate]s with verification errors mapped by their [ServerName]
///  - A list of [Certificate]s for which to ignore verification errors.
#[derive(Clone, Debug, Default)]
pub struct CertificateErrorOverrideManager(Arc<Mutex<CertificateErrorOverrideManagerInternal>>);

impl CertificateErrorOverrideManager {
    pub fn new() -> Self {
        Self(Default::default())
    }

    /// Add a certificate to this manager's list of certificates for which to ignore
    /// validation errors.
    pub fn add_override(&self, certificate: &CertificateDer<'static>) {
        self.0.lock().overrides.push(certificate.clone());
    }

    /// Given the a string representation of a sever host name, remove information about
    /// a [Certificate] with verification errors. If a certificate with
    /// verification errors was found, return it, otherwise None.
    pub(crate) fn remove_certificate_failing_verification(
        &self,
        host: &str,
    ) -> Option<CertificateDer<'static>> {
        let server_name = match ServerName::try_from(host) {
            Ok(name) => name.to_owned(),
            Err(error) => {
                warn!("Could not convert host string into RustTLS ServerName: {error:?}");
                return None;
            },
        };
        self.0
            .lock()
            .certificates_failing_to_verify
            .remove(&server_name)
    }
}

#[derive(Clone, Debug, Default)]
pub enum CACertificates<'de> {
    #[default]
    Default,
    Override(Vec<CertificateDer<'de>>),
}

/// Create a [TlsConfig] to use for managing a HTTP connection. This currently creates
/// a rustls [ClientConfig].
///
/// FIXME: The `ignore_certificate_errors` argument ignores all certificate errors. This
/// is used when running the WPT tests, because rustls currently rejects the WPT certificiate.
/// See <https://github.com/servo/servo/issues/30080>
#[servo_tracing::instrument(skip_all)]
pub fn create_tls_config(
    ca_certificates: CACertificates<'static>,
    ignore_certificate_errors: bool,
    override_manager: CertificateErrorOverrideManager,
) -> TlsConfig {
    let verifier = CertificateVerificationOverrideVerifier::new(
        ca_certificates,
        ignore_certificate_errors,
        override_manager,
    );
    let verifier: Arc<dyn ServerCertVerifier> = Arc::new(verifier);
    // TODO: After <https://github.com/rustls/rustls-platform-verifier/pull/204> is merged,
    // `dangerous` can be removed.
    let plain = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    TlsConfig { plain, verifier }
}

#[derive(Clone)]
pub(crate) struct TokioExecutor {}

impl<F> Executor<F> for TokioExecutor
where
    F: Future<Output = ()> + 'static + std::marker::Send,
{
    fn execute(&self, fut: F) {
        spawn_task(fut);
    }
}

static CRYPTO_PROVIDER_CACHE: LazyLock<Arc<CryptoProvider>> = LazyLock::new(|| {
    CryptoProvider::get_default()
        .cloned()
        // The embedder should have initialized the default crypto provider before
        // initializing servo, so this should never fail.
        .unwrap_or_else(|| {
            #[cfg(feature = "aws-lc-rs")]
            {
                warn!("Default crypto provider not initialized before first access in connector.");
                Arc::new(rustls::crypto::aws_lc_rs::default_provider())
            }
            #[cfg(not(feature = "aws-lc-rs"))]
            {
                panic!("Default crypto provider not initialized before first access in connector.");
            }
        })
});

/// A cache for the default rustls platform verifier.
///
/// Instantiating a new verifier can be expensive, since it can read through all certificates:
/// <https://github.com/rustls/rustls-platform-verifier/blob/996b1c903491641b17b3c9afb65d1352f6fc6b76/rustls-platform-verifier/src/verification/others.rs#L92>
static RUSTLS_PLATFORM_VERIFIER_CACHE: LazyLock<Arc<rustls_platform_verifier::Verifier>> =
    LazyLock::new(|| {
        Arc::new(
            rustls_platform_verifier::Verifier::new(CRYPTO_PROVIDER_CACHE.clone())
                .expect("Could not initialize platform certificate verifier"),
        )
    });

/// Hedgewren patch 17: checks certificates without asking anyone.
///
/// Windows can load missing certificates and lists of revoked ones from addresses that are in the
/// certificate. It doesn't know our proxy, so it goes around it. A website could put an address of
/// its own there and see who is behind the proxy.
///
/// This one knows the authorities that Mozilla trusts, and the ones that this computer trusts, such as
/// the one of a company. It doesn't notice if a certificate was revoked.
static QUIET_VERIFIER: LazyLock<Arc<WebPkiServerVerifier>> = LazyLock::new(|| {
    let mut roots =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let provider = CRYPTO_PROVIDER_CACHE.clone();
    WebPkiServerVerifier::builder_with_provider(roots.into(), provider)
        .build()
        .expect("Mozilla trusts somebody")
});

/// Prewarm the TLS stack to speed up the first connection
///
/// Currently, this force-seeds the crypto provider (from aws_lc_rs),
/// which on my system takes around 30-50ms according to samply, spent in
/// `tree_jitter_initialize_once`. If we don't call this function, then
/// the initialization will happen much later, on a tokio runtime thread.
#[inline]
pub fn prewarm_tls() {
    #[servo_tracing::instrument]
    fn prewarm_tls_impl() {
        let mut sink = [0u8; 32];
        // The first access can be slow, if the provider needs to gather entropy.
        let _ = CRYPTO_PROVIDER_CACHE.secure_random.fill(&mut sink);
        // Note: We don't need to explicitly force initialize RUSTLS_PLATFORM_VERIFIER_CACHE,
        // since the resource manager thread will do that during startup.
    }

    if let Err(error) = std::thread::Builder::new()
        .name("Net-TLS-prewarm".into())
        .spawn(prewarm_tls_impl)
    {
        warn!("Failed to spawn thread to prewarm TLS: {error:?}");
    }
}

#[derive(Debug)]
struct CertificateVerificationOverrideVerifier {
    main_verifier: Arc<dyn ServerCertVerifier>,
    /// Hedgewren patch 17: whether `main_verifier` may ask the internet about a certificate.
    asks_around: bool,
    ignore_certificate_errors: bool,
    override_manager: CertificateErrorOverrideManager,
}

impl CertificateVerificationOverrideVerifier {
    fn new(
        ca_certficates: CACertificates<'static>,
        ignore_certificate_errors: bool,
        override_manager: CertificateErrorOverrideManager,
    ) -> Self {
        // From <https://github.com/rustls/rustls-platform-verifier/blob/main/README.md>:
        // > Some manual setup is required, outside of cargo, to use this crate on
        // > Android. In order to use Android's certificate verifier, the crate needs to
        // > call into the JVM. A small Kotlin component must be included in your app's
        // > build to support rustls-platform-verifier.
        //
        // Since we cannot count on embedders to do this setup, just stick with webpki roots
        // on Android.
        let use_webpki_roots = cfg!(target_os = "android") || pref!(network_use_webpki_roots);
        let asks_around = !use_webpki_roots && matches!(ca_certficates, CACertificates::Default);
        let main_verifier = if !use_webpki_roots {
            let verifier = match ca_certficates {
                CACertificates::Default => RUSTLS_PLATFORM_VERIFIER_CACHE.clone(),
                // Android doesn't support `Verifier::new_with_extra_roots`, but currently Android
                // never uses the platform verifier at all.
                CACertificates::Override(_certificates) => {
                    #[cfg(target_os = "android")]
                    unreachable!("Android should always use the WebPKI verifier.");
                    #[cfg(not(target_os = "android"))]
                    {
                        let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots(
                            _certificates,
                            CRYPTO_PROVIDER_CACHE.clone(),
                        )
                        .expect("Could not initialize platform certificate verifier");
                        Arc::new(verifier)
                    }
                },
            };
            verifier as Arc<dyn ServerCertVerifier>
        } else {
            let mut root_store =
                rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            match ca_certficates {
                CACertificates::Default => {},
                CACertificates::Override(certificates) => {
                    for certificate in certificates {
                        if root_store.add(certificate).is_err() {
                            log::error!("Could not add an override certificate.");
                        }
                    }
                },
            }
            rustls::client::WebPkiServerVerifier::builder(root_store.into())
                .build()
                .expect("Could not initialize platform certificate verifier.")
                as Arc<dyn ServerCertVerifier>
        };

        Self {
            main_verifier,
            asks_around,
            ignore_certificate_errors,
            override_manager,
        }
    }
}

impl rustls::client::danger::ServerCertVerifier for CertificateVerificationOverrideVerifier {
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.main_verifier
            .verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.main_verifier
            .verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.main_verifier.supported_verify_schemes()
    }

    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        // Hedgewren patch 17
        let is_quiet = self.asks_around && hedgewren_gate::has_proxy();
        let verifier: &dyn ServerCertVerifier =
            if is_quiet { &**QUIET_VERIFIER } else { &*self.main_verifier };
        let verified = verifier.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        // Hedgewren patch 20: the authority may have made it in secret.
        let error = match verified.and_then(|result| {
            hedgewren_transparency::check(end_entity, intermediates, now, !is_quiet)
                .map(|()| result)
                .map_err(|why| CertificateError::Other(OtherError(Arc::new(why))).into())
        }) {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };

        if self.ignore_certificate_errors {
            warn!("Ignoring certficate error: {error:?}");
            return Ok(rustls::client::danger::ServerCertVerified::assertion());
        }

        // If there's an override for this certificate, just accept it.
        for cert_with_exception in &*self.override_manager.0.lock().overrides {
            if *end_entity == *cert_with_exception {
                return Ok(rustls::client::danger::ServerCertVerified::assertion());
            }
        }
        self.override_manager
            .0
            .lock()
            .certificates_failing_to_verify
            .insert(server_name.to_owned(), end_entity.clone().into_owned());
        Err(error)
    }
}

pub type BoxedBody = BoxBody<Bytes, hyper::Error>;

#[derive(Debug)]
/// The error type for the MaybeProxyConnector
pub enum ConnectionError {
    HttpError(BoxError),
    // It looks like currently the type is not exported.
    ProxyError(BoxError),
}

impl std::fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ConnectionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ConnectionError::HttpError(error) => error.source(),
            ConnectionError::ProxyError(error) => error.source(),
        }
    }
}

#[derive(Clone)]
/// A proxy connector. This will automatically open a proxy connection if the uri matches the proxy uri.
/// Also respects 'no_proxy'.
pub struct ProxyConnector {
    /// A client without proxy for `no_proxy` matches.
    client: ServoHttpConnector,
    /// Matcher to see if we should forward to the proxy or not.
    matcher: std::sync::Arc<hyper_util::client::proxy::matcher::Matcher>,
    /// Hedgewren patch 13: the website in the tab that these connections are for.
    tab: Option<Host>,
}

/// Hedgewren patch 13
fn nowhere() -> ConnectionError {
    ConnectionError::ProxyError("a hidden window has no way there".into())
}

fn proxy_matcher() -> hyper_util::client::proxy::matcher::Matcher {
    hyper_util::client::proxy::matcher::Matcher::builder()
        .http(servo_config::pref!(network_http_proxy_uri))
        .https(servo_config::pref!(network_https_proxy_uri))
        .no(servo_config::pref!(network_http_no_proxy))
        .build()
}

impl ProxyConnector {
    fn new(tab: Option<Host>) -> Self {
        ProxyConnector {
            tab,
            client: ServoHttpConnector::new(),
            matcher: std::sync::Arc::new(proxy_matcher()),
        }
    }
}

// Just forward everything to the inner type except that we modify the errors returned.
impl Service<Destination> for ProxyConnector {
    type Response = TokioIo<TcpStream>;
    type Error = ConnectionError;
    type Future =
        std::pin::Pin<Box<dyn Future<Output = Result<TokioIo<TcpStream>, ConnectionError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.client
            .poll_ready(cx)
            .map_err(|error| ConnectionError::ProxyError(BoxError::from(error)))
    }

    fn call(&mut self, req: Destination) -> Self::Future {
        // Hedgewren patch 13: the proxy that the person chose. If it doesn't answer, nothing goes
        // around it.
        let host = req.host().and_then(|host| Host::parse(host).ok());
        match host.map(|host| hedgewren_gate::way_to(&host, self.tab.as_ref())) {
            Some(WayOut::Through(proxy)) => {
                return Box::pin(through(proxy, req, self.client.clone()));
            },
            Some(WayOut::Nowhere) => return Box::pin(async { Err(nowhere()) }),
            Some(WayOut::Direct) | None => {},
        }
        match self.matcher.intercept(&req) {
            Some(intercept) => {
                let mut tunnel = Tunnel::new(intercept.uri().clone(), self.client.clone());
                let final_tunnel = if let Some(auth) = intercept.basic_auth() {
                    tunnel.with_auth(auth.clone())
                } else {
                    tunnel
                }
                .call(req)
                .map_err(|error| ConnectionError::ProxyError(BoxError::from(error)));
                Box::pin(final_tunnel)
            },
            None => Box::pin(
                self.client
                    .call(req)
                    .map_err(|error| ConnectionError::ProxyError(BoxError::from(error))),
            ),
        }
    }
}

/// Hedgewren patch 13: opens a connection through a proxy. The proxy finds the name.
async fn through(
    proxy: Arc<Proxy>,
    address: Destination,
    connector: ServoHttpConnector,
) -> Result<TokioIo<TcpStream>, ConnectionError> {
    let failed = |error: BoxError| ConnectionError::ProxyError(error);
    let way = Destination::builder()
        .scheme("http")
        .authority(proxy.address())
        .path_and_query("/")
        .build()
        .map_err(|error| failed(error.into()))?;
    let (user, password) = (proxy.user.clone(), proxy.password.clone());
    match proxy.kind {
        ProxyKind::Socks5 => {
            let mut socks = SocksV5::new(way, connector);
            if !user.is_empty() {
                socks = socks.with_auth(user, password);
            }
            socks.call(address).await.map_err(|error| failed(error.into()))
        },
        ProxyKind::Http => {
            let mut tunnel = Tunnel::new(way, connector);
            if !user.is_empty() {
                let mut headers = http::HeaderMap::new();
                headers.typed_insert(Authorization::basic(&user, &password));
                if let Some(pass) = headers.remove(http::header::AUTHORIZATION) {
                    tunnel = tunnel.with_auth(pass);
                }
            }
            tunnel.call(address).await.map_err(|error| failed(error.into()))
        },
    }
}

/// Hedgewren patch 13: opens a connection for a WebSocket.
pub(crate) async fn connect(host: &str, port: u16, tab: Option<Host>) -> io::Result<TcpStream> {
    let host = Host::parse(host).map_err(io::Error::other)?;
    let way = hedgewren_gate::way_to(&host, tab.as_ref());
    if way == WayOut::Nowhere {
        return Err(io::Error::other(nowhere()));
    }
    if let WayOut::Through(proxy) = way {
        let address = Destination::builder()
            .scheme("https")
            .authority(format!("{host}:{port}"))
            .path_and_query("/")
            .build()
            .map_err(io::Error::other)?;
        let stream = through(proxy, address, ServoHttpConnector::new()).await;
        return Ok(stream.map_err(io::Error::other)?.into_inner());
    }
    // Hedgewren patch 4: the same rules about names as for any other connection.
    let mut addresses = match &host {
        Host::Domain(name) => look_up(name).await?,
        Host::Ipv4(address) => vec![(*address, port).into()],
        Host::Ipv6(address) => vec![(*address, port).into()],
    };
    addresses.iter_mut().for_each(|address| address.set_port(port));
    if !hedgewren_gate::may_connect(&host.to_string(), Some(port)) {
        return Err(io::Error::other(nowhere()));
    }
    TcpStream::connect(&*addresses).await
}

/// Hedgewren patch 10: how many websites have connections of their own that wait for the next
/// request. The ones of the website that nobody used for the longest time close first.
const MOST_SITES: usize = 50;

/// Hedgewren patch 10: how many servers the browser may greet as an old friend, for each website in
/// a tab. Without a limit, a page could fill the memory with them.
const MOST_TICKETS: usize = 64;

/// The connections of the browser.
///
/// Hedgewren patch 10: every website in a tab has its own. Two websites that load something from the
/// same company would otherwise share one connection to it, and the company would know that both
/// visits are from the same person. The tickets that let a browser greet a server faster the next
/// time would tell it too.
///
/// Hedgewren patch 13: a client keeps its connections for the next request. After a change of the
/// way to the internet, none of the old ones may be used again.
pub struct Clients {
    tls: TlsConfig,
    current: Mutex<Current>,
}

struct Current {
    /// The number of the way to the internet that all of them take.
    way: u64,
    /// The website in the tab, and its connections. The one that was used last comes last.
    clients: Vec<(Option<Host>, ServoClient)>,
}

impl Clients {
    pub fn new(tls: TlsConfig) -> Self {
        let current = Current { way: hedgewren_gate::route_number(), clients: Vec::new() };
        Self { tls, current: Mutex::new(current) }
    }

    /// The connections for everything that belongs to the page of `tab`.
    pub fn get(&self, tab: Option<Host>) -> ServoClient {
        let mut current = self.current.lock();
        let way = hedgewren_gate::route_number();
        if current.way != way {
            *current = Current { way, clients: Vec::new() };
        }
        let clients = &mut current.clients;
        let known = clients.iter().position(|(owner, _)| *owner == tab);
        let entry = match known {
            Some(place) => clients.remove(place),
            None => {
                if clients.len() == MOST_SITES {
                    clients.remove(0);
                }
                let mut tls = self.tls.clone();
                // A copy of the settings would share the tickets of the original.
                tls.plain.resumption = Resumption::in_memory_sessions(MOST_TICKETS);
                (tab.clone(), create_http_client(tls, tab))
            },
        };
        let client = entry.1.clone();
        clients.push(entry);
        client
    }

    /// Closes the connections of all websites except these, once nothing uses them any more.
    pub fn keep_only(&self, sites: &HashSet<Host>) {
        let is_open = |tab: &Option<Host>| tab.as_ref().is_some_and(|tab| sites.contains(tab));
        self.current.lock().clients.retain(|(tab, _)| is_open(tab));
    }

    /// Closes all connections once nothing uses them any more.
    pub fn close(&self) {
        self.current.lock().clients.clear();
    }
}

#[derive(Clone)]
pub struct ServoClient {
    client: Client<InstrumentedConnector<ProxyConnector>, BoxedBody>,
    /// Hedgewren patch 25: who may open a connection already.
    doors: Arc<Doors>,
}

impl ServoClient {
    /// Hedgewren patch 25: sends a request, and doesn't open more connections than it needs.
    pub async fn request(
        &self,
        mut request: hyper::Request<BoxedBody>,
    ) -> Result<hyper::Response<hyper::body::Incoming>, hyper_util::client::legacy::Error> {
        // Without encryption, every request needs a connection of its own anyway.
        let server = request.uri().authority().filter(|_| request.uri().scheme_str() == Some("https"));
        let ahead = match server.map(ToString::to_string) {
            Some(server) => self.doors.enter(&server).await,
            None => None,
        };
        let Some(ahead) = ahead else { return self.client.request(request).await };
        let mut connection = capture_connection(&mut request);
        let mut response = self.client.request(request);
        tokio::select! {
            biased;
            _ = connection.wait_for_connection_metadata() => {},
            response = &mut response => return response,
        }
        if connection.connection_metadata().is_some() {
            ahead.open();
        }
        response.await
    }
}

pub fn create_http_client(tls_config: TlsConfig, tab: Option<Host>) -> ServoClient {
    let connector = InstrumentedConnector::new(tls_config, ProxyConnector::new(tab.clone()), tab);

    let client = Client::builder(TokioExecutor {})
        .http1_title_case_headers(true)
        // The default 16 KiB size is insufficient for certain sites like YouTube
        .http2_max_header_list_size(HTTP2_MAX_HEADER_LIST_SIZE)
        // Hedgewren patch 25: how much a server may send before it has to wait for us. The defaults,
        // 2 and 5 MB, hold up a fast connection to a server that is far away. Chrome has these numbers.
        .http2_initial_stream_window_size(6 * 1024 * 1024)
        .http2_initial_connection_window_size(15 * 1024 * 1024)
        // This is necessary to allow hyper to perform various background tasks for HTTP/2.
        .timer(TokioTimer::new())
        // This is necessary for hyper to reap unused idle keep-alive connections.
        .pool_timer(TokioTimer::new())
        // Other browsers control the maximum connections per host, tyipcally set to 6, but hyper
        // does not allow controlling this directly. Until we have code to manually do that, this
        // limit controls the maximum idle connections per host, which we still don't want to grow
        // without bound.
        .pool_max_idle_per_host(6)
        .build(connector);
    ServoClient { client, doors: Arc::default() }
}
