//! The way through the Tor network, with Arti, the Tor Project's own library in Rust.

use std::collections::HashMap;
use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use arti_client::config::{BoolOrAuto, TorClientConfigBuilder};
use arti_client::{DataStream, ErrorKind, HasKind, IsolationToken, StreamPrefs, TorClient};
use futures::StreamExt;
use tokio::time::sleep;
use tor_rtcompat::PreferredRuntime;

use crate::socks::{Carrier, Refusal};
use hedgewren_core::RelayNews;

/// How many websites have a way of their own at the same time.
const MOST_GROUPS: usize = 1_000;
/// How long to wait before the next try, if nobody in the network answers.
const PAUSE: Duration = Duration::from_secs(5);

pub struct Tor {
    client: Arc<TorClient<PreferredRuntime>>,
    /// Two connections can share a way through the network only if they have the same token.
    groups: Mutex<HashMap<String, IsolationToken>>,
}

impl Tor {
    /// Connects nowhere yet. `folder` keeps what the network looks like and which relays are the
    /// first ones. They have to stay the same for weeks, because a new one every time would sooner or
    /// later be one that watches. Nothing in there says what someone visited.
    pub fn new(folder: &Path) -> Result<Self, Box<dyn Error>> {
        let config = TorClientConfigBuilder::from_directories(
            folder.join("relays"),
            folder.join("directory"),
        );
        let client = TorClient::builder().config(config.build()?).create_unbootstrapped()?;
        Ok(Self { client, groups: Mutex::default() })
    }

    /// Gets to know the network, and tells `tell` how far it is. Returns once connections work.
    pub async fn join(&self, tell: impl Fn(RelayNews) + Send + 'static) {
        let mut events = self.client.bootstrap_events();
        let watcher = tokio::spawn(async move {
            while let Some(status) = events.next().await {
                let percent = (status.as_frac() * 100.0) as u8;
                // The text is for someone who reads a report about a problem.
                let problem = status.blocked().map(|problem| problem.to_string());
                tell(RelayNews::Progress { percent: percent.min(99), problem });
            }
        });
        while self.client.bootstrap().await.is_err() {
            sleep(PAUSE).await;
        }
        watcher.abort();
    }

    fn token(&self, group: &str) -> IsolationToken {
        let mut groups = self.groups.lock().unwrap_or_else(PoisonError::into_inner);
        if groups.len() >= MOST_GROUPS && !groups.contains_key(group) {
            // Everyone gets a new way with the next connection. Nobody shares one because of that.
            groups.clear();
        }
        *groups.entry(group.to_owned()).or_insert_with(IsolationToken::new)
    }
}

impl Carrier for Tor {
    type Stream = DataStream;

    async fn open(&self, host: &str, port: u16, group: &str) -> Result<DataStream, Refusal> {
        let mut wishes = StreamPrefs::new();
        wishes
            .set_isolation(self.token(group))
            .connect_to_onion_services(BoolOrAuto::Explicit(true))
            // A name on the internet must not lead into the network of the last relay.
            .connect_to_local_addrs(BoolOrAuto::Explicit(false));
        let opened = self.client.connect_with_prefs((host, port), &wishes).await;
        opened.map_err(|error| refusal(error.kind()))
    }
}

/// What the page in the tab can say about it. `Unreachable` means that there is no such website.
fn refusal(kind: ErrorKind) -> Refusal {
    match kind {
        ErrorKind::RemoteConnectionRefused => Refusal::Refused,
        ErrorKind::ExitPolicyRejected
        | ErrorKind::ForbiddenStreamTarget
        | ErrorKind::InvalidStreamTarget => Refusal::NotAllowed,
        ErrorKind::ExitTimeout | ErrorKind::RemoteNetworkTimeout | ErrorKind::TorNetworkTimeout => {
            Refusal::TimedOut
        }
        ErrorKind::RemoteHostNotFound
        | ErrorKind::RemoteHostResolutionFailed
        | ErrorKind::OnionServiceNotFound
        | ErrorKind::OnionServiceAddressInvalid => Refusal::Unreachable,
        _ => Refusal::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_website_has_a_way_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // This connects to nobody.
        let tor = Tor::new(folder.path()).unwrap();
        let news = tor.token("news.example");
        assert_eq!(tor.token("news.example"), news);
        assert_ne!(tor.token("shop.example"), news);
        for number in 0..MOST_GROUPS {
            tor.token(&format!("{number}.example"));
        }
        assert_ne!(tor.token("news.example"), news);
        assert!(tor.groups.lock().unwrap().len() <= MOST_GROUPS);
    }
}
