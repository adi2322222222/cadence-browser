use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rustls_pki_types::pem::PemObject;

use super::*;
use crate::der::{EXTENSIONS, OCTETS, SEQUENCE, write};

/// 27 December 2026, 19:35:06 UTC.
const NOW: u64 = 1_798_400_106;
const DAY: u64 = 24 * 60 * 60;
/// The name of the extension with the receipts, and of another one.
const RECEIPTS: [u8; 12] = [6, 10, 0x2b, 6, 1, 4, 1, 0xd6, 0x79, 2, 4, 2];
const OTHER: [u8; 5] = [6, 3, 0x55, 0x1d, 0x11];
const ISSUER: &[u8] = b"the key of an authority";
const TOO_FEW: fn(usize, usize) -> Result<(), Secret> =
    |logs, needed| Err(Secret::TooFew { logs, needed });

/// A log of our own, which signs everything.
struct Log {
    key: EcdsaKeyPair,
    operator: usize,
    state: &'static str,
}

impl Log {
    fn new(operator: usize, state: &'static str) -> Self {
        let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
        Self { key, operator, state }
    }

    fn spki(&self) -> Vec<u8> {
        let mut spki = vec![0x30, 0x59, 0x30, 0x13, 6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 8];
        spki.extend([0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7, 3, 0x42, 0]);
        spki.extend_from_slice(self.key.public_key().as_ref());
        spki
    }

    /// A receipt for a certificate, as RFC 6962 wants it.
    fn receipt(&self, logged: &[u8], issuer: &[u8], time: u64) -> Vec<u8> {
        let sha256 = |bytes: &[u8]| {
            aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes).as_ref().to_vec()
        };
        let time = (time * 1000).to_be_bytes();
        let extensions = [0, 3, 7, 7, 7];
        let length = (logged.len() as u32).to_be_bytes();
        let signed =
            [&[0, 0], &time[..], &[0, 1], &sha256(issuer), &length[1..], logged, &extensions]
                .concat();
        let signature = self.key.sign(&SystemRandom::new(), &signed).unwrap();
        let length = (signature.as_ref().len() as u16).to_be_bytes();
        let id = sha256(&self.spki());
        [&[0], &id[..], &time, &extensions, &[4, 3], &length, signature.as_ref()].concat()
    }
}

fn list(logs: &[&Log], made: &str) -> Logs {
    let operators: Vec<_> = (0..3)
        .map(|operator| {
            let logs: Vec<_> = logs
                .iter()
                .filter(|log| log.operator == operator)
                .map(|log| {
                    let state = serde_json::json!({ "timestamp": "2026-12-01T00:00:00Z" });
                    serde_json::json!({
                        "key": BASE64_STANDARD.encode(log.spki()),
                        "state": { log.state: state },
                    })
                })
                .collect();
            // Both kinds of logs count.
            let kind = if operator == 0 { "logs" } else { "tiled_logs" };
            serde_json::json!({ kind: logs })
        })
        .collect();
    let list = serde_json::json!({ "log_list_timestamp": made, "operators": operators });
    Logs::read(&list.to_string()).unwrap()
}

/// The part of a certificate that an authority signs.
fn body(until: &str, receipts: Option<&[Vec<u8>]>) -> Vec<u8> {
    let times = [write(0x17, b"261201000000Z"), write(0x18, until.as_bytes())].concat();
    let mut extensions =
        write(SEQUENCE, &[&OTHER[..], &[1, 1, 0xff], &write(OCTETS, &[1])].concat());
    if let Some(receipts) = receipts {
        let with_length = |bytes: &[u8]| [&(bytes.len() as u16).to_be_bytes(), bytes].concat();
        let all: Vec<_> = receipts.iter().flat_map(|receipt| with_length(receipt)).collect();
        let all = write(OCTETS, &write(OCTETS, &with_length(&all)));
        extensions.extend(write(SEQUENCE, &[&RECEIPTS[..], &all].concat()));
    }
    let parts = [
        write(0xa0, &write(2, &[2])),
        write(2, &[1; 200]),
        write(SEQUENCE, &OTHER),
        write(SEQUENCE, &[]),
        write(SEQUENCE, &times),
        write(SEQUENCE, b""),
        write(EXTENSIONS, &write(SEQUENCE, &extensions)),
    ];
    write(SEQUENCE, &parts.concat())
}

