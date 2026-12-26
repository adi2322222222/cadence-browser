//! A window that a person has open, and an AI agent that uses it.

// Not every test file has an agent.
#![allow(unused_imports, unused_macros)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, RgbaImage};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{end, processes};

pub const TIME_LIMIT: Duration = Duration::from_secs(50);

pub struct Agent {
    /// The program that the AI program starts.
    pub bridge: Child,
    /// The browser of the person.
    pub window: Child,
    pub input: Option<ChildStdin>,
    pub lines: Receiver<String>,
    pub calls: u32,
    /// The tab for every call that names none.
    pub tab: Value,
    pub folder: TempDir,
}

/// What the browser answered.
#[derive(Debug)]
pub struct Reply {
    pub text: String,
    pub failed: bool,
    pub picture: Option<RgbaImage>,
}

impl Reply {
    pub fn tab(&self) -> Value {
        let line = self.text.lines().next().unwrap();
        json!(line.strip_prefix("Tab: ").unwrap_or_else(|| panic!("no tab in {}", self.text)))
    }

    /// The reference of the first thing with this in its description.
    pub fn reference(&self, wanted: &str) -> String {
        let mut things =
            self.text.split("[e").skip(1).map(|thing| thing.split(']').next().unwrap());
        let thing = things.find(|thing| thing.contains(wanted));
        let thing = thing.unwrap_or_else(|| panic!("no {wanted} in {}", self.text));
        format!("e{}", thing.split(' ').next().unwrap())
    }
}

/// [`Agent::start`]. Gives up if there is no screen.
macro_rules! agent {
    ($($argument:expr),*) => {
        match $crate::common::agent::Agent::start($($argument),*) {
            Some(agent) => agent,
            None => return,
        }
    };
}

pub(crate) use agent;

