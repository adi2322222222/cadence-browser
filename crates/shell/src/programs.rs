//! Tells AI programs on this computer where Hedgewren is, so that their agents can use it.
//!
//! Some programs keep their list of MCP servers in a file that others may change. Hedgewren adds
//! itself there if the person wants that, and leaves everything else in the file as it is. Others,
//! such as Claude Code, change their file all the time and have a command for this. Hedgewren runs that
//! command then. Those also get a guide, which their agents read when they need a browser.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use hedgewren_core::NAME;
use serde_json::{Map, Value, json};

use crate::mode;

const SERVERS: &str = "mcpServers";
/// How the folder of Claude Desktop begins if it came as a package of Windows. The rest of the name
/// belongs to whoever signed it.
const PACKAGE: &str = "Claude_";
/// How long the command of a program may take.
const COMMAND_TIME: Duration = Duration::from_secs(30);

/// An AI program on this computer that Hedgewren can tell where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: &'static str,
    /// What to do if the program doesn't notice.
    pub then: &'static str,
    way: Way,
    pub is_connected: bool,
}

/// How a program gets to know this browser.
#[derive(Clone, Debug, PartialEq)]
enum Way {
    /// It reads one of these files.
    Files(Vec<PathBuf>),
    Command(Helper),
}

/// A program with a command for its list.
#[derive(Clone, Debug, PartialEq)]
struct Helper {
    program: PathBuf,
    kind: Kind,
    /// The file with its list, which only the program itself changes.
    list: PathBuf,
    /// The guide for its agents.
    guide: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    ClaudeCode,
    Codex,
}

/// Why Hedgewren couldn't change the file of a program.
#[derive(Debug)]
pub enum Problem {
    File(io::Error),
    /// The file isn't what the program would write.
    Strange(PathBuf),
    /// The program has a command for this, which didn't work.
    Command,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

/// The programs that are here.
pub fn find() -> Vec<Program> {
    let folder = |folder: Option<PathBuf>| folder.unwrap_or_default();
    let (home, settings) = (folder(dirs::home_dir()), folder(dirs::config_dir()));
    let mut found = find_in(&home, &settings, &folder(dirs::data_local_dir()));
    let path = env::var_os("PATH").unwrap_or_default();
    // A window that someone starts from the desktop may know less than a terminal.
    let usual = [
        home.join(".local/bin"),
        settings.join("npm"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
    ];
    let places: Vec<_> = env::split_paths(&path).chain(usual).collect();
    found.extend(find_helpers(&places, &Homes::new(home)));
    found
}

/// Where the programs with a command keep their files. The person can choose another folder for each.
struct Homes {
    claude_list: PathBuf,
    claude_skills: PathBuf,
    codex_list: PathBuf,
    codex_skills: PathBuf,
}

impl Homes {
    fn new(home: PathBuf) -> Self {
        let own = |name| env::var_os(name).map(PathBuf::from);
        let (claude, codex) = (own("CLAUDE_CONFIG_DIR"), own("CODEX_HOME"));
        Self {
            claude_list: claude.as_ref().unwrap_or(&home).join(".claude.json"),
            claude_skills: claude.unwrap_or_else(|| home.join(".claude")).join("skills"),
            codex_list: codex.unwrap_or_else(|| home.join(".codex")).join("config.toml"),
            codex_skills: home.join(".agents").join("skills"),
        }
    }

    /// The guides for the agents of both.
    fn guides(&self) -> [PathBuf; 2] {
        [&self.claude_skills, &self.codex_skills].map(|skills| skills.join(key()).join("SKILL.md"))
    }
}

/// The programs with a command, which is in one of these places.
fn find_helpers(places: &[PathBuf], homes: &Homes) -> Vec<Program> {
    let [claude_guide, codex_guide] = homes.guides();
    let mut found = Vec::new();
    for (name, command, kind, list, guide) in [
        ("Claude Code", "claude", Kind::ClaudeCode, &homes.claude_list, claude_guide),
        ("Codex", "codex", Kind::Codex, &homes.codex_list, codex_guide),
    ] {
        if let Some(program) = find_program(places, command) {
            let helper = Helper { program, kind, list: list.clone(), guide };
            let is_connected = helper.is_connected();
            let then = "start it again.";
            found.push(Program { name, then, way: Way::Command(helper), is_connected });
        }
    }
    found
}

/// Finds a program by its name. A place that depends on the folder of this process doesn't count,
/// because someone else could put a program there.
fn find_program(places: &[PathBuf], name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let places = places.iter().filter(|place| place.is_absolute());
    let mut files = places
        .flat_map(|place| endings.iter().map(move |ending| place.join(format!("{name}{ending}"))));
    files.find(|file| file.is_file())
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
            found.push(Program { name, then, way: Way::Files(files), is_connected });
        }
    }
    found
}