fn certificate(until: &str, receipts: &[Vec<u8>]) -> Vec<u8> {
    let signature = [write(SEQUENCE, &OTHER), write(3, &[0, 1, 2])].concat();
    write(SEQUENCE, &[body(until, Some(receipts)), signature].concat())
}

const SHORT: &str = "20270301000000Z";
const LONG: &str = "20271201000000Z";
const TODAY: &str = "2026-12-27T00:00:00Z";

/// Checks a certificate with receipts from these logs, each of them from a time.
fn check_with(until: &str, receipts: &[(&Log, u64)], logs: &[&Log]) -> Result<(), Secret> {
    let logged = body(until, None);
    let receipts: Vec<_> =
        receipts.iter().map(|(log, time)| log.receipt(&logged, ISSUER, *time)).collect();
    list(logs, TODAY).check(&certificate(until, &receipts), ISSUER, NOW)
}

#[test]
fn two_operators_have_to_know_a_certificate() {
    let [a, b, c, d] = [0, 0, 1, 2].map(|operator| Log::new(operator, "usable"));
    let all = [&a, &b, &c, &d];
    let [a, b, c, d] = [&a, &b, &c, &d].map(|log| (log, NOW - DAY));
    assert_eq!(check_with(SHORT, &[a, c], &all), Ok(()));
    assert_eq!(check_with(SHORT, &[], &all), TOO_FEW(0, 2));
    assert_eq!(check_with(SHORT, &[a], &all), TOO_FEW(1, 2));
    // The same log twice, and two logs of the same operator.
    assert_eq!(check_with(SHORT, &[a, a], &all), TOO_FEW(1, 2));
    assert_eq!(check_with(SHORT, &[a, b], &all), TOO_FEW(2, 2));
    // One that is valid for a year needs three.
    assert_eq!(check_with(LONG, &[a, c], &all), TOO_FEW(2, 3));
    assert_eq!(check_with(LONG, &[a, b, c], &all), Ok(()));
    assert_eq!(check_with(LONG, &[a, c, d], &all), Ok(()));
    // Logs that aren't in the list don't count.
    assert_eq!(check_with(SHORT, &[a, c], &all[..2]), TOO_FEW(1, 2));
}

#[test]
fn closed_logs_count_only_for_what_they_saw_before() {
    let old = Log::new(0, "retired");
    let older = Log::new(1, "retired");
    let open = Log::new(1, "readonly");
    let bad = Log::new(2, "rejected");
    let new = Log::new(2, "pending");
    let all = [&old, &older, &open, &bad, &new];
    let (before, after) = (NOW - 40 * DAY, NOW - DAY);
    assert_eq!(check_with(SHORT, &[(&old, before), (&open, after)], &all), Ok(()));
    assert_eq!(check_with(SHORT, &[(&old, after), (&open, after)], &all), TOO_FEW(1, 2));
    assert_eq!(check_with(SHORT, &[(&old, before), (&older, before)], &all), TOO_FEW(2, 2));
    assert_eq!(check_with(SHORT, &[(&bad, before), (&open, before)], &all), TOO_FEW(1, 2));
    assert_eq!(check_with(SHORT, &[(&new, before), (&open, before)], &all), TOO_FEW(1, 2));
}

#[test]
fn receipts_from_elsewhere_dont_count() {
    let (a, b) = (Log::new(0, "usable"), Log::new(1, "usable"));
    let logs = list(&[&a, &b], TODAY);
    let logged = body(SHORT, None);
    let real = |time| [&a, &b].map(|log| log.receipt(&logged, ISSUER, time));
    let check = |receipts: &[Vec<u8>]| logs.check(&certificate(SHORT, receipts), ISSUER, NOW);
    assert_eq!(check(&real(NOW)), Ok(()));
    assert_eq!(check(&real(NOW + 60)), TOO_FEW(0, 2), "from the future");
    // For the certificate of another authority, or for another certificate.
    assert_eq!(logs.check(&certificate(SHORT, &real(NOW)), b"other", NOW), TOO_FEW(0, 2));
    assert_eq!(logs.check(&certificate(LONG, &real(NOW)), ISSUER, NOW), TOO_FEW(0, 3));
    // Each signature is a different one, and not even their length is the same.
    let real = real(NOW);
    for at in 0..real[0].len() {
        let mut receipts = real.clone();
        receipts[0][at] ^= 1;
        assert_ne!(check(&receipts), Ok(()), "changed at {at}");
    }
}

