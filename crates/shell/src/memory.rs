//! What the browser remembers after it closes: spaces, bookmarks and settings, in one encrypted
//! file.

use std::path::PathBuf;

use hedgewren_core::{Search, Url};
use hedgewren_vault::{Error, Vault, set_aside};
use serde::{Deserialize, Deserializer, Serialize};

use crate::icon::Icon;
use crate::inks::Inks;

/// The size of the file tells how many bookmarks there are, so it only grows in steps. One step
/// has room for about ten bookmarks with an icon.
const STEP: usize = 64 * 1024;
/// A page chooses its own title, so it could be endless.
const LONGEST_NAME: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub bookmarks: Vec<Bookmark>,
    /// There is always at least one.
    spaces: Vec<Space>,
    pub search: Search,
    pub preset: Preset,
    /// Kept for older vault files; Standard mode now enables fast scripts by default.
    fast_sites: Vec<String>,
    /// The sites whose scripts the person turned the JIT off for in Standard mode.
    slow_sites: Vec<String>,
    /// Whether to look for new versions of Hedgewren.
    pub updates: bool,
    #[serde(deserialize_with = "known_look")]
    pub look: Look,
    /// The version whose news the person saw last. Before the first time, it is empty.
    pub news: String,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            spaces: vec![Space { id: 0, name: "Personal".to_owned() }],
            search: Search::default(),
            preset: Preset::default(),
            fast_sites: Vec::new(),
            slow_sites: Vec::new(),
            updates: true,
            look: Look::default(),
            news: String::new(),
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

/// What the window looks like.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub picture: Picture,
    /// Nothing means the ones that go with the picture.
    pub inks: Option<Inks>,
    pub light: Light,
    pub title: Title,
    pub side: Side,
}

/// What is behind the start page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Picture {
    /// Another one every time Hedgewren starts.
    #[default]
    Any,
    /// Always the scene with this name in `scenery.rs`.
    Always(String),
    Nothing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Light {
    Day,
    Night,
    /// What the other programs on this computer do.
    #[default]
    Computer,
}

/// What is above the address on the start page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Title {
    #[default]
    Name,
    Time,
    Nothing,
}

/// Where the sidebar is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    #[default]
    Left,
    Right,
}

/// A newer Hedgewren may have looks that this one doesn't know. Nobody should lose their bookmarks
/// over that, so the look is then the usual one.
fn known_look<'de, D: Deserializer<'de>>(file: D) -> Result<Look, D::Error> {
    let look = serde_json::Value::deserialize(file)?;
    Ok(serde_json::from_value(look).unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub address: Url,
    /// The number of its space.
    #[serde(default)]
    pub space: u32,
    /// The name of its folder. Bookmarks without one are at the top of the sidebar.
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub icon: Option<Icon>,
}

/// A group of tabs and bookmarks, for example for work. Only one is on the screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: u32,
    pub name: String,
}

