//! Remote agents: an AI program from somewhere else uses the open window, and gets clean pages only.
//!
//! The front desk has tests of its own in `crates/frontdesk`. As in `agent.rs`, nothing is tested
//! without a screen.

mod common;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use common::agent::{Agent, allow, browser};
use common::{Site, page, path};
use serde_json::{Value, json};
use tempfile::TempDir;

const HOST: &str = "my-pc.tail1234.ts.net";
const PATIENCE: Duration = Duration::from_secs(50);
/// A program has this since it was paired, and the browser only knows its SHA-256.
const RENEWAL: &str = "a-renewal-key-for-this-test";
const PRINT: [u8; 32] = [
    10, 35, 199, 173, 125, 138, 14, 205, 51, 0, 84, 184, 57, 193, 122, 1, 93, 196, 130, 250, 52,
    132, 139, 222, 140, 216, 110, 69, 199, 167, 218, 234,
];

/// The window of a person, and Claude somewhere else.
struct Afar {
    window: std::process::Child,
    folder: TempDir,
    port: u16,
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
fn choose(folder: &TempDir, port: u16, until: u64) {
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
    fn start(rights: &Value, internet: &Site, address: &str) -> Option<Self> {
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

    fn is_open(&self) -> bool {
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

    fn ask(&mut self, method: &str, mut parameters: Value) -> Value {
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
    fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.ask("tools/call", json!({ "name": tool, "arguments": arguments }));
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{answer}")).to_owned();
        (text, result["isError"] == true)
    }
}

impl Drop for Afar {
    fn drop(&mut self) {
        for program in common::processes(self.window.id()) {
            common::end(program.id);
        }
        let _ = self.window.wait();
    }
}

fn tab(text: &str) -> &str {
    text.lines().next().unwrap().strip_prefix("Tab: ").unwrap_or_else(|| panic!("no tab: {text}"))
}

/// Everything on the internet. Only names that end in `onion` need no certificate.
fn internet() -> Site {
    Site::answering(|request| {
        let address = path(request);
        page(&format!(
            "<title>Shop</title><p>This is {address}.</p><p>Cookies: {}.</p>\
             <button onclick=\"out.textContent = 'You bought an owl.'\">Buy</button><p id=out></p>",
            common::header(request, "Cookie"),
        ))
    })
}

#[test]
fn from_afar_there_are_only_clean_pages() {
    let (internet, home) = (internet(), Site::new("<p>The secrets of the person</p>"));
    // The person allowed their home network, but for programs on this computer. And programs there have
    // to ask, but this one is paired.
    let rights = json!({ "asks": true, "home": true });
    let Some(mut claude) = Afar::start(&rights, &internet, &home.address()) else { return };
    home.wait_for("/");

    let list = claude.ask("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.len() > 10 && tools.iter().all(|tool| tool["name"] != "read_open_page"));

    // It says nothing about clean pages, and gets one.
    let (text, failed) = claude.call("open_page", json!({ "address": "http://shop.onion/owls" }));
    assert!(!failed && text.contains("This is /owls."), "{text}");
    let page = tab(&text).to_owned();
    assert!(page.starts_with('c'), "{page}");
    let button = text.split("[e").nth(1).unwrap().split(' ').next().unwrap();
    let click = json!({ "tab": page, "ref": format!("e{button}") });
    let (text, failed) = claude.call("click", click);
    assert!(!failed && text.contains("You bought an owl."), "{text}");

    // Nothing of the computer or the home network opens, in no way.
    let secret = home.address();
    for (tool, arguments) in [
        ("open_page", json!({ "address": secret })),
        ("open_page", json!({ "address": secret, "clean": false })),
        ("open_page", json!({ "address": secret, "tab": page })),
        ("read_pages", json!({ "addresses": [secret] })),
        ("collect_rows", json!({ "address": secret })),
        ("read_page", json!({ "tab": "t0000000001" })),
        ("read_page", json!({ "tab": "c0000000001" })),
        ("open_page", json!({ "address": "file:///etc/passwd" })),
    ] {
        let (text, failed) = claude.call(tool, arguments);
        assert!(failed || tool == "read_pages", "{tool}: {text}");
        assert!(!text.contains("secrets") && !text.contains("root:"), "{tool}: {text}");
        assert!(!text.contains("change that"), "{tool}: {text}");
    }
    let code = format!("return fetch('{secret}').then(a => a.text(), () => 'nothing')");
    let (text, _) = claude.call("run_script", json!({ "tab": page, "code": code }));
    assert!(!text.contains("secrets"), "{text}");
    assert_eq!(home.paths(), [""; 0]);

    // There is no file that it couldn't open anyway.
    let code = "return 'x'.repeat(200000)";
    let (text, _) = claude.call("run_script", json!({ "tab": page, "code": code }));
    assert!(text.contains("no file"), "{}", &text[text.len() - 500..]);
    assert!(!claude.folder.path().join("agent-files").exists());

    // The tab of the person stayed as it was, and none is new.
    let (text, failed) = claude.call("close_tab", json!({ "tab": page }));
    assert!(!failed, "{text}");
}

#[test]
fn the_person_ends_it_at_any_time() {
    let internet = internet();
    let start = "http://person.onion/";
    let Some(mut claude) = Afar::start(&json!({}), &internet, start) else { return };
    let read = json!({ "addresses": ["http://shop.onion/"] });
    let (text, failed) = claude.call("read_pages", read.clone());
    assert!(!failed && text.contains("This is /."), "{text}");

    // They only want it to read.
    allow(&claude.folder, &json!({ "acts": false }));
    let (text, _) = claude.call("open_page", json!({ "address": "http://shop.onion/" }));
    let click = json!({ "tab": tab(&text), "x": 1, "y": 1 });
    assert!(claude.call("click", click).0.contains("lets agents only read"));
    // They turn off all agents.
    allow(&claude.folder, &json!({ "allowed": false }));
    let (text, failed) = claude.call("read_pages", read);
    assert!(failed && text.contains("turned agents off"), "{text}");

    // Remote agents are off, or their time is over. Then nobody listens any more.
    choose(&claude.folder, claude.port, 0);
    let start = Instant::now();
    while claude.is_open() {
        assert!(start.elapsed() < PATIENCE, "still open");
        thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn it_is_off_at_first() {
    let Some(agent) = Agent::start(&json!({}), None) else { return };
    // The file is only there once the person chose something.
    assert!(!agent.folder.path().join("remote").exists());
    let children = common::processes(agent.window.id());
    assert!(!children.is_empty());
    #[cfg(not(windows))]
    for child in children {
        let command = fs::read_to_string(format!("/proc/{}/cmdline", child.id)).unwrap_or_default();
        assert!(!command.contains("--front-desk"), "{command}");
    }
}
