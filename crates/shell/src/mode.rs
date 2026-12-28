//! How much the browser remembers from one start to the next.
//!
//! The choice is in a file of its own that isn't encrypted. The browser has to know it before
//! someone types a passphrase, and it has to survive when everything else is deleted.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use hedgewren_vault::delete;
use serde::{Deserialize, Deserializer, Serialize};

use hedgewren_core::{Preset, Proxy, Route};

/// The file with the choice.
const CHOICE: &str = "mode";
/// The encrypted file with bookmarks and settings.
pub const VAULT: &str = "vault";
/// The folder with what websites stored.
pub const SITES: &str = "sites";
/// The folder with the pages that someone visited.
pub const HISTORY: &str = "history";
/// The folder with the files that AI agents got.
pub const AGENT_FILES: &str = "agent-files";
/// The file with what the person chose for remote agents, and who is paired.
pub const REMOTE: &str = "remote";
/// The folder with what the relay of a hidden window knows about the network. It has to stay in every
/// mode: whoever chooses new relays all the time meets a bad one sooner.
pub const RELAY: &str = "relay";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Remembers what other browsers remember.
    Everyday,
    /// Forgets the history.
    #[default]
    ShortMemory,
    /// Forgets everything.
    CleanSlate,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Everyday, Self::ShortMemory, Self::CleanSlate];

    pub fn name(self) -> &'static str {
        match self {
            Self::Everyday => "Everyday",
            Self::ShortMemory => "Short memory",
            Self::CleanSlate => "Clean slate",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Self::Everyday => {
                "Works like other browsers. Your history, sign-ins, bookmarks and settings are \
                 there the next time."
            }
            Self::ShortMemory => {
                "Deletes your history every time. You stay signed in to websites, and your \
                 bookmarks and settings stay too."
            }
            Self::CleanSlate => {
                "Deletes everything every time: your history, sign-ins, bookmarks, spaces and \
                 settings. Only this choice, your protection level, your connection, what AI \
                 agents may do, whether to look for updates and which relays a hidden window uses \
                 stay."
            }
        }
    }
}

/// What the file says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub mode: Mode,
    /// These are here for [`Mode::CleanSlate`]. Without them, someone with strict protection would
    /// lose it at every start, and the browser would ask for updates again after someone said no.
    pub preset: Preset,
    pub updates: bool,
    /// Whether sites that someone comes back to get faster scripts. In files from before 0.0.8, the
    /// preset decided that.
    pub fast_scripts: Option<bool>,
    /// The way to the internet, without the password of a proxy. The browser needs it before the
    /// encrypted file is open, or if that is damaged. Otherwise, it would go around the proxy.
    #[serde(deserialize_with = "known_route")]
    pub route: Route,
}

/// A newer Hedgewren may know other services. This file has to work without them too.
fn known_route<'de, D: Deserializer<'de>>(file: D) -> Result<Route, D::Error> {
    let route = serde_json::Value::deserialize(file)?;
    Ok(serde_json::from_value(route).unwrap_or_default())
}

/// The route without what nobody may read.
pub fn without_password(route: &Route) -> Route {
    let proxy = route.proxy.clone().map(|proxy| Proxy { password: String::new(), ..proxy });
    Route { proxy, ..route.clone() }
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            preset: Preset::default(),
            updates: true,
            fast_scripts: None,
            route: Route::default(),
        }
    }
}

impl Choice {
    /// Reads the file. Without one that makes sense, nothing gets deleted that someone would miss.
    pub fn read(folder: &Path) -> Self {
        let file = fs::read(folder.join(CHOICE)).ok();
        file.and_then(|file| serde_json::from_slice(&file).ok()).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_vec(self).expect("these are only words");
        hedgewren_vault::write(&folder.join(CHOICE), &text)
    }
}

/// Names another folder for all of this. Tests set it, so that they can't delete what someone has.
const FOLDER: &str = "HEDGEWREN_FOLDER";