impl Contents {
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return Some(Self::default());
        }
        let mut contents: Self = serde_json::from_slice(bytes).ok()?;
        if contents.spaces.is_empty() {
            contents.spaces = Self::default().spaces;
        }
        Some(contents)
    }

    fn write(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(self).expect("names, addresses and choices are text");
        bytes.resize(bytes.len().next_multiple_of(STEP), b' ');
        bytes
    }

    pub fn has_bookmark(&self, space: u32, address: &Url) -> bool {
        self.bookmarks_in(space).any(|bookmark| bookmark.address == *address)
    }

    pub fn bookmarks_in(&self, space: u32) -> impl Iterator<Item = &Bookmark> {
        self.bookmarks.iter().filter(move |bookmark| bookmark.space == space)
    }

    /// The names of the folders in a space, in order.
    pub fn folders(&self, space: u32) -> Vec<&str> {
        let folders = self.bookmarks_in(space).map(|bookmark| bookmark.folder.as_str());
        let mut folders: Vec<_> = folders.filter(|folder| !folder.is_empty()).collect();
        folders.sort_unstable();
        folders.dedup();
        folders
    }

    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    fn bookmark_mut(&mut self, space: u32, address: &Url) -> Option<&mut Bookmark> {
        let mut bookmarks = self.bookmarks.iter_mut();
        bookmarks.find(|bookmark| bookmark.space == space && bookmark.address == *address)
    }

    /// The sites whose scripts the person turned off in Standard mode.
    pub fn slow_sites(&self) -> &[String] {
        match self.preset {
            Preset::Standard => &self.slow_sites,
            Preset::Strict => &[],
        }
    }

    pub fn has_fast_scripts(&self, site: &str) -> bool {
        match self.preset {
            Preset::Standard => !self.slow_sites.iter().any(|other| other == site),
            Preset::Strict => false,
        }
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

    pub fn open_at(path: PathBuf) -> Self {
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

    /// Whether a change is still there the next time. Without Windows, only a passphrase can
    /// protect the file, so nothing is saved until there is one.
    pub fn lasts(&self) -> bool {
        self.is_open() && (cfg!(windows) || self.has_passphrase())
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

    /// Adds a bookmark, or removes the one that is there.
    pub fn toggle_bookmark(&mut self, space: u32, name: &str, address: &Url, icon: Option<Icon>) {
        let remove = self.contents.has_bookmark(space, address);
        self.change(|contents| {
            contents
                .bookmarks
                .retain(|bookmark| bookmark.space != space || bookmark.address != *address);
            if !remove {
                contents.bookmarks.push(Bookmark {
                    name: short(name),
                    address: address.clone(),
                    space,
                    folder: String::new(),
                    icon,
                });
            }
        });
    }

    /// Puts a bookmark into a folder, or at the top if the folder has no name.
    pub fn move_bookmark(&mut self, space: u32, address: &Url, folder: &str) {
        self.change(|contents| {
            if let Some(bookmark) = contents.bookmark_mut(space, address) {
                bookmark.folder = short(folder);
            }
        });
    }

    /// Gives an icon to the bookmarks of this address that have none.
    pub fn add_icon(&mut self, address: &Url, icon: &Icon) {
        let needs_it =
            |bookmark: &Bookmark| bookmark.icon.is_none() && bookmark.address == *address;
        if self.contents.bookmarks.iter().any(needs_it) {
            self.change(|contents| {
                for bookmark in contents.bookmarks.iter_mut().filter(|other| needs_it(other)) {
                    bookmark.icon = Some(icon.clone());
                }
            });
        }
    }

    /// Renames a folder. If the new name is empty, its bookmarks go to the top.
    pub fn rename_folder(&mut self, space: u32, folder: &str, name: &str) {
        self.change(|contents| {
            for bookmark in &mut contents.bookmarks {
                if bookmark.space == space && bookmark.folder == folder {
                    bookmark.folder = short(name);
                }
            }
        });
    }

    /// Adds a space and returns its number, or nothing while the file is locked.
    pub fn add_space(&mut self) -> Option<u32> {
        self.change(|contents| {
            let id = contents.spaces.iter().map(|space| space.id).max().map_or(0, |id| id + 1);
            let name = format!("Space {}", contents.spaces.len() + 1);
            contents.spaces.push(Space { id, name });
        });
        self.contents.spaces.last().filter(|_| self.is_open()).map(|space| space.id)
    }

    pub fn rename_space(&mut self, id: u32, name: &str) {
        self.change(|contents| {
            if let Some(space) = contents.spaces.iter_mut().find(|space| space.id == id) {
                space.name = short(name);
            }
        });
    }

    /// Removes a space, unless it is the last one. Its bookmarks go to the first space that is
    /// left, and the ones without a folder get one with the name of the old space.
    pub fn remove_space(&mut self, id: u32) {
        self.change(|contents| {
            let Some(next) = contents.spaces.iter().find(|space| space.id != id) else { return };
            let next = next.id;
            let Some(index) = contents.spaces.iter().position(|space| space.id == id) else {
                return;
            };
            let old = contents.spaces.remove(index);
            let (moving, mut staying): (Vec<_>, Vec<_>) =
                contents.bookmarks.drain(..).partition(|bookmark| bookmark.space == id);
            for mut bookmark in moving {
                bookmark.space = next;
                if bookmark.folder.is_empty() {
                    bookmark.folder.clone_from(&old.name);
                }
                let is_there =
                    |other: &Bookmark| other.space == next && other.address == bookmark.address;
                if !staying.iter().any(is_there) {
                    staying.push(bookmark);
                }
            }
            contents.bookmarks = staying;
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

    pub fn set_look(&mut self, look: Look) {
        self.change(|contents| contents.look = look);
    }

    /// Remembers which news the person saw.
    pub fn set_news(&mut self, version: &str) {
        self.change(|contents| version.clone_into(&mut contents.news));
    }

    pub fn set_fast_scripts(&mut self, site: &str, allowed: bool) {
        self.change(|contents| {
            contents.slow_sites.retain(|other| other != site);
            if !allowed {
                contents.slow_sites.push(site.to_owned());
                contents.slow_sites.sort();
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

fn short(name: &str) -> String {
    name.trim().chars().take(LONGEST_NAME).collect()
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
        memory.toggle_bookmark(0, "Zero", &address(0), None);
        assert_eq!(memory.problem().is_none(), cfg!(windows));
        assert!(memory.contents().has_bookmark(0, &address(0)));
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        assert!(memory.problem().is_none());

        memory.toggle_bookmark(0, &"One".repeat(1000), &address(1), None);
        memory.toggle_bookmark(0, "Zero", &address(0), None);
        memory.set_search(Search::Mojeek);
        memory.set_fast_scripts("example.org", false);
        memory.set_fast_scripts("example.com", false);
        memory.set_fast_scripts("example.org", true);
        let expected = memory.contents().clone();
        assert_eq!(expected.bookmarks.len(), 1);
        assert_eq!(expected.bookmarks[0].name.len(), LONGEST_NAME);

        let mut memory = Memory::open_at(path.clone());
        assert!(matches!(memory.problem(), Some(Error::Locked)));
        memory.toggle_bookmark(0, "Two", &address(2), None);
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
            Contents { slow_sites: vec!["example.org".to_owned()], ..Contents::default() };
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
        first.toggle_bookmark(0, "One", &address(1), None);
        second.toggle_bookmark(0, "Two", &address(2), None);
        assert_eq!(second.contents().bookmarks.len(), 2);

        first.set_passphrase(Some("another passphrase")).unwrap();
        second.toggle_bookmark(0, "Three", &address(3), None);
        assert!(matches!(second.problem(), Some(Error::Locked)));
    }

    #[test]
    fn the_size_of_the_file_says_little() {
        let mut contents = Contents::default();
        let empty = contents.write().len();
        contents.bookmarks.push(Bookmark {
            name: "One".to_owned(),
            address: address(1),
            space: 0,
            folder: String::new(),
            icon: Some(Icon::filled(7)),
        });
        assert_eq!(contents.write().len(), empty);
        assert_eq!(Contents::read(&contents.write()), Some(contents));
    }

    /// A memory that is open, whether or not it can save.
    fn memory() -> (tempfile::TempDir, Memory) {
        let folder = tempfile::tempdir().unwrap();
        let memory = Memory::open_at(folder.path().join("vault"));
        assert!(memory.is_open());
        (folder, memory)
    }

    #[test]
    fn files_from_before_there_were_spaces_still_open() {
        let old = br#"{"bookmarks":[{"name":"One","address":"https://site1.example/"}]}  "#;
        let contents = Contents::read(old).unwrap();
        assert_eq!(contents.spaces(), Contents::default().spaces());
        assert!(contents.has_bookmark(0, &address(1)));
        assert_eq!(Contents::read(br#"{"spaces":[]}"#), Some(Contents::default()));
    }

    #[test]
    fn an_unknown_look_loses_nothing_else() {
        let look = Look { inks: Some(Inks::Sloe), light: Light::Night, ..Look::default() };
        let contents = Contents { look, ..Contents::default() };
        assert_eq!(Contents::read(&contents.write()), Some(contents));
        let newer = br#"{"look":{"light":"Dusk"},"bookmarks":[{"name":"One","address":"https://site1.example/"}]}"#;
        let contents = Contents::read(newer).unwrap();
        assert_eq!(contents.look, Look::default());
        assert!(contents.has_bookmark(0, &address(1)));
    }

    #[test]
    fn folders_exist_as_long_as_something_is_in_them() {
        let (_folder, mut memory) = memory();
        for number in 0..3 {
            memory.toggle_bookmark(0, "Name", &address(number), None);
        }
        memory.move_bookmark(0, &address(1), "Work");
        memory.move_bookmark(0, &address(2), " Games ");
        assert_eq!(memory.contents().folders(0), ["Games", "Work"]);
        memory.rename_folder(0, "Games", "Work");
        assert_eq!(memory.contents().folders(0), ["Work"]);
        memory.rename_folder(0, "Work", "");
        assert!(memory.contents().folders(0).is_empty());
        assert_eq!(memory.contents().bookmarks_in(0).count(), 3);
    }

    #[test]
    fn removing_a_space_loses_no_bookmark() {
        let (_folder, mut memory) = memory();
        memory.toggle_bookmark(0, "Here", &address(0), None);
        let work = memory.add_space().unwrap();
        memory.rename_space(work, "Work");
        for number in 0..3 {
            memory.toggle_bookmark(work, "There", &address(number), None);
        }
        memory.move_bookmark(work, &address(2), "Games");
        memory.remove_space(work);
        let contents = memory.contents();
        assert_eq!(contents.spaces().len(), 1);
        assert_eq!(contents.folders(0), ["Games", "Work"]);
        assert_eq!(contents.bookmarks_in(0).count(), 3);
        // The last one stays.
        memory.remove_space(0);
        assert_eq!(memory.contents().spaces().len(), 1);
    }

    #[test]
    fn a_bookmark_keeps_its_first_icon() {
        let (_folder, mut memory) = memory();
        memory.toggle_bookmark(0, "One", &address(1), None);
        memory.add_icon(&address(1), &Icon::filled(1));
        memory.add_icon(&address(1), &Icon::filled(2));
        assert_eq!(memory.contents().bookmarks[0].icon, Some(Icon::filled(1)));
    }
}
