//! The folder that Hedgewren is installed in, and the new version that waits in it.
//!
//! The setup program unpacks a new version into the folder `next` while the browser is open, which
//! takes seconds. Putting it in place later is only a few renames.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};

/// `installer/hedgewren.iss` has the same names for these two.
const NEXT: &str = "next";
const EARLIER: &str = "earlier-";
/// Says that everything in `next` is there.
const READY: &str = "ready";
/// The program itself, with or without the ending that Windows wants.
const PROGRAM: &str = "hedgewren";

/// Virus scanners can keep a file for a moment after it was written.
const RENAME_ATTEMPTS: u32 = 20;
const RENAME_PAUSE: Duration = Duration::from_millis(100);

#[derive(Serialize, Deserialize)]
struct Ready {
    version: Version,
    files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Place {
    folder: PathBuf,
}

impl Place {
    /// `folder` is the one with the program in it.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The version that can go in, if all of its files are still there. A virus scanner can have
    /// taken one away.
    pub fn next(&self) -> Option<Version> {
        self.ready().map(|ready| ready.version)
    }

    /// The program of the version that waits.
    pub(crate) fn next_program(&self) -> PathBuf {
        self.folder.join(NEXT).join(format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX))
    }

    fn ready(&self) -> Option<Ready> {
        let next = self.folder.join(NEXT);
        let ready: Ready = serde_json::from_slice(&fs::read(next.join(READY)).ok()?).ok()?;
        let has_program = ready.files.iter().any(|name| is_program(name));
        let is_whole = ready.files.iter().all(|name| is_plain(name) && next.join(name).is_file());
        (has_program && is_whole).then_some(ready)
    }

    /// Notes that the setup program has unpacked all of `version`.
    pub(crate) fn set_ready(&self, version: &Version) -> io::Result<()> {
        let next = self.folder.join(NEXT);
        let files = files(&next)?;
        if !files.iter().any(|name| is_program(name)) {
            return Err(io::Error::other("the setup program left no new version"));
        }
        let ready = serde_json::to_vec(&Ready { version: version.clone(), files })?;
        fs::write(next.join(READY), ready)
    }

    /// Deletes the version that waits.
    pub fn forget_next(&self) -> io::Result<()> {
        let next = self.folder.join(NEXT);
        // Without this file, whatever is left counts for nothing.
        gone(fs::remove_file(next.join(READY)))?;
        gone(fs::remove_dir_all(next))
    }

    /// Puts the version that waits in place of this one. No window may be open. Programs that still
    /// run, such as this one, go on from a folder beside it.
    ///
    /// If something goes wrong, everything is as before.
    pub fn put_in(&self) -> io::Result<()> {
        let ready = self.ready().ok_or(io::ErrorKind::NotFound)?;
        let next = self.folder.join(NEXT);
        let earlier = self.make_earlier()?;
        let is_replaced = |name: &String| {
            let is_ours = !name.starts_with("unins")
                && [".exe", ".com", ".dll"].iter().any(|end| name.to_lowercase().ends_with(end));
            is_ours || is_program(name) || ready.files.contains(name)
        };
        let old = files(&self.folder)?;
        let old = old.iter().filter(|name| is_replaced(name));
        let ways = old
            .map(|name| (self.folder.join(name), earlier.join(name)))
            .chain(ready.files.iter().map(|name| (next.join(name), self.folder.join(name))));

        let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (from, to) in ways {
            if let Err(error) = rename(&from, &to) {
                for (from, to) in done.iter().rev() {
                    let _ = rename(to, from);
                }
                let _ = fs::remove_dir(earlier);
                return Err(error);
            }
            done.push((from, to));
        }
        // What is left of it counts for nothing now, and the next update deletes it.
        let _ = self.forget_next();
        Ok(())
    }

    fn make_earlier(&self) -> io::Result<PathBuf> {
        let mut number = 1;
        loop {
            let folder = self.folder.join(format!("{EARLIER}{number}"));
            match fs::create_dir(&folder) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                made => return made.map(|()| folder),
            }
        }
    }

    /// Deletes the versions from before, except those that an agent still uses.
    pub fn delete_earlier(&self) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let is_earlier = entry.file_name().to_string_lossy().starts_with(EARLIER);
            let folder = entry.path();
            // Windows doesn't delete a program that runs. If it did, the rest could go too.
            let program = folder.join(format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX));
            if is_earlier && gone(fs::remove_file(program)).is_ok() {
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

/// Whether this is the browser itself.
fn is_program(name: &str) -> bool {
    name.strip_suffix(".exe").unwrap_or(name) == PROGRAM
}

/// Whether this names a file right in the folder.
fn is_plain(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && name != ".." && name != READY
}

/// The names of the files right in this folder.
fn files(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && let Ok(name) = entry.file_name().into_string()
            && name != READY
        {
            names.push(name);
        }
    }
    Ok(names)
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempts = 1;
    loop {
        match fs::rename(from, to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound && attempts < RENAME_ATTEMPTS => {
                attempts += 1;
                thread::sleep(RENAME_PAUSE);
            }
            result => return result,
        }
    }
}

