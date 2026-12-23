//! A folder of encrypted files, for what changes too often for the [`Vault`](crate::Vault).
//!
//! One key opens all of them, and it is kept in the vault. So whoever can't open the vault can't
//! open these either, and once the vault is deleted, nobody can.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fmt, fs, io, thread};

use aws_lc_rs::hmac::{self, HMAC_SHA256};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{Key, open, private_file, random, read, seal, write};

/// The first bytes of every file. The number goes up when anything about the format changes.
const FORMAT: &[u8] = b"HEDGEWREN FILE 1\n";
/// The size of a file says something about what is in it, so it only grows in steps.
const STEP: usize = 4096;
const LOCK: &str = "lock";

/// Opens the files in a [`SealedFolder`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "[u8; 32]", into = "[u8; 32]")]
pub struct FolderKey(Key);

impl FolderKey {
    /// A new key, which nobody else has.
    pub fn random() -> Self {
        random().into()
    }

    /// A key that is good for only one thing.
    fn part(&self, what: &[u8]) -> Key {
        let tag = hmac::sign(&hmac::Key::new(HMAC_SHA256, &*self.0), what);
        Key::new(tag.as_ref().try_into().expect("SHA-256 has 32 bytes"))
    }
}

impl From<[u8; 32]> for FolderKey {
    fn from(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }
}

impl From<FolderKey> for [u8; 32] {
    fn from(key: FolderKey) -> Self {
        *key.0
    }
}

impl fmt::Debug for FolderKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FolderKey")
    }
}

/// Files that have a name for whoever has the key. For everyone else, the names are random letters.
pub struct SealedFolder {
    path: PathBuf,
    names: hmac::Key,
    contents: Key,
}

impl SealedFolder {
    /// The folder doesn't have to exist yet.
    pub fn new(path: PathBuf, key: &FolderKey) -> Self {
        let names = hmac::Key::new(HMAC_SHA256, &*key.part(b"names"));
        Self { path, names, contents: key.part(b"contents") }
    }

    fn place(&self, name: &str) -> PathBuf {
        let tag = hmac::sign(&self.names, name.as_bytes());
        let mut letters = String::new();
        for byte in &tag.as_ref()[..16] {
            write!(letters, "{byte:02x}").expect("a text takes everything");
        }
        self.path.join(letters)
    }

    /// Returns what is in a file. A damaged one counts as missing, and so does one that was made
    /// with another key.
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let file = read(&self.place(name)).ok()??;
        let sealed = file.strip_prefix(FORMAT)?;
        let filled = open(&self.contents, &head(name), sealed)?;
        let (&length, contents) = filled.split_first_chunk()?;
        let length = usize::try_from(u64::from_le_bytes(length)).ok()?;
        contents.get(..length).map(<[u8]>::to_vec)
    }

    /// Replaces what is in a file. `change` gets what is there now, because another browser may
    /// have changed it. If it returns nothing, the file is deleted.
    pub fn change(
        &self,
        name: &str,
        change: impl FnOnce(Option<Vec<u8>>) -> Option<Vec<u8>>,
    ) -> io::Result<()> {
        fs::create_dir_all(&self.path)?;
        let turn = private_file(&self.path.join(LOCK))?;
        turn.lock()?;
        let Some(contents) = change(self.read(name)) else { return self.delete(name) };
        let mut filled = (contents.len() as u64).to_le_bytes().to_vec();
        filled.extend(contents);
        filled.resize(filled.len().next_multiple_of(STEP), 0);
        let sealed = seal(&self.contents, &head(name), &filled);
        write(&self.place(name), &[FORMAT, &sealed].concat())
    }

    pub fn delete(&self, name: &str) -> io::Result<()> {
        ignore_missing(fs::remove_file(self.place(name)))
    }

    /// Deletes the files that nobody changed for the longest time, until only `most` are left.
    pub fn keep_newest(&self, most: usize) -> io::Result<()> {
        let mut files = Vec::new();
        for file in fs::read_dir(&self.path)? {
            let file = file?;
            if file.file_name() != LOCK {
                let time = file.metadata()?.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((time, file.path()));
            }
        }
        files.sort();
        for (_, path) in &files[..files.len().saturating_sub(most)] {
            ignore_missing(fs::remove_file(path))?;
        }
        Ok(())
    }
}

/// The encryption includes the name, so that nobody can swap two files.
fn head(name: &str) -> Vec<u8> {
    [FORMAT, name.as_bytes()].concat()
}

