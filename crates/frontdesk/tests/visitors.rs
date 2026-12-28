//! Comes to the front desk as Claude would, and then as someone who means no good.
//!
//! This program is also the front desk that it starts, so it can't use the usual test harness.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_frontdesk::{Address, News, Paired, Program, Reception};
use serde_json::{Value, json};

const HOST: &str = "my-pc.tail1234.ts.net";
const BACK: &str = "https://claude.ai/api/mcp/auth_callback";
/// The example of RFC 7636.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const CODE: &str = "12345678";
const PATIENCE: Duration = Duration::from_secs(20);

fn main() {
    if let Some(token) = hedgewren_frontdesk::token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_frontdesk::work(token));
    }
    for (name, test) in [
        ("claude_gets_in_with_the_code", claude_gets_in_with_the_code as fn()),
        ("claude_knows_its_way_after_a_restart", claude_knows_its_way_after_a_restart),
        ("nobody_gets_in_without_a_yes", nobody_gets_in_without_a_yes),
        ("answers_go_to_the_one_who_asked", answers_go_to_the_one_who_asked),
        ("strangers_get_nothing", strangers_get_nothing),
        ("broken_messages_do_no_harm", broken_messages_do_no_harm),
        ("a_crowd_doesnt_stop_it", a_crowd_doesnt_stop_it),
    ] {
        let start = Instant::now();
        test();
        println!("test {name} ... ok ({:.1} s)", start.elapsed().as_secs_f32());
    }
}

struct Place {
    desk: Reception,
    news: Mutex<Receiver<News>>,
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name).then_some(value)
        })
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("{}\n{}", self.head, self.body))
    }
}

impl Place {
    fn open(paired: Vec<Paired>) -> Self {
        let (sender, news) = channel();
        let address = Address::read(HOST).unwrap();
        let tell = move |news| drop(sender.send(news));
        Self { desk: Reception::open(0, &address, paired, tell).unwrap(), news: Mutex::new(news) }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.desk.port())).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream
    }

    /// Sends exactly this, and returns everything that comes back.
    fn raw(&self, bytes: &[u8]) -> String {
        let mut stream = self.connect();
        let _ = stream.write_all(bytes);
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    }

    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Reply {
        read_reply(&self.raw(request(method, path, headers, body).as_bytes()))
    }

    fn form(&self, path: &str, fields: &[(&str, &str)]) -> Reply {
        let body: Vec<_> =
            fields.iter().map(|(name, value)| format!("{name}={}", encode(value))).collect();
        let kind = [("Content-Type", "application/x-www-form-urlencoded")];
        self.send("POST", path, &kind, &body.join("&"))
    }

    fn news(&self) -> News {
        self.news.lock().unwrap().recv_timeout(PATIENCE).expect("there are news")
    }

    /// Nobody told the browser anything.
    fn is_quiet(&self) -> bool {
        let news = self.news.lock().unwrap().recv_timeout(Duration::from_millis(200));
        matches!(news, Err(RecvTimeoutError::Timeout))
    }

    fn type_code(&self, code: &str) -> Reply {
        self.form("/authorize", &[&question()[..], &[("code", code)]].concat())
    }

    /// Types the right code, answers the question in the window, and returns the way back.
    fn sign_in(&self, allows: bool) -> String {
        self.desk.invite(Some(CODE.to_owned()));
        thread::scope(|scope| {
            let page = scope.spawn(|| self.type_code(CODE));
            let News::Asks(program) = self.news() else { panic!() };
            assert_eq!(program, "Claude");
            self.desk.decide(allows);
            let page = page.join().unwrap();
            assert_eq!(page.status, 303);
            page.header("location").unwrap().to_owned()
        })
    }

    fn exchange(&self, grant: &str) -> Reply {
        self.form(
            "/token",
            &[
                ("grant_type", "authorization_code"),
                ("code", grant),
                ("redirect_uri", BACK),
                ("client_id", "client"),
                ("code_verifier", VERIFIER),
                ("resource", &format!("https://{HOST}/mcp")),
            ],
        )
    }

    /// Pairs Claude, and returns its access key, its renewal key and what stays on the disk.
    fn pair(&self) -> (String, String, Vec<Paired>) {
        let keys = self.exchange(&grant(&self.sign_in(true)));
        assert_eq!(keys.status, 200, "{}", keys.body);
        let News::Paired(paired) = self.news() else { panic!() };
        let keys = keys.json();
        let key = |name: &str| keys[name].as_str().unwrap().to_owned();
        (key("access_token"), key("refresh_token"), paired)
    }

    fn renew(&self, key: &str) -> Reply {
        let fields =
            [("grant_type", "refresh_token"), ("refresh_token", key), ("client_id", "client")];
        self.form("/token", &fields)
    }

    fn mcp(&self, key: &str, message: &Value) -> Reply {
        read_reply(&self.raw(mcp(key, message).as_bytes()))
    }
}

