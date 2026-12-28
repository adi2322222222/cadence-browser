//! Who gets in: the one-time code, and the keys that a program gets for it.
//!
//! This is OAuth 2.1, as far as a front desk with one door needs it. Each step has its own secret:
//!
//! 1. The window shows a **code** of eight digits. It works once, for five minutes, and a few wrong tries
//!    end it.
//! 2. Whoever typed it and got a yes in the window takes a **grant** back to their AI program. It works
//!    once, for a minute, and only for the program that asked for it.
//! 3. The program gets an **access key** for an hour and a **renewal key** for the next one. Each renewal
//!    key works once. If an old one comes again, someone else may have it, so the program is out.
//!
//! Only fingerprints of the keys are kept. All keys are random and long, so nobody finds one by trying.

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::message::Program;

/// How many digits the code has.
pub const CODE_LETTERS: usize = 8;
/// How long the code works, in seconds.
pub const INVITED: u64 = 5 * 60;
/// How many wrong codes end that.
pub const MOST_TRIES: u32 = 5;
/// How many programs can be paired.
pub const MOST_PROGRAMS: usize = 8;

const GRANTED: u64 = 60;
/// How long an access key works.
pub const ACCESS: u64 = 60 * 60;
/// A program may ask twice for a new key, for example because the first answer got lost on the way.
const RENEWING: u64 = 60;
/// Who didn't come for this long has to be paired again.
const FORGOTTEN: u64 = 30 * 24 * 60 * 60;
/// How many old renewal keys to remember.
const MOST_OLD: usize = 8;
/// Programs ask for a new access key before the old one ends, and use both for a while.
const MOST_ACCESS: usize = 8;
/// The longest key, name or challenge that anyone here sends.
const LONGEST: usize = 512;

type Print = [u8; 32];

/// A program that the person let in for good. This is what stays on the disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    pub id: Program,
    /// What the person calls it, such as "Claude".
    pub name: String,
    /// When it got its first key, in seconds since 1970.
    pub since: u64,
    /// When it came last.
    pub last: u64,
    /// The name that it has for the front desk.
    client: String,
    /// The fingerprint of its renewal key.
    renewal: Print,
    /// The ones before, the newest at the end, and when each was used first.
    old: Vec<(Print, u64)>,
}

/// What came of typing a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Right,
    /// It can be tried again.
    Wrong,
    /// The window doesn't show a code, or not any more.
    Closed,
}

/// What a program wants in the name of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    pub name: &'static str,
    pub client: String,
    pub redirect: &'static str,
    pub challenge: String,
}

/// What a program gets.
#[derive(Debug, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub renewal: String,
}

/// Why a program gets no keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The grant or the renewal key isn't valid, or not any more.
    Grant,
    /// Something of the question is missing or makes no sense.
    Question,
}

struct Invitation {
    code: Print,
    until: u64,
    tries: u32,
}

struct Grant {
    print: Print,
    until: u64,
    wish: Wish,
    /// The program that came with it.
    used: Option<Program>,
}

struct Access {
    print: Print,
    until: u64,
    program: Program,
}

/// All of it. `now` is always the time in seconds since 1970.
#[derive(Default)]
pub struct Keys {
    paired: Vec<Paired>,
    invitation: Option<Invitation>,
    grants: Vec<Grant>,
    access: Vec<Access>,
}

/// A code for the window to show.
pub fn new_code() -> String {
    // The remainder makes some codes a little more likely, but by less than one in a trillion.
    let number = u64::from_le_bytes(random()) % 10_u64.pow(CODE_LETTERS as u32);
    format!("{number:0width$}", width = CODE_LETTERS)
}

impl Keys {
    pub fn new(paired: Vec<Paired>) -> Self {
        Self { paired, ..Self::default() }
    }

    pub fn paired(&self) -> &[Paired] {
        &self.paired
    }

    /// The window shows this code from now on, or none any more.
    pub fn invite(&mut self, code: Option<&str>, now: u64) {
        self.invitation =
            code.map(|code| Invitation { code: print(code), until: now + INVITED, tries: 0 });
    }

