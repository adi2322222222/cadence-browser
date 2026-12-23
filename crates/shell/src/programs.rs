//! Tells AI programs on this computer where Hedgewren is, so that their agents can use it.
//!
//! Some programs keep their list of MCP servers in a file that others may change. Hedgewren adds
//! itself there if the person wants that, and leaves everything else in the file as it is.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use hedgewren_core::NAME;
use serde_json::{Map, Value, json};

const SERVERS: &str = "mcpServers";
/// How the folder of Claude Desktop begins if it came as a package of Windows. The rest of the name
/// belongs to whoever signed it.
const PACKAGE: &str = "Claude_";

/// An AI program on this computer whose file Hedgewren can change.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: &'static str,
    /// What to do if the program doesn't notice.
    pub then: &'static str,
    /// One of these is the file that it reads.
    files: Vec<PathBuf>,
    pub is_connected: bool,
}

/// Why Hedgewren couldn't change the file of a program.
#[derive(Debug)]
pub enum Problem {
    File(io::Error),
    /// The file isn't what the program would write.
    Strange(PathBuf),
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// The programs that are here.
pub fn find() -> Vec<Program> {
    let folder = |folder: Option<PathBuf>| folder.unwrap_or_default();
    find_in(&folder(dirs::home_dir()), &folder(dirs::config_dir()), &folder(dirs::data_local_dir()))
}

fn find_in(home: &Path, settings: &Path, local: &Path) -> Vec<Program> {
    let mut desktop = vec![settings.join("Claude")];
    // Windows gives a package a folder of its own in place of the usual one.
    let packages = fs::read_dir(local.join("Packages")).into_iter().flatten().flatten();
    for package in packages {
        if package.file_name().to_string_lossy().starts_with(PACKAGE) {
            desktop.push(package.path().join("LocalCache").join("Roaming").join("Claude"));
        }
    }
    let programs = [
        (
            "Claude Desktop",
            "quit it, also with its icon next to the clock, and open it again.",
            desktop,
            "claude_desktop_config.json",
        ),
        (
            "Cursor",
            "look under MCP in its settings, or open it again.",
            vec![home.join(".cursor")],
            "mcp.json",
        ),
    ];
    let mut found = Vec::new();
    for (name, then, folders, file) in programs {
        // Without its folder, the program isn't here.
        let folders = folders.into_iter().filter(|folder| folder.is_absolute() && folder.is_dir());
        let files: Vec<_> = folders.map(|folder| folder.join(file)).collect();
        if !files.is_empty() {
            let is_connected = files.iter().all(|file| is_in(file));
            found.push(Program { name, then, files, is_connected });
        }
    }
    found
}

impl Program {
    /// Adds this browser to the file of the program, or takes it out.
    pub fn connect(&mut self, connects: bool) -> Result<(), Problem> {
        for file in &self.files {
            change(file, connects)?;
        }
        self.is_connected = connects;
        Ok(())
    }
}

fn change(file: &Path, connects: bool) -> Result<(), Problem> {
    let strange = || Problem::Strange(file.to_owned());
    // Some people keep the real file elsewhere, and only have a link here.
    let place = fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let mut contents = read(&place)?.ok_or_else(strange)?;
    let servers = contents.as_object_mut().ok_or_else(strange)?;
    if !connects && !servers.contains_key(SERVERS) {
        return Ok(());
    }
    let servers = servers.entry(SERVERS).or_insert_with(|| Map::new().into());
    let servers = servers.as_object_mut().ok_or_else(strange)?;
    if connects {
        // Whatever else someone wrote about this browser stays.
        let entry = servers.entry(key()).or_insert_with(|| Map::new().into());
        let entry = entry.as_object_mut().ok_or_else(strange)?;
        entry.extend(server().as_object().cloned().unwrap_or_default());
    } else if servers.shift_remove(&key()).is_none() {
        return Ok(());
    }
    let text = serde_json::to_string_pretty(&contents).expect("this was JSON before");
    Ok(hedgewren_vault::write(&place, format!("{text}\n").as_bytes())?)
}

/// What is in the file, or nothing if that isn't JSON.
fn read(file: &Path) -> io::Result<Option<Value>> {
    let text = match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        text => text?,
    };
    // Some editors put a mark in front.
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
    if text.trim_ascii().is_empty() {
        return Ok(Some(json!({})));
    }
    Ok(serde_json::from_slice(text).ok())
}

fn is_in(file: &Path) -> bool {
    let contents = read(file).ok().flatten().unwrap_or_default();
    let (entry, server) = (&contents[SERVERS][key()], server());
    entry["command"] == server["command"] && entry["args"] == server["args"]
}

