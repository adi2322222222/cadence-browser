//! What someone types into a terminal, or a script does: `hedgewren do read <address>`.
//!
//! These are tools of agents, each for one address. They go through the same door to the window as an
//! agent, and the person has to allow them there too. They only work in clean pages, so nothing
//! happens in the person's tabs.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs, path};

use hedgewren_core::{NAME, Search, parse_address};
use hedgewren_sandbox::Connection;
use image::{DynamicImage, ImageFormat};
use serde_json::{Map, Value, json};

use crate::bridge::{NO_WINDOW, find_window};

/// The word that comes before a command.
pub const DO: &str = "do";
/// What the console program next to this one says if someone looks. See `crates/console`.
const TERMINAL: &str = "HEDGEWREN_TERMINAL";
/// The options that make no sense here, because they need something from an earlier call.
const LEFT_OUT: [&str; 10] =
    ["tab", "address", "addresses", "code", "ref", "steps", "format", "from_row", "area", "labels"];

/// Something that a command can do.
struct Word {
    name: &'static str,
    tool: &'static str,
    takes: &'static str,
    about: &'static str,
    gives: Gives,
}

#[derive(Clone, Copy, PartialEq)]
enum Gives {
    /// The answer as an agent gets it.
    Text,
    /// Only what a script returned.
    Value,
    /// A file with one of these endings. The first one is usual.
    File(&'static [&'static str]),
}

const WORDS: [Word; 6] = [
    Word {
        name: "read",
        tool: "read_pages",
        takes: "<address>...",
        about: "Print the text of up to 20 pages",
        gives: Gives::Text,
    },
    Word {
        name: "rows",
        tool: "collect_rows",
        takes: "<address>",
        about: "Save products, search results or a table as rows",
        gives: Gives::File(&["csv", "json"]),
    },
    Word {
        name: "shot",
        tool: "take_screenshot",
        takes: "<address>",
        about: "Save a picture of the whole page",
        gives: Gives::File(&["webp", "png", "jpg", "jpeg"]),
    },
    Word {
        name: "film",
        tool: "record_page",
        takes: "<address>",
        about: "Save a film of what moves in the page",
        gives: Gives::File(&["gif"]),
    },
    Word {
        name: "script",
        tool: "run_script",
        takes: "<address> <code>",
        about: "Run JavaScript in the page and print its value",
        gives: Gives::Value,
    },
    Word {
        name: "log",
        tool: "page_log",
        takes: "<address>",
        about: "Print the console of the page, and which files it loaded",
        gives: Gives::Text,
    },
];

/// What a command wants.
#[derive(Debug, PartialEq)]
enum Wish {
    Help(String),
    Do(Task),
}

#[derive(Debug, PartialEq)]
struct Task {
    word: &'static Word,
    /// The page to open first. The other tools take the address themselves.
    opens: Option<String>,
    arguments: Map<String, Value>,
    /// Where to put the file.
    out: Option<PathBuf>,
    /// The name of the website, for a file without a name.
    site: String,
}