fn question() -> [(&'static str, &'static str); 6] {
    [
        ("response_type", "code"),
        ("client_id", "client"),
        ("redirect_uri", BACK),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("state", "s&t"),
    ]
}

/// The address to which Claude sends the person.
fn sign_in_address() -> String {
    let query: Vec<_> =
        question().iter().map(|(name, value)| format!("{name}={}", encode(value))).collect();
    format!("/authorize?{}", query.join("&"))
}

fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> String {
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n");
    for (name, value) in headers {
        text += &format!("{name}: {value}\r\n");
    }
    format!("{text}Content-Length: {}\r\n\r\n{body}", body.len())
}

fn mcp(key: &str, message: &Value) -> String {
    let key = format!("Bearer {key}");
    let mut headers = vec![("Authorization", key.as_str()), ("Content-Type", "application/json")];
    let version = &message["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
    if let Some(version) = version.as_str() {
        headers.push(("MCP-Protocol-Version", version));
        headers.push(("Mcp-Method", message["method"].as_str().unwrap()));
        headers.extend(message["params"]["name"].as_str().map(|name| ("Mcp-Name", name)));
    }
    headers.push(("Accept", "application/json, text/event-stream"));
    request("POST", "/mcp", &headers, &message.to_string())
}

fn call(id: u32) -> Value {
    let meta = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28" });
    let parameters = json!({ "name": "read_page", "arguments": {}, "_meta": meta });
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": parameters })
}

fn read_reply(text: &str) -> Reply {
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or_else(|| panic!("no answer: {text:?}"));
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    Reply { status, head: head.to_owned(), body: body.to_owned() }
}

fn encode(text: &str) -> String {
    let letter = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
        byte => format!("%{byte:02X}"),
    };
    text.bytes().map(letter).collect()
}

fn grant(way_back: &str) -> String {
    let (place, rest) = way_back.split_once("?code=").unwrap();
    assert_eq!(place, BACK);
    let (grant, rest) = rest.split_once('&').unwrap();
    assert_eq!(rest, format!("state=s%26t&iss=https%3A%2F%2F{HOST}"));
    grant.to_owned()
}

fn claude_gets_in_with_the_code() {
    let place = Place::open(Vec::new());
    // Claude finds out by itself where to sign in.
    let greeting = json!({ "id": 0, "method": "initialize", "params": {} });
    let refused =
        place.send("POST", "/mcp", &[("Content-Type", "application/json")], &greeting.to_string());
    assert_eq!(refused.status, 401);
    let how = refused.header("www-authenticate").unwrap();
    let about = how.strip_prefix("Bearer resource_metadata=\"").unwrap().strip_suffix('"').unwrap();
    let start = format!("https://{HOST}");
    let about = place.send("GET", about.strip_prefix(&start).unwrap(), &[], "").json();
    assert_eq!(about["resource"], format!("{start}/mcp"));
    assert_eq!(about["authorization_servers"], json!([start]));
    let server = place.send("GET", "/.well-known/oauth-authorization-server", &[], "").json();
    assert_eq!(
        (&server["issuer"], &server["code_challenge_methods_supported"][0]),
        (&json!(start), &json!("S256"))
    );
    let client = place.send(
        "POST",
        "/register",
        &[("Content-Type", "application/json")],
        &json!({ "client_name": "Claude", "redirect_uris": [BACK] }).to_string(),
    );
    assert_eq!((client.status, client.json()["client_id"].is_string()), (201, true));

    // The page for the person works only while the window shows a code.
    let page = place.send("GET", &sign_in_address(), &[], "");
    assert!(page.body.contains("There is no code"), "{}", page.body);
    place.desk.invite(Some(CODE.to_owned()));
    let page = place.send("GET", &sign_in_address(), &[], "");
    assert!(page.body.contains("<h1>Let Claude use Hedgewren</h1>"), "{}", page.body);
    assert!(page.header("content-security-policy").unwrap().contains("default-src 'none'"));
    assert_eq!(page.header("referrer-policy"), Some("no-referrer"));
    assert!(place.type_code("00000000").body.contains("That isn't the code"));
    assert!(place.is_quiet());

    let (access, renewal, paired) = place.pair();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].name, "Claude");

    // Now it can speak with the browser, in the old way and in the new one.
    let echo = |message: Value| {
        thread::scope(|scope| {
            let (place, access) = (&place, &access);
            let reply = scope.spawn(move || place.mcp(access, &message));
            let News::Line(program, line) = place.news() else { panic!() };
            assert_eq!(program, paired[0].id);
            let line: Value = serde_json::from_str(&line).unwrap();
            let answer = json!({ "jsonrpc": "2.0", "id": line["id"], "result": line["method"] });
            place.desk.send(program, answer.to_string());
            reply.join().unwrap()
        })
    };
    let reply = echo(json!({ "id": "x", "method": "initialize", "params": {} }));
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.json(), json!({ "jsonrpc": "2.0", "id": "x", "result": "initialize" }));
    assert_eq!(echo(call(7)).json()["id"], 7);
    let ready = place.mcp(&access, &json!({ "method": "notifications/initialized" }));
    assert_eq!((ready.status, ready.body.as_str()), (202, ""));

    // It gets new keys with the old ones, and gives them up in the end.
    let keys = place.renew(&renewal);
    assert_eq!(keys.status, 200);
    let access = keys.json()["access_token"].as_str().unwrap().to_owned();
    assert!(matches!(place.news(), News::Paired(paired) if paired.len() == 1));
    assert_eq!(place.form("/revoke", &[("token", &access)]).status, 200);
    assert!(matches!(place.news(), News::Paired(paired) if paired.is_empty()));
    assert_eq!(place.mcp(&access, &call(1)).status, 401);
}

