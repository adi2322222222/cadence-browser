//! The public logs, and what they say about a certificate.

use std::collections::{HashMap, HashSet};

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;

use crate::Secret;
use crate::der::{EXTENSIONS, OCTETS, SEQUENCE, TIMES, only, time, values, write};

const DAY: u64 = 24 * 60 * 60;
/// An older list doesn't know the new logs. Then nothing is checked, as in Chrome.
const FRESH_FOR: u64 = 70 * DAY;
/// Certificates that are valid for longer need to be in one more log.
const LONG: u64 = 180 * DAY;
/// The list had 87 logs in December 2026.
const FEWEST: usize = 40;

/// The name of the extension with the receipts of the logs, 1.3.6.1.4.1.11129.2.4.2.
const RECEIPTS: &[u8] = &[0x06, 0x0a, 0x2b, 0x06, 0x01, 0x04, 0x01, 0xd6, 0x79, 0x02, 0x04, 0x02];
/// What comes before the point of the curve in the keys of the logs.
const P256: &[u8] = &[
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// The logs that count, from the list of Chrome.
pub struct Logs {
    /// Seconds since 1970.
    made: u64,
    logs: HashMap<[u8; 32], Log>,
}

struct Log {
    key: Vec<u8>,
    operator: usize,
    /// When it stopped counting for new certificates, in milliseconds since 1970.
    retired: Option<u64>,
}

/// What a log gave for a certificate: the promise to show it to everyone.
struct Receipt<'a> {
    log: [u8; 32],
    /// In milliseconds since 1970.
    time: u64,
    extensions: &'a [u8],
    signature: &'a [u8],
}

/// The parts of a certificate that matter here.
struct Certificate<'a> {
    /// What the logs signed: everything but the receipts and the signature of the authority.
    logged: Vec<u8>,
    receipts: Vec<Receipt<'a>>,
    /// In seconds.
    valid_for: u64,
}

impl Logs {
    /// Reads the list in the format of Chrome.
    pub fn read(json: &str) -> Option<Self> {
        let list: List = serde_json::from_str(json).ok()?;
        let mut logs = HashMap::new();
        for (operator, entry) in list.operators.into_iter().enumerate() {
            for log in entry.logs.into_iter().chain(entry.tiled_logs) {
                let retired = match log.state.keys().next().map(String::as_str) {
                    Some("qualified" | "usable" | "readonly") => None,
                    Some("retired") => {
                        Some(seconds(&log.state["retired"].timestamp)?.checked_mul(1000)?)
                    }
                    _ => continue,
                };
                let key = BASE64_STANDARD.decode(log.key).ok()?;
                let id = sha256(&key);
                // The others can't sign anything that we could check.
                if let Some(point) = key.strip_prefix(P256) {
                    logs.insert(id, Log { key: point.to_owned(), operator, retired });
                }
            }
        }
        Some(Self { made: seconds(&list.log_list_timestamp)?, logs })
    }

    /// Whether this can be the whole list. Without enough logs, no website would open any more.
    pub fn is_complete(&self) -> bool {
        self.logs.len() >= FEWEST
    }

    pub(crate) fn is_newer_than(&self, other: &Self) -> bool {
        self.made > other.made
    }

    /// Whether enough logs promise to show this certificate to everyone. The rules are the ones of
    /// Chrome: <https://googlechrome.github.io/CertificateTransparency/ct_policy.html>.
    ///
    /// `issuer_key` is the key of the authority that signed it, and `now` is in seconds since 1970.
    pub fn check(&self, certificate: &[u8], issuer_key: &[u8], now: u64) -> Result<(), Secret> {
        if now > self.made + FRESH_FOR {
            return Ok(());
        }
        let certificate = Certificate::read(certificate).ok_or(Secret::Unreadable)?;
        let issuer = sha256(issuer_key);
        let real: Vec<_> = certificate
            .receipts
            .iter()
            .filter(|receipt| receipt.time / 1000 <= now)
            .filter_map(|receipt| {
                let log = self.logs.get(&receipt.log)?;
                receipt.is_real(log, &issuer, &certificate.logged).then_some((receipt, log))
            })
            .collect();
        let first = real.iter().map(|(receipt, _)| receipt.time).min().unwrap_or(u64::MAX);
        let counts = |log: &Log| log.retired.is_none_or(|retired| first < retired);
        let logs: HashMap<_, _> = real
            .iter()
            .filter(|(_, log)| counts(log))
            .map(|(receipt, log)| (receipt.log, *log))
            .collect();
        let operators: HashSet<_> = logs.values().map(|log| log.operator).collect();
        let needed = if certificate.valid_for > LONG { 3 } else { 2 };
        let is_running = logs.values().any(|log| log.retired.is_none());
        if logs.len() >= needed && operators.len() >= 2 && is_running {
            Ok(())
        } else {
            Err(Secret::TooFew { logs: logs.len(), needed })
        }
    }
}