/// Deletes a file, or a folder with everything in it. It is fine if there is none.
pub fn delete(path: &Path) -> io::Result<()> {
    let try_it = || match fs::symlink_metadata(path) {
        Ok(kind) if kind.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    // On Windows, a virus scanner can hold on to a file for a moment.
    for _ in 0..20 {
        if ignore_missing(try_it()).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    ignore_missing(try_it())
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|error| match error.kind() {
        io::ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"https://secret.example/";

    fn folder(path: &Path) -> SealedFolder {
        SealedFolder::new(path.join("sites"), &FolderKey::from([7; 32]))
    }

    fn files(folder: &SealedFolder) -> Vec<PathBuf> {
        let files = fs::read_dir(&folder.path).unwrap().map(|file| file.unwrap().path());
        files.filter(|file| !file.ends_with(LOCK)).collect()
    }

    #[test]
    fn only_the_key_opens_it() {
        let place = tempfile::tempdir().unwrap();
        let mine = folder(place.path());
        assert_eq!(mine.read("one"), None);
        mine.change("one", |before| before.is_none().then(|| SECRET.to_vec())).unwrap();
        assert_eq!(folder(place.path()).read("one").unwrap(), SECRET);

        let [file] = files(&mine).try_into().unwrap();
        assert!(!file.to_str().unwrap().contains("one"));
        assert!(!fs::read(&file).unwrap().windows(6).any(|part| part == b"secret"));
        let other = SealedFolder::new(mine.path.clone(), &FolderKey::random());
        assert_eq!(other.read("one"), None);
        assert_ne!(other.place("one"), mine.place("one"));
        // Someone who can write files can't make one site's file count as another's.
        fs::copy(&file, mine.place("two")).unwrap();
        assert_eq!(mine.read("two"), None);
        // Even with the right name, it needs the right key.
        fs::copy(&file, other.place("one")).unwrap();
        assert_eq!(other.read("one"), None);
    }

    #[test]
    fn a_damaged_file_counts_as_missing() {
        let place = tempfile::tempdir().unwrap();
        let folder = folder(place.path());
        folder.change("one", |_| Some(SECRET.to_vec())).unwrap();
        let path = folder.place("one");
        let good = fs::read(&path).unwrap();
        for index in [0, FORMAT.len(), FORMAT.len() + 20, good.len() - 1] {
            let mut bad = good.clone();
            bad[index] ^= 1;
            fs::write(&path, bad).unwrap();
            assert_eq!(folder.read("one"), None, "byte {index}");
        }
        for length in [0, 5, FORMAT.len() + 3, good.len() - 1] {
            fs::write(&path, &good[..length]).unwrap();
            assert_eq!(folder.read("one"), None, "{length} bytes");
        }
        // A new one takes its place.
        folder.change("one", |before| before.or(Some(b"new".to_vec()))).unwrap();
        assert_eq!(folder.read("one").unwrap(), b"new");
    }

    #[test]
    fn the_size_says_little() {
        let place = tempfile::tempdir().unwrap();
        let folder = folder(place.path());
        let mut sizes = [0, 1, 4000].map(|length| {
            folder.change("one", |_| Some(vec![1; length])).unwrap();
            assert_eq!(folder.read("one").unwrap().len(), length);
            fs::metadata(folder.place("one")).unwrap().len()
        });
        sizes.sort_unstable();
        assert_eq!(sizes[0], sizes[2]);
    }

    #[test]
    fn files_can_go() {
        let place = tempfile::tempdir().unwrap();
        let folder = folder(place.path());
        folder.delete("one").unwrap();
        for name in ["one", "two", "three"] {
            folder.change(name, |_| Some(SECRET.to_vec())).unwrap();
            thread::sleep(Duration::from_millis(20));
        }
        folder.keep_newest(2).unwrap();
        assert_eq!(folder.read("one"), None);
        assert!(folder.read("two").is_some() && folder.read("three").is_some());
        folder.change("two", |_| None).unwrap();
        assert_eq!(files(&folder), [folder.place("three")]);
        delete(&folder.path).unwrap();
        assert!(!folder.path.exists());
        delete(&folder.path).unwrap();
    }

    #[test]
    fn a_key_survives_being_written_down() {
        let key = FolderKey::random();
        let text = serde_json::to_string(&key).unwrap();
        assert!(serde_json::from_str::<FolderKey>(&text).unwrap() == key);
        assert_eq!(format!("{key:?}"), "FolderKey");
    }
}
