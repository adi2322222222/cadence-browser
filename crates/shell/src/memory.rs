//! What the browser remembers after it closes: bookmarks and settings, in one encrypted file.

use std::path::PathBuf;

use hedgewren_core::{Search, Url};
use hedgewren_vault::{Error, Vault, set_aside};
use serde::{Deserialize, Serialize};

/// The size of the file tells how many bookmarks there are, so it only grows in steps.
const STEP: usize = 4096;
/// A page chooses its own title, so it could be endless.
const LONGEST_NAME: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub bookmarks: Vec<Bookmark>,
    pub search: Search,
    pub preset: Preset,
    /// The sites whose scripts may use the JIT.
    fast_sites: Vec<String>,
    /// Whether to look for new versions of Hedgewren.
    pub updates: bool,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            search: Search::default(),
            preset: Preset::default(),
            fast_sites: Vec::new(),
            updates: true,
        }
    }
}

/// How much the browser gives up for safety. There are only two, because every other switch would
/// make people easier to tell apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Standard,
    /// No site gets the JIT, and pages see only a rounded window size.
    Strict,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub address: Url,
}

impl Contents {
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() { Some(Self::default()) } else { serde_json::from_slice(bytes).ok() }
    }

    fn write(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(self).expect("names, addresses and choices are text");
        bytes.resize(bytes.len().next_multiple_of(STEP), b' ');
        bytes
    }

    pub fn has_bookmark(&self, address: &Url) -> bool {
        self.bookmarks.iter().any(|bookmark| bookmark.address == *address)
    }

    /// The sites whose scripts may use the JIT now.
    pub fn fast_sites(&self) -> &[String] {
        match self.preset {
            Preset::Standard => &self.fast_sites,
            Preset::Strict => &[],
        }
    }

    pub fn has_fast_scripts(&self, site: &str) -> bool {
        self.fast_sites().iter().any(|other| other == site)
    }
}

pub struct Memory {
    path: PathBuf,
    /// Missing if the file can't be opened. `problem` says why.
    vault: Option<Vault>,
    contents: Contents,
    /// With an open file, this is why the last change isn't in it.
    problem: Option<Error>,
}

impl Memory {
    /// Opens the file of this person.
    pub fn open() -> Self {
        // On Windows, this folder stays on this computer. A key from Windows does too.
        let folder = dirs::data_local_dir().unwrap_or_default();
        Self::open_at(folder.join("Hedgewren").join("vault"))
    }

    fn open_at(path: PathBuf) -> Self {
        let mut memory = Self { path, vault: None, contents: Contents::default(), problem: None };
        memory.load(None);
        memory
    }

    fn load(&mut self, passphrase: Option<&str>) {
        let result = Vault::open(&self.path, passphrase)
            .and_then(|(vault, bytes)| Ok((vault, Contents::read(&bytes).ok_or(Error::Damaged)?)));
        match result {
            Ok((vault, contents)) => {
                self.vault = Some(vault);
                self.contents = contents;
                self.problem = None;
            }
            Err(error) => self.close(error),
        }
    }

