//! What the browser remembers after it closes: spaces, bookmarks and settings, in one encrypted
//! file. The file also has the key for the history and for what websites stored.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use hedgewren_core::{Preset, Route, Search, Url};
use hedgewren_vault::{Error, FolderKey, Vault, delete, set_aside};
use serde::{Deserialize, Deserializer, Serialize};

use crate::icon::Icon;
use crate::inks::Inks;
use crate::mode::{self, Choice, HISTORY, Mode, SITES, VAULT};
use crate::tally::Tally;

/// The size of the file tells how many bookmarks there are, so it only grows in steps. One step
/// has room for about ten bookmarks with an icon.
const STEP: usize = 64 * 1024;
/// A page chooses its own title, so it could be endless.
const LONGEST_NAME: usize = 200;
/// How long the numbers of what was blocked wait until they are in the file. If the browser crashes,
/// that much is lost.
const TALLY_WAIT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub bookmarks: Vec<Bookmark>,
    /// There is always at least one.
    spaces: Vec<Space>,
    /// Every folder that a bookmark is in, and the empty ones.
    folders: Vec<Folder>,
    pub search: Search,
    pub preset: Preset,
    /// The websites where the protection is off.
    open_sites: Vec<String>,
    /// The way to the internet.
    pub route: Route,
    /// Whether sites that the person comes back to get faster scripts. In files from before 0.0.8, the
    /// preset decided that.
    fast_scripts: Option<bool>,
    /// The sites whose scripts may use the JIT because the person said so.
    fast_sites: Vec<String>,
    /// The sites whose scripts may not, however often the person comes back.
    slow_sites: Vec<String>,
    /// The websites that agents from afar may always use in real tabs, in the order of the alphabet.
    agent_sites: Vec<String>,
    /// Whether to look for new versions of Hedgewren.
    pub updates: bool,
    #[serde(deserialize_with = "known_look")]
    pub look: Look,
    /// Whether the person says for every file where it goes.
    pub asks_where: bool,
    /// Whether the tabs of the last time open again. This works only where the history stays.
    pub opens_tabs_again: bool,
    /// Whether the pages of tabs end that nobody looks at. They load again once someone does.
    pub tabs_sleep: bool,
    /// The version whose news the person saw last. Before the first time, it is empty.
    pub news: String,
    /// What was blocked until the last change of the file. [`Memory::tally`] knows all of it.
    tally: Tally,
    /// Opens the files of [`Place`]. There is none before the first one.
    key: Option<FolderKey>,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            spaces: vec![Space { id: 0, name: "Personal".to_owned() }],
            folders: Vec::new(),
            search: Search::default(),
            preset: Preset::default(),
            open_sites: Vec::new(),
            route: Route::default(),
            fast_scripts: None,
            fast_sites: Vec::new(),
            slow_sites: Vec::new(),
            agent_sites: Vec::new(),
            updates: true,
            look: Look::default(),
            asks_where: false,
            opens_tabs_again: false,
            tabs_sleep: true,
            news: String::new(),
            tally: Tally::default(),
            key: None,
        }
    }
}

/// Where the history goes, and what websites stored.
#[derive(Clone, PartialEq)]
pub struct Place {
    pub sites: PathBuf,
    pub history: PathBuf,
    pub key: FolderKey,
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
    pub birds: Flock,
    pub bar: Bar,
    pub side: Side,
    /// Whether there is no sidebar until someone asks for it.
    pub hides_sidebar: bool,
    /// Whether the sidebar leaves out its picture.
    pub hides_strip: bool,
    /// Whether the sidebar leaves out the websites that someone opened last.
    pub hides_recent: bool,
    /// Whether everything changes at once, without moving dots.
    pub is_still: bool,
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

impl Light {
    /// `is_dark` says whether the other programs are dark.
    pub fn is_night(self, is_dark: bool) -> bool {
        match self {
            Self::Day => false,
            Self::Night => true,
            Self::Computer => is_dark,
        }
    }
}

/// What is above the address on the start page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Title {
    #[default]
    Name,
    Time,
    Nothing,
}

/// Which birds sit on the start page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flock {
    #[default]
    Both,
    Bluebird,
    BlueTit,
    Nobody,
}

impl Flock {
    /// Whether the bluebird is there, which is the first one, or the blue tit.
    pub fn has(self, number: usize) -> bool {
        match self {
            Self::Both => true,
            Self::Bluebird => number == 0,
            Self::BlueTit => number == 1,
            Self::Nobody => false,
        }
    }
}

/// Where the address of a page is, which is also where someone searches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bar {
    #[default]
    Top,
    /// While the sidebar is hidden, it is at the top.
    Sidebar,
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
    /// The name of its folder. Bookmarks without one are above all folders.
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub icon: Option<Icon>,
}

/// A page that someone wants to keep as a bookmark.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: String,
    pub address: Url,
    pub icon: Option<Icon>,
}

