//! Opens pages through a service for names and through proxies. All of them are in this program.
//!
//! No name here exists anywhere else. So a page that arrives took the way that it should.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use hedgewren_core::{Names, Proxy, ProxyKind, Request, Route, Unwanted, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, PageEvent, Surface};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection};
use winit::dpi::PhysicalSize;

/// Windows sometimes looks for a proxy of its own before it asks about a certificate.
const TIME_LIMIT: Duration = Duration::from_secs(60);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// The page counts as loaded once everything on it arrived or failed. Nothing arrives, because nobody
/// knows who signed the certificates of the websites. But they see who tries to greet them.
///
/// Every visit has names of its own, because something from the last one can still be on its way.
const PAGE: &str = "<!DOCTYPE html><script src='https://VISIT-cdn.news.example:PORT/'></script>
    <script src='https://VISIT-bank.news.example:PORT/'></script>
    <script src='https://VISIT-stats.news.example:PORT/'></script>
    <img src='https://VISIT-nowhere.example:PORT/'>
    <script>
        const socket = new WebSocket('wss://VISIT-chat.news.example:PORT/');
        socket.onerror = () => { document.title = 'done'; };
    </script>";
const NAMES: [&str; 5] = [
    "bank.news.example",
    "cdn.news.example",
    "chat.news.example",
    "nowhere.example",
    "stats.news.example",
];
/// The websites that can be greeted without a proxy. Two of them have a key, so nobody on the way sees
/// their name, only the one that they share with others.
const GREETED: [&str; 3] = ["cdn.news.example", "cover-of-bank.example", "cover-of-chat.example"];

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    // The threads below couldn't stop the test if something were wrong with the certificates.
    drop(identity("x.example", 1));
    let (greeted, asked, website) = website();
    let (names, resolver) = resolver();
    let (through_socks, socks) = proxy(socks);
    let (through_http, http) = proxy(http);

    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let judge = |request: &Request| match request.url.host_str() {
        Some("x.tracker.example") => Verdict::Block(Unwanted::Tracker, None),
        _ => Verdict::Allow,
    };
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), Arc::new(judge));
    let surface = Surface::offscreen(SIZE).unwrap();
    let visit = Cell::new(0);
    // What arrived of this visit, without its number and without repetitions.
    let all = |receiver: &Receiver<String>| {
        let mark = format!("{}-", visit.get());
        let names =
            receiver.try_iter().filter_map(|name| Some(name.strip_prefix(&mark)?.to_owned()));
        names.collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>()
    };
    // Opens the page, and returns the names of the websites that heard from it.
    let open = || {
        visit.set(visit.get() + 1);
        let address = format!("http://127.0.0.1:{website}/{}", visit.get());
        let page = engine.open(Url::parse(&address).unwrap(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        let until = Instant::now() + TIME_LIMIT;
        let mut is_loaded = false;
        while !is_loaded || page.title().as_deref() != Some("done") {
            assert!(Instant::now() < until, "the page takes too long");
            engine.work();
            for event in page.take_events() {
                match event {
                    PageEvent::NewFrame => {
                        page.paint();
                    }
                    PageEvent::Loaded => is_loaded = true,
                    PageEvent::Failed { why, .. } => panic!("the page itself failed: {why:?}"),
                    PageEvent::Crashed(why) => panic!("crashed: {why}"),
                    _ => {}
                }
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
        all(&greeted)
    };
    let at = |kind, port| Proxy::parse(kind, &format!("127.0.0.1:{port}")).unwrap();
    let service = |port| Names::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let use_names = |port| engine.use_route(&Route { names: service(port), ..Route::default() });
    let use_proxy = |proxy| engine.use_route(&Route { proxy: Some(proxy), ..Route::default() });

    // The computer knows none of the names.
    assert_eq!(open(), [""; 0]);
    assert_eq!(all(&names), [""; 0]);

    use_names(resolver);
    // The service says that one of the names leads nowhere, and that one belongs to a tracker.
    assert_eq!(open(), GREETED);
    assert_eq!(all(&names), NAMES);
    // Windows asks about a certificate that it doesn't know.
    assert_eq!(all(&asked), if cfg!(windows) { &GREETED[..] } else { &[] });

    // If the service is gone, nobody else gets to know the names.
    use_names(1);
    assert_eq!(open(), [""; 0]);

    let mut with_password = at(ProxyKind::Socks5, socks);
    (with_password.user, with_password.password) = ("me".to_owned(), "secret".to_owned());
    let proxies = [(with_password, &through_socks), (at(ProxyKind::Http, http), &through_http)];
    for (proxy, connections) in proxies {
        use_proxy(proxy.clone());
        assert_eq!(open(), NAMES, "{proxy:?}");
        // The page itself is on this computer, and that isn't on the other side of a proxy.
        let expected = NAMES.map(|name| format!("{name}:{website}"));
        assert_eq!(all(connections), expected, "{proxy:?}");
        // Windows would ask around the proxy, so it must not even know about the certificate.
        assert_eq!(all(&asked), [""; 0], "{proxy:?}");
    }

    let mut wrong = at(ProxyKind::Socks5, socks);
    (wrong.user, wrong.password) = ("me".to_owned(), "wrong".to_owned());
    for proxy in [wrong, at(ProxyKind::Socks5, 1), at(ProxyKind::Http, 1)] {
        use_proxy(proxy.clone());
        assert_eq!(open(), [""; 0], "{proxy:?}");
    }
    // A proxy finds the names itself.
    assert_eq!(all(&names), [""; 0]);
    println!("everything took its way");
}

/// Has the page. Says which websites someone looks for here, and about whose certificate someone wants
/// to know more.
fn website() -> (Receiver<String>, Receiver<String>, u16) {
    let ((sender, greeted), (tell, asked)) = (channel(), channel());
    let port = serve(move |port, mut stream| {
        let mut start = [0; 4096];
        let length = stream.read(&mut start).unwrap_or_default();
        let start = &start[..length];
        // This is how an encrypted connection starts, and the name follows as it is.
        if start.first() == Some(&0x16) {
            let is_part = |byte: &u8| byte.is_ascii_alphanumeric() || b"-.".contains(byte);
            let mut words = start.split(|byte| !is_part(byte));
            let name =
                words.find(|word| word.ends_with(b".example")).expect("the name of a website");
            let name = String::from_utf8_lossy(name).into_owned();
            let _ = sender.send(name.clone());
            let mut connection = ServerConnection::new(Arc::new(identity(&name, port))).unwrap();
            let mut all = start.chain(&stream);
            while connection.is_handshaking() {
                let is_over = connection.wants_read()
                    && connection.read_tls(&mut all).unwrap_or_default() == 0;
                let is_wrong = connection.process_new_packets().is_err();
                while connection.wants_write() && connection.write_tls(&mut &stream).is_ok() {}
                if is_over || is_wrong {
                    break;
                }
            }
        } else {
            let request = String::from_utf8_lossy(start);
            let path = request.split(' ').nth(1).unwrap_or_default();
            if let Some(name) = path.strip_prefix("/who-signed/") {
                let _ = tell.send(name.to_owned());
            }
            let page = PAGE.replace("PORT", &port.to_string()).replace("VISIT", &path[1..]);
            answer(&stream, "text/html", page.as_bytes());
        }
    });
    (greeted, asked, port)
}

/// A certificate for a website. Nobody knows who signed it, and it has an address where one can ask.
/// It is written down as in RFC 5280.
fn identity(name: &str, port: u16) -> ServerConfig {
    const SEQUENCE: u8 = 0x30;
    fn item(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
        let content = parts.concat();
        let [high, low] = u16::try_from(content.len()).unwrap().to_be_bytes();
        // Nobody accepts a longer way to write a length than it needs.
        let length: &[u8] = match (high, low) {
            (0, 0..0x80) => &[low],
            (0, _) => &[0x81, low],
            _ => &[0x82, high, low],
        };
        [&[kind], length, &content].concat()
    }
    let named = |name: &str| {
        let name = item(SEQUENCE, &[b"\x06\x03\x55\x04\x03", &item(0x0c, &[name.as_bytes()])]);
        item(SEQUENCE, &[&item(0x31, &[&name])])
    };
    let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let signed_with = item(SEQUENCE, &[b"\x06\x08\x2a\x86\x48\xce\x3d\x04\x03\x02"]);
    let years = item(SEQUENCE, &[b"\x17\x0d250101000000Z\x17\x0d491231235959Z"]);
    let names = item(SEQUENCE, &[&item(0x82, &[name.as_bytes()])]);
    let names = item(SEQUENCE, &[b"\x06\x03\x55\x1d\x11", &item(0x04, &[&names])]);
    let place = format!("http://127.0.0.1:{port}/who-signed/{name}");
    let signer =
        [&b"\x06\x08\x2b\x06\x01\x05\x05\x07\x30\x02"[..], &item(0x86, &[place.as_bytes()])];
    let signer = item(0x04, &[&item(SEQUENCE, &[&item(SEQUENCE, &signer)])]);
    let signer = item(SEQUENCE, &[b"\x06\x08\x2b\x06\x01\x05\x05\x07\x01\x01", &signer]);
    let content = item(
        SEQUENCE,
        &[
            b"\xa0\x03\x02\x01\x02\x02\x01\x01",
            &signed_with,
            &named("Nobody"),
            &years,
            &named(name),
            key.public_key().as_der().unwrap().as_ref(),
            &item(0xa3, &[&item(SEQUENCE, &[&names, &signer])]),
        ],
    );
    let signature = key.sign(&SystemRandom::new(), &content).unwrap();
    let signature = item(0x03, &[&[0], signature.as_ref()]);
    let certificate = CertificateDer::from(item(SEQUENCE, &[&content, &signed_with, &signature]));
    let key = PrivatePkcs8KeyDer::from(key.to_pkcs8v1().unwrap().as_ref().to_vec());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ServerConfig::builder_with_provider(provider);
    let builder = builder.with_safe_default_protocol_versions().unwrap().with_no_client_auth();
    builder.with_single_cert(vec![certificate], key.into()).unwrap()
}

/// Finds names over HTTP, and says which ones.
fn resolver() -> (Receiver<String>, u16) {
    let (sender, names) = channel();
    let port = serve(move |_, stream| {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let lines = reader.by_ref().lines().map_while(Result::ok);
        let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
        assert_eq!(head[0], "POST /dns-query HTTP/1.1");
        let length = head.iter().find_map(|line| line.strip_prefix("content-length: "));
        let mut question = vec![0; length.unwrap().parse().unwrap()];
        reader.read_exact(&mut question).unwrap();
        let (name, end) = read_name(&question);
        let kind = question[end + 1];
        // The question again, with the bits for an answer.
        let mut reply = question[..end + 4].to_vec();
        reply[2..4].copy_from_slice(&[0x81, 0x80]);
        reply[6..12].fill(0);
        let mut add = |owner: &[u8], kind: u8, data: &[u8]| {
            reply[7] += 1;
            reply.extend(owner);
            reply.extend([0, kind, 0, 1, 0, 0, 0, 60, 0, data.len() as u8]);
            reply.extend(data);
        };
        // The place of the name in the question.
        let mut owner = vec![0xc0, 12];
        if name.ends_with("-stats.news.example") {
            let tracker = write_name("x.tracker.example");
            add(&owner, 5, &tracker);
            owner = tracker;
        }
        // About another port than the usual one, the question has it in front of the name.
        let website = name.rsplit("._https.").next().unwrap();
        let mut labels = website.split(['-', '.']);
        if let (true, Some(visit), Some(start @ ("bank" | "chat"))) =
            (kind == 65 && website != name, labels.next(), labels.next())
        {
            let key = key(&format!("{visit}-cover-of-{start}.example"));
            let length = [0, 5, 0, key.len() as u8];
            add(&owner, 65, &[&[0, 1][..], &write_name(website), &length, &key].concat());
        }
        if kind == 1 && !name.ends_with("-nowhere.example") {
            add(&owner, 1, &[127, 0, 0, 1]);
        }
        let _ = sender.send(name);
        answer(&stream, "application/dns-message", &reply);
    });
    (names, port)
}

/// The key of a website that is behind the public name of a bigger one, as in RFC 9849. Nobody has the
/// other half of it, so the website can't open.
fn key(public_name: &str) -> Vec<u8> {
    let part = |bytes: &[u8]| [&[0, bytes.len() as u8], bytes].concat();
    let mut place = [0; 32];
    place[0] = 9;
    let name = [&[public_name.len() as u8], public_name.as_bytes()].concat();
    // X25519, and then SHA-256 with AES-128.
    let content = [&[1, 0, 0x20][..], &part(&place), &part(&[0, 1, 0, 1]), &[0], &name, &[0, 0]];
    part(&[&[0xfe, 0x0d][..], &part(&content.concat())].concat())
}

/// The name in a question, and where it ends.
fn read_name(message: &[u8]) -> (String, usize) {
    let (mut parts, mut place) = (Vec::new(), 12);
    while message[place] != 0 {
        let end = place + 1 + message[place] as usize;
        parts.push(String::from_utf8(message[place + 1..end].to_vec()).unwrap());
        place = end;
    }
    (parts.join("."), place + 1)
}

fn write_name(name: &str) -> Vec<u8> {
    let parts = name.split('.').flat_map(|part| [&[part.len() as u8], part.as_bytes()].concat());
    parts.chain([0]).collect()
}

/// Leads every connection to this computer, whatever its name is, and says that name.
fn proxy(greet: fn(&mut TcpStream) -> Option<String>) -> (Receiver<String>, u16) {
    let (sender, connections) = channel();
    let port = serve(move |_, mut stream| {
        let Some(target) = greet(&mut stream) else { return };
        let port: u16 = target.rsplit(':').next().unwrap().parse().unwrap();
        let _ = sender.send(target);
        let there = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut back, mut to) = (there.try_clone().unwrap(), stream.try_clone().unwrap());
        thread::spawn(move || {
            let _ = std::io::copy(&mut back, &mut to);
            let _ = to.shutdown(Shutdown::Both);
        });
        let _ = std::io::copy(&mut stream, &mut { there });
    });
    (connections, port)
}

/// The start of a connection as in RFC 1928 and 1929. Lets in only one person.
fn socks(stream: &mut TcpStream) -> Option<String> {
    let mut read = |length: usize| {
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let [5, count] = read(2)?[..] else { panic!("not SOCKS5") };
    assert!(read(count.into())?.contains(&2), "the browser offers no password");
    stream.write_all(&[5, 2]).ok()?;
    let mut read = |length: usize| {
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let length = read(2)?[1];
    let user = read(length.into())?;
    let length = read(1)?[0];
    let password = read(length.into())?;
    let is_right = user == b"me" && password == b"secret";
    stream.write_all(&[1, u8::from(!is_right)]).ok()?;
    if !is_right {
        return None;
    }
    let mut start = [0; 5];
    stream.read_exact(&mut start).ok()?;
    let [5, 1, 0, 3, length] = start else { panic!("the name should go to the proxy: {start:?}") };
    let mut rest = vec![0; usize::from(length) + 2];
    stream.read_exact(&mut rest).ok()?;
    let (name, port) = rest.split_at(length.into());
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).ok()?;
    let port = u16::from_be_bytes([port[0], port[1]]);
    Some(format!("{}:{port}", String::from_utf8_lossy(name)))
}

fn http(stream: &mut TcpStream) -> Option<String> {
    // One at a time, because everything after the empty line belongs to the connection.
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut words = head.split(' ');
    assert_eq!(words.next(), Some("CONNECT"), "{head}");
    stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").ok()?;
    words.next().map(str::to_owned)
}

/// Calls `answer` for every connection, each on its own thread.
fn serve(answer: impl Fn(u16, TcpStream) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = Arc::new(answer);
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let answer = answer.clone();
            thread::spawn(move || answer(port, stream));
        }
    });
    port
}

fn answer(mut stream: &TcpStream, kind: &str, body: &[u8]) {
    let length = body.len();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
         Connection: close\r\n\r\n"
    );
    let _ = stream.write_all(&[head.as_bytes(), body].concat());
}

#[derive(Clone)]
struct Waker(SyncSender<()>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.try_send(());
    }
}