    fn close(&mut self, why: Error) {
        self.vault = None;
        self.contents = Contents::default();
        self.problem = Some(why);
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    pub fn is_open(&self) -> bool {
        self.vault.is_some()
    }

    pub fn problem(&self) -> Option<&Error> {
        self.problem.as_ref()
    }

    /// Opens a locked file. If it stays locked, the passphrase was wrong.
    pub fn unlock(&mut self, passphrase: &str) {
        self.load(Some(passphrase));
    }

    /// Begins with nothing. The file that couldn't be opened stays next to the new one.
    pub fn start_over(&mut self) {
        match set_aside(&self.path) {
            Ok(_) => self.load(None),
            Err(error) => self.problem = Some(error.into()),
        }
    }

    pub fn toggle_bookmark(&mut self, name: &str, address: &Url) {
        let remove = self.contents.has_bookmark(address);
        let name: String = name.chars().take(LONGEST_NAME).collect();
        self.change(|contents| {
            contents.bookmarks.retain(|bookmark| bookmark.address != *address);
            if !remove {
                contents.bookmarks.push(Bookmark { name, address: address.clone() });
            }
        });
    }

    pub fn set_search(&mut self, search: Search) {
        self.change(|contents| contents.search = search);
    }

    pub fn set_preset(&mut self, preset: Preset) {
        self.change(|contents| contents.preset = preset);
    }

    pub fn set_updates(&mut self, allowed: bool) {
        self.change(|contents| contents.updates = allowed);
    }

    pub fn set_fast_scripts(&mut self, site: &str, allowed: bool) {
        self.change(|contents| {
            contents.fast_sites.retain(|other| other != site);
            if allowed {
                contents.fast_sites.push(site.to_owned());
                contents.fast_sites.sort();
            }
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Contents)) {
        let Some(vault) = &self.vault else { return };
        let mut new = self.contents.clone();
        let is_saved = self.problem.is_none();
        let result = vault.change(|bytes| {
            if is_saved {
                // Another browser may have added something since we read the file.
                new = Contents::read(bytes)?;
            }
            change(&mut new);
            Some(new.write())
        });
        match result {
            Ok(_) => {
                self.contents = new;
                self.problem = None;
            }
            // Another browser set a new passphrase, or something else changed the file.
            Err(error @ (Error::Locked | Error::Damaged | Error::OtherAccount)) => {
                self.close(error);
            }
            Err(error) => {
                self.contents = new;
                self.problem = Some(error);
            }
        }
    }

    pub fn has_passphrase(&self) -> bool {
        self.vault.as_ref().is_some_and(Vault::has_passphrase)
    }

    pub fn is_passphrase(&self, passphrase: &str) -> bool {
        self.vault.as_ref().is_some_and(|vault| vault.is_passphrase(passphrase))
    }

    pub fn set_passphrase(&mut self, passphrase: Option<&str>) -> Result<(), Error> {
        let Some(vault) = &mut self.vault else { return Err(Error::Locked) };
        vault.set_passphrase(passphrase)?;
        if self.problem.is_some() {
            // Now there may be a way to save what we have.
            self.change(|_| {});
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery staple";

    fn address(number: usize) -> Url {
        Url::parse(&format!("https://site{number}.example/")).unwrap()
    }

    #[test]
    fn bookmarks_and_settings_are_there_the_next_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("vault");
        let mut memory = Memory::open_at(path.clone());
        assert_eq!(memory.contents(), &Contents::default());
        // Without a passphrase, only Windows can protect the file.
        memory.toggle_bookmark("Zero", &address(0));
        assert_eq!(memory.problem().is_none(), cfg!(windows));
        assert!(memory.contents().has_bookmark(&address(0)));
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        assert!(memory.problem().is_none());

        memory.toggle_bookmark(&"One".repeat(1000), &address(1));
        memory.toggle_bookmark("Zero", &address(0));
        memory.set_search(Search::Mojeek);
        memory.set_fast_scripts("example.org", true);
        memory.set_fast_scripts("example.com", true);
        memory.set_fast_scripts("example.org", false);
        let expected = memory.contents().clone();
        assert_eq!(expected.bookmarks.len(), 1);
        assert_eq!(expected.bookmarks[0].name.len(), LONGEST_NAME);

        let mut memory = Memory::open_at(path.clone());
        assert!(matches!(memory.problem(), Some(Error::Locked)));
        memory.toggle_bookmark("Two", &address(2));
        memory.unlock("wrong");
        assert!(!memory.is_open());
        memory.unlock(PASSPHRASE);
        assert_eq!(memory.contents(), &expected);

        std::fs::write(&path, "damaged").unwrap();
        let mut memory = Memory::open_at(path);
        assert!(matches!(memory.problem(), Some(Error::Damaged)));
        memory.start_over();
        assert!(memory.is_open());
        assert_eq!(memory.contents(), &Contents::default());
    }

    #[test]
    fn strict_lets_no_site_use_the_jit() {
        let mut contents =
            Contents { fast_sites: vec!["example.com".to_owned()], ..Contents::default() };
        assert!(contents.has_fast_scripts("example.com"));
        assert!(!contents.has_fast_scripts("example.org"));
        contents.preset = Preset::Strict;
        assert!(!contents.has_fast_scripts("example.com"));
    }

    #[test]
    fn two_browsers_share_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("vault");
        let mut first = Memory::open_at(path.clone());
        first.set_passphrase(Some(PASSPHRASE)).unwrap();
        let mut second = Memory::open_at(path);
        second.unlock(PASSPHRASE);
        first.toggle_bookmark("One", &address(1));
        second.toggle_bookmark("Two", &address(2));
        assert_eq!(second.contents().bookmarks.len(), 2);

        first.set_passphrase(Some("another passphrase")).unwrap();
        second.toggle_bookmark("Three", &address(3));
        assert!(matches!(second.problem(), Some(Error::Locked)));
    }

    #[test]
    fn the_size_of_the_file_says_little() {
        let mut contents = Contents::default();
        let empty = contents.write().len();
        contents.bookmarks.push(Bookmark { name: "One".to_owned(), address: address(1) });
        assert_eq!(contents.write().len(), empty);
        assert_eq!(Contents::read(&contents.write()), Some(contents));
    }
}
