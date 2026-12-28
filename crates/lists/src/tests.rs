use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use hedgewren_blocker::Blocker;
use hedgewren_core::{Preset, Request, RequestKind, Url};
use tempfile::TempDir;

use super::*;
use crate::store::PASSES;

/// The lists in the repository, with `extra` at the end of EasyList.
fn lists(extra: &str) -> Lists {
    upstream()
        .map(|(name, _)| {
            let path = format!("{}/../blocker/lists/{name}.txt", env!("CARGO_MANIFEST_DIR"));
            if name == PASSING {
                return (name.to_owned(), format!("||{HARMFUL}^\n"));
            }
            let mut text = std::fs::read_to_string(path).unwrap();
            if name == "easylist/easylist" {
                text.push_str(extra);
            }
            (name.to_owned(), text)
        })
        .collect()
}

fn blocks(blocker: &Blocker, url: &str) -> bool {
    let request = Request {
        url: Url::parse(url).unwrap(),
        page: Url::parse("https://news.example/").ok(),
        kind: RequestKind::Script,
        method: "GET".to_owned(),
        asked_by_person: false,
    };
    blocker.check(&request, Preset::Standard).is_some()
}

/// A website that someone broke into.
const HARMFUL: &str = "broken-into.example";
const FRESH: &str = "https://fresh-tracker.example/a.js";
const EXTRA: &str = "\n||fresh-tracker.example^\n";

/// A server with a note and the lists. Returns its address and the requests that it got.
fn serve(note: Vec<u8>, bundle: Vec<u8>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (sender, requests) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let name = request[0].split(' ').nth(1).unwrap().trim_start_matches('/');
            let file = if name == NOTE { &note } else { &bundle };
            let _ = sender.send(request.join("\n"));
            let length = file.len();
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(file));
        }
    });
    (address, requests)
}

fn release(lists: &Lists, made: u64) -> (Vec<u8>, Vec<u8>) {
    let (note, bytes) = bundle(lists, made).unwrap();
    (serde_json::to_vec(&note).unwrap(), bytes)
}

fn store(folder: &TempDir, version: &str) -> Store {
    Store::new(folder.path().join("lists"), version)
}

fn ask(store: &Store, note: Vec<u8>, bundle: Vec<u8>) -> (Result<Option<Blocker>, Error>, usize) {
    let (address, requests) = serve(note, bundle);
    let answer = check(&Source::new(&address), store);
    (answer, requests.try_iter().count())
}

#[test]
fn newer_lists_are_taken_and_kept() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder, "1.0");
    assert!(store.load().is_none());
    assert_eq!(store.made(), built_in_made());

    let mut lists = lists(EXTRA);
    lists.insert(LOGS.to_owned(), "the logs".to_owned());
    let (note, bytes) = release(&lists, built_in_made() + 1);
    let (answer, requests) = ask(&store, note, bytes);
    assert!(blocks(&answer.unwrap().unwrap(), FRESH));
    assert_eq!(requests, 2);
    assert_eq!(store.logs().as_deref(), Some("the logs"));
    assert_eq!(store.made(), built_in_made() + 1);
    assert!(store.last_check().is_some());

    // The next start takes them without asking anyone.
    assert!(blocks(&store.load().unwrap(), FRESH));
    // Another version of the browser makes its own rules out of them.
    let updated = self::store(&folder, "2.0");
    assert!(updated.load().is_none());
    assert!(blocks(&updated.rebuild().unwrap().unwrap(), FRESH));
    assert!(updated.load().is_some());
}

#[test]
fn websites_that_were_broken_into_are_soon_forgotten() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder, "1.0");
    let harmful = format!("https://{HARMFUL}/");
    let made = built_in_made() + 1;
    let (note, bytes) = release(&lists(EXTRA), made);
    assert!(blocks(&ask(&store, note, bytes).0.unwrap().unwrap(), &harmful));
    for (now, still_counts) in [(made + PASSES, true), (made + PASSES + 1, false)] {
        let loaded = store.load_at(now).unwrap();
        let rebuilt = store.rebuild_at(now).unwrap().unwrap();
        for blocker in [loaded, rebuilt] {
            assert_eq!(blocks(&blocker, &harmful), still_counts);
            assert!(blocks(&blocker, FRESH));
        }
    }
}

#[test]
fn nothing_older_is_taken() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder, "1.0");
    for made in [1, built_in_made(), u64::MAX / 2] {
        let (note, bytes) = release(&lists(EXTRA), made);
        let (answer, requests) = ask(&store, note, bytes);
        assert!(answer.unwrap().is_none(), "{made}");
        assert_eq!(requests, 1, "it doesn't need the lists");
    }
    assert!(store.load().is_none());
}

#[test]
fn damaged_or_spoiled_lists_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder, "1.0");
    let made = built_in_made() + 1;

    let (note, mut bytes) = release(&lists(EXTRA), made);
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    assert!(matches!(ask(&store, note.clone(), bytes).0, Err(Error::Damaged)));

    let (_, longer) = release(&lists(""), made);
    assert!(ask(&store, note, longer).0.is_err());

    let (note, bytes) = release(&lists("\n||youtube.com^$document\n"), made);
    assert!(matches!(ask(&store, note, bytes).0, Err(Error::Unfit(_))));

    let mut missing = lists("");
    missing.remove("ublock/privacy");
    let (note, bytes) = release(&missing, made);
    assert!(matches!(ask(&store, note, bytes).0, Err(Error::Unfit(_))));

    assert!(store.load().is_none());
}

#[test]
fn requests_say_nothing_about_the_person() {
    let folder = tempfile::tempdir().unwrap();
    let (note, bytes) = release(&lists(EXTRA), built_in_made() + 1);
    let (address, requests) = serve(note, bytes);
    check(&Source::new(&address), &store(&folder, "1.0")).unwrap();
    for (request, file) in requests.try_iter().zip([NOTE, BUNDLE]) {
        let mut lines: Vec<_> =
            request.lines().filter(|line| !line.starts_with("host: 127.0.0.1:")).collect();
        lines.sort();
        let first = format!("GET /{file} HTTP/1.1");
        assert_eq!(lines, [&first, "accept: */*", "user-agent: Hedgewren"]);
    }
}

#[test]
fn every_list_has_a_place_to_come_from() {
    let all: Vec<_> = upstream().collect();
    assert!(all.len() > 20);
    assert!(all.iter().any(|(_, path)| path == "thirdparties/easylist/easylist.txt"));
}