/// The name of this browser in those lists. Hedgewren Dev has another one than Hedgewren.
fn key() -> String {
    NAME.to_lowercase().replace(' ', "-")
}

fn this_program() -> String {
    env::current_exe().unwrap_or_default().to_string_lossy().into_owned()
}

fn server() -> Value {
    json!({ "command": this_program(), "args": ["--agent"] })
}

/// What most other programs want to have in their file.
pub fn entry() -> String {
    let entry = json!({ SERVERS: { key(): server() } });
    serde_json::to_string_pretty(&entry).expect("these are only words")
}

/// The command that tells Claude Code, for all folders.
pub fn claude_code() -> String {
    format!("claude mcp add --scope user {} -- \"{}\" --agent", key(), this_program())
}

/// The command that tells Codex.
pub fn codex() -> String {
    format!("codex mcp add {} -- \"{}\" --agent", key(), this_program())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_connected_and_nothing_else_changes() {
        let place = tempfile::tempdir().unwrap();
        let [home, settings, local] = ["home", "settings", "local"].map(|it| place.path().join(it));
        let find = || find_in(&home, &settings, &local);
        assert_eq!(find(), []);

        let usual = settings.join("Claude");
        let package = local.join("Packages/Claude_abc/LocalCache/Roaming/Claude");
        for folder in [&usual, &package, &home.join(".cursor")] {
            fs::create_dir_all(folder).unwrap();
        }
        let before = "\u{feff}{\"zoom\": 1.5, \"mcpServers\": {\"b\": {\"command\": \"x\"}, \
                      \"a\": {}}, \"list\": [1]}";
        fs::write(usual.join("claude_desktop_config.json"), before).unwrap();
        let mut programs = find();
        let names: Vec<_> = programs.iter().map(|it| (it.name, it.is_connected)).collect();
        assert_eq!(names, [("Claude Desktop", false), ("Cursor", false)]);

        // Twice is the same as once.
        for _ in 0..2 {
            programs.iter_mut().for_each(|program| program.connect(true).unwrap());
            assert!(find().iter().all(|program| program.is_connected));
        }
        let text = fs::read_to_string(usual.join("claude_desktop_config.json")).unwrap();
        let place_of = |word: &str| text.find(word).unwrap_or_else(|| panic!("no {word}: {text}"));
        assert!(place_of("zoom") < place_of("\"b\"") && place_of("\"b\"") < place_of("\"a\""));
        assert!(place_of("--agent") < place_of("list"));
        let text = fs::read_to_string(package.join("claude_desktop_config.json")).unwrap();
        assert_eq!(text.trim(), entry());

        programs.iter_mut().for_each(|program| program.connect(false).unwrap());
        assert!(find().iter().all(|program| !program.is_connected));
        let text = fs::read(usual.join("claude_desktop_config.json")).unwrap();
        let before = before.trim_start_matches('\u{feff}');
        assert_eq!(
            serde_json::from_slice::<Value>(&text).unwrap(),
            serde_json::from_str::<Value>(before).unwrap()
        );
    }

    #[test]
    fn a_file_that_makes_no_sense_stays_as_it_is() {
        let place = tempfile::tempdir().unwrap();
        fs::create_dir(place.path().join(".cursor")).unwrap();
        let file = place.path().join(".cursor/mcp.json");
        let elsewhere = place.path().join("nothing");
        for text in ["{ // mine\n}", "[]", r#"{"mcpServers": []}"#, r#"{"mcpServers": {"#] {
            fs::write(&file, text).unwrap();
            let mut programs = find_in(place.path(), &elsewhere, &elsewhere);
            assert!(!programs[0].is_connected);
            assert!(matches!(programs[0].connect(true), Err(Problem::Strange(_))), "{text}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn an_old_place_of_the_browser_is_replaced() {
        let place = tempfile::tempdir().unwrap();
        fs::create_dir(place.path().join(".cursor")).unwrap();
        let file = place.path().join(".cursor/mcp.json");
        let old = json!({ SERVERS: { key(): {
            "command": "old", "args": ["--agent", "--allow-local"], "env": { "A": "1" },
        } } });
        fs::write(&file, old.to_string()).unwrap();
        let elsewhere = place.path().join("nothing");
        let mut programs = find_in(place.path(), &elsewhere, &elsewhere);
        assert!(!programs[0].is_connected);
        programs[0].connect(true).unwrap();
        let entry = &read(&file).unwrap().unwrap()[SERVERS][key()];
        assert_eq!((&entry["args"], &entry["env"]["A"]), (&json!(["--agent"]), &json!("1")));
        assert!(is_in(&file));
    }
}
