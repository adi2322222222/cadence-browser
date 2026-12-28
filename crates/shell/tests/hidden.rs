//! Opens a hidden window with a relay that only pretends, and looks at everything that wants to get
//! out. The websites are inside of the relay, so whatever goes around it doesn't find them.
//!
//! Without a screen there is no window, and then this test does nothing. See `light.rs`.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use common::{header, lead_here, page, path};

/// With this, the program is the relay. It names the folder where both find what the other one wrote.
const PLACE: &str = "HEDGEWREN_TEST_PLACE";
const TIME_LIMIT: Duration = Duration::from_secs(60);
/// How long something that shouldn't happen has time to happen.
const MOMENT: Duration = Duration::from_secs(3);

/// Tries everything that could go around the relay, says what it can find out, and then goes to
/// another website. `HOME` is a port of this computer.
const PAGE: &str = "<!DOCTYPE html><title>News</title>
    <img src='http://cdn.onion/picture'>
    <img src='http://127.0.0.1:HOME/home'>
    <img src='https://direct.example:HOME/direct'>
    <iframe src='http://localhost:HOME/frame'></iframe>
    <script>
        for (const address of ['ws://chat.onion/', 'ws://127.0.0.1:HOME/', 'wss://chat.example/'])
            new WebSocket(address);
        const zone = Intl.DateTimeFormat().resolvedOptions();
        const seen = new URLSearchParams({
            zone: zone.timeZone,
            locale: zone.locale,
            offset: new Date(2026, 6, 1).getTimezoneOffset(),
            language: navigator.language,
            cores: navigator.hardwareConcurrency,
        });
        const send = address => fetch(address, { method: 'POST', mode: 'no-cors', body: 'x' });
        addEventListener('load', async () => {
            await send('http://other.onion/post');
            await fetch('/seen?' + seen);
            location = 'http://second.onion/next';
        });
    </script>";

/// What someone asked the relay for.
struct Wish {
    user: String,
    password: String,
    place: String,
    /// The first line and the headers, or nothing if it is encrypted.
    request: String,
}

fn main() -> ExitCode {
    if let Some(place) = env::var_os(PLACE).filter(|_| env::args_os().len() == 2) {
        return relay(Path::new(&place));
    }
    let has_screen = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|name| env::var_os(name).is_some());
    if cfg!(not(windows)) && !has_screen {
        println!("not tested, because there is no screen");
        return ExitCode::SUCCESS;
    }
    let folder = tempfile::tempdir().unwrap();
    let (at_home, home) = home();
    let (wishes, port) = websites(home);
    let place = folder.path().join("place");
    fs::create_dir(&place).unwrap();
    fs::write(place.join("port"), port.to_string()).unwrap();

    let mut window = open(folder.path(), &place, "http://news.onion/");
    // It is still connecting, so nothing leaves.
    wait_until(|| place.join("password").exists());
    thread::sleep(MOMENT);
    assert_eq!(wishes.try_iter().count(), 0, "something didn't wait for the relay");
    fs::write(place.join("go"), "").unwrap();

    let mut all = Vec::new();
    wait_until(|| {
        all.extend(wishes.try_iter());
        all.iter().any(|wish: &Wish| path(&wish.request) == "/next")
    });
    thread::sleep(MOMENT);
    all.extend(wishes.try_iter());
    window.kill().unwrap();
    window.wait().unwrap();

    let password = fs::read_to_string(place.join("password")).unwrap();
    assert!(password.len() >= 32);
    let mut places = Vec::new();
    for Wish { user, password: given, place, request } in &all {
        println!("{user} to {place}: {}", request.lines().next().unwrap_or("encrypted"));
        assert_eq!(given, &password);
        places.push((user.as_str(), place.as_str()));
    }
    places.sort_unstable();
    places.dedup();
    let direct = format!("direct.example:{home}");
    // Every website in the tab has a way of its own, and everything on its page uses that.
    assert_eq!(
        places,
        [
            ("news.onion", "cdn.onion:80"),
            ("news.onion", "chat.example:443"),
            ("news.onion", "chat.onion:80"),
            ("news.onion", &*direct),
            ("news.onion", "news.onion:80"),
            ("news.onion", "other.onion:80"),
            ("second.onion", "second.onion:80"),
        ]
    );
    assert_eq!(at_home.try_iter().collect::<Vec<_>>(), [""; 0], "something went around the relay");

    let find = |wanted: &str| {
        let request = all.iter().find(|wish| path(&wish.request).starts_with(wanted));
        request.unwrap_or_else(|| panic!("no {wanted}")).request.as_str()
    };
    let seen = path(find("/seen?"));
    for expected in ["zone=UTC", "locale=en-US", "offset=0", "language=en-US", "cores=4"] {
        assert!(seen.split(['?', '&']).any(|pair| pair == expected), "{expected} in {seen}");
    }
    assert_eq!(header(find("/seen?"), "Accept-Language"), "en-US");
    // Nobody else hears the name of the first website.
    for wanted in ["/picture", "/post", "/next"] {
        assert!(!find(wanted).contains("news.onion"), "{}", find(wanted));
    }
    // Only what the relay needs the next time stays. It wrote nothing, so there is nothing.
    let left = fs::read_dir(folder.path().join("remembered")).into_iter().flatten().count();
    assert_eq!(left, 0, "a hidden window left something behind");
    println!("nothing went around the relay");
    ExitCode::SUCCESS
}

