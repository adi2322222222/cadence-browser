//! Keeps the block lists fresh without a new version of the browser.
//!
//! A job on GitHub takes the lists from the makers of uBlock Origin every day, checks that they work
//! and publishes two files: the lists (`lists.json.gz`) and a note about them (`lists.json`). The
//! browser takes them when they are newer than the ones it has, checks them again, and keeps them.
//! Nobody signs them or reads them before that. So the browser leaves out every rule that could run
//! code of its own or send something away, and takes lists only from the address it was built with,
//! over HTTPS.
//!
//! The list of public logs for certificates comes the same way (`hedgewren-transparency`).
//!
//! The requests say nothing about the person or the computer.

mod store;
mod web;

use std::collections::BTreeMap;
use std::io::{self, Read, Write};

use aws_lc_rs::digest::{SHA256, digest};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hedgewren_blocker::pack::{LISTS, PASSING};
use hedgewren_blocker::{Blocker, Packed, pack};
use serde::{Deserialize, Serialize};

pub use store::{Store, built_in_made};
pub use web::{Source, check};

pub const NOTE: &str = "lists.json";
pub const BUNDLE: &str = "lists.json.gz";

/// The name of the list of logs for certificates, which comes along with the block lists. It is the
/// one of Chrome.
pub const LOGS: &str = "certificate-logs";

/// Our own list isn't taken from anyone else.
const OWN: &str = include_str!("../../blocker/lists/hedgewren.txt");
const OWN_NAME: &str = "hedgewren";

/// More than the lists need by far.
const LARGEST_BUNDLE: u64 = 32 * 1024 * 1024;
const LARGEST_TEXT: u64 = 96 * 1024 * 1024;

/// What a set of lists says about itself.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// When they were made, in seconds since 1970. Only newer ones replace others.
    pub made: u64,
    /// Of the file with the lists, in bytes.
    pub size: u64,
    pub sha256: String,
}

/// The texts of the lists, by their names.
pub type Lists = BTreeMap<String, String>;

/// The names of the lists that are taken from others, and their addresses in
/// [uAssets](https://github.com/uBlockOrigin/uAssets).
pub fn upstream() -> impl Iterator<Item = (&'static str, String)> {
    LISTS.iter().filter(|(_, name)| *name != OWN_NAME).map(|(_, name)| {
        let path = match name.split_once('/') {
            Some(("easylist", list)) => format!("thirdparties/easylist/{list}.txt"),
            Some(("ublock", list)) => format!("filters/{list}.txt"),
            Some(("urlhaus", list)) => format!("thirdparties/urlhaus-filter/{list}.txt"),
            _ => panic!("{name} has no place to come from"),
        };
        (*name, path)
    })
}

/// Packs the lists and makes the two files that are published.
pub fn bundle(lists: &Lists, made: u64) -> io::Result<(Note, Vec<u8>)> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(&serde_json::to_vec(lists)?)?;
    let bytes = gzip.finish()?;
    let note = Note { made, size: bytes.len() as u64, sha256: sha256(&bytes) };
    Ok((note, bytes))
}

/// Takes the lists out of a file, if it is the one that the note is about.
fn unbundle(note: &Note, bytes: &[u8]) -> Result<Lists, Error> {
    if bytes.len() as u64 != note.size || sha256(bytes) != note.sha256 {
        return Err(Error::Damaged);
    }
    let mut text = Vec::new();
    GzDecoder::new(bytes).take(LARGEST_TEXT + 1).read_to_end(&mut text)?;
    if text.len() as u64 > LARGEST_TEXT {
        return Err(Error::Damaged);
    }
    serde_json::from_slice(&text).map_err(|_| Error::Damaged)
}

/// Turns the lists into a blocker, if they are complete and do what they should.
pub fn ready(lists: &Lists) -> Result<(Packed, Blocker), Error> {
    if upstream().any(|(name, _)| name != PASSING && !lists.contains_key(name)) {
        return Err(Error::Unfit("a list is missing".to_owned()));
    }
    let read = |name: &str| match name {
        OWN_NAME => Ok(OWN.to_owned()),
        PASSING => Ok(lists.get(name).cloned().unwrap_or_default()),
        _ => lists.get(name).cloned().ok_or_else(|| format!("the list {name} is missing")),
    };
    let packed = pack(read).map_err(Error::Unfit)?;
    let blocker = Blocker::from_packed(packed.clone()).map_err(Error::Unfit)?;
    blocker.is_sane().map_err(Error::Unfit)?;
    Ok((packed, blocker))
}

fn sha256(bytes: &[u8]) -> String {
    digest(&SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why there are no new lists.
#[derive(Debug)]
pub enum Error {
    Network(Box<ureq::Error>),
    File(io::Error),
    /// Not what the note about them says.
    Damaged,
    /// They don't do what they should.
    Unfit(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Network(error) => write!(formatter, "The new block lists can't be got: {error}"),
            Self::File(error) => write!(formatter, "The new block lists can't be saved: {error}"),
            Self::Damaged => formatter.write_str("The new block lists are damaged."),
            Self::Unfit(why) => write!(formatter, "The new block lists don't work: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

#[cfg(test)]
mod tests;
