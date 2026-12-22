//! Opens real pages, served from this computer, in the finished browser program.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::thread;

/// Serves the same HTML for every request and returns the port.
fn serve(html: impl Into<String>) -> u16 {
    let html = html.into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = BufReader::new(&stream).lines();
            request.map_while(Result::ok).take_while(|line| !line.is_empty()).for_each(drop);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{html}",
                html.len()
            );
        }
    });
    port
}

fn check(address: &str) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_cadence"))
        .args(["--check", address])
        .env("CADENCE_REPORT_PROCESSES", "1")
        .output()
        .unwrap();
    println!("{}{}", stdout(&output), String::from_utf8_lossy(&output.stderr));
    output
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
fn scripts_run_without_webassembly() {
    let port = serve("<script>document.title = 'wasm is ' + typeof WebAssembly</script>");
    let output = check(&format!("http://127.0.0.1:{port}/"));
    assert!(output.status.success());
    assert!(stdout(&output).contains("wasm is undefined"));
}

#[test]
fn each_site_gets_its_own_process() {
    let other = serve("<p>another site</p>");
    let port = serve(format!("<iframe src='http://localhost:{other}/'></iframe>"));
    let output = check(&format!("http://127.0.0.1:{port}/"));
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
