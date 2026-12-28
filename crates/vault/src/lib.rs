//! The encrypted file with what the browser remembers.
//!
//! A new random key encrypts the contents every time they change (AES-256-GCM). The key is in the
//! file too, encrypted by Windows for this person's account (DPAPI). If there is a passphrase,
//! the key is first encrypted with a second one, which is made from the passphrase (Argon2id).
//!
//! That keeps the contents from someone who has the disk, another account on this computer, or
//! a copy of the file. It can't keep them from a harmful program that this person runs, because
//! Windows would decrypt the key for that program too.

mod folder;
#[cfg(windows)]
mod windows;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fmt, thread};

use argon2::{Algorithm, Argon2, Params, Version};
use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::rand;
use zeroize::Zeroizing;

pub use folder::{FolderKey, SealedFolder, delete};

/// The first bytes of the file. The number goes up when anything about the format changes, and
/// that includes the numbers below.
const FORMAT: &[u8] = b"HEDGEWREN VAULT 1\n";
/// What protects the key.
const BY_WINDOWS: u8 = 1;
const BY_PASSPHRASE: u8 = 2;

/// How much work it is to try a passphrase, in KiB of memory and rounds. It takes about a quarter
/// of a second here, and an attacker needs the same memory for each one they try.
const MEMORY: u32 = if cfg!(test) { 64 } else { 128 * 1024 };
const ROUNDS: u32 = 3;

/// Nothing that Hedgewren writes comes close to this.
const LONGEST_FILE: u64 = 64 << 20;

type Key = Zeroizing<[u8; 32]>;
type Salt = [u8; 16];

#[derive(Debug)]
pub enum Error {
    /// The file needs a passphrase, or a different one.
    Locked,
    /// The file isn't as Hedgewren wrote it.
    Damaged,
    /// Windows doesn't decrypt the key for this account.
    OtherAccount,
    /// Without Windows and without a passphrase, everyone could read the file.
    Unprotected,
    File(io::Error),
}

impl std::error::Error for Error {}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locked => formatter.write_str("The passphrase is missing or wrong."),
            Self::Damaged => formatter.write_str("The file is damaged."),
            Self::OtherAccount => {
                formatter.write_str("Only the Windows account that made the file can open it.")
            }
            Self::Unprotected => formatter.write_str("There is no passphrase to protect the file."),
            Self::File(error) => error.fmt(formatter),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// An open file. It keeps the key that was made from the passphrase, but not the passphrase.
pub struct Vault {
    path: PathBuf,
    passphrase: Option<PassphraseKey>,
}

struct PassphraseKey {
    salt: Salt,
    key: Key,
}

impl PassphraseKey {
    fn new(passphrase: &str, salt: Salt) -> Self {
        let mut key = Key::default();
        let params = Params::new(MEMORY, ROUNDS, 1, Some(key.len())).expect("these are allowed");
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, &mut *key)
            .expect("the lengths are allowed");
        Self { salt, key }
    }
}

impl Vault {
    /// A file that is still to be written. Whatever is there now doesn't matter.
    pub fn new(path: &Path) -> Self {
        Self { path: path.to_owned(), passphrase: None }
    }

    /// Opens the file and returns what is in it, which is nothing if there is no file yet.
    pub fn open(path: &Path, passphrase: Option<&str>) -> Result<(Self, Vec<u8>), Error> {
        let mut vault = Self::new(path);
        let Some(file) = read(path)? else { return Ok((vault, Vec::new())) };
        let parts = Parts::of(&file).ok_or(Error::Damaged)?;
        if parts.protection & BY_PASSPHRASE != 0 {
            let passphrase = passphrase.ok_or(Error::Locked)?;
            vault.passphrase = Some(PassphraseKey::new(passphrase, parts.salt));
        }
        let contents = parts.decrypt(vault.passphrase.as_ref())?;
        Ok((vault, contents))
    }

