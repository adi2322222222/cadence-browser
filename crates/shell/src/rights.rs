//! What AI agents may do. See `agent.rs`.
//!
//! This is in a file of its own that isn't encrypted, so that it counts before the person types their
//! passphrase, and stays with Clean slate. The threads of agents look into it again and again, so a
//! change counts at once.

use std::path::Path;
use std::time::Duration;
use std::{fs, io, thread};

use serde::{Deserialize, Serialize};

const RIGHTS: &str = "agent";
/// How often to try to read the file, and how long to wait in between.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    /// Whether agents may use the browser at all.
    pub allowed: bool,
    /// Whether they may also click and type.
    pub acts: bool,
    /// Whether they may also run scripts in pages, if they may click.
    pub scripts: bool,
    /// Whether each one has to ask before it starts.
    pub asks: bool,
    /// Whether they may open pages of this computer and the home network.
    pub home: bool,
    /// Whether the files that they get stay when they are done.
    pub keeps_files: bool,
    /// Whether agents on this computer get real tabs, where the person is signed in, and not only
    /// clean pages.
    pub tabs: bool,
    /// The same for agents from afar.
    pub tabs_afar: bool,
    /// Whether the person decides about each website that an agent from afar uses in a real tab.
    pub asks_sites: bool,
}

impl Default for Rights {
    fn default() -> Self {
        // Nobody but the person can answer the question, so this is no risk.
        Self {
            allowed: true,
            acts: true,
            scripts: true,
            asks: true,
            home: false,
            keeps_files: false,
            tabs: true,
            // Whoever paired a program before there was a choice was told that it gets clean pages.
            tabs_afar: false,
            asks_sites: true,
        }
    }
}

impl Rights {
    /// Reads the file. If nobody can tell what the person chose, agents may do nothing.
    pub fn read(folder: &Path) -> Self {
        let nothing = Self {
            allowed: false,
            acts: false,
            scripts: false,
            asks: true,
            home: false,
            keeps_files: false,
            tabs: false,
            tabs_afar: false,
            asks_sites: true,
        };
        // On Windows, a file can be out of reach for a moment, for example while it is replaced. An
        // agent at work shouldn't lose its tabs because of that.
        for _ in 0..TRIES {
            match fs::read(folder.join(RIGHTS)) {
                Ok(file) => return serde_json::from_slice(&file).unwrap_or(nothing),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
                Err(_) => thread::sleep(PAUSE),
            }
        }
        nothing
    }

    pub fn write(self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_vec(&self).expect("these are only words");
        hedgewren_vault::write(&folder.join(RIGHTS), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_stays_and_a_damaged_file_allows_nothing() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("Hedgewren");
        assert_eq!(Rights::read(&folder), Rights::default());
        let rights = Rights {
            allowed: true,
            acts: false,
            scripts: false,
            asks: false,
            home: true,
            keeps_files: true,
            tabs: false,
            tabs_afar: true,
            asks_sites: false,
        };
        rights.write(&folder).unwrap();
        assert_eq!(Rights::read(&folder), rights);
        for text in ["", "{", r#"{"allowed":"yes"}"#] {
            fs::write(folder.join(RIGHTS), text).unwrap();
            assert!(!Rights::read(&folder).allowed, "{text}");
        }
        // Nobody can read a folder as a file.
        fs::remove_file(folder.join(RIGHTS)).unwrap();
        fs::create_dir(folder.join(RIGHTS)).unwrap();
        assert!(!Rights::read(&folder).allowed);
        fs::remove_dir(folder.join(RIGHTS)).unwrap();
        // Another version may know more. The one before had a choice about a window to watch.
        fs::write(folder.join(RIGHTS), r#"{"acts":false,"watched":false}"#).unwrap();
        assert_eq!(Rights::read(&folder), Rights { acts: false, ..Rights::default() });
    }
}
