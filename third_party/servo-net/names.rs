/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 13: finds names over an encrypted connection, if the person chose a service for
//! that. The rules are in `route.rs` and `dns.rs` of the gate.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hedgewren_gate::dns::{Found, Kind, answer, question};
use hedgewren_gate::{
    Resolver, is_hidden, is_never_asked, names_behind, remember, remember_key, remembered,
    remembered_key, resolver_of, route_number,
};
use http::header::{ACCEPT, CONTENT_TYPE};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use parking_lot::Mutex;
use tower::Service;

use crate::connector::{
    CACertificates, CertificateErrorOverrideManager, TokioExecutor, create_tls_config,
};

const TYPE: &str = "application/dns-message";
/// How long a service may take. A page waits for the name, and so does the person.
const PATIENCE: Duration = Duration::from_secs(5);
/// How much longer than for the name itself a page waits for the key of the website.
const PATIENCE_FOR_KEY: Duration = Duration::from_millis(300);
/// No answer is longer than this.
const MOST: usize = 65_535;

type Asker = Client<HttpsConnector<HttpConnector<Fixed>>, Full<Bytes>>;

/// The connection to the service, and the way that it belongs to.
static ASKER: Mutex<Option<(u64, Asker)>> = Mutex::new(None);

/// Leads to the service, wherever its name leads.
#[derive(Clone)]
struct Fixed(Arc<Resolver>);

impl Service<Name> for Fixed {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        let resolver = self.0.clone();
        Box::pin(async move {
            if !resolver.at.is_empty() {
                let known = resolver.at.iter().map(|address| (*address, 0).into());
                return Ok(known.collect::<Vec<_>>().into_iter());
            }
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            Ok(found.collect::<Vec<_>>().into_iter())
        })
    }
}

fn asker(resolver: &Arc<Resolver>, number: u64) -> Asker {
    let mut asker = ASKER.lock();
    if let Some((known, asker)) = &*asker &&
        *known == number
    {
        return asker.clone();
    }
    let mut connector = HttpConnector::new_with_resolver(Fixed(resolver.clone()));
    connector.enforce_http(false);
    connector.set_connect_timeout(Some(PATIENCE / 2));
    // Nobody can accept a wrong certificate here, unlike for a website.
    let tls = create_tls_config(
        CACertificates::Default,
        false,
        CertificateErrorOverrideManager::new(),
    );
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(tls.plain)
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .wrap_connector(connector);
    let new = Client::builder(TokioExecutor {}).build(connector);
    *asker = Some((number, new.clone()));
    new
}

/// Finds a name. IPv4 comes first, because the browser tries the addresses in order, and IPv6 is
/// broken in many homes.
pub(crate) async fn find(name: &str) -> io::Result<Vec<SocketAddr>> {
    if is_hidden() {
        // Only the proxy finds names, and it is on this computer.
        return Err(io::Error::other("a hidden window asks nobody for names"));
    }
    if is_never_asked(name) {
        return Err(io::Error::other("this name isn't part of the domain name system"));
    }
    let number = route_number();
    let Some(resolver) = resolver_of(name) else {
        let found = tokio::net::lookup_host((name, 0)).await?.collect();
        // The computer remembers what it just heard, so this is no second question.
        let own = name.to_owned();
        let aliases = tokio::task::spawn_blocking(move || names_behind(&own));
        let aliases = aliases.await.unwrap_or_default();
        remember(name, Found { aliases, ..Found::default() }, number);
        return Ok(found);
    };
    let addresses = match remembered(name) {
        Some(addresses) => addresses,
        None => {
            let asker = asker(&resolver, number);
            let ask = |kind| ask(&asker, &resolver, name, kind);
            let both = async { tokio::join!(ask(Kind::V4), ask(Kind::V6)) };
            // Hedgewren patch 22: the key comes along, so it is there when the connection starts.
            let (both, key) = (tokio::time::timeout(PATIENCE, both), ask(Kind::Https));
            tokio::pin!(both, key);
            let (both, key) = tokio::select! {
                both = &mut both => {
                    let key = tokio::time::timeout(PATIENCE_FOR_KEY, key).await;
                    (both, key.ok().flatten())
                },
                key = &mut key => (both.await, key),
            };
            if let Some(found) = key {
                remember_key(name, found.key, found.fresh, number);
            }
            let found = match both {
                Ok((Some(mut v4), Some(v6))) => {
                    v4.addresses.extend(v6.addresses);
                    v4.fresh = v4.fresh.min(v6.fresh);
                    v4
                },
                Ok((Some(found), None) | (None, Some(found))) => found,
                Ok((None, None)) => return Err(io::Error::other("no answer about a name")),
                Err(_) => return Err(io::ErrorKind::TimedOut.into()),
            };
            let addresses = found.addresses.clone();
            remember(name, found, number);
            addresses
        },
    };
    Ok(addresses.into_iter().map(|address| (address, 0).into()).collect())
}

/// Hedgewren patch 22: the key that hides the name of a website when a connection starts. Without it,
/// the website opens anyway. Nobody knows it if the computer finds the names.
pub(crate) async fn key(name: &str, port: u16) -> Option<Vec<u8>> {
    let resolver = resolver_of(name)?;
    if is_hidden() || is_never_asked(name) {
        return None;
    }
    // This is how RFC 9460 asks about another port.
    let is_usual = port == 443;
    let place = if is_usual { name.to_owned() } else { format!("_{port}._https.{name}") };
    if let Some(key) = remembered_key(&place) {
        return Some(key);
    }
    if is_usual && remembered(name).is_none() {
        find(name).await.ok()?;
        return remembered_key(&place);
    }
    let number = route_number();
    let asker = asker(&resolver, number);
    let answer = ask(&asker, &resolver, &place, Kind::Https);
    let found = tokio::time::timeout(PATIENCE_FOR_KEY, answer).await.ok()??;
    remember_key(&place, found.key.clone(), found.fresh, number);
    Some(found.key)
}

async fn ask(asker: &Asker, resolver: &Resolver, name: &str, kind: Kind) -> Option<Found> {
    let request = http::Request::post(resolver.address.as_str())
        .header(CONTENT_TYPE, TYPE)
        .header(ACCEPT, TYPE)
        .body(Full::from(question(name, kind)?))
        .ok()?;
    let response = asker.request(request).await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = Limited::new(response.into_body(), MOST).collect().await.ok()?;
    answer(&body.to_bytes(), name)
}