/// A group of bookmarks in a space. People know it as a folio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    /// No other folder in the space has the same one.
    pub name: String,
    /// The number of its space.
    space: u32,
    /// Whether the sidebar shows what is in it.
    pub is_open: bool,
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
        // Until 0.0.8, whoever chose strict protection chose to do without faster scripts.
        if contents.fast_scripts.is_none() && contents.preset == Preset::Strict {
            contents.fast_scripts = Some(false);
            contents.fast_sites.clear();
        }
        // Until 0.0.3, a folder was only a name on its bookmarks.
        let mut used: Vec<_> = contents.bookmarks.iter().map(Bookmark::place).collect();
        used.sort_unstable();
        for (space, folder) in used {
            contents.add_folder(space, &folder);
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

    /// The folders in a space, in the order in which someone made them.
    pub fn folders(&self, space: u32) -> impl Iterator<Item = &Folder> {
        self.folders.iter().filter(move |folder| folder.space == space)
    }

    fn folder_mut(&mut self, space: u32, name: &str) -> Option<&mut Folder> {
        self.folders.iter_mut().find(|folder| folder.space == space && folder.name == name)
    }

    /// Makes a folder, unless there is one with this name or the name is empty.
    fn add_folder(&mut self, space: u32, name: &str) {
        if !name.is_empty() && self.folder_mut(space, name).is_none() {
            self.folders.push(Folder { name: name.to_owned(), space, is_open: false });
        }
    }

    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    /// The websites where the protection is off, in the order of the alphabet.
    pub fn open_sites(&self) -> &[String] {
        &self.open_sites
    }

    /// The websites that agents from afar may always use in real tabs.
    pub fn agent_sites(&self) -> &[String] {
        &self.agent_sites
    }

    /// Takes back what a hidden window must not have.
    fn stay_hidden(&mut self) {
        self.preset = Preset::Strict;
        self.fast_scripts = Some(false);
        self.fast_sites.clear();
        self.updates = false;
        self.route = Route { is_hidden: true, ..Route::default() };
    }

    /// Whether sites that the person comes back to get faster scripts.
    pub fn has_fast_scripts(&self) -> bool {
        self.fast_scripts.unwrap_or(self.preset == Preset::Standard)
    }
}

impl Bookmark {
    /// Its space and its folder.
    fn place(&self) -> (u32, String) {
        (self.space, self.folder.clone())
    }
}

pub struct Memory {
    folder: PathBuf,
    /// What the file next to the encrypted one says.
    choice: Choice,
    /// Missing if the file can't be opened. `problem` says why.
    vault: Option<Vault>,
    contents: Contents,
    /// The sites that the person came back to. They are kept with the history and not in this file.
    familiar: Vec<String>,
    /// What was blocked since the file has the numbers, and since when that is.
    fresh: Tally,
    written: Instant,
    /// With an open file, this is why the last change isn't in it.
    problem: Option<Error>,
    /// Why something that should be gone is still there.
    leftover: Option<io::Error>,
    /// Whether this is for a hidden window. Then some settings are always the same.
    is_hidden: bool,
}

impl Memory {
    /// Opens the file of this person, or forgets it, whatever they chose.
    pub fn open() -> Self {
        Self::open_at(mode::folder())
    }

    pub fn open_at(folder: PathBuf) -> Self {
        let choice = Choice::read(&folder);
        let mut memory = Self {
            leftover: mode::forget(&folder, choice.mode).err(),
            choice,
            vault: None,
            contents: Contents::default(),
            familiar: Vec::new(),
            fresh: Tally::default(),
            written: Instant::now(),
            problem: None,
            folder,
            is_hidden: false,
        };
        if memory.choice.mode == Mode::CleanSlate {
            memory.vault = Some(Vault::new(&memory.folder.join(VAULT)));
            let Choice { preset, updates, fast_scripts, route, .. } = memory.choice.clone();
            memory.contents =
                Contents { preset, updates, fast_scripts, route, ..Contents::default() };
        } else {
            memory.load(None);
        }
        memory
    }

