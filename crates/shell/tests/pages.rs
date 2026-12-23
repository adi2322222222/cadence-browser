//! Opens real pages, served from this computer, in the finished browser program.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

/// A website on this computer.
struct Site {
    port: u16,
    /// The first line and the headers of every request it got.
    requests: Receiver<String>,
}

impl Site {
    /// Serves `html` at every address. Only `/wait` never answers, and `/until-done` answers
    /// once someone asks for `/done`.
    fn new(html: impl Into<String>) -> Self {
        let html = html.into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, requests) = channel();
        thread::spawn(move || {
            let mut waiting = Vec::new();
            let mut until_done = Vec::new();
            let mut done = false;
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let request = request.join("\n");
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let _ = sender.send(request);
                match path.as_str() {
                    "/wait" => waiting.push(stream),
                    "/until-done" if !done => until_done.push(stream),
                    "/done" => {
                        done = true;
                        until_done.drain(..).chain([stream]).for_each(|to| send(to, &html));
                    }
                    _ => send(stream, &html),
                }
            }
        });
        Self { port, requests }
    }

    fn address(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Returns once a page asked for `path`.
    fn wait_for(&self, path: &str) {
        let start = format!("GET {path} ");
        while !self.requests.recv_timeout(Duration::from_secs(50)).unwrap().starts_with(&start) {}
    }

    /// The paths that were asked for until now.
    fn paths(&self) -> Vec<String> {
        let requests = self.requests.try_iter();
        requests.map(|request| request.split(' ').nth(1).unwrap().to_owned()).collect()
    }
}

fn send(mut stream: TcpStream, html: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{html}",
        html.len()
    );
}

/// The browser program, set up to use `temporary` for its temporary files.
fn cadence(address: &str, temporary: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cadence"));
    command.args(["--check", address]).env("CADENCE_REPORT_PROCESSES", "1");
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, temporary);
    }
    // Everything these tests open is on this computer.
    command.env_remove("https_proxy").env_remove("HTTPS_PROXY");
    command
}

fn check(address: &str) -> Output {
    let temporary = tempfile::tempdir().unwrap();
    let output = cadence(address, temporary.path()).output().unwrap();
    println!("{}{}", stdout(&output), String::from_utf8_lossy(&output.stderr));
    output
}

/// Opens a page with this script and returns the title that the script gave it.
fn title_from(script: &str) -> String {
    let site = Site::new(format!("<body><script>{script}</script>"));
    let output = check(&site.address());
    assert!(output.status.success());
    stdout(&output).lines().next().unwrap().rsplit('\t').next().unwrap().to_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn page_processes(output: &Output) -> HashSet<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("page process ").map(str::to_owned))
        .collect()
}

#[test]
fn each_site_gets_its_own_process() {
    let other = Site::new("<p>another site</p>");
    let site = Site::new(format!("<iframe src='http://localhost:{}/'></iframe>", other.port));
    let output = check(&site.address());
    assert!(output.status.success());
    assert_eq!(page_processes(&output).len(), 2);
}

#[test]
fn an_unreachable_page_counts_as_a_failure() {
    // Nothing listens on this port once the listener is dropped.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let output = check(&format!("http://127.0.0.1:{port}/"));
    assert!(!output.status.success());
    assert!(stdout(&output).contains("0 of 1 pages loaded"));
}

#[test]
fn nothing_is_sent_without_encryption() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, first_bytes) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut first = [0];
            // The browser can also give up a connection without sending anything.
            if stream.unwrap().read_exact(&mut first).is_ok() {
                let _ = sender.send(first[0]);
            }
        }
    });

    let temporary = tempfile::tempdir().unwrap();
    let hosts = temporary.path().join("hosts");
    fs::write(&hosts, "127.0.0.1 site.test").unwrap();
    let mut browser = cadence(&format!("http://site.test:{port}/"), temporary.path());
    assert!(!browser.env("HOST_FILE", &hosts).output().unwrap().status.success());

    // An encrypted connection starts with the byte 22, and a plain request with a letter.
    let first_bytes: Vec<_> = first_bytes.try_iter().collect();
    assert!(!first_bytes.is_empty());
    assert!(first_bytes.iter().all(|&byte| byte == 22), "{first_bytes:?}");
}

#[test]
fn risky_features_are_off() {
    let script = "document.title = ['WebAssembly', 'RTCPeerConnection', 'Notification', 'GPU']
        .filter(name => name in window)
        .concat(['getGamepads', 'xr', 'geolocation', 'bluetooth', 'clipboard']
            .filter(name => name in navigator))
        .join(' ') || 'nothing'";
    assert_eq!(title_from(script), "nothing");
}

#[test]
fn a_page_cannot_open_tabs_on_its_own() {
    let script = "document.title = window.open('/another') ? 'opened' : 'refused'";
    assert_eq!(title_from(script), "refused");
}