impl Agent {
    /// Opens a window with this page, or with the start page, as if the person had chosen `rights` in
    /// the settings. Then it starts an agent. Returns nothing if there is no screen.
    pub fn start(rights: &Value, address: Option<&str>) -> Option<Self> {
        let has_screen =
            ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| env::var_os(name).is_some());
        if cfg!(not(windows)) && !has_screen {
            println!("not tested, because there is no screen");
            return None;
        }
        let folder = tempfile::tempdir().unwrap();
        let mut all = json!({ "asks": false, "home": true });
        all.as_object_mut().unwrap().extend(rights.as_object().unwrap().clone());
        allow(&folder, &all);
        let window = browser(&folder).args(address).spawn().expect("it starts");
        let start = Instant::now();
        while !folder.path().join("door").exists() {
            assert!(start.elapsed() < TIME_LIMIT, "the window doesn't open");
            thread::sleep(Duration::from_millis(100));
        }
        let mut command = browser(&folder);
        command.arg("--agent").stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut bridge = command.spawn().expect("it starts");
        let output = BufReader::new(bridge.stdout.take().unwrap());
        let (sender, lines) = channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                println!("{}", line.replace("\\n", "\n    "));
                let _ = sender.send(line);
            }
        });
        let input = bridge.stdin.take();
        Some(Self { bridge, window, input, lines, calls: 0, tab: Value::Null, folder })
    }

    pub fn say(&mut self, message: &Value) {
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    pub fn begin(&mut self, tool: &str, mut arguments: Value) -> u32 {
        self.calls += 1;
        if arguments.get("tab").is_none() && tool != "read_open_page" {
            arguments["tab"] = self.tab.clone();
        }
        let parameters = json!({ "name": tool, "arguments": arguments });
        let method = "tools/call";
        self.say(
            &json!({ "jsonrpc": "2.0", "id": self.calls, "method": method, "params": parameters }),
        );
        self.calls
    }

    /// Reads the next line, which has to be an answer and nothing else. Returns the number of its
    /// call too.
    fn next(&self) -> (u32, Reply) {
        let line = self.lines.recv_timeout(TIME_LIMIT).expect("there is an answer");
        let line: Value = serde_json::from_str(&line).expect("every line is JSON");
        let call = line["id"].as_u64().unwrap_or_else(|| panic!("no answer: {line}"));
        let result = &line["result"];
        let reply = Reply {
            text: result["content"][0]["text"].as_str().unwrap().to_owned(),
            failed: result["isError"].as_bool().unwrap(),
            picture: picture(&result["content"][1]),
        };
        (call as u32, reply)
    }

    /// Reads the answer to this call, which has to be the next one.
    pub fn end(&self, call: u32) -> Reply {
        let (number, reply) = self.next();
        assert_eq!(number, call, "{reply:?}");
        reply
    }

    /// Does the same thing with several arguments at once, and returns the answers in this order.
    pub fn call_all(
        &mut self,
        tool: &str,
        arguments: impl IntoIterator<Item = Value>,
    ) -> Vec<Reply> {
        let calls: Vec<_> = arguments.into_iter().map(|one| self.begin(tool, one)).collect();
        let mut replies: Vec<_> = calls.iter().map(|_| self.next()).collect();
        replies.sort_by_key(|(call, _)| *call);
        assert!(replies.iter().map(|(call, _)| call).eq(&calls), "{replies:?}");
        replies.into_iter().map(|(_, reply)| reply).collect()
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> Reply {
        let call = self.begin(tool, arguments);
        self.end(call)
    }

    /// Opens a page, always in the same tab.
    pub fn open(&mut self, address: &str) -> Reply {
        let reply = self.call("open_page", json!({ "address": address }));
        if self.tab.is_null() && !reply.failed {
            self.tab = reply.tab();
        }
        reply
    }

    /// Closes the line and returns how long the bridge took to end.
    pub fn leave(mut self) -> Duration {
        let bridge = self.bridge.id();
        let opened = processes(bridge).into_iter().filter(|program| program.id != bridge);
        let opened: Vec<_> = opened.map(|window| window.id).collect();
        let start = Instant::now();
        drop(self.input.take());
        assert!(self.bridge.wait().unwrap().success());
        let time = start.elapsed();
        for window in opened {
            let programs = processes(window);
            assert!(!programs.is_empty(), "a window that the agent opened belongs to the person");
            programs.iter().for_each(|program| end(program.id));
        }
        time
    }
}

/// Opens the picture in an answer. It has to be the kind of file that the answer says.
fn picture(part: &Value) -> Option<RgbaImage> {
    let file = BASE64_STANDARD.decode(part["data"].as_str()?).unwrap();
    let kind = ImageFormat::from_mime_type(part["mimeType"].as_str().unwrap()).unwrap();
    Some(image::load_from_memory_with_format(&file, kind).unwrap().into_rgba8())
}

/// The browser with a place of its own for everything.
pub fn browser(folder: &TempDir) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hedgewren"));
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, folder.path());
    }
    command.env("HEDGEWREN_FOLDER", folder.path());
    command.env_remove("https_proxy").env_remove("HTTPS_PROXY");
    command
}

/// Does what the settings do. The names are the ones in `rights.rs`.
pub fn allow(folder: &TempDir, rights: &Value) {
    let (new, file) = (folder.path().join("agent.new"), folder.path().join("agent"));
    fs::write(&new, rights.to_string()).unwrap();
    fs::rename(new, file).unwrap();
}

impl Drop for Agent {
    fn drop(&mut self) {
        // The bridge may have opened a window too.
        let windows = [&self.window, &self.bridge].map(|program| processes(program.id()));
        let mut others: Vec<_> = windows.iter().flatten().map(|program| program.id).collect();
        let pages: Vec<_> = others.iter().flat_map(|id| processes(*id)).collect();
        others.extend(pages.iter().map(|page| page.id));
        others.into_iter().for_each(end);
        let _ = self.bridge.wait();
        let _ = self.window.wait();
    }
}