    /// Changes the contents and returns the new ones.
    ///
    /// `change` gets what is in the file now, because another browser may have changed it. If it
    /// returns nothing, the file counts as damaged and stays as it is.
    pub fn change(&self, change: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>, Error> {
        self.rewrite(self.passphrase.as_ref(), change)
    }

    pub fn has_passphrase(&self) -> bool {
        self.passphrase.is_some()
    }

    /// Whether this is the passphrase. True if there is none.
    pub fn is_passphrase(&self, passphrase: &str) -> bool {
        self.passphrase.as_ref().is_none_or(|current| {
            let given = PassphraseKey::new(passphrase, current.salt);
            verify_slices_are_equal(&*given.key, &*current.key).is_ok()
        })
    }

    /// Sets, changes or removes the passphrase.
    pub fn set_passphrase(&mut self, passphrase: Option<&str>) -> Result<(), Error> {
        let new = passphrase.map(|passphrase| PassphraseKey::new(passphrase, random()));
        self.rewrite(new.as_ref(), |contents| Some(contents.to_vec()))?;
        self.passphrase = new;
        Ok(())
    }

    fn rewrite(
        &self,
        new_passphrase: Option<&PassphraseKey>,
        change: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Result<Vec<u8>, Error> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Only one browser at a time may do this, or one of the changes would be lost.
        let turn = private_file(&self.path.with_extension("lock"))?;
        turn.lock()?;
        let before = match read(&self.path)? {
            Some(file) => {
                let parts = Parts::of(&file).ok_or(Error::Damaged)?;
                parts.decrypt(self.passphrase.as_ref())?
            }
            None => Vec::new(),
        };
        let contents = change(&before).ok_or(Error::Damaged)?;
        write(&self.path, &encrypt(&contents, new_passphrase)?)?;
        Ok(contents)
    }
}

/// Moves a file that can't be opened out of the way, and returns where it is now.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut number = 1;
    loop {
        let place = path.with_extension(format!("old{number}"));
        if !place.exists() {
            rename(path, &place)?;
            return Ok(place);
        }
        number += 1;
    }
}

/// The parts of a file, in the order they are in.
struct Parts<'a> {
    protection: u8,
    salt: Salt,
    key: &'a [u8],
    contents: &'a [u8],
    /// Everything in front of the contents.
    head: &'a [u8],
}

impl<'a> Parts<'a> {
    /// Returns nothing if the file changed since it was written. This only finds accidents,
    /// but before the person types the passphrase. Encryption finds changes on purpose.
    fn of(file: &'a [u8]) -> Option<Self> {
        let (file, sum) = file.split_last_chunk::<32>()?;
        if digest(&SHA256, file).as_ref() != sum {
            return None;
        }
        let rest = file.strip_prefix(FORMAT)?;
        let (&[protection], rest) = rest.split_first_chunk()?;
        let (&salt, rest) = rest.split_first_chunk()?;
        let (&length, rest) = rest.split_first_chunk()?;
        let (key, contents) = rest.split_at_checked(u16::from_le_bytes(length).into())?;
        let head = &file[..file.len() - contents.len()];
        Some(Self { protection, salt, key, contents, head })
    }

    fn decrypt(&self, passphrase: Option<&PassphraseKey>) -> Result<Vec<u8>, Error> {
        let mut key = if self.protection & BY_WINDOWS != 0 {
            unprotect(self.key)?
        } else {
            Zeroizing::new(self.key.to_vec())
        };
        if self.protection & BY_PASSPHRASE != 0 {
            // Another browser may have set a new passphrase, which has a new salt.
            let passphrase = passphrase.filter(|passphrase| passphrase.salt == self.salt);
            let passphrase = passphrase.ok_or(Error::Locked)?;
            let head = passphrase_head(self.protection, &self.salt);
            key = open(&passphrase.key, &head, &key).map(Zeroizing::new).ok_or(Error::Locked)?;
        }
        let key = Key::new(key.as_slice().try_into().map_err(|_| Error::Damaged)?);
        open(&key, self.head, self.contents).ok_or(Error::Damaged)
    }
}

fn encrypt(contents: &[u8], passphrase: Option<&PassphraseKey>) -> Result<Vec<u8>, Error> {
    let by_passphrase = if passphrase.is_some() { BY_PASSPHRASE } else { 0 };
    let protection = by_passphrase | if cfg!(windows) { BY_WINDOWS } else { 0 };
    if protection == 0 {
        return Err(Error::Unprotected);
    }
    let salt = passphrase.map_or_else(random, |passphrase| passphrase.salt);
    let mut file = passphrase_head(protection, &salt);

    let key = Key::new(random());
    let mut protected = Zeroizing::new(key.to_vec());
    if let Some(passphrase) = passphrase {
        *protected = seal(&passphrase.key, &file, &protected);
    }
    if cfg!(windows) {
        *protected = protect(&protected)?;
    }
    let length = u16::try_from(protected.len()).expect("a protected key is short");
    file.extend(length.to_le_bytes());
    file.extend_from_slice(&protected);

    let contents = seal(&key, &file, contents);
    file.extend(contents);
    file.extend_from_slice(digest(&SHA256, &file).as_ref());
    Ok(file)
}