/// Opens the window like the browser does, but so that it can be closed again.
fn open(folder: &Path, place: &Path, address: &str) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hedgewren"));
    lead_here(&mut command, folder, &["direct.example"]);
    command
        .args(["--hidden", "-"])
        .env("TZ", "UTC")
        .env("HEDGEWREN_FOLDER", folder.join("remembered"))
        .env("HEDGEWREN_TEST_RELAY", env::current_exe().unwrap())
        .env(PLACE, place)
        .env_remove("https_proxy")
        .env_remove("HTTPS_PROXY")
        .stdin(Stdio::piped());
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, folder);
    }
    let mut window = command.spawn().unwrap();
    writeln!(window.stdin.take().unwrap(), "{address}").unwrap();
    window
}

fn wait_until(mut is_true: impl FnMut() -> bool) {
    let until = Instant::now() + TIME_LIMIT;
    while !is_true() {
        assert!(Instant::now() < until, "that takes too long");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The program that the browser starts. The other half of the relay is in [`websites`].
fn relay(place: &Path) -> ExitCode {
    let mut lines = io::stdin().lines().map_while(Result::ok);
    let password = lines.next().unwrap();
    println!("progress 40 ");
    fs::write(place.join("password"), password).unwrap();
    wait_until(|| place.join("go").exists());
    println!("open {}", fs::read_to_string(place.join("port")).unwrap());
    // The browser is gone once the pipe ends.
    lines.for_each(drop);
    ExitCode::SUCCESS
}

/// A port of this computer where nobody should come. Says who did.
fn home() -> (Receiver<String>, u16) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let (sender, came) = channel();
    thread::spawn(move || {
        for mut stream in door.incoming().map_while(Result::ok) {
            let mut start = [0; 100];
            let length = stream.read(&mut start).unwrap_or_default();
            let _ = sender.send(String::from_utf8_lossy(&start[..length]).into_owned());
        }
    });
    (came, port)
}

/// All websites, behind a SOCKS5 proxy.
fn websites(home: u16) -> (Receiver<Wish>, u16) {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let (sender, wishes) = channel();
    thread::spawn(move || {
        for stream in door.incoming().map_while(Result::ok) {
            let sender = sender.clone();
            // Whoever leaves in the middle of it doesn't matter.
            thread::spawn(move || drop(serve(stream, home, &sender)));
        }
    });
    (wishes, port)
}

fn serve(mut stream: TcpStream, home: u16, sender: &Sender<Wish>) -> io::Result<()> {
    let some = |stream: &mut TcpStream| {
        let mut length = [0];
        stream.read_exact(&mut length)?;
        let mut bytes = vec![0; length[0].into()];
        stream.read_exact(&mut bytes)?;
        io::Result::Ok(bytes)
    };
    let text = |bytes| String::from_utf8(bytes).unwrap();
    stream.read_exact(&mut [0])?;
    some(&mut stream)?;
    stream.write_all(&[5, 2])?;
    stream.read_exact(&mut [0])?;
    let (user, password) = (text(some(&mut stream)?), text(some(&mut stream)?));
    stream.write_all(&[1, 0])?;
    let mut head = [0; 4];
    stream.read_exact(&mut head)?;
    assert_eq!(head, [5, 1, 0, 3], "it says the name, and doesn't look it up");
    let host = text(some(&mut stream)?);
    let mut port = [0; 2];
    stream.read_exact(&mut port)?;
    let place = format!("{host}:{}", u16::from_be_bytes(port));
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])?;

    if !host.ends_with(".onion") {
        // It would have to be encrypted, and nobody here has a certificate.
        let mut start = [0];
        stream.read_exact(&mut start)?;
        assert_eq!(start, [0x16], "{place} hears something that isn't encrypted");
        let _ = sender.send(Wish { user, password, place, request: String::new() });
        return Ok(());
    }
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    while !request.ends_with("\r\n\r\n") {
        if reader.read_line(&mut request)? == 0 {
            return Ok(());
        }
    }
    let request = request.replace("\r\n", "\n");
    let mut body = vec![0; header(&request, "Content-Length").parse().unwrap_or_default()];
    reader.read_exact(&mut body)?;
    let html = if path(&request) == "/" { PAGE } else { "<title>Something</title>" };
    let html = html.replace("HOME", &home.to_string());
    let _ = sender.send(Wish { user, password, place, request });
    reader.get_mut().write_all(page(&html).as_bytes())
}