#[test]
fn an_old_list_checks_nothing() {
    let log = Log::new(0, "usable");
    let certificate = certificate(SHORT, &[]);
    let check = |made| list(&[&log], made).check(&certificate, ISSUER, NOW);
    assert_eq!(check("2026-10-19T00:00:00Z"), TOO_FEW(0, 2));
    assert_eq!(check("2026-10-18T00:00:00Z"), Ok(()));
}

#[test]
fn broken_certificates_end_well() {
    let (a, b) = (Log::new(0, "usable"), Log::new(1, "usable"));
    let logs = list(&[&a, &b], TODAY);
    let logged = body(SHORT, None);
    let whole = certificate(SHORT, &[&a, &b].map(|log| log.receipt(&logged, ISSUER, NOW)));
    for at in 0..whole.len() {
        assert_eq!(logs.check(&whole[..at], ISSUER, NOW), Err(Secret::Unreadable));
        for change in [1, 0x80, 0xff] {
            let mut broken = whole.clone();
            broken[at] ^= change;
            // Only the signature of the authority isn't looked at here.
            let _ = logs.check(&broken, ISSUER, NOW);
        }
    }
}

/// The certificate of a website from December 2026, with the one of the authority that made it.
fn website() -> Vec<CertificateDer<'static>> {
    let chain = CertificateDer::pem_slice_iter(include_bytes!("../tests/website.pem"));
    chain.collect::<Result<_, _>>().unwrap()
}

/// If the logs of this certificate aren't in the list any more, take the one of another website.
#[test]
fn a_real_certificate_is_in_the_logs() {
    let chain = website();
    let now = UnixTime::since_unix_epoch(Duration::from_secs(NOW));
    let key = issuer_key(&chain[0], &chain[1..], now, false).unwrap().unwrap();
    assert_eq!(check(&chain[0], &chain[1..], now, false), Ok(()));

    // Two letters in the name of the website, the other way round.
    let mut other = chain[0].to_vec();
    let at = other.windows(5).rposition(|name| name == b"rouen").unwrap();
    other.swap(at, at + 1);
    assert_eq!(LOGS.read().unwrap().check(&other, &key, NOW), TOO_FEW(0, 3));
}

/// An authority that only this computer knows makes certificates that nobody else sees.
#[cfg(not(windows))]
#[test]
fn own_authorities_need_no_logs() {
    let chain = website();
    let now = UnixTime::since_unix_epoch(Duration::from_secs(NOW));
    // Without the one in between, there is no way to an authority that everyone knows.
    assert_eq!(issuer_key(&chain[0], &[], now, false), Ok(None));
}

#[cfg(windows)]
#[test]
fn windows_finds_the_same_authority() {
    let chain = website();
    let now = UnixTime::since_unix_epoch(Duration::from_secs(NOW));
    let key = issuer_key(&chain[0], &chain[1..], now, true).unwrap();
    assert!(key.is_some());
    assert_eq!(windows::issuer_key(&chain[0], &chain[1..], true), Ok(key));
}

#[test]
fn only_a_whole_and_newer_list_is_used() {
    let chrome = include_str!("../log_list.json");
    let logs = Logs::read(chrome).unwrap();
    assert!(logs.is_complete());
    let made = chrome.split('"').nth(7).unwrap();
    let newer = chrome.replacen(made, "2099-01-01T00:00:00Z", 1);
    assert!(Logs::read(&newer).unwrap().is_newer_than(&logs));

    assert!(!use_list(chrome), "the same list");
    assert!(!use_list(r#"{"log_list_timestamp": "2099-01-01T00:00:00Z", "operators": []}"#));
    assert!(!use_list(&newer[..newer.len() / 2]));
}