impl Receipt<'_> {
    /// Whether the log signed this for the certificate. RFC 6962, section 3.2.
    fn is_real(&self, log: &Log, issuer: &[u8; 32], logged: &[u8]) -> bool {
        let (Ok(size), Ok(rest)) =
            (u32::try_from(logged.len()), u16::try_from(self.extensions.len()))
        else {
            return false;
        };
        // The first version of the format, and the signature of a certificate with its time.
        let mut signed = vec![0, 0];
        signed.extend_from_slice(&self.time.to_be_bytes());
        // A certificate without its receipts.
        signed.extend_from_slice(&[0, 1]);
        signed.extend_from_slice(issuer);
        signed.extend_from_slice(&size.to_be_bytes()[1..]);
        signed.extend_from_slice(logged);
        signed.extend_from_slice(&rest.to_be_bytes());
        signed.extend_from_slice(self.extensions);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &log.key)
            .verify(&signed, self.signature)
            .is_ok()
    }
}

impl<'a> Certificate<'a> {
    fn read(certificate: &'a [u8]) -> Option<Self> {
        let content = only(certificate, SEQUENCE)?;
        let body = values(content).next()??;
        if body.tag != SEQUENCE {
            return None;
        }
        let (mut logged, mut receipts, mut valid_for) = (Vec::new(), Vec::new(), None);
        for value in values(body.content) {
            let value = value?;
            if value.tag == EXTENSIONS {
                let mut others = Vec::new();
                for extension in values(only(value.content, SEQUENCE)?) {
                    let extension = extension?;
                    match extension.content.strip_prefix(RECEIPTS) {
                        Some(list) => receipts.extend(read_receipts(list)?),
                        None => others.extend_from_slice(extension.whole),
                    }
                }
                logged.extend(write(EXTENSIONS, &write(SEQUENCE, &others)));
                continue;
            }
            if value.tag == SEQUENCE && valid_for.is_none() {
                valid_for = read_validity(value.content);
            }
            logged.extend_from_slice(value.whole);
        }
        Some(Self { logged: write(SEQUENCE, &logged), receipts, valid_for: valid_for? })
    }
}

/// Seconds between the two times, if these are two times.
fn read_validity(content: &[u8]) -> Option<u64> {
    let mut times = values(content).map(|value| {
        let value = value?;
        TIMES.contains(&value.tag).then(|| time(value.content))?
    });
    let (from, to) = (times.next()??, times.next()??);
    if times.next().is_some() { None } else { to.checked_sub(from) }
}

/// The receipts in what comes after the name of the extension. The ones in a newer format are left
/// out.
fn read_receipts(list: &[u8]) -> Option<Vec<Receipt<'_>>> {
    // There can be a mark in between that says how important the extension is.
    let list = values(list).last()??;
    let list = (list.tag == OCTETS).then_some(list.content)?;
    let (mut list, rest) = split(only(list, OCTETS)?)?;
    if !rest.is_empty() {
        return None;
    }
    let mut receipts = Vec::new();
    while !list.is_empty() {
        let (receipt, others) = split(list)?;
        list = others;
        let (version, receipt) = receipt.split_first()?;
        if *version != 0 {
            continue;
        }
        let (log, receipt) = receipt.split_first_chunk()?;
        let (time, receipt) = receipt.split_first_chunk()?;
        let (extensions, receipt) = split(receipt)?;
        // SHA-256 and ECDSA. Every log has to use them, or RSA, which none does any more.
        let Some(signature) = receipt.strip_prefix(&[4, 3]) else { continue };
        let (signature, rest) = split(signature)?;
        if !rest.is_empty() {
            return None;
        }
        receipts.push(Receipt {
            log: *log,
            time: u64::from_be_bytes(*time),
            extensions,
            signature,
        });
    }
    Some(receipts)
}

/// Takes a part with its length in front, and gives the rest too.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk()?;
    rest.split_at_checked(u16::from_be_bytes(*length).into())
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    digest(&SHA256, bytes).as_ref().try_into().expect("SHA-256 has 32 bytes")
}

/// Reads a time like `2026-12-27T19:35:06Z`.
fn seconds(text: &str) -> Option<u64> {
    let digits: Vec<_> = text.bytes().filter(|byte| !b"-:T".contains(byte)).collect();
    (digits.len() == 15).then(|| time(&digits))?
}

#[derive(Deserialize)]
struct List {
    log_list_timestamp: String,
    operators: Vec<Operator>,
}

#[derive(Deserialize)]
struct Operator {
    #[serde(default)]
    logs: Vec<Entry>,
    #[serde(default)]
    tiled_logs: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    key: String,
    #[serde(default)]
    state: HashMap<String, State>,
}

#[derive(Deserialize)]
struct State {
    timestamp: String,
}