#[test]
fn trackers_are_never_contacted() {
    // Everything is on this computer, but the block lists have the first two names.
    let site = Site::new(
        "<script src='/bottomads.js'></script><iframe src='/topad.html'></iframe>
         <script src='/story.js'></script>",
    );
    assert!(check(&site.address()).status.success());
    let paths = site.paths();
    assert!(paths.contains(&"/story.js".to_owned()), "{paths:?}");
    assert!(!paths.contains(&"/bottomads.js".to_owned()), "{paths:?}");
    assert!(!paths.contains(&"/topad.html".to_owned()), "{paths:?}");
}

#[test]
fn tracking_codes_never_reach_the_site() {
    let site = Site::new("<p>hello</p>");
    assert!(check(&format!("{}story?id=7&utm_source=mail", site.address())).status.success());
    let requests: Vec<_> = site.requests.try_iter().collect();
    assert!(requests.iter().any(|request| request.starts_with("GET /story?id=7 ")));
    assert!(requests.iter().all(|request| !request.contains("utm_source")), "{requests:?}");
}

/// Puts a marker word everywhere a page can store something, then waits for `/done`.
const STORE_MARKER: &str = "<body><form><input name=a value=marker-word></form><script>
    const word = 'marker-word';
    document.cookie = 'a=' + word;
    localStorage.a = sessionStorage.a = word;
    history.replaceState(word, '', '#' + word);
    const steps = [new Promise(done => {
        const open = indexedDB.open(word);
        open.onupgradeneeded = () => open.result.createObjectStore('a');
        open.onerror = done;
        open.onsuccess = () => {
            const change = open.result.transaction('a', 'readwrite');
            change.objectStore('a').put(word, word);
            change.oncomplete = change.onerror = done;
        };
    })];
    const form = new FormData();
    form.append('file', new Blob([word]), word);
    steps.push(new Response(form).formData());
    if (window.caches) {
        steps.push(caches.open(word).then(cache => cache.put('/a', new Response(word))));
    }
    Promise.allSettled(steps).then(() => { new Image().src = '/done'; });
    </script>";

/// Every file under `folder` that has the marker word in its name or contents.
fn files_with_marker(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else { return found };
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            found.extend(files_with_marker(&path));
            continue;
        }
        let contents = fs::read(&path).unwrap_or_default();
        let inside = contents.windows(11).any(|part| part == b"marker-word");
        if inside || path.display().to_string().contains("marker-word") {
            found.push(path.display().to_string());
        }
    }
    found
}

/// Everything in the browser's temporary folder, apart from an empty file that browsers take
/// turns with.
fn left_behind(temporary: &Path) -> Vec<String> {
    let entries = [temporary.to_owned(), temporary.join("Cadence")];
    let entries = entries.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name != "Cadence" && name != "turn").collect()
}

#[test]
fn nothing_stays_on_disk_after_closing() {
    let temporary = tempfile::tempdir().unwrap();
    // The picture keeps the page loading until it stored everything.
    let site = Site::new(format!("{STORE_MARKER}<img src='/until-done'>"));
    let output = cadence(&site.address(), temporary.path()).output().unwrap();
    println!("{}{}", stdout(&output), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success());
    assert_eq!(left_behind(temporary.path()), Vec::<String>::new());
}

#[test]
fn the_next_start_deletes_what_a_killed_browser_left() {
    let temporary = tempfile::tempdir().unwrap();
    let site = Site::new(format!("{STORE_MARKER}<img src='/wait'>"));
    let mut browser = cadence(&site.address(), temporary.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Kill the browser once the page stored everything.
    site.wait_for("/done");
    browser.kill().unwrap();
    browser.wait().unwrap();
    println!("left by the killed browser: {:?}", files_with_marker(temporary.path()));
    assert_ne!(left_behind(temporary.path()), Vec::<String>::new());

    let next = Site::new("<p>hello</p>");
    assert!(cadence(&next.address(), temporary.path()).output().unwrap().status.success());
    assert_eq!(left_behind(temporary.path()), Vec::<String>::new());
}

#[test]
fn page_processes_end_when_the_browser_is_killed() {
    let temporary = tempfile::tempdir().unwrap();
    let site = Site::new("<img src='/wait'>");
    let mut browser = cadence(&site.address(), temporary.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut messages = BufReader::new(browser.stderr.take().unwrap()).lines().map_while(Result::ok);
    assert!(messages.any(|line| line.starts_with("page process ")));
    // Wait until the page runs, because a page process that is still starting ends by itself.
    site.wait_for("/wait");
    thread::sleep(Duration::from_secs(1));
    browser.kill().unwrap();
    browser.wait().unwrap();

    // Page processes write to the same pipe, so it only ends once all of them have.
    let (sender, ended) = channel();
    thread::spawn(move || {
        messages.for_each(drop);
        let _ = sender.send(());
    });
    ended.recv_timeout(Duration::from_secs(10)).expect("a page process should have ended");
}