impl PartialEq for Word {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl std::fmt::Debug for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

/// Does what comes after `do`.
pub fn run(arguments: &[String]) -> ExitCode {
    const MISUSED: u8 = 2;
    let task = match read(arguments) {
        Ok(Wish::Help(text)) => {
            say(&text);
            return ExitCode::SUCCESS;
        }
        Ok(Wish::Do(task)) => task,
        Err(wrong) => {
            eprintln!("{wrong}");
            return ExitCode::from(MISUSED);
        }
    };
    match task.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// Writes to the output. Whoever reads it may have seen enough already.
fn say(text: &str) {
    let mut output = io::stdout().lock();
    let _ = writeln!(output, "{text}").and_then(|()| output.flush());
}

/// Understands what someone typed, or says what is wrong with it.
fn read(arguments: &[String]) -> Result<Wish, String> {
    let is_help = |argument: &String| ["--help", "-h", "help"].contains(&argument.as_str());
    let Some((name, rest)) = arguments.split_first().filter(|(name, _)| !is_help(name)) else {
        return Ok(Wish::Help(help()));
    };
    let word = WORDS.iter().find(|word| word.name == name);
    let word = word.ok_or_else(|| format!("There is no {DO} {name}.\n\n{}", help()))?;
    if rest.iter().any(|argument| ["--help", "-h"].contains(&argument.as_str())) {
        return Ok(Wish::Help(word.help()));
    }
    word.read(rest).map(Wish::Do).map_err(|wrong| format!("{wrong}\n\n{}", word.help()))
}

fn help() -> String {
    let lines = WORDS.iter().map(|Word { name, takes, about, .. }| {
        let start = format!("{name} {takes}");
        format!("  {start:<26}{about}\n")
    });
    format!(
        "hedgewren {DO} <what> <address> [options]\n\n{}\n\
         These work in clean pages, where nobody is signed in. {NAME} asks in its window before the \
         first one.\nThe options of one of them: hedgewren {DO} rows --help",
        lines.collect::<String>()
    )
}

impl Word {
    fn help(&self) -> String {
        let mut lines =
            vec![format!("hedgewren {DO} {} {} [options]", self.name, self.takes), String::new()];
        lines.push(format!("{}.", self.about));
        let mut options: Vec<_> = self
            .options()
            .into_iter()
            .map(|(name, about)| {
                let name = name.replace('_', "-");
                let value = match about["type"].as_str() {
                    Some("boolean") => String::new(),
                    Some("integer" | "number") => " 5".to_owned(),
                    Some("array") => " a,b".to_owned(),
                    _ => " text".to_owned(),
                };
                let choices = about["enum"].as_array().map(|choices| {
                    let choices = choices.iter().filter_map(Value::as_str);
                    format!(" {}", choices.collect::<Vec<_>>().join("|"))
                });
                let about = about["description"].as_str().unwrap_or_default().to_owned();
                (format!("--{name}{}", choices.unwrap_or(value)), about)
            })
            .collect();
        if let Gives::File(endings) = self.gives {
            let about = format!(
                "Where to put the file. Its name can end with .{}. Without this, it goes into this \
                 folder and has the name of the website",
                endings.join(" or .")
            );
            options.push(("--out file".to_owned(), about));
        }
        lines.push(String::new());
        lines.extend(options.iter().map(|(name, about)| format!("  {name:<30}{about}")));
        lines.join("\n")
    }

    /// What the tool takes, apart from what comes first or makes no sense here.
    fn options(&self) -> Vec<(String, Value)> {
        let tools = hedgewren_agent::list();
        let tool = tools.into_iter().find(|tool| tool["name"] == self.tool).unwrap_or_default();
        let options = tool["inputSchema"]["properties"].as_object().cloned().unwrap_or_default();
        options.into_iter().filter(|(name, _)| !LEFT_OUT.contains(&name.as_str())).collect()
    }

    fn read(&'static self, words: &[String]) -> Result<Task, String> {
        let options = self.options();
        let (mut plain, mut arguments, mut out) = (Vec::new(), Map::new(), None);
        let mut words = words.iter();
        while let Some(word) = words.next() {
            let Some(name) = word.strip_prefix("--") else {
                plain.push(word.clone());
                continue;
            };
            // Everything after this is no option, for example code that begins with two lines.
            if name.is_empty() {
                plain.extend(words.by_ref().cloned());
                break;
            }
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (name, None),
            };
            let name = name.replace('-', "_");
            let mut value = || {
                value.clone().or_else(|| words.next().cloned()).ok_or(format!("{word} needs more."))
            };
            if name == "out" && matches!(self.gives, Gives::File(_)) {
                out = Some(PathBuf::from(value()?));
                continue;
            }
            let option = options.iter().find(|(known, _)| *known == name);
            let (_, about) = option.ok_or_else(|| format!("There is no {word} here."))?;
            let value = match about["type"].as_str() {
                Some("boolean") => json!(true),
                Some("integer" | "number") => {
                    let value = value()?;
                    let number = serde_json::from_str::<Value>(&value).ok();
                    number.filter(Value::is_number).ok_or(format!("{word} needs a number."))?
                }
                Some("array") => value()?.split(',').map(|part| json!(part.trim())).collect(),
                _ => json!(value()?),
            };
            arguments.insert(name, value);
        }
        self.task(plain, arguments, out)
    }

    /// Puts together what the tool wants to have.
    fn task(
        &'static self,
        plain: Vec<String>,
        mut arguments: Map<String, Value>,
        out: Option<PathBuf>,
    ) -> Result<Task, String> {
        let first = plain.first().ok_or("An address is missing.")?.clone();
        let mut opens = Some(first.clone());
        let most = if self.gives == Gives::Value { 2 } else { 1 };
        match (self.tool, plain.get(1)) {
            ("read_pages", _) => {
                opens = None;
                arguments.insert("addresses".to_owned(), json!(plain));
            }
            (_, _) if plain.len() > most => {
                return Err(format!("This is too much: {}", plain[most]));
            }
            ("collect_rows", _) => {
                opens = None;
                arguments.insert("address".to_owned(), json!(first));
                let is_json = out.as_deref().is_some_and(|out| ending(out) == "json");
                let format = if is_json { "json" } else { "csv" };
                arguments.insert("format".to_owned(), json!(format));
            }
            ("take_screenshot", _) => {
                arguments.insert("area".to_owned(), json!("page"));
            }
            ("run_script", Some(code)) => {
                arguments.insert("code".to_owned(), json!(code));
            }
            ("run_script", None) => return Err("The code is missing.".to_owned()),
            _ => {}
        }
        if let (Gives::File(endings), Some(out)) = (self.gives, &out)
            && !endings.contains(&ending(out).as_str())
        {
            return Err(format!(
                "The name of the file has to end with .{}.",
                endings.join(" or .")
            ));
        }
        let url = parse_address(&first, Search::default()).ok();
        let site = url.and_then(|url| url.host_str().map(str::to_owned));
        let site = site.unwrap_or_else(|| "page".to_owned()).replace([':', '[', ']'], "-");
        Ok(Task { word: self, opens, arguments, out, site })
    }
}

fn ending(file: &Path) -> String {
    file.extension().and_then(OsStr::to_str).unwrap_or_default().to_lowercase()
}

impl Task {
    fn run(mut self) -> Result<(), String> {
        let mut line = Line::open()?;
        if self.opens.is_none() && self.word.gives == Gives::Text {
            let answer = line.call(self.word.tool, &self.arguments.into())?;
            say(&answer.text);
            return Ok(());
        }
        if let Some(address) = &self.opens {
            let page = line.call("open_page", &json!({ "address": address, "clean": true }))?;
            self.arguments.insert("tab".to_owned(), json!(page.tab));
        }
        let arguments = std::mem::take(&mut self.arguments);
        let answer = line.call(self.word.tool, &arguments.into())?;
        let endings = match self.word.gives {
            Gives::Text => {
                say(&answer.text);
                return Ok(());
            }
            Gives::Value => {
                // Without a file, there is no value, and the notes say why.
                let file = answer.file.as_deref().map(fs::read_to_string).transpose();
                if let Some(value) = file.map_err(|error| error.to_string())? {
                    say(&value);
                }
                let console = answer.text.split_once("\nConsole:\n").map(|(_, lines)| lines);
                if let Some((lines, _)) = console.and_then(|lines| lines.split_once("\n</page")) {
                    eprintln!("{lines}");
                }
                eprint!("{}", answer.notes());
                return Ok(());
            }
            Gives::File(endings) => endings,
        };
        let file = answer.file.as_deref().ok_or_else(|| answer.text.clone())?;
        // The window deletes its file once this line is closed.
        let out = self
            .save(Path::new(file), endings[0])
            .map_err(|error| format!("{NAME} couldn't write the file. {error}"))?;
        eprint!("{}", answer.notes());
        say(&out.display().to_string());
        Ok(())
    }