/// Whether this is only a test.
pub fn is_test() -> bool {
    env::var_os(FOLDER).is_some()
}

/// The folder with everything that the browser remembers.
pub fn folder() -> PathBuf {
    if let Some(folder) = env::var_os(FOLDER) {
        return folder.into();
    }
    // On Windows, this folder stays on this computer. A key from Windows does too.
    dirs::data_local_dir().unwrap_or_default().join(hedgewren_core::NAME)
}

/// Deletes what the chosen mode doesn't keep. This runs when the browser starts and when it
/// closes, so it also happens if the browser was killed.
pub fn forget(folder: &Path, mode: Mode) -> io::Result<()> {
    let mut result = Ok(());
    let mut forget =
        |path: PathBuf| result = std::mem::replace(&mut result, Ok(())).and(delete(&path));
    match mode {
        Mode::Everyday => {}
        Mode::ShortMemory => forget(folder.join(HISTORY)),
        Mode::CleanSlate => {
            // The key for the other two is in this file, so it goes first.
            forget(folder.join(VAULT));
            forget(folder.join(HISTORY));
            forget(folder.join(SITES));
            forget(folder.join(AGENT_FILES));
            forget(folder.join(REMOTE));
            // Files that couldn't be opened, or that weren't finished.
            let files = fs::read_dir(folder).into_iter().flatten().flatten();
            for name in files.map(|file| file.file_name()) {
                let is_old = name.to_str().and_then(|name| name.strip_prefix(VAULT));
                if is_old.is_some_and(|rest| rest.starts_with(".old") || rest == ".new") {
                    forget(folder.join(name));
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use hedgewren_core::Names;

    use super::*;

    /// Everything that can be in the folder.
    const FILES: [&str; 12] = [
        "agent-files/a",
        "history/a",
        "mode",
        "relay/state",
        "remote",
        "sites/a",
        "sites/lock",
        "update/last",
        "vault",
        "vault.lock",
        "vault.new",
        "vault.old1",
    ];

    /// What is left after the browser forgot what this mode doesn't keep.
    fn left(mode: Mode) -> Vec<&'static str> {
        let place = tempfile::tempdir().unwrap();
        for file in FILES {
            let path = place.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "something").unwrap();
        }
        forget(place.path(), mode).unwrap();
        // It is fine if there is nothing to delete.
        forget(place.path(), mode).unwrap();
        FILES.into_iter().filter(|file| place.path().join(file).exists()).collect()
    }

    #[test]
    fn each_mode_deletes_what_it_says() {
        assert_eq!(left(Mode::Everyday), FILES);
        let others: Vec<_> = FILES.into_iter().filter(|file| *file != "history/a").collect();
        assert_eq!(left(Mode::ShortMemory), others);
        assert_eq!(left(Mode::CleanSlate), ["mode", "relay/state", "update/last", "vault.lock"]);
    }

    #[test]
    fn the_choice_is_there_the_next_time() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("Hedgewren");
        assert_eq!(Choice::read(&folder), Choice::default());
        let choice = Choice {
            mode: Mode::CleanSlate,
            preset: Preset::Strict,
            updates: false,
            fast_scripts: Some(false),
            route: Route { names: Names::Quad9, ..Route::default() },
        };
        choice.write(&folder).unwrap();
        assert_eq!(Choice::read(&folder), choice);
        // Nobody should lose bookmarks because a file is damaged or from a newer version.
        for text in ["", "{", r#"{"mode":"Dusk"}"#] {
            fs::write(folder.join(CHOICE), text).unwrap();
            assert_eq!(Choice::read(&folder).mode, Mode::ShortMemory);
        }
        let newer = r#"{"mode":"Everyday","route":{"names":"Carrier pigeon"}}"#;
        fs::write(folder.join(CHOICE), newer).unwrap();
        let expected = Choice { mode: Mode::Everyday, ..Choice::default() };
        assert_eq!(Choice::read(&folder), expected);
    }
}
