//! The lists that are on this computer: the file they came in, and the finished rules.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use hedgewren_blocker::{Blocker, Packed};

use crate::{BUNDLE, Error, LOGS, NOTE, Note, ready, unbundle};

/// An empty file from the last check.
const CHECKED: &str = "checked";
/// The finished rules, so that the browser doesn't have to make them at every start.
const PACKED: &str = "packed";

/// How long the websites count that spread harmful programs right now, in seconds.
pub(crate) const PASSES: u64 = 14 * 24 * 60 * 60;

/// When the lists that came with the browser were made.
pub fn built_in_made() -> u64 {
    hedgewren_blocker::built_in_made()
}

/// A folder with the newest lists that the browser took.
pub struct Store {
    folder: PathBuf,
    /// The rules of another version of the browser may not fit this one.
    version: String,
}

impl Store {
    pub fn new(folder: PathBuf, version: &str) -> Self {
        Self { folder, version: version.to_owned() }
    }

    /// Keeps other browsers from writing here at the same time.
    pub(crate) fn turn(&self) -> io::Result<Option<File>> {
        fs::create_dir_all(&self.folder)?;
        let turn = File::create(self.folder.join("turn"))?;
        Ok(turn.try_lock().is_ok().then_some(turn))
    }

    /// When the newest lists here were made. Those in the browser count, too.
    pub fn made(&self) -> u64 {
        self.note().map_or(0, |note| note.made).max(built_in_made())
    }

    fn note(&self) -> Option<Note> {
        serde_json::from_slice(&fs::read(self.folder.join(NOTE)).ok()?).ok()
    }

    /// The newest list of logs for certificates that came with the block lists.
    pub fn logs(&self) -> Option<String> {
        fs::read_to_string(self.folder.join(LOGS)).ok()
    }

    /// The finished rules, if they are there, made by this version and newer than the browser's own.
    /// That takes no time at a start.
    pub fn load(&self) -> Option<Blocker> {
        self.load_at(now())
    }

    pub(crate) fn load_at(&self, now: u64) -> Option<Blocker> {
        let made = self.note()?.made;
        if made <= built_in_made() {
            return None;
        }
        let folder = self.folder.join(PACKED);
        if fs::read_to_string(folder.join("version")).ok()? != self.version {
            return None;
        }
        let mut packed = Packed::default();
        for file in fs::read_dir(&folder).ok()?.flatten() {
            let path = file.path();
            let name = path.file_name()?.to_str()?;
            if let Some(shelf) = name.strip_suffix(".rules") {
                packed.shelves.insert(shelf.to_owned(), fs::read(&path).ok()?);
            }
        }
        packed.hidden = fs::read_to_string(folder.join("hidden")).ok()?;
        packed.strict_hidden = fs::read_to_string(folder.join("strict-hidden")).ok()?;
        packed.ways = fs::read_to_string(folder.join("ways")).ok()?;
        if now > made + PASSES {
            packed.forget_passing();
        }
        Blocker::from_packed(packed).ok()
    }

    /// Makes the finished rules again from the file that came from the server, for example after the
    /// browser was updated.
    pub fn rebuild(&self) -> Result<Option<Blocker>, Error> {
        self.rebuild_at(now())
    }

    pub(crate) fn rebuild_at(&self, now: u64) -> Result<Option<Blocker>, Error> {
        let Some(note) = self.note().filter(|note| note.made > built_in_made()) else {
            return Ok(None);
        };
        let Some(_turn) = self.turn()? else { return Ok(None) };
        let lists = unbundle(&note, &fs::read(self.folder.join(BUNDLE))?)?;
        let (mut packed, blocker) = ready(&lists)?;
        self.keep_packed(&packed)?;
        if now <= note.made + PASSES {
            return Ok(Some(blocker));
        }
        packed.forget_passing();
        Blocker::from_packed(packed).map(Some).map_err(Error::Unfit)
    }

    /// Keeps lists that work. The note comes last, so a crash in between leaves the old ones.
    pub(crate) fn keep(
        &self,
        note: &Note,
        bundle: &[u8],
        packed: &Packed,
        logs: Option<&str>,
    ) -> io::Result<()> {
        if let Some(logs) = logs {
            write(&self.folder.join(LOGS), logs.as_bytes())?;
        }
        write(&self.folder.join(BUNDLE), bundle)?;
        self.keep_packed(packed)?;
        write(&self.folder.join(NOTE), &serde_json::to_vec(note)?)
    }

    fn keep_packed(&self, packed: &Packed) -> io::Result<()> {
        let new = self.folder.join("packed.new");
        remove_folder(&new)?;
        fs::create_dir_all(&new)?;
        for (shelf, rules) in &packed.shelves {
            fs::write(new.join(format!("{shelf}.rules")), rules)?;
        }
        fs::write(new.join("hidden"), &packed.hidden)?;
        fs::write(new.join("strict-hidden"), &packed.strict_hidden)?;
        fs::write(new.join("ways"), &packed.ways)?;
        fs::write(new.join("version"), &self.version)?;
        let old = self.folder.join(PACKED);
        remove_folder(&old)?;
        fs::rename(new, old)
    }

    /// When the server last answered.
    pub fn last_check(&self) -> Option<SystemTime> {
        fs::metadata(self.folder.join(CHECKED)).and_then(|file| file.modified()).ok()
    }

    pub(crate) fn has_checked(&self) -> io::Result<()> {
        File::create(self.folder.join(CHECKED)).map(drop)
    }
}

/// In seconds since 1970.
pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn write(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, content)?;
    fs::rename(new, path)
}

fn remove_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