    /// Puts the file where the person wants it, or into this folder under a name that is free.
    fn save(&self, file: &Path, usual: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let names = |number| match number {
            1 => format!("{}.{usual}", self.site),
            _ => format!("{}-{number}.{usual}", self.site),
        };
        let free = || (1..).map(|number| PathBuf::from(names(number))).find(|out| !out.exists());
        let out = self.out.clone().or_else(free).unwrap_or_default();
        let kind =
            ImageFormat::from_path(&out).ok().filter(|_| self.word.tool == "take_screenshot");
        match kind.filter(|kind| *kind != ImageFormat::WebP) {
            Some(kind) => {
                let picture =
                    image::load_from_memory_with_format(&fs::read(file)?, ImageFormat::WebP)?;
                // This kind of file knows nothing that one can see through.
                let picture = match kind {
                    ImageFormat::Jpeg => DynamicImage::from(picture.into_rgb8()),
                    _ => picture,
                };
                picture.save_with_format(&out, kind)?;
            }
            None => drop(fs::copy(file, &out)?),
        }
        Ok(path::absolute(&out)?)
    }
}

/// What the window answered.
struct Reply {
    /// The name of the page.
    tab: String,
    text: String,
    file: Option<String>,
}

impl Reply {
    /// What the window has to say about it, apart from what it is and where its own file is.
    fn notes(&self) -> String {
        let after = |mark: &str| self.text.rfind(mark).map(|start| &self.text[start..]);
        let lines = after("\n</page ").map_or(&*self.text, |end| {
            end.trim_start().split_once('\n').map_or("", |(_, rest)| rest)
        });
        let is_wanted =
            |line: &&str| !self.file.as_ref().is_some_and(|file| line.contains(file.as_str()));
        lines.lines().filter(is_wanted).map(|line| format!("{line}\n")).collect()
    }
}

/// The line to the window.
struct Line {
    input: BufReader<Box<dyn Read + Send>>,
    output: Box<dyn Write + Send>,
    count: u32,
}

impl Line {
    fn open() -> Result<Self, String> {
        let Connection { input, output } = find_window().map_err(|_| NO_WINDOW.to_owned())?;
        let mut line = Self { input: BufReader::new(input), output, count: 0 };
        let version = env!("CARGO_PKG_VERSION");
        line.send(&json!({ "program": "A command", "command": true, "version": version }))?;
        Ok(line)
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let sent = self.output.write_all(format!("{message}\n").as_bytes());
        sent.and_then(|()| self.output.flush()).map_err(|_| CLOSED.to_owned())
    }

