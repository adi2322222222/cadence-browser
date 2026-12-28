//! Files for what is too big for an answer, such as a thousand rows.
//!
//! Each agent has a folder of its own, and Hedgewren chooses the names. So no agent and no website
//! decides where a file goes. The folder goes when the agent leaves, unless the person wants to keep
//! such files.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Once;

use hedgewren_vault::delete;

use crate::mode::AGENT_FILES;
use crate::rights::Rights;

/// How large one file can be, and all files of an agent together.
const MOST_IN_FILE: usize = 50_000_000;
const MOST_IN_ALL: usize = 500_000_000;

/// The files of one agent.
pub struct Files {
    /// Where the settings are.
    settings: PathBuf,
    folder: PathBuf,
    count: usize,
    size: usize,
    /// Whether there are none, because the agent works somewhere else and couldn't open them.
    is_afar: bool,
}

impl Files {
    /// For an agent that works somewhere else.
    pub fn none(settings: &Path) -> Self {
        let mut files = Self::new(settings);
        files.is_afar = true;
        files
    }

    pub fn new(settings: &Path) -> Self {
        static START: Once = Once::new();
        // Nobody could delete these if the browser was killed.
        START.call_once(|| forget(settings));
        let folder =
            settings.join(AGENT_FILES).join(format!("{:016x}", RandomState::new().hash_one(0)));
        Self { settings: settings.to_owned(), folder, count: 0, size: 0, is_afar: false }
    }

    /// Writes a file and returns where it is. The name begins with `name`, and `kind` is its ending.
    pub fn write(&mut self, name: &str, kind: &str, file: &[u8]) -> Result<PathBuf, String> {
        if self.is_afar {
            return Err("There is no file, because you work from afar.".to_owned());
        }
        if file.len() > MOST_IN_FILE || self.size + file.len() > MOST_IN_ALL {
            return Err("There is no room for a file as large as that.".to_owned());
        }
        let place = self.folder.join(format!("{name}-{}.{kind}", self.count + 1));
        let result = fs::create_dir_all(&self.folder).and_then(|()| fs::write(&place, file));
        result.map_err(|error| format!("Hedgewren couldn't write a file. {error}"))?;
        self.count += 1;
        self.size += file.len();
        Ok(place)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if self.count > 0 && !Rights::read(&self.settings).keeps_files {
            // The next start tries it again.
            let _ = delete(&self.folder);
        }
    }
}

/// Deletes the files of agents that left, if nobody wants to keep them.
fn forget(settings: &Path) {
    if !Rights::read(settings).keeps_files {
        let _ = delete(&settings.join(AGENT_FILES));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_with_their_agent_unless_someone_keeps_them() {
        let place = tempfile::tempdir().unwrap();
        for keeps_files in [false, true] {
            Rights { keeps_files, ..Rights::default() }.write(place.path()).unwrap();
            let mut files = Files::new(place.path());
            let mut others = Files::new(place.path());
            let rows = files.write("rows", "csv", b"a,b\n").unwrap();
            assert!(
                rows.starts_with(place.path().join(AGENT_FILES)) && rows.ends_with("rows-1.csv")
            );
            assert!(files.write("rows", "csv", b"").unwrap().ends_with("rows-2.csv"));
            let other = others.write("rows", "csv", b"").unwrap();
            assert_ne!(other.parent(), rows.parent());
            drop(files);
            assert_eq!((rows.exists(), other.exists()), (keeps_files, true));
            drop(others);
            assert_eq!(other.exists(), keeps_files);
        }
        // What stayed goes with the next start, once nobody wants to keep it any more.
        forget(place.path());
        assert!(place.path().join(AGENT_FILES).exists());
        Rights::default().write(place.path()).unwrap();
        forget(place.path());
        assert!(!place.path().join(AGENT_FILES).exists());
    }

    #[test]
    fn an_agent_cant_fill_the_disk() {
        let place = tempfile::tempdir().unwrap();
        assert!(Files::none(place.path()).write("rows", "csv", b"a").is_err());
        assert!(!place.path().join(AGENT_FILES).exists());
        let mut files = Files::new(place.path());
        assert!(files.write("rows", "csv", &vec![0; MOST_IN_FILE + 1]).is_err());
        files.size = MOST_IN_ALL;
        assert!(files.write("rows", "csv", b"a").is_err());
    }
}