    pub fn is_open(&self, now: u64) -> bool {
        self.invitation.as_ref().is_some_and(|invitation| now < invitation.until)
    }

    /// Someone typed this code. The right one works only once.
    pub fn try_code(&mut self, typed: &str, now: u64) -> Said {
        self.invitation.take_if(|invitation| now >= invitation.until);
        let Some(invitation) = &mut self.invitation else { return Said::Closed };
        // People type it as they read it.
        let typed: String = typed.chars().filter(|letter| !" -".contains(*letter)).collect();
        if is_same(&print(&typed), &invitation.code) {
            self.invitation = None;
            return Said::Right;
        }
        invitation.tries += 1;
        if invitation.tries < MOST_TRIES {
            return Said::Wrong;
        }
        self.invitation = None;
        Said::Closed
    }

    /// The person said yes. Returns what their AI program needs to get its first keys.
    pub fn grant(&mut self, wish: Wish, now: u64) -> String {
        self.grants.retain(|grant| now < grant.until);
        let grant = new_key();
        let until = now + GRANTED;
        self.grants.push(Grant { print: print(&grant), until, wish, used: None });
        grant
    }

    /// Gives a program its first keys.
    pub fn exchange(
        &mut self,
        grant: &str,
        verifier: &str,
        redirect: &str,
        client: &str,
        now: u64,
    ) -> Result<Tokens, Refused> {
        let is_proof = |letter: u8| letter.is_ascii_alphanumeric() || b"-._~".contains(&letter);
        if !(43..=128).contains(&verifier.len()) || !verifier.bytes().all(is_proof) {
            return Err(Refused::Question);
        }
        self.grants.retain(|grant| now < grant.until);
        let given = print(grant);
        let known = self.grants.iter_mut().find(|grant| is_same(&grant.print, &given));
        let grant = known.ok_or(Refused::Grant)?;
        if let Some(program) = grant.used {
            // Someone else saw it on the way, and nobody knows who came first.
            self.remove(program);
            return Err(Refused::Grant);
        }
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(print(verifier));
        let wish = &grant.wish;
        if !is_same(challenge.as_bytes(), wish.challenge.as_bytes())
            || wish.redirect != redirect
            || wish.client != client
            || self.paired.len() >= MOST_PROGRAMS
        {
            return Err(Refused::Grant);
        }
        let id = Program(u64::from_le_bytes(random()));
        grant.used = Some(id);
        let (name, client) = (wish.name.to_owned(), wish.client.clone());
        let renewal = new_key();
        self.paired.push(Paired {
            id,
            name,
            since: now,
            last: now,
            client,
            renewal: print(&renewal),
            old: Vec::new(),
        });
        Ok(Tokens { access: self.new_access(id, now), renewal })
    }

    /// Gives a program new keys for its renewal key.
    pub fn renew(&mut self, key: &str, client: &str, now: u64) -> Result<Tokens, Refused> {
        self.forget_old(now);
        let given = print(key);
        let is_its = |paired: &&mut Paired| {
            is_same(&paired.renewal, &given)
                || paired.old.iter().any(|(old, _)| is_same(old, &given))
        };
        let paired = self.paired.iter_mut().find(is_its).ok_or(Refused::Grant)?;
        let id = paired.id;
        let used = paired.old.iter().find(|(old, _)| is_same(old, &given)).map(|(_, since)| *since);
        if paired.client != client || used.is_some_and(|since| now >= since + RENEWING) {
            self.remove(id);
            return Err(Refused::Grant);
        }
        let renewal = new_key();
        let before = std::mem::replace(&mut paired.renewal, print(&renewal));
        paired.old.push((before, now));
        if paired.old.len() > MOST_OLD {
            paired.old.remove(0);
        }
        paired.last = now;
        Ok(Tokens { access: self.new_access(id, now), renewal })
    }

    /// The program that has this access key.
    pub fn whose(&mut self, access: &str, now: u64) -> Option<Program> {
        self.forget_old(now);
        if access.len() > LONGEST {
            return None;
        }
        let given = print(access);
        let id = self.access.iter().find(|access| is_same(&access.print, &given))?.program;
        self.paired.iter_mut().find(|paired| paired.id == id)?.last = now;
        Some(id)
    }