    /// Uses a tool and waits for its answer. If something went wrong, that is the error.
    fn call(&mut self, tool: &str, arguments: &Value) -> Result<Reply, String> {
        self.count += 1;
        let about = json!({ "progressToken": self.count });
        let parameters = json!({ "name": tool, "arguments": arguments, "_meta": about });
        self.send(&json!({
            "jsonrpc": "2.0", "id": self.count, "method": "tools/call", "params": parameters,
        }))?;
        let is_seen = io::stderr().is_terminal() || env::var_os(TERMINAL).is_some();
        loop {
            let mut line = String::new();
            if !matches!(self.input.read_line(&mut line), Ok(1..)) {
                return Err(CLOSED.to_owned());
            }
            let line: Value = serde_json::from_str(&line).unwrap_or_default();
            if hedgewren_agent::token(&line).is_some() {
                let progress = &line["params"];
                // The first one says that someone has to press Allow.
                if let Some(words) = progress["message"].as_str()
                    && (is_seen || progress["progress"] == 0)
                {
                    eprintln!("{words}");
                }
                continue;
            }
            if line["id"] != self.count {
                continue;
            }
            let text = line["result"]["content"][0]["text"].as_str();
            let text = text.or(line["error"]["message"].as_str()).unwrap_or(CLOSED);
            // The page closes when the command is done, so nobody needs its name.
            let (tab, text) = match text.strip_prefix("Tab: ") {
                Some(rest) => rest.split_once('\n').unwrap_or((rest, "")),
                None => ("", text),
            };
            if line["result"]["isError"] != false {
                return Err(text.to_owned());
            }
            let file = hedgewren_agent::file(&line).map(str::to_owned);
            return Ok(Reply { tab: tab.to_owned(), text: text.to_owned(), file });
        }
    }
}

const CLOSED: &str = "The window of Hedgewren closed before this was done.";

#[cfg(test)]
mod tests {
    use hedgewren_agent::Order;