    /// For a hidden window. It knows nothing of what the other windows remember, and forgets
    /// everything. `folder` is a temporary one.
    pub fn hidden(folder: PathBuf) -> Self {
        let choice = Choice { mode: Mode::CleanSlate, ..Choice::default() };
        let look = Look {
            // Nobody should mix it up with another window.
            picture: Picture::Nothing,
            inks: Some(Inks::Sloe),
            light: Light::Night,
            birds: Flock::Nobody,
            hides_strip: true,
            ..Look::default()
        };
        let mut contents = Contents { look, ..Contents::default() };
        contents.stay_hidden();
        Self {
            vault: Some(Vault::new(&folder.join(VAULT))),
            folder,
            choice,
            contents,
            familiar: Vec::new(),
            fresh: Tally::default(),
            written: Instant::now(),
            problem: None,
            leftover: None,
            is_hidden: true,
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }

    fn load(&mut self, passphrase: Option<&str>) {
        let result = Vault::open(&self.folder.join(VAULT), passphrase)
            .and_then(|(vault, bytes)| Ok((vault, Contents::read(&bytes).ok_or(Error::Damaged)?)));
        match result {
            Ok((vault, contents)) => {
                self.vault = Some(vault);
                self.contents = contents;
                if self.contents.route == Route::default() {
                    // Maybe nothing protects the encrypted file here, so it is empty.
                    self.contents.route = self.choice.route.clone();
                }
                self.problem = None;
            }
            Err(error) => self.close(error),
        }
    }

    fn close(&mut self, why: Error) {
        self.vault = None;
        // Nothing may go around the proxy, only because the file is locked or damaged.
        self.contents = Contents { route: self.choice.route.clone(), ..Contents::default() };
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
        let is_protected = cfg!(windows) || self.has_passphrase();
        self.is_open() && self.mode() != Mode::CleanSlate && is_protected
    }

    pub fn mode(&self) -> Mode {
        self.choice.mode
    }

    /// Changes what stays the next time. Nothing is deleted before the browser closes, so the
    /// person can still change their mind.
    pub fn set_mode(&mut self, mode: Mode) {
        if !self.is_open() || mode == self.mode() || self.is_hidden {
            return;
        }
        let was = self.mode();
        self.write_choice(mode);
        if self.mode() != mode {
            return;
        }
        if was == Mode::CleanSlate {
            // Until now, nothing was saved.
            self.save(false, |_| {});
        } else if mode == Mode::CleanSlate {
            // From now on, nothing has to be.
            self.problem = None;
        }
    }

    /// Writes down what the browser has to know before the encrypted file is open.
    fn write_choice(&mut self, mode: Mode) {
        let Contents { preset, updates, fast_scripts, .. } = self.contents;
        let route = mode::without_password(&self.contents.route);
        let choice = Choice { mode, preset, updates, fast_scripts, route };
        if choice == self.choice {
            return;
        }
        match choice.write(&self.folder) {
            Ok(()) => self.choice = choice,
            Err(error) => self.problem = Some(error.into()),
        }
    }

    /// Where the history goes, and what websites stored. Returns nothing if that can't last.
    pub fn place(&mut self) -> Option<Place> {
        if !self.lasts() {
            return None;
        }
        if self.contents.key.is_none() {
            self.change(|contents| {
                // Another browser may have made one since we read the file.
                contents.key.get_or_insert_with(FolderKey::random);
            });
        }
        let key = self.contents.key.clone()?;
        Some(Place { sites: self.folder.join(SITES), history: self.folder.join(HISTORY), key })
    }

    /// Why something that should be gone is still there.
    pub fn leftover(&self) -> Option<&io::Error> {
        self.leftover.as_ref()
    }

    /// Forgets what doesn't stay. After this, nothing may be saved any more.
    pub fn end(&self) {
        // Another window may have changed it.
        let mode = Choice::read(&self.folder).mode;
        if let Err(error) = mode::forget(&self.folder, mode) {
            // The next start tries it again, and tells the person if it doesn't work then either.
            eprintln!("hedgewren: can't delete everything: {error}");
        }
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
        match set_aside(&self.folder.join(VAULT)) {
            Ok(_) => {
                // Without their key, nobody can open these.
                for name in [SITES, HISTORY] {
                    if let Err(error) = delete(&self.folder.join(name)) {
                        eprintln!("hedgewren: can't delete the folder {name}: {error}");
                    }
                }
                self.load(None);
            }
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

    /// Puts a bookmark into a folder, or above all folders if the name is empty. If there is no such
    /// bookmark or no such folder yet, there is afterwards.
    pub fn keep(&mut self, space: u32, page: &Kept, folder: &str) {
        let folder = short(folder);
        self.change(|contents| {
            contents.add_folder(space, &folder);
            // Whoever puts something there wants to see it there.
            if let Some(folder) = contents.folder_mut(space, &folder) {
                folder.is_open = true;
            }
            let is_it = |other: &Bookmark| other.space == space && other.address == page.address;
            let bookmark = match contents.bookmarks.iter().position(is_it) {
                Some(index) if contents.bookmarks[index].folder == folder => return,
                Some(index) => Bookmark { folder, ..contents.bookmarks.remove(index) },
                None => {
                    let Kept { name, address, icon } = page.clone();
                    Bookmark { name: short(&name), address, space, folder, icon }
                }
            };
            contents.bookmarks.push(bookmark);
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

    /// Makes an empty folder and returns its name, or nothing while the file is locked.
    pub fn add_folder(&mut self, space: u32) -> Option<String> {
        let is_free = |name: &String| self.contents.folders(space).all(|other| other.name != *name);
        let mut names = (1..).map(|number| match number {
            1 => "Folio".to_owned(),
            _ => format!("Folio {number}"),
        });
        let name = names.find(is_free).filter(|_| self.is_open())?;
        self.change(|contents| {
            contents.add_folder(space, &name);
            if let Some(folder) = contents.folder_mut(space, &name) {
                folder.is_open = true;
            }
        });
        Some(name)
    }

    /// Shows what is in a folder, or hides it.
    pub fn toggle_folder(&mut self, space: u32, folder: &str) {
        self.change(|contents| {
            if let Some(folder) = contents.folder_mut(space, folder) {
                folder.is_open = !folder.is_open;
            }
        });
    }

    /// Renames a folder. If another one has that name, the two become one.
    pub fn rename_folder(&mut self, space: u32, folder: &str, name: &str) {
        let name = short(name);
        if !name.is_empty() && name != folder {
            self.move_folder(space, folder, &name);
        }
    }

    /// Removes a folder. Its bookmarks stay, above all folders.
    pub fn remove_folder(&mut self, space: u32, folder: &str) {
        self.move_folder(space, folder, "");
    }

    fn move_folder(&mut self, space: u32, folder: &str, name: &str) {
        self.change(|contents| {
            for bookmark in &mut contents.bookmarks {
                if bookmark.space == space && bookmark.folder == folder {
                    name.clone_into(&mut bookmark.folder);
                }
            }
            if name.is_empty() || contents.folder_mut(space, name).is_some() {
                contents.folders.retain(|other| other.space != space || other.name != folder);
            } else if let Some(folder) = contents.folder_mut(space, folder) {
                name.clone_into(&mut folder.name);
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

    /// Removes a space, unless it is the last one. Its bookmarks and folders go to the first space
    /// that is left, and bookmarks without a folder get one with the name of the old space.
    pub fn remove_space(&mut self, id: u32) {
        self.change(|contents| {
            let Some(next) = contents.spaces.iter().find(|space| space.id != id) else { return };
            let next = next.id;
            let Some(index) = contents.spaces.iter().position(|space| space.id == id) else {
                return;
            };
            let old = contents.spaces.remove(index);
            let folders = std::mem::take(&mut contents.folders);
            let (moving, staying): (Vec<_>, Vec<_>) =
                folders.into_iter().partition(|folder| folder.space == id);
            contents.folders = staying;
            for folder in moving {
                contents.add_folder(next, &folder.name);
            }
            let (moving, mut staying): (Vec<_>, Vec<_>) =
                contents.bookmarks.drain(..).partition(|bookmark| bookmark.space == id);
            for mut bookmark in moving {
                bookmark.space = next;
                if bookmark.folder.is_empty() {
                    bookmark.folder.clone_from(&old.name);
                    contents.add_folder(next, &old.name);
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
        self.change(|contents| {
            // From now on, the one has nothing to do with the other.
            contents.fast_scripts = Some(contents.has_fast_scripts());
            contents.preset = preset;
        });
    }

    /// Turns the protection off or on for a website.
    pub fn set_open(&mut self, site: &str, is_open: bool) {
        self.change(|contents| {
            contents.open_sites.retain(|other| other != site);
            if is_open {
                contents.open_sites.push(site.to_owned());
                contents.open_sites.sort_unstable();
            }
        });
    }

    /// Lets agents from afar always use a website in real tabs, or not any more.
    pub fn set_agent_site(&mut self, site: &str, allowed: bool) {
        self.change(|contents| {
            contents.agent_sites.retain(|other| other != site);
            if allowed {
                contents.agent_sites.push(site.to_owned());
                contents.agent_sites.sort_unstable();
            }
        });
    }

    pub fn set_route(&mut self, route: Route) {
        self.change(|contents| contents.route = route);
    }

    /// Whether sites that the person comes back to get faster scripts.
    pub fn set_fast_scripts_again(&mut self, allowed: bool) {
        self.change(|contents| contents.fast_scripts = Some(allowed));
    }

    pub fn set_updates(&mut self, allowed: bool) {
        self.change(|contents| contents.updates = allowed);
    }

    pub fn set_asks_where(&mut self, asks: bool) {
        self.change(|contents| contents.asks_where = asks);
    }

    pub fn set_opens_tabs_again(&mut self, opens: bool) {
        self.change(|contents| contents.opens_tabs_again = opens);
    }

    pub fn set_tabs_sleep(&mut self, sleep: bool) {
        self.change(|contents| contents.tabs_sleep = sleep);
    }

    /// Whether the tabs that are open now open again the next time.
    pub fn keeps_tabs(&self) -> bool {
        self.contents.opens_tabs_again && self.mode() == Mode::Everyday && self.lasts()
    }

    pub fn set_look(&mut self, look: Look) {
        self.change(|contents| contents.look = look);
    }

    /// What was blocked in all this time.
    pub fn tally(&self) -> Tally {
        let mut all = self.contents.tally.clone();
        all.add(&self.fresh);
        all
    }

    /// Where to count what is blocked now. Nothing has to be written for that.
    pub fn counts(&mut self) -> &mut Tally {
        &mut self.fresh
    }

    /// Writes the numbers down if the last time is long ago.
    pub fn write_tally_if_due(&mut self) {
        if self.written.elapsed() > TALLY_WAIT {
            self.write_tally();
        }
    }

    pub fn write_tally(&mut self) {
        self.written = Instant::now();
        // Nobody should see a message about a file only because something was blocked.
        if self.lasts() && self.problem.is_none() && !self.fresh.is_empty() {
            let fresh = std::mem::take(&mut self.fresh);
            self.change(|contents| contents.tally.add(&fresh));
        }
    }

    /// Begins to count at zero again.
    pub fn forget_tally(&mut self) {
        self.fresh = Tally::default();
        self.change(|contents| contents.tally = Tally::default());
    }

    /// Remembers which news the person saw.
    pub fn set_news(&mut self, version: &str) {
        self.change(|contents| version.clone_into(&mut contents.news));
    }

    pub fn set_fast_scripts(&mut self, site: &str, allowed: bool) {
        self.change(|contents| {
            contents.fast_sites.retain(|other| other != site);
            contents.slow_sites.retain(|other| other != site);
            let sites = if allowed { &mut contents.fast_sites } else { &mut contents.slow_sites };
            sites.push(site.to_owned());
        });
    }

    /// Sets which sites the person came back to.
    pub fn set_familiar(&mut self, sites: Vec<String>) {
        self.familiar = sites;
    }

    /// The sites that the person came back to, if that says something about their scripts.
    fn familiar(&self) -> &[String] {
        if self.contents.has_fast_scripts() { &self.familiar } else { &[] }
    }

    /// The sites whose scripts may use the JIT now, in the order of the alphabet.
    pub fn fast_sites(&self) -> Vec<String> {
        let sites = self.contents.fast_sites.iter().chain(self.familiar());
        let mut sites: Vec<_> =
            sites.filter(|site| !self.refuses_fast_scripts(site)).cloned().collect();
        sites.sort_unstable();
        sites.dedup();
        sites
    }

    pub fn has_fast_scripts(&self, site: &str) -> bool {
        let mut sites = self.contents.fast_sites.iter().chain(self.familiar());
        !self.refuses_fast_scripts(site) && sites.any(|other| other == site)
    }

    /// Whether a check inside of any website may have a part of the faster scripts, and the sites for
    /// which the person said no to that. Until the file is open, nobody knows.
    pub fn checks(&self) -> (bool, &[String]) {
        (self.is_open() && self.contents.has_fast_scripts(), &self.contents.slow_sites)
    }

    /// Whether the person said no to the JIT for this site. Until the file is open, nobody knows.
    pub fn refuses_fast_scripts(&self, site: &str) -> bool {
        let is_chosen = self.contents.fast_sites.iter().any(|other| other == site);
        !self.is_open()
            || !self.contents.has_fast_scripts() && !is_chosen
            || self.contents.slow_sites.iter().any(|other| other == site)
    }

    fn change(&mut self, change: impl FnOnce(&mut Contents)) {
        if !self.is_open() {
            return;
        }
        if self.is_hidden {
            change(&mut self.contents);
            self.contents.stay_hidden();
            return;
        }
        // Another window may have chosen to forget everything, and may have done it already.
        self.choice.mode = Choice::read(&self.folder).mode;
        if self.mode() != Mode::CleanSlate {
            self.save(self.problem.is_none(), change);
            if self.is_open() && mode::without_password(&self.contents.route) != self.choice.route {
                self.write_choice(self.mode());
            }
            return;
        }
        change(&mut self.contents);
        self.write_choice(Mode::CleanSlate);
    }

    /// Changes the file. If it `is_saved`, the file has everything that we know, and maybe more.
    fn save(&mut self, is_saved: bool, change: impl FnOnce(&mut Contents)) {
        let Some(vault) = &self.vault else { return };
        let mut new = self.contents.clone();
        let result = vault.change(|bytes| {
            if is_saved {
                // Another browser may have added something since we read the file.
                new = Contents::read(bytes)?;
                if bytes.is_empty() {
                    // There was no file, so it says nothing about the way. Nothing may go around
                    // the proxy because of that.
                    new.route = self.contents.route.clone();
                }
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
        let Some(vault) = self.vault.as_mut().filter(|_| self.choice.mode != Mode::CleanSlate)
        else {
            return Err(Error::Locked);
        };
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
    use hedgewren_core::{Names, Proxy, ProxyKind};

    use super::*;

    const PASSPHRASE: &str = "correct horse battery staple";

    fn address(number: usize) -> Url {
        Url::parse(&format!("https://site{number}.example/")).unwrap()
    }

    #[test]
    fn bookmarks_and_settings_are_there_the_next_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Hedgewren");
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
        memory.set_fast_scripts("example.org", true);
        memory.set_fast_scripts("example.com", true);
        memory.set_fast_scripts("example.org", false);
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

        std::fs::write(path.join(VAULT), "damaged").unwrap();
        let mut memory = Memory::open_at(path);
        assert!(matches!(memory.problem(), Some(Error::Damaged)));
        memory.start_over();
        assert!(memory.is_open());
        assert_eq!(memory.contents(), &Contents::default());
    }

    #[test]
    fn a_hidden_window_stays_strict_and_writes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut memory = Memory::hidden(folder.path().to_owned());
        assert!(memory.is_open() && !memory.lasts() && memory.place().is_none());
        let before = memory.contents().clone();
        memory.set_preset(Preset::Standard);
        memory.set_fast_scripts_again(true);
        memory.set_fast_scripts("example.org", true);
        memory.set_familiar(vec!["example.org".to_owned()]);
        memory.set_updates(true);
        memory.set_mode(Mode::Everyday);
        memory.set_route(Route::default());
        assert!(memory.contents().route.is_hidden && memory.fast_sites().is_empty());
        assert_eq!(memory.contents(), &before);
        // This changes nothing for anyone else.
        memory.set_search(Search::Mojeek);
        memory.set_open("example.org", true);
        memory.toggle_bookmark(0, "Zero", &address(0), None);
        assert!(memory.contents().has_bookmark(0, &address(0)));
        memory.write_tally();
        memory.end();
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    /// What someone sees who starts the browser again.
    fn again(memory: Memory) -> Memory {
        memory.end();
        let mut memory = Memory::open_at(memory.folder);
        if !memory.is_open() {
            memory.unlock(PASSPHRASE);
        }
        assert!(memory.is_open() && memory.leftover().is_none());
        memory
    }

    /// Everything that is on the disk.
    fn files(memory: &Memory) -> Vec<String> {
        let files = std::fs::read_dir(&memory.folder).unwrap();
        let mut files: Vec<_> =
            files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        files.sort_unstable();
        files
    }

    #[test]
    fn only_a_clean_slate_forgets_the_bookmarks() {
        let (_folder, mut memory) = memory();
        assert_eq!(memory.mode(), Mode::ShortMemory);
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        for mode in [Mode::Everyday, Mode::ShortMemory] {
            memory.set_mode(mode);
            memory.toggle_bookmark(0, "Name", &address(memory.contents().bookmarks.len()), None);
            let expected = memory.contents().clone();
            memory = again(memory);
            assert_eq!((memory.mode(), memory.contents()), (mode, &expected));
        }

        memory.set_mode(Mode::CleanSlate);
        memory.toggle_bookmark(0, "Name", &address(2), None);
        memory.set_preset(Preset::Strict);
        memory.set_updates(false);
        memory.set_search(Search::Mojeek);
        assert!(!memory.lasts() && memory.place().is_none());
        // Until the browser closes, everything is still there.
        assert_eq!(memory.contents().bookmarks.len(), 3);
        assert!(files(&memory).contains(&VAULT.to_owned()));
        // Someone who chose this doesn't become less safe with every start.
        let expected = Contents {
            preset: Preset::Strict,
            updates: false,
            fast_scripts: Some(true),
            ..Contents::default()
        };
        for _ in 0..2 {
            memory = again(memory);
            assert_eq!((memory.mode(), memory.contents()), (Mode::CleanSlate, &expected));
            assert!(!memory.has_passphrase());
            assert_eq!(files(&memory), ["mode", "vault.lock"]);
        }
        // Nothing that someone does from now on gets to the disk.
        memory.toggle_bookmark(0, "Name", &address(2), None);
        memory.set_look(Look { light: Light::Night, ..Look::default() });
        assert!(memory.set_passphrase(Some(PASSPHRASE)).is_err());
        assert_eq!(files(&memory), ["mode", "vault.lock"]);
        assert!(memory.problem().is_none());
    }

    /// After a crash or a power cut, nothing ran that could have deleted anything.
    #[test]
    fn the_next_start_deletes_what_a_crash_left() {
        for (mode, left) in [
            (Mode::Everyday, &["history", "mode", "sites", "vault", "vault.lock"][..]),
            (Mode::ShortMemory, &["mode", "sites", "vault", "vault.lock"]),
            (Mode::CleanSlate, &["mode", "vault.lock"]),
        ] {
            let (_folder, mut memory) = memory();
            memory.set_passphrase(Some(PASSPHRASE)).unwrap();
            memory.set_mode(Mode::Everyday);
            memory.toggle_bookmark(0, "One", &address(1), None);
            let Place { sites, history, .. } = memory.place().unwrap();
            for folder in [sites, history] {
                std::fs::create_dir(&folder).unwrap();
                std::fs::write(folder.join("file"), "something").unwrap();
            }
            memory.set_mode(mode);
            assert_eq!(files(&memory).len(), 5);

            let mut next = Memory::open_at(memory.folder.clone());
            // This is before anyone could type the passphrase, and before there is a window.
            assert_eq!(files(&next), left, "{mode:?}");
            next.unlock(PASSPHRASE);
            let has_bookmark = next.contents().has_bookmark(0, &address(1));
            assert_eq!(has_bookmark, mode != Mode::CleanSlate, "{mode:?}");
        }
    }

    #[test]
    fn someone_can_change_their_mind() {
        let (_folder, mut memory) = memory();
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        memory.toggle_bookmark(0, "One", &address(1), None);
        let place = memory.place();
        assert!(place.is_some());
        memory.set_mode(Mode::CleanSlate);
        memory.toggle_bookmark(0, "Two", &address(2), None);
        memory.set_mode(Mode::Everyday);
        assert!(memory.problem().is_none());
        let mut memory = again(memory);
        assert_eq!(memory.contents().bookmarks.len(), 2);
        assert!(memory.place() == place);
    }

    #[test]
    fn a_locked_file_goes_too() {
        let (_folder, mut memory) = memory();
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        let mut locked = Memory::open_at(memory.folder.clone());
        assert!(!locked.is_open());
        // Whoever can't open the file can't have it deleted here either.
        locked.set_mode(Mode::CleanSlate);
        assert_eq!(locked.mode(), Mode::ShortMemory);
        // Another window can, and this one follows.
        memory.set_mode(Mode::CleanSlate);
        locked.unlock(PASSPHRASE);
        locked.toggle_bookmark(0, "One", &address(1), None);
        assert_eq!(locked.mode(), Mode::CleanSlate);
        locked.end();
        assert_eq!(files(&memory), ["mode", "vault.lock"]);
    }

    #[test]
    fn the_person_decides_which_sites_use_the_jit() {
        let folder = tempfile::tempdir().unwrap();
        let mut memory = Memory::open_at(folder.path().to_owned());
        memory.set_fast_scripts("chosen.example", true);
        memory.set_familiar(vec!["often.example".to_owned(), "chosen.example".to_owned()]);
        assert_eq!(memory.fast_sites(), ["chosen.example", "often.example"]);
        assert!(!memory.has_fast_scripts("other.example"));
        // What the person says counts more than how often they are there.
        memory.set_fast_scripts("often.example", false);
        memory.set_fast_scripts("chosen.example", false);
        assert!(memory.fast_sites().is_empty() && !memory.has_fast_scripts("often.example"));
        let slow = ["often.example".to_owned(), "chosen.example".to_owned()];
        assert_eq!(memory.checks(), (true, &slow[..]));
        assert!(!memory.refuses_fast_scripts("other.example"));
        memory.set_fast_scripts("often.example", true);
        assert_eq!(memory.fast_sites(), ["often.example"]);
        // How much is blocked has nothing to do with it.
        memory.set_preset(Preset::Strict);
        memory.set_familiar(vec!["new.example".to_owned()]);
        assert_eq!(memory.fast_sites(), ["new.example", "often.example"]);
        memory.set_fast_scripts_again(false);
        assert_eq!(memory.fast_sites(), ["often.example"]);
        assert!(memory.refuses_fast_scripts("new.example"));
        assert!(!memory.refuses_fast_scripts("often.example"));
        assert!(!memory.checks().0);
    }

    #[test]
    fn whoever_was_strict_stays_without_faster_scripts() {
        let old = br#"{"preset":"Strict","fast_sites":["chosen.example"]}"#;
        let contents = Contents::read(old).unwrap();
        assert!(!contents.has_fast_scripts() && contents.fast_sites.is_empty());
        let contents = Contents::read(br#"{"fast_sites":["chosen.example"]}"#).unwrap();
        assert!(contents.has_fast_scripts() && contents.fast_sites.len() == 1);
    }

    #[test]
    fn nothing_goes_around_the_proxy_while_the_file_is_locked() {
        let folder = tempfile::tempdir().unwrap();
        let open = || Memory::open_at(folder.path().to_owned());
        let mut memory = open();
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        let proxy = Proxy::parse(ProxyKind::Socks5, "me:secret@proxy.example:1080").unwrap();
        let route = Route { names: Names::Quad9, proxy: Some(proxy), ..Route::default() };
        memory.set_route(route.clone());
        let public = mode::without_password(&route);

        let mut memory = open();
        assert!(!memory.is_open());
        assert_eq!(memory.contents().route, public);
        memory.unlock(PASSPHRASE);
        assert_eq!(memory.contents().route, route);
        let text = std::fs::read_to_string(folder.path().join("mode")).unwrap();
        assert!(text.contains("proxy.example") && !text.contains("secret"));

        std::fs::write(folder.path().join(VAULT), "damaged").unwrap();
        let mut memory = open();
        memory.start_over();
        assert_eq!(memory.contents().route, public);
        memory.set_mode(Mode::CleanSlate);
        let mut memory = again(memory);
        assert_eq!(memory.contents().route, public);
        memory.set_route(Route::default());
        assert_eq!(again(memory).contents().route, Route::default());
    }

    #[test]
    fn a_new_file_keeps_the_proxy() {
        let folder = tempfile::tempdir().unwrap();
        let proxy = Proxy::parse(ProxyKind::Socks5, "proxy.example:1080").unwrap();
        let route = Route { proxy: Some(proxy), ..Route::default() };
        // The file with everything else is gone, for example because it was damaged.
        Choice { route: route.clone(), ..Choice::default() }.write(folder.path()).unwrap();
        let mut memory = Memory::open_at(folder.path().to_owned());
        assert_eq!(memory.contents().route, route);
        memory.toggle_bookmark(0, "One", &address(1), None);
        assert_eq!(memory.contents().route, route);
        memory.set_passphrase(Some(PASSPHRASE)).unwrap();
        memory.toggle_bookmark(0, "Two", &address(2), None);
        assert_eq!(memory.contents().route, route);
        assert_eq!(Choice::read(folder.path()).route, route);
        memory.set_route(Route::default());
        memory.toggle_bookmark(0, "Three", &address(3), None);
        assert_eq!(memory.contents().route, Route::default());
    }

    #[test]
    fn two_browsers_share_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Hedgewren");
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
        let memory = Memory::open_at(folder.path().join("Hedgewren"));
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

    /// The names of the folders in the first space.
    fn folders(memory: &Memory) -> Vec<&str> {
        memory.contents().folders(0).map(|folder| folder.name.as_str()).collect()
    }

    fn kept(number: usize) -> Kept {
        Kept { name: "Name".to_owned(), address: address(number), icon: None }
    }

    #[test]
    fn folders_stay_when_they_are_empty() {
        let (_folder, mut memory) = memory();
        assert_eq!(memory.add_folder(0).as_deref(), Some("Folio"));
        assert_eq!(memory.add_folder(0).as_deref(), Some("Folio 2"));
        memory.toggle_bookmark(0, "Name", &address(0), None);
        memory.keep(0, &kept(0), " Work ");
        memory.keep(0, &kept(1), "Folio");
        memory.keep(0, &kept(1), "Folio");
        assert_eq!(folders(&memory), ["Folio", "Folio 2", "Work"]);
        assert_eq!(memory.contents().bookmarks_in(0).count(), 2);
        assert!(memory.contents().folders(0).all(|folder| folder.is_open));
        memory.toggle_folder(0, "Work");
        assert!(
            !memory.contents().folders(0).any(|folder| folder.is_open && folder.name == "Work")
        );

        memory.rename_folder(0, "Folio 2", " ");
        memory.rename_folder(0, "Folio 2", "Games");
        assert_eq!(folders(&memory), ["Folio", "Games", "Work"]);
        // Two folders with the same name would be impossible to tell apart.
        memory.rename_folder(0, "Folio", "Work");
        assert_eq!(folders(&memory), ["Games", "Work"]);
        assert!(memory.contents().bookmarks_in(0).all(|bookmark| bookmark.folder == "Work"));
        memory.remove_folder(0, "Work");
        assert_eq!(folders(&memory), ["Games"]);
        assert!(memory.contents().bookmarks_in(0).all(|bookmark| bookmark.folder.is_empty()));
        assert_eq!(memory.contents().bookmarks_in(0).count(), 2);
    }

    #[test]
    fn folders_from_before_they_could_be_empty_are_there() {
        let old = br#"{"bookmarks":[
            {"name":"One","address":"https://site1.example/","folder":"Work"},
            {"name":"Two","address":"https://site2.example/","folder":"Games"},
            {"name":"Three","address":"https://site3.example/","folder":"Work"},
            {"name":"Four","address":"https://site4.example/"}]}"#;
        let contents = Contents::read(old).unwrap();
        let folders: Vec<_> = contents.folders(0).map(|folder| folder.name.as_str()).collect();
        assert_eq!(folders, ["Games", "Work"]);
        assert_eq!(Contents::read(&contents.write()), Some(contents));
    }

    /// Until 0.0.8, Hedgewren stood still if Windows' own animations were off.
    #[test]
    fn dots_move_from_the_start_and_after_an_update() {
        assert!(!Contents::default().look.is_still);
        let old = br#"{"look":{"is_still":false,"moves_anyway":false}}"#;
        assert!(!Contents::read(old).unwrap().look.is_still);
        // Whoever turned them off here still wants that.
        let still = br#"{"look":{"is_still":true,"moves_anyway":false}}"#;
        assert!(Contents::read(still).unwrap().look.is_still);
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
        memory.keep(work, &kept(2), "Games");
        assert_eq!(memory.add_folder(work).as_deref(), Some("Folio"));
        memory.remove_space(work);
        let contents = memory.contents();
        assert_eq!(contents.spaces().len(), 1);
        assert_eq!(folders(&memory), ["Games", "Folio", "Work"]);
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
