//! Websites on this computer, and the browser program that opens them.

// Every test file includes this and uses only some of it.
#![allow(dead_code)]

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

/// A website on this computer.
pub struct Site {
    host: Ipv4Addr,
    pub port: u16,
    /// The first line and the headers of every request it got.
    pub requests: Receiver<String>,
}

impl Site {
    /// Serves `html` at every address, apart from the two in [`Site::answering`].
    pub fn new(html: impl Into<String>) -> Self {
        let html = html.into();
        Self::answering(move |_| page(&html))
    }

    /// Answers every request with what `answer` returns for it. Only `/wait` never gets an
    /// answer, and `/until-done` gets one once someone asks for `/done`.
    pub fn answering(answer: impl Fn(&str) -> String + Send + 'static) -> Self {
        Self::at([127, 0, 0, 1], answer)
    }

    /// Like [`Site::answering`], but at another of the many addresses that lead to this computer.
    /// Each of them is a website of its own.
    pub fn at(host: [u8; 4], answer: impl Fn(&str) -> String + Send + 'static) -> Self {
        let host = Ipv4Addr::from(host);
        let listener = TcpListener::bind((host, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, requests) = channel();
        thread::spawn(move || {
            let mut waiting = Vec::new();
            let mut until_done = Vec::new();
            let mut done = false;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let request = request.join("\n");
                let _ = sender.send(request.clone());
                match path(&request) {
                    "/wait" => waiting.push(stream),
                    "/until-done" if !done => until_done.push(stream),
                    "/done" => {
                        done = true;
                        for mut stream in until_done.drain(..).chain([stream]) {
                            let _ = stream.write_all(answer(&request).as_bytes());
                        }
                    }
                    _ => {
                        let _ = stream.write_all(answer(&request).as_bytes());
                    }
                }
            }
        });
        Self { host, port, requests }
    }

    pub fn address(&self) -> String {
        format!("http://{}:{}/", self.host, self.port)
    }

    /// Returns once a page asked for `wanted`.
    pub fn wait_for(&self, wanted: &str) {
        while path(&self.requests.recv_timeout(Duration::from_secs(50)).unwrap()) != wanted {}
    }

    /// The paths that were asked for until now, except for the icon of pages that name none. When
    /// that comes is up to Servo.
    pub fn paths(&self) -> Vec<String> {
        self.all_paths().into_iter().filter(|path| path != "/favicon.ico").collect()
    }

    pub fn all_paths(&self) -> Vec<String> {
        let paths = self.requests.try_iter().map(|request| path(&request).to_owned());
        // The browser may close while it connects for the icon. Then nothing arrives.
        paths.filter(|path| !path.is_empty()).collect()
    }
}

/// The path in the first line of a request.
pub fn path(request: &str) -> &str {
    request.split(' ').nth(1).unwrap_or_default()
}

/// The value of a header, or nothing if the request doesn't have it.
pub fn header<'a>(request: &'a str, name: &str) -> &'a str {
    let mut headers = request.lines().skip(1).filter_map(|line| line.split_once(": "));
    headers.find(|(other, _)| other.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value)
}

/// An answer with a page.
pub fn page(html: &str) -> String {
    answer(&["Content-Type: text/html"], html)
}

pub fn answer(headers: &[&str], body: &str) -> String {
    let headers: String = headers.iter().map(|header| format!("{header}\r\n")).collect();
    let length = body.len();
    format!(
        "HTTP/1.1 200 OK\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
}

/// An answer that leads to another address.
pub fn redirect(status: &str, address: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nLocation: {address}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// The browser program, set up to use `temporary` for its temporary files.
pub fn hedgewren(addresses: &[&str], temporary: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hedgewren"));
    command.arg("--check").args(addresses).env("HEDGEWREN_REPORT_PROCESSES", "1");
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, temporary);
    }
    // Everything these tests open is on this computer.
    command.env_remove("https_proxy").env_remove("HTTPS_PROXY");
    command
}

/// Makes these hosts lead to this computer.
pub fn lead_here(command: &mut Command, folder: &Path, hosts: &[&str]) {
    let file = folder.join("hosts");
    fs::write(&file, format!("127.0.0.1 {}", hosts.join(" "))).unwrap();
    command.env("HOST_FILE", file);
}

/// Runs the browser to its end and prints what it said.
pub fn run(mut command: Command) -> Output {
    let output = command.output().unwrap();
    println!("{}{}", stdout(&output), String::from_utf8_lossy(&output.stderr));
    output
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The numbers of the page processes that the browser started.
pub fn page_processes(output: &Output) -> HashSet<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("page process ").map(str::to_owned))
        .collect()
}