/// It is fine if there was nothing to delete.
fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// An installed version, and a newer one in `next` with a library more and one less.
    fn installed() -> (TempDir, Place) {
        let folder = tempfile::tempdir().unwrap();
        let place = Place::new(folder.path().to_owned());
        for name in ["hedgewren.exe", "hedgewren.com", "old.dll", "same.dll", "LICENSE"] {
            fs::write(folder.path().join(name), "old").unwrap();
        }
        fs::write(folder.path().join("unins000.exe"), "remover").unwrap();
        fs::create_dir(folder.path().join(NEXT)).unwrap();
        for name in ["hedgewren.exe", "hedgewren.com", "new.dll", "same.dll", "LICENSE"] {
            fs::write(folder.path().join(NEXT).join(name), "new").unwrap();
        }
        (folder, place)
    }

    fn read(place: &Place, name: &str) -> Option<String> {
        fs::read_to_string(place.folder().join(name)).ok()
    }

    fn version() -> Version {
        Version::new(0, 3, 0)
    }

    #[test]
    fn a_version_that_waits_goes_in() {
        let (_folder, place) = installed();
        assert_eq!(place.next(), None, "nobody said that it is complete");
        assert!(place.put_in().is_err());
        place.set_ready(&version()).unwrap();
        assert_eq!(place.next(), Some(version()));
        place.put_in().unwrap();
        for name in ["hedgewren.exe", "hedgewren.com", "new.dll", "same.dll", "LICENSE"] {
            assert_eq!(read(&place, name).as_deref(), Some("new"), "{name}");
        }
        assert_eq!(read(&place, "old.dll"), None);
        assert_eq!(read(&place, "unins000.exe").as_deref(), Some("remover"));
        assert_eq!(read(&place, "earlier-1/hedgewren.exe").as_deref(), Some("old"));
        assert_eq!(read(&place, "earlier-1/old.dll").as_deref(), Some("old"));
        assert_eq!(place.next(), None);
        assert!(!place.folder().join(NEXT).exists());
        place.delete_earlier();
        assert!(!place.folder().join("earlier-1").exists());
    }

    #[test]
    fn a_version_with_a_missing_file_stays_out() {
        for missing in ["hedgewren.exe", "new.dll"] {
            let (_folder, place) = installed();
            place.set_ready(&version()).unwrap();
            fs::remove_file(place.folder().join(NEXT).join(missing)).unwrap();
            assert_eq!(place.next(), None, "without {missing}");
            assert!(place.put_in().is_err());
            assert_eq!(read(&place, "hedgewren.exe").as_deref(), Some("old"));
        }
    }

    #[test]
    fn what_goes_wrong_changes_nothing() {
        let (_folder, place) = installed();
        // A folder is in the way of the last file.
        fs::write(place.folder().join(NEXT).join("blocked"), "new").unwrap();
        fs::create_dir_all(place.folder().join("blocked/full")).unwrap();
        place.set_ready(&version()).unwrap();
        place.put_in().unwrap_err();
        for name in ["hedgewren.exe", "hedgewren.com", "old.dll", "same.dll", "LICENSE"] {
            assert_eq!(read(&place, name).as_deref(), Some("old"), "{name}");
        }
        assert_eq!(read(&place, "new.dll"), None);
        assert!(!place.folder().join("earlier-1").exists());
        assert_eq!(place.next(), Some(version()), "it can go in later");
    }

    #[test]
    fn a_note_leads_nowhere_else() {
        let (_folder, place) = installed();
        for name in ["../secret", "..\\secret", "C:secret", ".."] {
            let files = vec!["hedgewren.exe".to_owned(), name.to_owned()];
            let ready = serde_json::to_vec(&Ready { version: version(), files }).unwrap();
            fs::write(place.folder().join(NEXT).join(READY), ready).unwrap();
            assert_eq!(place.next(), None, "{name}");
        }
    }

    #[test]
    fn someone_can_change_their_mind() {
        let (_folder, place) = installed();
        place.set_ready(&version()).unwrap();
        place.forget_next().unwrap();
        assert_eq!(place.next(), None);
        place.forget_next().unwrap();
    }
}