fn claude_knows_its_way_after_a_restart() {
    let place = Place::open(Vec::new());
    let (access, renewal, paired) = place.pair();
    let port = place.desk.port();
    drop(place);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(), "still open");

    let place = Place::open(paired.clone());
    let refused = place.mcp(&access, &call(1));
    assert_eq!(refused.status, 401);
    assert!(refused.header("www-authenticate").unwrap().contains("invalid_token"));
    let keys = place.renew(&renewal);
    let access = keys.json()["access_token"].as_str().unwrap().to_owned();
    assert!(matches!(place.news(), News::Paired(now) if now[0].id == paired[0].id));
    let ready = json!({ "method": "notifications/initialized" });
    assert_eq!(place.mcp(&access, &ready).status, 202);
    // The person removes it.
    place.desk.remove(paired[0].id);
    assert!(matches!(place.news(), News::Paired(paired) if paired.is_empty()));
    assert_eq!(place.mcp(&access, &ready).status, 401);
    let refused = place.renew(keys.json()["refresh_token"].as_str().unwrap());
    assert_eq!((refused.status, refused.json()), (400, json!({ "error": "invalid_grant" })));
}

fn nobody_gets_in_without_a_yes() {
    let place = Place::open(Vec::new());
    let way_back = place.sign_in(false);
    assert!(way_back.starts_with(&format!("{BACK}?error=access_denied&")), "{way_back}");
    // The code worked once.
    assert!(place.type_code(CODE).body.contains("There is no code"));

    // Some tries, and the code is over.
    place.desk.invite(Some(CODE.to_owned()));
    for _ in 0..4 {
        assert!(place.type_code("99999999").body.contains("That isn't the code"));
    }
    assert!(place.type_code("99999999").body.contains("There is no code"));
    assert!(matches!(place.news(), News::CodeIsOver));
    assert!(place.type_code(CODE).body.contains("There is no code"));

    // Someone who closes the page doesn't wait any more.
    place.desk.invite(Some(CODE.to_owned()));
    let mut stream = place.connect();
    let body = [&question()[..], &[("code", CODE)]].concat();
    let body: Vec<_> =
        body.iter().map(|(name, value)| format!("{name}={}", encode(value))).collect();
    stream.write_all(request("POST", "/authorize", &[], &body.join("&")).as_bytes()).unwrap();
    assert!(matches!(place.news(), News::Asks(_)));
    drop(stream);
    assert!(matches!(place.news(), News::AsksNoMore));

    // A grant works once. If it comes again, nobody knows who has it.
    let grant = grant(&place.sign_in(true));
    let keys = place.exchange(&grant);
    assert!(matches!(place.news(), News::Paired(paired) if paired.len() == 1));
    assert_eq!(place.exchange(&grant).status, 400);
    assert!(matches!(place.news(), News::Paired(paired) if paired.is_empty()));
    assert_eq!(place.mcp(keys.json()["access_token"].as_str().unwrap(), &call(1)).status, 401);
}