impl Program {
    /// Adds this browser to the list of the program, or takes it out. This can take some seconds.
    pub fn connect(&mut self, connects: bool) -> Result<(), Problem> {
        match &self.way {
            Way::Files(files) => files.iter().try_for_each(|file| change(file, connects))?,
            Way::Command(helper) => helper.connect(connects)?,
        }
        self.is_connected = connects;
        Ok(())
    }
}

impl Helper {
    fn connect(&self, connects: bool) -> Result<(), Problem> {
        let key = key();
        // Claude Code wants to know where to look, and doesn't change what is there already.
        let scope: &[&str] = if self.kind == Kind::ClaudeCode { &["--scope", "user"] } else { &[] };
        let words = |what: &'static str| ["mcp", what].into_iter().chain(scope.iter().copied());
        if !connects || self.kind == Kind::ClaudeCode {
            self.run(words("remove").chain([&*key]))?;
        }
        if connects {
            self.run(words("add").chain([&*key, "--", &this_program(), "--agent"]))?;
        }
        if self.is_connected() != connects {
            return Err(Problem::Command);
        }
        if connects {
            fs::create_dir_all(self.guide.parent().unwrap_or(&self.guide))?;
            hedgewren_vault::write(&self.guide, guide().as_bytes())?;
        } else {
            forget_guide(&self.guide);
        }
        Ok(())
    }