/// The start of the file. Both encryptions include it, so that nobody can change it.
fn passphrase_head(protection: u8, salt: &Salt) -> Vec<u8> {
    [FORMAT, &[protection], salt].concat()
}

/// Encrypts `contents`. Whoever opens it has to have the same `head`.
fn seal(key: &Key, head: &[u8], contents: &[u8]) -> Vec<u8> {
    let key = RandomizedNonceKey::new(&AES_256_GCM, &**key).expect("the key has the right length");
    let mut sealed = contents.to_vec();
    let nonce = key.seal_in_place_append_tag(Aad::from(head), &mut sealed);
    let nonce = nonce.expect("encrypting short texts doesn't fail");
    [nonce.as_ref().as_slice(), &sealed].concat()
}

fn open(key: &Key, head: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let key = RandomizedNonceKey::new(&AES_256_GCM, &**key).expect("the key has the right length");
    let (&nonce, sealed) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut contents = sealed.to_vec();
    let nonce = Nonce::assume_unique_for_key(nonce);
    let length = key.open_in_place(nonce, Aad::from(head), &mut contents).ok()?.len();
    contents.truncate(length);
    Some(contents)
}

/// Bytes that nobody can guess.
pub fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    rand::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

#[cfg(windows)]
fn protect(secret: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(windows::protect(secret)?)
}

#[cfg(windows)]
fn unprotect(protected: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    windows::unprotect(protected).map_err(|_| Error::OtherAccount)
}

#[cfg(not(windows))]
fn protect(_: &[u8]) -> Result<Vec<u8>, Error> {
    Err(Error::Unprotected)
}

#[cfg(not(windows))]
fn unprotect(_: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    Err(Error::OtherAccount)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    let file = match File::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    let mut bytes = Vec::new();
    file.take(LONGEST_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LONGEST_FILE { Err(Error::Damaged) } else { Ok(Some(bytes)) }
}

/// Replaces a file. If the computer loses power, either the old or the new one is there.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = private_file(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    rename(&new, path)
}

/// Tries more than once, because on Windows a virus scanner can hold on to a file for a moment.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..20 {
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            result => return result,
        }
        thread::sleep(Duration::from_millis(50));
    }
    fs::rename(from, to)
}