    use super::*;

    fn parse(command: &str) -> Result<Wish, String> {
        // Two spaces stand for one inside a word.
        let words = command.replace("  ", "\u{a0}");
        let words = words.split(' ').map(|word| word.replace('\u{a0}', " "));
        read(&words.collect::<Vec<_>>())
    }

    fn task(command: &str) -> Task {
        match parse(command) {
            Ok(Wish::Do(task)) => task,
            other => panic!("{command}: {other:?}"),
        }
    }

    #[test]
    fn every_command_is_something_that_its_tool_takes() {
        for (command, wanted) in [
            (
                "read a.example b.example/x?y=1&z=2 --find barn  owl --scripts",
                json!({
                    "addresses": ["a.example", "b.example/x?y=1&z=2"],
                    "find": "barn owl",
                    "scripts": true,
                }),
            ),
            (
                "rows a.example --pages 5 --fields=title,  price --out owls.JSON",
                json!({
                    "address": "a.example",
                    "pages": 5,
                    "fields": ["title", "price"],
                    "format": "json",
                }),
            ),
            ("rows a.example", json!({ "address": "a.example", "format": "csv" })),
            ("shot a.example", json!({ "area": "page" })),
            ("film --seconds 2.5 a.example", json!({ "seconds": 2.5 })),
            ("script a.example -- --n", json!({ "code": "--n" })),
            ("log a.example --get files --from-line 3", json!({ "get": "files", "from_line": 3 })),
        ] {
            let task = task(command);
            let mut arguments = Value::from(task.arguments);
            assert_eq!(arguments, wanted, "{command}");
            if task.opens.is_some() {
                assert_eq!(task.opens.as_deref(), Some("a.example"));
                arguments["tab"] = json!("c3fa91c07be");
            }
            Order::read(task.word.tool, &arguments).unwrap().unwrap();
        }
        // Whatever a tool can do is known here, or left out on purpose.
        for word in &WORDS {
            assert!(!word.options().is_empty() || word.name == "shot", "{}", word.name);
            assert!(word.help().contains(word.about));
        }
    }

    #[test]
    fn someone_learns_what_is_wrong_and_what_there_is() {
        for (command, wanted) in [
            ("fly a.example", "There is no do fly."),
            ("read", "An address is missing."),
            ("shot a.example b.example", "This is too much: b.example"),
            ("shot a.example --out page.bmp", "has to end with .webp or .png"),
            ("rows a.example --pages many", "--pages needs a number."),
            ("rows a.example --pages", "--pages needs more."),
            ("rows a.example --from-row 3", "There is no --from-row here."),
            ("script a.example", "The code is missing."),
        ] {
            let wrong = parse(command).unwrap_err();
            assert!(wrong.contains(wanted) && wrong.contains("hedgewren do"), "{wrong}");
        }
        for (command, wanted) in [("help", "script <address> <code>"), ("rows --help", "--pages 5")]
        {
            let Ok(Wish::Help(text)) = parse(command) else { panic!("{command}") };
            assert!(text.contains(wanted), "{text}");
        }
        assert!(matches!(read(&[]), Ok(Wish::Help(_))));
    }

    #[test]
    fn notes_are_only_the_words_of_the_window() {
        let text = "<page 1a>\nAll of it\n</page 2b>\nfalse\n</page 1a>\nAll 30 rows, from one \
                    page.\nAll rows are in this file: /files/rows-1.csv\nThe list goes on.";
        let file = Some("/files/rows-1.csv".to_owned());
        let reply = Reply { tab: String::new(), text: text.to_owned(), file };
        assert_eq!(reply.notes(), "All 30 rows, from one page.\nThe list goes on.\n");
        let reply = Reply { text: "One\nTwo".to_owned(), ..reply };
        assert_eq!(reply.notes(), "One\nTwo\n");
    }
}