    /// Takes all keys away from a program.
    pub fn remove(&mut self, program: Program) {
        self.paired.retain(|paired| paired.id != program);
        self.access.retain(|access| access.program != program);
    }

    /// Gives up the keys of whoever has this one.
    pub fn revoke(&mut self, key: &str) {
        let given = print(key);
        let access = self.access.iter().find(|access| is_same(&access.print, &given));
        let paired = self.paired.iter().find(|paired| is_same(&paired.renewal, &given));
        if let Some(id) = access.map(|access| access.program).or(paired.map(|paired| paired.id)) {
            self.remove(id);
        }
    }

    fn new_access(&mut self, program: Program, now: u64) -> String {
        let is_its = |access: &Access| access.program == program;
        if self.access.iter().filter(|access| is_its(access)).count() >= MOST_ACCESS
            && let Some(oldest) = self.access.iter().position(is_its)
        {
            self.access.remove(oldest);
        }
        let key = new_key();
        self.access.push(Access { print: print(&key), until: now + ACCESS, program });
        key
    }

    fn forget_old(&mut self, now: u64) {
        self.paired.retain(|paired| now < paired.last.saturating_add(FORGOTTEN));
        let is_there = |id| self.paired.iter().any(|paired| paired.id == id);
        self.access.retain(|access| now < access.until && is_there(access.program));
    }
}

