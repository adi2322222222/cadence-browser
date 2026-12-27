//! Commands in a terminal, such as `hedgewren do read <address>`.
//!
//! As in `agent.rs`, nothing is tested without a screen.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;

use common::agent::{Agent, agent, allow, browser};
use common::{Site, page, path, stdout};
use hedgewren_sandbox::knock;
use serde_json::{Value, json};
use tempfile::TempDir;

/// `hedgewren do` with these words, in a folder of its own.
fn command(agent: &Agent, folder: &TempDir, words: &[&str]) -> Command {
    let mut command = browser(&agent.folder);
    command.arg("do").args(words).current_dir(folder.path());
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn run(agent: &Agent, folder: &TempDir, words: &[&str]) -> Output {
    let output = command(agent, folder, words).output().unwrap();
    println!("do {words:?}: {output:?}");
    output
}

/// What a command prints if it works.
fn printed(agent: &Agent, folder: &TempDir, words: &[&str]) -> String {
    let output = run(agent, folder, words);
    assert!(output.status.success());
    stdout(&output).trim_end().replace('\r', "")
}

fn notes(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace('\r', "")
}

/// A small shop with two pages, and a square that moves.
fn shop() -> Site {
    Site::answering(|request| {
        let owls = |first: usize| {
            let owl = |number| {
                format!(
                    "<li class=owl><h2><a href='/owl/{number}'>Owl {number}</a></h2><p>€{number}</li>"
                )
            };
            format!("<ul>{}</ul>", (first..first + 6).map(owl).collect::<String>())
        };
        page(&match path(request) {
            "/owls" => {
                format!(
                    "<title>Owls</title><h1>Owls</h1>{}<a rel=next href='/owls/2'>Next</a>",
                    owls(1)
                )
            }
            "/owls/2" => format!("<title>Owls</title><h1>Owls</h1>{}", owls(7)),
            "/high" => "<title>High</title><body style='margin: 0'><div style='height: 3000px; \
                        background: rgb(0, 128, 0)'></div>"
                .to_owned(),
            "/moves" => "<title>Moves</title><p id=count>0</p><script>let count = 0; \
                         setInterval(() => document.getElementById('count').textContent = ++count, \
                         200); console.log('ready')</script>"
                .to_owned(),
            _ => "<title>Barn owl</title><h1>Barn owl</h1><p>It hunts at night.</p>".to_owned(),
        })
    })
}

#[test]
fn a_command_prints_what_an_agent_would_read() {
    let site = shop();
    let agent = agent!(&json!({}), None);
    let folder = tempfile::tempdir().unwrap();
    let address = site.address();
    let owl = format!("{address}owl");

    let text = printed(&agent, &folder, &["read", &owl, &format!("{address}owls")]);
    assert!(text.contains("It hunts at night.") && text.contains("Owl 6"), "{text}");
    // What the website says is marked, because an agent may read this too.
    assert!(text.contains("<page ") && text.contains("</page "), "{text}");
    let text = printed(&agent, &folder, &["read", &owl, "--find", "NIGHT"]);
    assert!(text.contains("It hunts at night."), "{text}");

    let value = |code: &str| printed(&agent, &folder, &["script", &owl, code]);
    assert_eq!(value("document.title"), "Barn owl");
    assert_eq!(value("({ a: [1, 2] })").replace([' ', '\n'], ""), r#"{"a":[1,2]}"#);
    // A long value isn't cut off.
    assert_eq!(value("'owl '.repeat(20_000)").len(), 80_000 - 1);
    let output = run(&agent, &folder, &["script", &owl, "console.log('One'); return 2"]);
    assert_eq!((stdout(&output).trim(), notes(&output).trim()), ("2", "log: One"));
    let output = run(&agent, &folder, &["script", &owl, "const a = 1;\nnothing.at.all"]);
    assert_eq!((output.status.code(), stdout(&output).as_str()), (Some(1), ""));
    assert!(notes(&output).contains("The script failed in line 2"), "{}", notes(&output));

    let text = printed(&agent, &folder, &["log", &format!("{address}moves")]);
    assert!(text.contains("log: ready") && text.contains("/moves"), "{text}");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn a_command_saves_files() {
    let site = shop();
    let agent = agent!(&json!({}), None);
    let folder = tempfile::tempdir().unwrap();
    let address = site.address();
    let in_folder = |name: &str| folder.path().canonicalize().unwrap().join(name);

    // Without a name, the file has the one of the website, and nothing that is there is lost.
    let owls = format!("{address}owls");
    for (name, pages, rows) in [("127.0.0.1.csv", "1", 6), ("127.0.0.1-2.csv", "3", 12)] {
        let output = run(&agent, &folder, &["rows", &owls, "--pages", pages]);
        assert!(output.status.success());
        let place = stdout(&output).trim().to_owned();
        assert_eq!(Path::new(&place).canonicalize().unwrap(), in_folder(name));
        let file = fs::read_to_string(place).unwrap();
        assert_eq!(file.lines().count(), 1 + rows, "{file}");
        let notes = notes(&output);
        assert!(notes.contains(&format!("All {rows} rows")), "{notes}");
        assert!(!notes.contains("agent-files") && !notes.contains("from_row"), "{notes}");
        assert_eq!(notes.contains("The list goes on"), pages == "1", "{notes}");
    }
    let words = ["rows", &owls, "--fields", "title", "--out", "owls.json"];
    for _ in 0..2 {
        printed(&agent, &folder, &words);
        let rows = fs::read(in_folder("owls.json")).unwrap();
        let rows: Value = serde_json::from_slice(&rows).unwrap();
        assert_eq!(rows[0], json!({ "title": "Owl 1" }));
    }
    assert!(!in_folder("owls-2.json").exists());

    let high = format!("{address}high");
    for (words, name) in [
        (&["shot", &high][..], "127.0.0.1.webp"),
        (&["shot", &high, "--out", "page.png"][..], "page.png"),
        (&["shot", &high, "--out=page.jpg"][..], "page.jpg"),
    ] {
        assert!(printed(&agent, &folder, words).ends_with(name));
        // The ending has to be true.
        let picture = image::open(in_folder(name)).unwrap().into_rgb8();
        assert_eq!(picture.height(), 3000, "{name}");
        let [red, green, blue] = picture.get_pixel(picture.width() / 2, 2900).0;
        assert!(red < 5 && blue < 5 && green.abs_diff(128) < 5, "{name}: {red} {green} {blue}");
    }

    let moves = format!("{address}moves");
    printed(&agent, &folder, &["film", &moves, "--seconds", "1", "--out", "a.gif"]);
    assert!(fs::read(in_folder("a.gif")).unwrap().starts_with(b"GIF89a"));
    let output = run(&agent, &folder, &["film", &high, "--seconds", "1", "--out", "b.gif"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(notes(&output).contains("Nothing moved") && !in_folder("b.gif").exists());

    // The window keeps nothing of all this.
    let left = agent.folder.path().join("agent-files");
    assert!(!left.exists() || fs::read_dir(left).unwrap().next().is_none());
}

#[test]
fn a_command_says_what_went_wrong() {
    let site = shop();
    let agent = agent!(&json!({}), None);
    let folder = tempfile::tempdir().unwrap();
    let owl = format!("{}owl", site.address());
    let fails = |words: &[&str], code: i32, wanted: &str| {
        let output = run(&agent, &folder, words);
        assert_eq!((output.status.code(), stdout(&output).as_str()), (Some(code), ""));
        assert!(notes(&output).contains(wanted), "{}", notes(&output));
    };
    fails(&["fly", &owl], 2, "There is no do fly.");
    fails(&["shot", &owl, "--out", "a.txt"], 2, "has to end with .webp");
    fails(&["rows", &owl], 1, "no list");
    fails(&["shot", &owl, "--out", "nowhere/a.webp"], 1, "couldn't write the file");
    fails(&["shot", "http://127.0.0.1:1/"], 1, "");
    allow(&agent.folder, &json!({ "asks": false }));
    fails(&["read", &owl], 1, "stays closed");
    allow(&agent.folder, &json!({ "asks": false, "home": true, "allowed": false }));
    fails(&["read", &owl], 1, "Agents and commands are turned off");
    allow(&agent.folder, &json!({ "asks": false, "home": true, "acts": false }));
    fails(&["script", &owl, "1"], 1, "only read");
    assert!(printed(&agent, &folder, &["read", &owl]).contains("Barn owl"));
}

#[test]
fn commands_wait_for_each_other_and_make_way_for_an_agent() {
    let site = shop();
    let mut agent = agent!(&json!({}), None);
    let folder = tempfile::tempdir().unwrap();
    let owl = format!("{}owl", site.address());
    let all: Vec<_> = (0..4)
        .map(|_| command(&agent, &folder, &["script", &owl, "document.title"]).spawn().unwrap())
        .collect();
    for one in all {
        let output = one.wait_with_output().unwrap();
        assert_eq!(stdout(&output).trim(), "Barn owl", "{output:?}");
    }
    // An agent has to wait a minute after another one, but not after a command.
    let reply = agent.call("read_pages", json!({ "addresses": [owl], "tab": null }));
    assert!(!reply.failed, "{}", reply.text);
}

#[test]
fn a_command_cant_use_the_tabs_of_the_person() {
    let site = shop();
    let agent = agent!(&json!({}), Some(&format!("{}owl", site.address())));
    let door = fs::read_to_string(agent.folder.path().join("door")).unwrap();
    let say = |asks: bool, tool: &str, arguments: Value| {
        allow(&agent.folder, &json!({ "asks": asks, "home": true }));
        let mut line = knock(&door).unwrap();
        let about = json!({ "progressToken": 1 });
        let parameters = json!({ "name": tool, "arguments": arguments, "_meta": about });
        for message in [
            json!({ "program": "A command", "command": true }),
            json!({ "id": 1, "method": "tools/call", "params": parameters }),
        ] {
            writeln!(line.output, "{message}").unwrap();
        }
        let (sender, answer) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut text = String::new();
            let _ = BufReader::new(line.input).read_line(&mut text);
            let _ = sender.send(text);
        });
        let answer = answer.recv_timeout(common::agent::TIME_LIMIT).unwrap();
        println!("{tool}: {answer}");
        serde_json::from_str::<Value>(&answer).unwrap()
    };
    let open = json!({ "address": site.address() });
    for (tool, arguments) in [("read_open_page", json!({})), ("open_page", open)] {
        let answer = say(false, tool, arguments);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("only work in clean pages"), "{text}");
    }
    // Whoever waits at the terminal learns that the window has a question.
    let answer = say(true, "read_pages", json!({ "addresses": [site.address()] }));
    assert!(answer["params"]["message"].as_str().unwrap().contains("press Allow"), "{answer}");
}