fn answers_go_to_the_one_who_asked() {
    let place = Place::open(Vec::new());
    let (first, _, paired) = place.pair();
    let program = paired[0].id;
    // Two conversations use the same number at the same time.
    thread::scope(|scope| {
        let one = scope.spawn(|| place.mcp(&first, &call(1)));
        let News::Line(_, line_one) = place.news() else { panic!() };
        let two = scope.spawn(|| place.mcp(&first, &call(1)));
        let News::Line(_, line_two) = place.news() else { panic!() };
        let answer = |line: &str, text: &str| {
            let line: Value = serde_json::from_str(line).unwrap();
            json!({ "jsonrpc": "2.0", "id": line["id"], "result": text }).to_string()
        };
        // Another program can't answer, and nobody listens for what isn't an answer.
        place.desk.send(Program(1), answer(&line_two, "wrong"));
        place.desk.send(program, r#"{"method":"notifications/progress","params":{}}"#.to_owned());
        place.desk.send(program, answer(&line_two, "two"));
        place.desk.send(program, answer(&line_one, "one"));
        assert_eq!(one.join().unwrap().json()["result"], "one");
        assert_eq!(two.join().unwrap().json()["result"], "two");
    });
    // Whoever hangs up doesn't want the answer any more.
    let mut stream = place.connect();
    stream.write_all(mcp(&first, &call(9)).as_bytes()).unwrap();
    let News::Line(_, asked) = place.news() else { panic!() };
    drop(stream);
    let News::Line(_, cancelled) = place.news() else { panic!() };
    let line = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    assert_eq!(line(&cancelled)["method"], "notifications/cancelled");
    assert_eq!(line(&cancelled)["params"]["requestId"], line(&asked)["id"]);
}

fn strangers_get_nothing() {
    let place = Place::open(Vec::new());
    let (access, ..) = place.pair();
    let body = call(1).to_string();
    let good = mcp(&access, &call(1));
    let status = |text: String| read_reply(&place.raw(text.as_bytes())).status;

    // A website that calls its own name the address of this computer.
    for host in ["evil.example", "127.0.0.1", "", &format!("{HOST}.evil.example")] {
        let text = good.replace(&format!("Host: {HOST}"), &format!("Host: {host}"));
        assert_eq!(status(text), 421, "{host}");
    }
    assert_eq!(status(good.replace("Host:", &format!("Host: {HOST}\r\nHost:"))), 421);
    assert_eq!(status(good.replace("POST /mcp", "POST http://evil.example/mcp")), 421);
    // A website that uses the browser of someone.
    assert_eq!(status(good.replace("Accept:", "Origin: https://evil.example\r\nAccept:")), 403);
    assert_eq!(status(good.replace("Accept:", "Origin: null\r\nAccept:")), 403);
    // Keys that aren't.
    for key in ["", "Bearer", "Bearer ", "Bearer x", "Basic eDp5", &format!("Basic {access}")] {
        let headers = [("Authorization", key), ("Content-Type", "application/json")];
        assert_eq!(place.send("POST", "/mcp", &headers, &body).status, 401, "{key}");
    }
    assert_eq!(
        status(good.replace("Authorization:", "Authorization: Bearer x\r\nAuthorization:")),
        401
    );
    let in_address = good.replace("POST /mcp", &format!("POST /mcp?access_token={access}"));
    assert_eq!(status(in_address.replace("Authorization", "X-Other")), 401);
    // Headers that say something else than the message.
    assert_eq!(status(good.replace("Mcp-Name: read_page", "Mcp-Name: click")), 400);
    assert_eq!(status(good.replace("Mcp-Name:", "Mcp-Name: read_page\r\nMcp-Name:")), 400);
    assert_eq!(status(good.replace("application/json\r\n", "text/plain\r\n")), 415);
    // Nothing of this got through.
    assert!(place.is_quiet());

    for (method, path, expected) in [
        ("GET", "/mcp", 405),
        ("DELETE", "/mcp", 405),
        ("GET", "/token", 405),
        ("PUT", "/authorize", 405),
        ("GET", "/../../secret", 404),
        ("GET", "/mcp/", 404),
        ("GET", "/", 200),
    ] {
        assert_eq!(place.send(method, path, &[], "").status, expected, "{method} {path}");
    }
    // Whoever wants the grant at another address gets a page and is sent nowhere.
    place.desk.invite(Some(CODE.to_owned()));
    let elsewhere = sign_in_address().replace("claude.ai", "evil.example");
    let page = place.send("GET", &elsewhere, &[], "");
    assert_eq!((page.status, page.header("location")), (400, None));
    let mut fields = question();
    fields[2].1 = "https://evil.example/api/mcp/auth_callback";
    let page = place.form("/authorize", &[&fields[..], &[("code", CODE)]].concat());
    assert_eq!((page.status, page.header("location")), (400, None));
    let twice = [("grant_type", "refresh_token"), ("grant_type", "authorization_code")];
    assert_eq!(place.form("/token", &twice).json()["error"], "invalid_request");
    assert_eq!(place.form("/token", &[]).json()["error"], "unsupported_grant_type");
    let other = [("grant_type", "refresh_token"), ("resource", "https://other.example/mcp")];
    assert_eq!(place.form("/token", &other).json()["error"], "invalid_target");
    assert!(place.is_quiet());
}

fn broken_messages_do_no_harm() {
    let place = Place::open(Vec::new());
    let (access, ..) = place.pair();
    let big = "x".repeat(20 << 10);
    assert_eq!(place.send("POST", "/token", &[], &big).status, 413);
    let huge = json!({ "id": 1, "method": "x".repeat(1 << 20) });
    // The rest of it is still on its way when the answer comes, so the answer can get lost.
    let answer = place.raw(mcp(&access, &huge).as_bytes());
    assert!(answer.is_empty() || answer.starts_with("HTTP/1.1 413"), "{answer}");

    let start = format!("POST /token HTTP/1.1\r\nHost: {HOST}\r\n");
    for text in [
        "\r\n\r\n\r\n".to_owned(),
        "GET\0/ HTTP/1.1\r\n\r\n".to_owned(),
        "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_owned(),
        "\u{16}\u{3}\u{1}hello".to_owned() + &"\0".repeat(200),
        format!("GET /{} HTTP/1.1\r\nHost: {HOST}\r\n\r\n", "a".repeat(100_000)),
        format!("GET / HTTP/1.1\r\nHost: {HOST}\r\n{}\r\n", "A: b\r\n".repeat(5000)),
        format!("{start}Content-Length: -1\r\n\r\n"),
        format!("{start}Content-Length: 5\r\nContent-Length: 6\r\n\r\nabcdef"),
        format!("{start}Transfer-Encoding: chunked\r\n\r\nffffffffffffffffff\r\n"),
        format!("{start}Transfer-Encoding: gzip\r\n\r\nabc"),
    ] {
        let answer = place.raw(text.as_bytes());
        let first = answer.lines().next().unwrap_or_default();
        assert!(!first.contains("200") && answer.matches("HTTP/1.1 ").count() <= 1, "{answer}");
    }
    // Two lengths can hide a second request in the first one from a program on the way.
    let hidden = "0\r\n\r\nGET / HTTP/1.1\r\nHost: x\r\n\r\n";
    let text = format!("{start}Content-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n{hidden}");
    let answer = place.raw(text.as_bytes());
    assert!(answer.matches("HTTP/1.1 ").count() <= 1, "{answer}");

    assert!(place.is_quiet());
    assert_eq!(place.send("GET", "/", &[], "").status, 200);
}

fn a_crowd_doesnt_stop_it() {
    let place = Place::open(Vec::new());
    let (access, ..) = place.pair();
    // Someone opens far more connections than there can be, and says nothing.
    let crowd: Vec<_> = (0..200).map(|_| place.connect()).collect();
    thread::sleep(Duration::from_millis(200));
    drop(crowd);
    let ready = json!({ "method": "notifications/initialized" });
    let start = Instant::now();
    loop {
        let answer = place.raw(mcp(&access, &ready).as_bytes());
        if answer.starts_with("HTTP/1.1 202") {
            break;
        }
        assert!(start.elapsed() < PATIENCE, "{answer}");
        thread::sleep(Duration::from_millis(50));
    }
    // Whoever is too slow has to go.
    let mut slow = place.connect();
    slow.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    let start = Instant::now();
    let mut rest = Vec::new();
    let _ = slow.read_to_end(&mut rest);
    assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
}