/// Something that nobody can guess, for a program to keep.
pub fn new_key() -> String {
    BASE64_URL_SAFE_NO_PAD.encode(random::<32>())
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

pub fn print(text: &str) -> Print {
    digest(&SHA256, text.as_bytes()).as_ref().try_into().expect("it has this length")
}

/// Compares without telling by the time it takes how much is the same.
fn is_same(one: &[u8], other: &[u8]) -> bool {
    verify_slices_are_equal(one, other).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const BACK: &str = "https://claude.ai/api/mcp/auth_callback";
    const START: u64 = 1_800_000_000;

    fn wish() -> Wish {
        Wish {
            name: "Claude",
            client: "client".to_owned(),
            redirect: BACK,
            // The example of RFC 7636.
            challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_owned(),
        }
    }

    fn pair(keys: &mut Keys, now: u64) -> Tokens {
        let grant = keys.grant(wish(), now);
        keys.exchange(&grant, VERIFIER, BACK, "client", now).unwrap()
    }

    #[test]
    fn a_code_works_once_and_not_for_long() {
        let code = new_code();
        assert!(code.len() == CODE_LETTERS && code.bytes().all(|letter| letter.is_ascii_digit()));
        assert_ne!(new_code(), new_code());

        let mut keys = Keys::default();
        assert_eq!(keys.try_code("12345678", START), Said::Closed);
        keys.invite(Some("12345678"), START);
        assert_eq!(keys.try_code("1234 5678", START + INVITED - 1), Said::Right);
        assert_eq!(keys.try_code("12345678", START), Said::Closed);

        keys.invite(Some("12345678"), START);
        assert!(!keys.is_open(START + INVITED));
        assert_eq!(keys.try_code("12345678", START + INVITED), Said::Closed);

        keys.invite(Some("12345678"), START);
        for _ in 1..MOST_TRIES {
            assert_eq!(keys.try_code("87654321", START), Said::Wrong);
        }
        assert_eq!(keys.try_code("87654321", START), Said::Closed);
        assert_eq!(keys.try_code("12345678", START), Said::Closed);

        keys.invite(Some("12345678"), START);
        keys.invite(None, START);
        assert_eq!(keys.try_code("12345678", START), Said::Closed);
    }

    #[test]
    fn only_the_program_that_asked_gets_keys() {
        let mut keys = Keys::default();
        let other = "x".repeat(43);
        for (verifier, redirect, client, now) in [
            (other.as_str(), BACK, "client", START),
            ("short", BACK, "client", START),
            (VERIFIER, "https://claude.com/api/mcp/auth_callback", "client", START),
            (VERIFIER, BACK, "other", START),
            (VERIFIER, BACK, "client", START + GRANTED),
        ] {
            let grant = keys.grant(wish(), START);
            assert!(keys.exchange(&grant, verifier, redirect, client, now).is_err());
        }
        assert!(keys.exchange("unknown", VERIFIER, BACK, "client", START).is_err());
        assert!(keys.paired().is_empty());

        let tokens = pair(&mut keys, START);
        assert_eq!(keys.whose(&tokens.access, START), Some(keys.paired()[0].id));
        assert_eq!(keys.whose(&tokens.renewal, START), None);
        assert_eq!(keys.whose("", START), None);
        assert_eq!(keys.whose(&tokens.access, START + ACCESS), None);
    }

    #[test]
    fn a_grant_that_comes_twice_ends_everything() {
        let mut keys = Keys::default();
        let grant = keys.grant(wish(), START);
        let tokens = keys.exchange(&grant, VERIFIER, BACK, "client", START).unwrap();
        let again = keys.exchange(&grant, VERIFIER, BACK, "client", START);
        assert_eq!(again, Err(Refused::Grant));
        assert_eq!(keys.whose(&tokens.access, START), None);
        assert!(keys.paired().is_empty());
    }

    #[test]
    fn a_stolen_renewal_key_ends_everything() {
        let mut keys = Keys::default();
        let first = pair(&mut keys, START);
        let second = keys.renew(&first.renewal, "client", START + 10).unwrap();
        // The answer may have got lost on the way.
        let third = keys.renew(&first.renewal, "client", START + 20).unwrap();
        for tokens in [&first, &second, &third] {
            assert!(keys.whose(&tokens.access, START + 20).is_some());
        }
        let fourth = keys.renew(&third.renewal, "client", START + 3000).unwrap();
        assert_eq!(keys.renew(&first.renewal, "client", START + 3000), Err(Refused::Grant));
        assert_eq!(keys.whose(&fourth.access, START + 3000), None);
        assert!(keys.paired().is_empty());

        let tokens = pair(&mut keys, START);
        assert_eq!(keys.renew(&tokens.renewal, "other", START), Err(Refused::Grant));
        assert!(keys.paired().is_empty());
    }

    #[test]
    fn who_stays_away_or_is_removed_has_to_be_paired_again() {
        let mut keys = Keys::default();
        let tokens = pair(&mut keys, START);
        let later = START + FORGOTTEN - 1;
        let tokens = keys.renew(&tokens.renewal, "client", later).unwrap();
        assert_eq!(keys.renew(&tokens.renewal, "client", later + FORGOTTEN), Err(Refused::Grant));
        assert!(keys.paired().is_empty());

        let tokens = pair(&mut keys, START);
        keys.remove(keys.paired()[0].id);
        assert_eq!(keys.whose(&tokens.access, START), None);

        let tokens = pair(&mut keys, START);
        keys.revoke(&tokens.renewal);
        assert_eq!(keys.whose(&tokens.access, START), None);
    }

    #[test]
    fn there_is_no_end_of_nothing() {
        let mut keys = Keys::default();
        for _ in 0..MOST_PROGRAMS {
            pair(&mut keys, START);
        }
        let grant = keys.grant(wish(), START);
        assert!(keys.exchange(&grant, VERIFIER, BACK, "client", START).is_err());
        let program = keys.paired()[0].id;
        for _ in 0..2 * MOST_ACCESS {
            keys.new_access(program, START);
        }
        let count = keys.access.iter().filter(|access| access.program == program).count();
        assert_eq!(count, MOST_ACCESS);
    }

    #[test]
    fn what_stays_on_the_disk_has_no_keys() {
        let mut keys = Keys::default();
        let first = pair(&mut keys, START);
        let tokens = keys.renew(&first.renewal, "client", START).unwrap();
        let file = serde_json::to_string(keys.paired()).unwrap();
        for key in [&first.access, &first.renewal, &tokens.access, &tokens.renewal] {
            assert!(!file.contains(key.as_str()));
        }
        // After the next start, the program needs a new access key, and gets one.
        let mut keys = Keys::new(serde_json::from_str(&file).unwrap());
        assert_eq!(keys.whose(&tokens.access, START), None);
        assert!(keys.renew(&tokens.renewal, "client", START).is_ok());
    }
}
