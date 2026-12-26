//! Asks the server for newer lists.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hedgewren_blocker::Blocker;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

use crate::{BUNDLE, Error, LARGEST_BUNDLE, NOTE, Note, Store, ready, unbundle};

const LONGEST_NOTE: u64 = 4 * 1024;
const TIME_TO_CONNECT: Duration = Duration::from_secs(30);
const TIME_TO_LOAD: Duration = Duration::from_secs(10 * 60);
/// A clock can be a little wrong. Lists from further in the future would keep newer ones out.
const AHEAD: u64 = 24 * 60 * 60;

/// Where new lists come from.
pub struct Source {
    address: String,
}

impl Source {
    pub fn new(address: &str) -> Self {
        Self { address: address.trim_end_matches('/').to_owned() }
    }

    fn agent(&self) -> Agent {
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        Agent::config_builder()
            .tls_config(tls)
            .https_only(self.address.starts_with("https:"))
            .user_agent("Hedgewren")
            .timeout_connect(Some(TIME_TO_CONNECT))
            .timeout_recv_response(Some(TIME_TO_CONNECT))
            .timeout_global(Some(TIME_TO_LOAD))
            .build()
            .into()
    }

    fn ask(&self, agent: &Agent, file: &str) -> Result<Body, Error> {
        let answer = agent.get(format!("{}/{file}", self.address)).call();
        Ok(answer.map_err(|error| Error::Network(Box::new(error)))?.into_body())
    }

    fn read(&self, agent: &Agent, file: &str, most: u64) -> Result<Vec<u8>, Error> {
        let mut body = self.ask(agent, file)?;
        let read = body.with_config().limit(most).read_to_vec();
        read.map_err(|error| Error::Network(Box::new(error)))
    }
}

/// Asks for newer lists than the ones here, and keeps them if they work.
///
/// Returns nothing if there are none, or if another Hedgewren is taking care of it.
pub fn check(source: &Source, store: &Store) -> Result<Option<Blocker>, Error> {
    let Some(_turn) = store.turn()? else { return Ok(None) };
    let agent = source.agent();
    let note = source.read(&agent, NOTE, LONGEST_NOTE)?;
    let note: Note = serde_json::from_slice(&note).map_err(|_| Error::Damaged)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if note.made <= store.made() || note.made > now + AHEAD {
        store.has_checked()?;
        return Ok(None);
    }
    if note.size > LARGEST_BUNDLE {
        return Err(Error::Damaged);
    }
    let bundle = source.read(&agent, BUNDLE, note.size + 1)?;
    let (packed, blocker) = ready(&unbundle(&note, &bundle)?)?;
    store.keep(&note, &bundle, &packed)?;
    store.has_checked()?;
    Ok(Some(blocker))
}
