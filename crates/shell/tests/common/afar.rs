//! Claude somewhere else, which uses the window of a person.

// Not every test file has one.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use serde_json::{Value, json};
use tempfile::TempDir;

use super::Site;
use super::agent::{allow, browser};

const HOST: &str = "my-pc.tail1234.ts.net";
pub const PATIENCE: Duration = Duration::from_secs(50);
/// A program has this since it was paired, and the browser only knows its SHA-256.
const RENEWAL: &str = "a-renewal-key-for-this-test";
const PRINT: [u8; 32] = [
    10, 35, 199, 173, 125, 138, 14, 205, 51, 0, 84, 184, 57, 193, 122, 1, 93, 196, 130, 250, 52,
    132, 139, 222, 140, 216, 110, 69, 199, 167, 218, 234,
];

/// The window of a person, and Claude somewhere else.
pub struct Afar {
    pub window: std::process::Child,
    pub folder: TempDir,
    pub port: u16,
    key: String,
    calls: u32,
}

/// Opens a proxy that leads everything here, whatever its name is. Returns the port.
fn proxy_to(site: &Site) -> u16 {
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (port, site) = (door.local_addr().unwrap().port(), site.port);
    thread::spawn(move || {
        for mut visitor in door.incoming().map_while(Result::ok) {
            // Whoever leaves in the middle of it doesn't matter.
            thread::spawn(move || {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    visitor.read_exact(&mut byte)?;
                    head.extend(byte);
                }
                let mut there = TcpStream::connect((Ipv4Addr::LOCALHOST, site))?;
                let (mut from, mut to) = (visitor.try_clone()?, there.try_clone()?);
                visitor.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
                thread::spawn(move || io::copy(&mut from, &mut to));
                io::copy(&mut there, &mut visitor)?;
                visitor.shutdown(Shutdown::Both)
            });
        }
    });
    port
}

/// Writes down what the person chose for remote agents. The names are the ones in `remote.rs`.
pub fn choose(folder: &TempDir, port: u16, until: u64) {
    let paired = json!({
        "id": 7, "name": "Claude", "since": 1, "last": 4_000_000_000_u64, "client": "client",
        "renewal": PRINT, "old": [],
    });
    let choice = json!({ "until": until, "port": port, "address": HOST, "paired": [paired] });
    let (new, file) = (folder.path().join("remote.new"), folder.path().join("remote"));
    fs::write(&new, choice.to_string()).unwrap();
    fs::rename(new, file).unwrap();
}

impl Afar {
    /// Opens the window with this page in front. Returns nothing if there is no screen.
    pub fn start(rights: &Value, internet: &Site, address: &str) -> Option<Self> {
        let has_screen =
            ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| env::var_os(name).is_some());
        if cfg!(not(windows)) && !has_screen {
            println!("not tested, because there is no screen");
            return None;
        }
        let folder = tempfile::tempdir().unwrap();
        allow(&folder, rights);
        let way = json!({ "kind": "Http", "host": "127.0.0.1", "port": proxy_to(internet) });
        let mode = json!({ "mode": "Everyday", "route": { "proxy": way } });
        fs::write(folder.path().join("mode"), mode.to_string()).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        choose(&folder, port, u64::MAX);
        let window = browser(&folder).arg(address).spawn().unwrap();
        let mut afar = Self { window, folder, port, key: String::new(), calls: 0 };
        let start = Instant::now();
        while !afar.is_open() {
            assert!(start.elapsed() < PATIENCE, "the front desk doesn't open");
            thread::sleep(Duration::from_millis(100));
        }
        let form = format!("grant_type=refresh_token&client_id=client&refresh_token={RENEWAL}");
        let kind = "Content-Type: application/x-www-form-urlencoded\r\n";
        let (status, keys) = afar.post("/token", kind, &form);
        assert_eq!(status, 200, "{keys}");
        afar.key = keys["access_token"].as_str().unwrap().to_owned();
        Some(afar)
    }

    pub fn is_open(&self) -> bool {
        TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_ok()
    }

    fn post(&self, path: &str, headers: &str, body: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let length = body.len();
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n{headers}\
             Content-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        println!("{}", body.replace("\\n", "\n    "));
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap_or_default())
    }

    pub fn ask(&mut self, method: &str, mut parameters: Value) -> Value {
        self.calls += 1;
        parameters["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        let name = parameters["name"].as_str().map(|name| format!("Mcp-Name: {name}\r\n"));
        let headers = format!(
            "Authorization: Bearer {}\r\nContent-Type: application/json\r\n\
             MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: {method}\r\n{}",
            self.key,
            name.unwrap_or_default()
        );
        let message =
            json!({ "jsonrpc": "2.0", "id": self.calls, "method": method, "params": parameters });
        let (status, answer) = self.post("/mcp", &headers, &message.to_string());
        assert_eq!((status, &answer["id"]), (200, &json!(self.calls)), "{answer}");
        answer
    }

    /// Returns the text of the answer, and whether it failed.
    pub fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.ask("tools/call", json!({ "name": tool, "arguments": arguments }));
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{answer}")).to_owned();
        (text, result["isError"] == true)
    }
}

impl Drop for Afar {
    fn drop(&mut self) {
        for program in super::processes(self.window.id()) {
            super::end(program.id);
        }
        let _ = self.window.wait();
    }
}

pub fn tab(text: &str) -> &str {
    text.lines().next().unwrap().strip_prefix("Tab: ").unwrap_or_else(|| panic!("no tab: {text}"))
}