/// Makes an empty file. On Windows, others can't open it because of the folder it is in.
fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const SECRET: &[u8] = b"https://secret.example/";
    const PASSPHRASE: Option<&str> = Some("correct horse battery staple");

    /// A file with [`SECRET`] in it.
    fn file(passphrase: Option<&str>) -> (TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Hedgewren/vault");
        let (mut vault, contents) = Vault::open(&path, None).unwrap();
        assert!(contents.is_empty());
        vault.set_passphrase(passphrase).unwrap();
        assert_eq!(vault.change(|_| Some(SECRET.to_vec())).unwrap(), SECRET);
        (folder, path)
    }

    fn copy(contents: &[u8]) -> Option<Vec<u8>> {
        Some(contents.to_vec())
    }

    fn contents(path: &Path, passphrase: Option<&str>) -> Result<Vec<u8>, Error> {
        Vault::open(path, passphrase).map(|(_, contents)| contents)
    }

    #[test]
    fn only_the_passphrase_opens_it() {
        let (_folder, path) = file(PASSPHRASE);
        assert_eq!(contents(&path, PASSPHRASE).unwrap(), SECRET);
        assert!(matches!(contents(&path, None), Err(Error::Locked)));
        assert!(matches!(contents(&path, Some("correct horse")), Err(Error::Locked)));
        let file = fs::read(&path).unwrap();
        assert!(!file.windows(6).any(|part| part == b"secret"));
    }

    #[test]
    fn the_passphrase_can_change() {
        let (_folder, path) = file(PASSPHRASE);
        let (mut vault, _) = Vault::open(&path, PASSPHRASE).unwrap();
        assert!(vault.has_passphrase());
        assert!(vault.is_passphrase(PASSPHRASE.unwrap()));
        assert!(!vault.is_passphrase("another"));
        vault.set_passphrase(Some("another")).unwrap();
        assert_eq!(contents(&path, Some("another")).unwrap(), SECRET);
        assert!(matches!(contents(&path, PASSPHRASE), Err(Error::Locked)));
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let (_folder, path) = file(PASSPHRASE);
        let good = fs::read(&path).unwrap();
        for index in 0..good.len() {
            let mut bad = good.clone();
            bad[index] ^= 1;
            fs::write(&path, &bad).unwrap();
            assert!(matches!(contents(&path, PASSPHRASE), Err(Error::Damaged)), "byte {index}");

            // Someone who changes it on purpose can make the sum right again.
            let Some((body, sum)) = bad.split_last_chunk_mut::<32>() else { unreachable!() };
            sum.copy_from_slice(digest(&SHA256, body).as_ref());
            if bad != good {
                fs::write(&path, &bad).unwrap();
                assert!(contents(&path, PASSPHRASE).is_err(), "byte {index}");
            }
        }
        for length in [0, 10, 40, good.len() - 1] {
            fs::write(&path, &good[..length]).unwrap();
            assert!(matches!(contents(&path, PASSPHRASE), Err(Error::Damaged)), "{length} bytes");
        }
        // It isn't written over either.
        fs::write(&path, &good).unwrap();
        let (vault, _) = Vault::open(&path, PASSPHRASE).unwrap();
        assert!(matches!(vault.change(|_| None), Err(Error::Damaged)));
        assert_eq!(contents(&path, PASSPHRASE).unwrap(), SECRET);
        fs::write(&path, b"damaged").unwrap();
        assert!(matches!(vault.change(copy), Err(Error::Damaged)));
        assert_eq!(fs::read(&path).unwrap(), b"damaged");

        let old = set_aside(&path).unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"damaged");
        assert!(contents(&path, None).unwrap().is_empty());
        fs::write(&path, b"damaged too").unwrap();
        assert_ne!(set_aside(&path).unwrap(), old);
    }

    #[test]
    fn two_browsers_lose_nothing() {
        let (_folder, path) = file(PASSPHRASE);
        let add = |letter: u8| {
            let (vault, _) = Vault::open(&path, PASSPHRASE).unwrap();
            for _ in 0..20 {
                vault.change(|before| Some([before, &[letter]].concat())).unwrap();
            }
        };
        thread::scope(|scope| {
            scope.spawn(|| add(b'1'));
            scope.spawn(|| add(b'2'));
        });
        assert_eq!(contents(&path, PASSPHRASE).unwrap().len(), SECRET.len() + 40);

        // The one that doesn't know the new passphrase is locked out.
        let (mut first, _) = Vault::open(&path, PASSPHRASE).unwrap();
        let (second, _) = Vault::open(&path, PASSPHRASE).unwrap();
        first.set_passphrase(Some("another")).unwrap();
        assert!(matches!(second.change(copy), Err(Error::Locked)));
    }

    #[cfg(windows)]
    #[test]
    fn windows_protects_it_without_a_passphrase() {
        let (_folder, path) = file(None);
        assert_eq!(contents(&path, None).unwrap(), SECRET);
        let (mut vault, _) = Vault::open(&path, None).unwrap();
        assert!(!vault.has_passphrase());
        vault.set_passphrase(PASSPHRASE).unwrap();
        assert!(matches!(contents(&path, None), Err(Error::Locked)));
        vault.set_passphrase(None).unwrap();
        assert_eq!(contents(&path, None).unwrap(), SECRET);
    }

    #[cfg(not(windows))]
    #[test]
    fn nothing_is_written_without_protection() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("vault");
        let (vault, _) = Vault::open(&path, None).unwrap();
        assert!(matches!(vault.change(|_| Some(SECRET.to_vec())), Err(Error::Unprotected)));
        assert!(!path.exists());
        // The passphrase of a file can't be removed either.
        let (_folder, path) = file(PASSPHRASE);
        let (mut vault, _) = Vault::open(&path, PASSPHRASE).unwrap();
        assert!(matches!(vault.set_passphrase(None), Err(Error::Unprotected)));
        assert_eq!(contents(&path, PASSPHRASE).unwrap(), SECRET);
    }
}