    /// Runs the program with these words. What came of it shows in its list.
    fn run<'a>(&self, words: impl Iterator<Item = &'a str>) -> Result<(), Problem> {
        let mut command = Command::new(&self.program);
        command.args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // It must not take a project for its own that happens to be in this folder.
        if let Some(folder) = self.list.parent().filter(|folder| folder.is_dir()) {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            // Otherwise, an empty console would come up.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let start = Instant::now();
        while child.try_wait()?.is_none() {
            if start.elapsed() > COMMAND_TIME {
                child.kill()?;
                child.wait()?;
                return Err(Problem::Command);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn is_connected(&self) -> bool {
        match self.kind {
            Kind::ClaudeCode => is_in(&self.list),
            Kind::Codex => {
                let text = fs::read_to_string(&self.list).unwrap_or_default();
                is_in_table(&text, &key(), &this_program())
            }
        }
    }
}

/// Whether a file of Codex has a server with this name and this program. Its lines look like
/// `[mcp_servers.hedgewren]` and `command = "/opt/hedgewren"`.
fn is_in_table(text: &str, key: &str, program: &str) -> bool {
    let names = [format!("[mcp_servers.{key}]"), format!("[mcp_servers.\"{key}\"]")];
    let values = [format!("'{program}'"), json!(program).to_string()];
    let lines = text.lines().map(str::trim);
    let table = lines.skip_while(|line| !names.iter().any(|name| name == line)).skip(1);
    table.take_while(|line| !line.starts_with('[')).any(|line| {
        let entry = line.split_once('=').map(|(name, value)| (name.trim(), value.trim()));
        entry.is_some_and(|(name, value)| name == "command" && values.iter().any(|it| it == value))
    })
}

/// The guide for the agents of a program.
fn guide() -> String {
    hedgewren_agent::guide(&key(), &terminal_program())
}

/// Writes the guides again if they are from another version of this browser.
pub fn renew_guides() {
    let Some(home) = dirs::home_dir().filter(|_| !mode::is_test()) else { return };
    Homes::new(home).guides().iter().for_each(|place| renew_guide(place, &guide()));
}

fn renew_guide(place: &Path, guide: &str) {
    // Without one, the person took it away, or never connected this program.
    if fs::read_to_string(place).is_ok_and(|known| known != guide)
        && let Err(error) = hedgewren_vault::write(place, guide.as_bytes())
    {
        eprintln!("hedgewren: the guide for agents is an old one: {error}");
    }
}

/// Deletes a guide, and its folder if nothing else is in there.
fn forget_guide(place: &Path) {
    if fs::remove_file(place).is_ok()
        && let Some(folder) = place.parent()
    {
        let _ = fs::remove_dir(folder);
    }
}

/// Takes this browser out of all programs, before someone removes it.
pub fn disconnect_all() {
    for mut program in find().into_iter().filter(|program| program.is_connected) {
        if let Err(problem) = program.connect(false) {
            eprintln!("hedgewren: {} still knows it: {problem:?}", program.name);
        }
    }
    // The program may be gone already.
    if let Some(home) = dirs::home_dir() {
        Homes::new(home).guides().iter().for_each(|place| forget_guide(place));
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

/// What to type into a terminal. On Windows, a small program next to this one is for that. See
/// `crates/console`.
fn terminal_program() -> String {
    let own = PathBuf::from(this_program());
    let other = own.with_extension("com");
    let place = if cfg!(windows) && other.is_file() { other } else { own };
    let place = place.to_string_lossy();
    if place.contains(' ') { format!("\"{place}\"") } else { place.into_owned() }
}

/// An example of a command, to paste into a terminal.
pub fn example() -> String {
    let program = terminal_program();
    // PowerShell would only print a program in quotes.
    let start = if cfg!(windows) && program.starts_with('"') { "& " } else { "" };
    format!("{start}{program} do read example.com")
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

    /// A program that writes down what it was asked, and changes its list as the real ones do.
    #[cfg(unix)]
    fn put_program(folder: &Path, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let file = folder.join(name);
        fs::write(&file, format!("#!/bin/sh\ncd '{}'\n{script}\n", folder.display())).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_program_with_a_command_is_connected_by_it_and_gets_a_guide() {
        const CLAUDE: &str = r#"echo "claude $*" >> said
            case $2 in
                add) printf '{"mcpServers": {"%s": {"type": "stdio", "command": "%s", "args": ["%s"]}}}' \
                    "$5" "$7" "$8" > .claude.json ;;
                remove) printf '{"mcpServers": {}}' > .claude.json ;;
            esac"#;
        const CODEX: &str = r#"echo "codex $*" >> said
            case $2 in
                add) printf '[a]\ncommand = "x"\n\n[mcp_servers.%s]\ncommand = "%s"\nargs = ["%s"]\n' \
                    "$3" "$5" "$6" > config.toml ;;
                remove) echo '[a]' > config.toml ;;
            esac"#;
        let place = tempfile::tempdir().unwrap();
        let folder = place.path();
        let homes = Homes {
            claude_list: folder.join(".claude.json"),
            claude_skills: folder.join("one/skills"),
            codex_list: folder.join("config.toml"),
            codex_skills: folder.join("other/skills"),
        };
        let places = [PathBuf::from("."), folder.to_owned()];
        assert_eq!(find_helpers(&places, &homes), []);
        put_program(folder, "claude", CLAUDE);
        put_program(folder, "codex", CODEX);
        // Nothing is run from the folder in which this process happens to be.
        assert_eq!(find_program(&places[..1], "Cargo.toml"), None);

        let mut programs = find_helpers(&places, &homes);
        let names: Vec<_> = programs.iter().map(|it| (it.name, it.is_connected)).collect();
        assert_eq!(names, [("Claude Code", false), ("Codex", false)]);
        programs.iter_mut().for_each(|program| program.connect(true).unwrap());
        assert!(find_helpers(&places, &homes).iter().all(|program| program.is_connected));
        for place in homes.guides() {
            let text = fs::read_to_string(&place).unwrap();
            assert!(text.contains(&format!("name: {}\n", key())) && text.contains(" do read "));
            // Another version of this browser writes it again, but only if it is still there.
            renew_guide(&place, "new");
            assert_eq!(fs::read_to_string(&place).unwrap(), "new");
        }

        // Someone else put a file next to a guide.
        let [guide, other] = homes.guides();
        fs::write(guide.with_file_name("mine.md"), "").unwrap();
        programs.iter_mut().for_each(|program| program.connect(false).unwrap());
        assert!(find_helpers(&places, &homes).iter().all(|program| !program.is_connected));
        assert!(!guide.exists() && guide.with_file_name("mine.md").exists());
        assert!(!other.parent().unwrap().exists());
        renew_guide(&other, "new");
        assert!(!other.exists());

        let (key, own) = (key(), this_program());
        let said = fs::read_to_string(folder.join("said")).unwrap();
        let expected = [
            format!("claude mcp remove --scope user {key}"),
            format!("claude mcp add --scope user {key} -- {own} --agent"),
            format!("codex mcp add {key} -- {own} --agent"),
            format!("claude mcp remove --scope user {key}"),
            format!("codex mcp remove {key}"),
        ];
        assert_eq!(said.lines().collect::<Vec<_>>(), expected);

        // A command that does nothing is no success.
        put_program(folder, "claude", "exit 1");
        assert!(matches!(programs[0].connect(true), Err(Problem::Command)));
        assert!(!programs[0].is_connected && !guide.exists());
    }

    #[test]
    fn the_list_of_codex_is_read_as_it_writes_it() {
        let program = r"C:\Users\Ana\Hedgewren Dev\hedgewren.exe";
        for list in [
            "a = 1\n[mcp_servers.owl]\ncommand = 'C:\\Users\\Ana\\Hedgewren Dev\\hedgewren.exe'\n",
            "[mcp_servers.\"owl\"]\r\nargs = []\r\ncommand = \"C:\\\\Users\\\\Ana\\\\Hedgewren \
             Dev\\\\hedgewren.exe\"\r\n",
        ] {
            assert!(is_in_table(list, "owl", program), "{list}");
            assert!(!is_in_table(list, "owls", program));
            assert!(!is_in_table(list, "owl", "/opt/hedgewren"));
        }
        let other = "[mcp_servers.owl]\nargs = []\n[mcp_servers.b]\ncommand = '/opt/hedgewren'\n";
        assert!(!is_in_table(other, "owl", "/opt/hedgewren"));
    }
}
