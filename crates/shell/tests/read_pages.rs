//! `read_pages`: many pages with one call.
//!
//! As in `agent.rs`, nothing is tested without a screen.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::agent::{Agent, TIME_LIMIT, agent, allow};
use common::{Site, answer, header, page, path, processes, redirect};
use serde_json::{Value, json};

/// A website that takes some time for each answer, and gives several at once.
struct Slow {
    address: String,
    /// The most questions that it had at the same time.
    most: Arc<AtomicUsize>,
    /// Every request, and when it came.
    requests: Arc<Mutex<Vec<(String, Instant)>>>,
}

impl Slow {
    fn new(
        host: u8,
        time: Duration,
        answer: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> Self {
        let host = Ipv4Addr::new(127, 0, 0, host);
        let listener = TcpListener::bind((host, 0)).unwrap();
        let address = format!("http://{host}:{}/", listener.local_addr().unwrap().port());
        let (now, most, requests) = <(Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<_>)>::default();
        let (seen, noted, answer) = (most.clone(), Arc::clone(&requests), Arc::new(answer));
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (now, seen, noted, answer) =
                    (now.clone(), seen.clone(), Arc::clone(&noted), answer.clone());
                thread::spawn(move || {
                    let mut stream = stream;
                    let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                    let lines: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                    let request = lines.join("\n");
                    let noted: &Mutex<Vec<_>> = &noted;
                    noted.lock().unwrap().push((request.clone(), Instant::now()));
                    seen.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    thread::sleep(time);
                    now.fetch_sub(1, Ordering::SeqCst);
                    let _ = stream.write_all(answer(&request).as_bytes());
                });
            }
        });
        Self { address, most, requests }
    }

    fn asked(&self) -> Vec<(String, Instant)> {
        let requests = self.requests.lock().unwrap();
        requests.iter().map(|(request, time)| (path(request).to_owned(), *time)).collect()
    }

    fn count(&self, wanted: &str) -> usize {
        self.asked().iter().filter(|(path, _)| path == wanted).count()
    }
}

/// What a website says that has no such file.
fn missing() -> String {
    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
}

/// A page with enough text to do without the engine.
fn owls(name: &str) -> String {
    page(&format!("<title>Owl {name}</title><main><p>This is owl {name}.</p></main>"))
}

/// How many clean pages there are, as programs. The person has one page.
fn page_programs(agent: &Agent) -> usize {
    processes(agent.window.id()).len()
}

#[test]
fn twenty_pages_come_with_one_call() {
    let time = Duration::from_millis(150);
    let sites: Vec<_> = (2..7)
        .map(|host| {
            Slow::new(host, time, |request| match path(request) {
                "/robots.txt" => missing(),
                "/in" => {
                    answer(&["Content-Type: text/html", "Set-Cookie: who=person; Path=/"], "in")
                }
                path => owls(path),
            })
        })
        .collect();
    let mut agent = agent!(&json!({}), Some(&format!("{}in", sites[0].address)));
    let theirs = agent.call("read_open_page", json!({}));
    let before = page_programs(&agent);

    let addresses: Vec<_> =
        (0..20).map(|number| format!("{}{number}", sites[number % sites.len()].address)).collect();
    let parameters = json!({
        "name": "read_pages",
        "arguments": { "addresses": addresses },
        "_meta": { "progressToken": "owls" },
    });
    let start = Instant::now();
    agent.say(
        &json!({ "jsonrpc": "2.0", "id": "many", "method": "tools/call", "params": parameters }),
    );
    let mut told = 0;
    let text = loop {
        let line = agent.lines.recv_timeout(TIME_LIMIT).expect("there is an answer");
        let line: Value = serde_json::from_str(&line).unwrap();
        if line["method"] != "notifications/progress" {
            assert_eq!(line["id"], "many");
            assert_eq!(line["result"]["isError"], false);
            break line["result"]["content"][0]["text"].as_str().unwrap().to_owned();
        }
        let news = &line["params"];
        assert_eq!((&news["progressToken"], &news["total"]), (&json!("owls"), &json!(20)));
        let done = news["progress"].as_u64().unwrap();
        assert!(done > told && done <= 20, "{line}");
        assert_eq!(news["message"], format!("Read {done} of 20 pages"));
        told = done;
    };
    println!("twenty pages took {:?}", start.elapsed());
    assert!(told > 10, "{told}");
    assert!(text.ends_with("20 of 20 pages are here."), "{text}");
    let mut rest = &text[..];
    for (number, address) in addresses.iter().enumerate() {
        for wanted in [
            format!("Page {}: {address}\n", number + 1),
            format!("Title: Owl /{number}\n"),
            format!("This is owl /{number}.\n"),
        ] {
            let place = rest.find(&wanted).unwrap_or_else(|| panic!("no {wanted} in {rest}"));
            rest = &rest[place + wanted.len()..];
        }
    }
    for site in &sites {
        assert_eq!(site.most.load(Ordering::SeqCst), 2, "a website gets two questions at once");
        assert_eq!(site.count("/robots.txt"), 1);
        // Nobody is signed in there.
        for (request, _) in site.requests.lock().unwrap().iter() {
            let is_person = path(request) == "/in" || path(request) == "/favicon.ico";
            assert!(is_person || header(request, "Cookie").is_empty(), "{request}");
        }
    }
    // None of these pages needed a program of its own, and the person's page is as it was.
    assert_eq!(page_programs(&agent), before);
    let after = agent.call("read_open_page", json!({}));
    assert_eq!(after.tab(), theirs.tab());
}

#[test]
fn a_page_that_needs_its_scripts_gets_them() {
    let site = Site::answering(|request| match path(request) {
        "/robots.txt" => missing(),
        "/list" => answer(&["Content-Type: application/json"], r#"["barn owl", "snowy owl"]"#),
        "/full" => page(&format!(
            "<title>Full</title><main><p>Two owls live in this barn. {}</p><p>They sleep all \
             day long.</p><p id=out>none</p></main><script>out.textContent = 'seen'</script>",
            "Both of them are old. ".repeat(20)
        )),
        "/sorry" => page(
            "<title>Sorry</title><div id=root></div><script>
             alert('Hello'); window.open('/other');
             root.textContent = document.cookie || 'nobody';</script>",
        ),
        _ => page(
            "<title>List</title><div id=root></div><script>
             fetch('/list').then(answer => answer.json()).then(owls => {
                 root.innerHTML = '<main>' + owls.map(owl => `<p>A ${owl}</p>`).join('') +
                     '<p style=\"display:none\">Nobody sees this</p><img src=/picture.png></main>';
             });</script>",
        ),
    });
    let mut agent = agent!(&json!({}), None);
    let before = page_programs(&agent);
    let at = |path: &str| format!("{}{path}", site.address());
    let read = agent.call("read_pages", json!({ "addresses": [at("a"), at("full"), at("sorry")] }));
    assert!(read.text.contains("Title: List\nA barn owl\nA snowy owl\n"), "{}", read.text);
    // The text was there without them.
    assert!(read.text.contains("all day long.\nnone\n"), "{}", read.text);
    // Nobody is there to click on OK, so the page goes on, and it opens nothing.
    assert!(read.text.contains("Title: Sorry\nnobody\n"), "{}", read.text);
    assert!(!read.text.contains("Nobody sees this"), "{}", read.text);
    let paths = site.paths();
    assert!(!paths.iter().any(|path| path == "/picture.png" || path == "/other"), "{paths:?}");

    let scripts = json!({ "addresses": [at("full")], "scripts": true });
    let read = agent.call("read_pages", scripts);
    assert!(read.text.contains("all day long.\nseen\n"), "{}", read.text);

    // All of them are gone again.
    let start = Instant::now();
    while page_programs(&agent) > before {
        assert!(start.elapsed() < Duration::from_secs(15), "a page is still open");
        thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn an_agent_gets_links_and_tables_and_the_rest_of_a_page() {
    let site = Site::answering(|request| {
        let rows: String =
            (1..=3000).map(|row| format!("<tr><td>Owl {row}<td>{} g</tr>", row * 10)).collect();
        match path(request) {
            "/robots.txt" => missing(),
            "/long" => page(&format!(
                "<table><caption>Owls</caption><tr><th>Name<th>Weight</tr>{rows}</table>"
            )),
            _ => page(
                "<nav><a href=/home>Home</a></nav>
                 <main><h1>Owls</h1><p>See the <a href='barn?a=1#top'>barn owl</a>.</p></main>",
            ),
        }
    });
    let mut agent = agent!(&json!({}), None);
    let (short, long) = (site.address(), format!("{}long", site.address()));
    let links = agent.call("read_pages", json!({ "addresses": [short], "get": "links" }));
    let (barn, home) =
        (format!("barn owl -> {short}barn?a=1#top\n"), format!("Home -> {short}home\n"));
    let places = (links.text.find(&barn), links.text.find(&home));
    assert!(matches!(places, (Some(barn), Some(home)) if barn < home), "{}", links.text);

    let tables = json!({ "addresses": [short, long], "get": "tables" });
    let tables = agent.call("read_pages", tables);
    assert!(tables.text.contains("This page has no tables."), "{}", tables.text);
    let start = "# Owls\nName | Weight\nOwl 1 | 10 g\nOwl 2 | 20 g\n";
    assert!(tables.text.contains(start), "{}", tables.text);
    let next = tables.text.split("Go on with from_line ").nth(1).expect("it is longer");
    let next: usize = next.split(',').next().unwrap().parse().unwrap();
    assert!(next > 100, "{next}");

    // For the rest, the agent needs no website.
    site.paths();
    let more = json!({ "addresses": [long], "get": "tables", "from_line": next });
    let more = agent.call("read_pages", more);
    let line = |row: usize| format!("Owl {row} | {} g\n", row * 10);
    // The first two lines are the name and the heads.
    assert!(more.text.contains(&line(next - 2)), "{}", more.text);
    assert!(!more.text.contains(&line(next - 3)), "{}", more.text);
    let find = json!({ "addresses": [long], "get": "tables", "find": "owl 2999" });
    let find = agent.call("read_pages", find);
    assert!(find.text.contains(&line(2999)), "{}", find.text);
    assert!(find.text.len() < 1000, "{}", find.text);
    assert_eq!(site.paths(), [""; 0]);
}

#[test]
fn a_website_says_what_programs_may_read_and_how_fast() {
    let robots = "User-agent: *\nDisallow: /private\nCrawl-delay: 1";
    let strict = Slow::new(2, Duration::ZERO, move |request| match path(request) {
        "/robots.txt" => answer(&["Content-Type: text/plain"], robots),
        path => owls(path),
    });
    let is_calm = AtomicUsize::new(0);
    let busy = Slow::new(3, Duration::ZERO, move |request| match path(request) {
        "/robots.txt" => missing(),
        "/ok" => owls("/ok"),
        _ if is_calm.fetch_add(1, Ordering::SeqCst) == 0 => {
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 2\r\nContent-Length: 0\r\n\
             Connection: close\r\n\r\n"
                .to_owned()
        }
        path => owls(path),
    });
    let closed = Slow::new(4, Duration::ZERO, |request| match path(request) {
        "/robots.txt" => missing(),
        _ => "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 600\r\nContent-Length: 0\r\n\
              Connection: close\r\n\r\n"
            .to_owned(),
    });
    let mut agent = agent!(&json!({}), None);
    let at = |site: &Slow, path: &str| format!("{}{path}", site.address);
    let addresses = [
        at(&strict, "1"),
        at(&strict, "private/2"),
        at(&strict, "3"),
        at(&busy, "4"),
        at(&busy, "ok"),
        at(&closed, "never"),
        at(&closed, "never/more"),
        at(&closed, "never/ever"),
    ];
    let read = agent.call("read_pages", json!({ "addresses": addresses }));
    let part = |number: usize| {
        let start = read.text.find(&format!("Page {number}: ")).expect("every page is there");
        let rest = &read.text[start + 1..];
        rest[..rest.find("\nPage ").unwrap_or(rest.len())].to_owned()
    };
    assert!(part(1).contains("This is owl /1."), "{}", read.text);
    assert!(part(2).contains("(robots.txt)"), "{}", read.text);
    assert_eq!(strict.count("/private/2"), 0);
    assert!(part(3).contains("This is owl /3."), "{}", read.text);
    assert_eq!(strict.most.load(Ordering::SeqCst), 1);
    let times: Vec<_> = strict.asked().into_iter().map(|(_, time)| time).collect();
    assert!(times[times.len() - 1] - times[0] >= Duration::from_secs(1), "{times:?}");

    assert!(part(4).contains("This is owl /4."), "{}", read.text);
    let times: Vec<_> = busy.asked().into_iter().filter(|(path, _)| path == "/4").collect();
    assert_eq!(times.len(), 2);
    assert!(times[1].1 - times[0].1 >= Duration::from_secs(2), "{times:?}");
    assert!(part(5).contains("This is owl /ok."), "{}", read.text);
    // Nobody waits ten minutes.
    assert!(part(6).contains("again in 600 seconds"), "{}", read.text);
    assert!(part(8).contains("again in 600 seconds"), "{}", read.text);
    assert_eq!(closed.count("/never/ever"), 0);
    assert!(read.text.ends_with("4 of 8 pages are here."), "{}", read.text);
}

#[test]
fn an_agent_learns_why_a_page_is_missing() {
    let site = Site::answering(|request| match path(request) {
        "/robots.txt" => missing(),
        "/closed" => {
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        }
        "/file" => answer(&["Content-Type: application/zip"], "PK"),
        "/text" => answer(&["Content-Type: application/json"], r#"{"owl": "barn"}"#),
        "/moved" => redirect("301 Moved", "/new"),
        "/new" => owls("new"),
        _ => missing(),
    });
    let mut agent = agent!(&json!({}), None);
    let at = |path: &str| format!("{}{path}", site.address());
    let nobody = {
        let listener = TcpListener::bind("127.0.0.9:0").unwrap();
        format!("http://{}/", listener.local_addr().unwrap())
    };
    let addresses = json!([
        at("gone"),
        at("closed"),
        at("file"),
        at("text"),
        at("moved"),
        nobody,
        "owls and more",
        "file:///etc/passwd",
        "javascript:alert(1)"
    ]);
    let read = agent.call("read_pages", json!({ "addresses": addresses }));
    let mut rest = &read.text[..];
    for wanted in [
        "no such page (404)",
        "doesn't show this page to everyone (403)",
        "a file (application/zip)",
        r#"{"owl": "barn"}"#,
        "/new\nTitle: Owl new\nThis is owl new.",
        "Page 6: ",
        "Use open_page to search",
        "only web addresses that start with http",
        "Page 9: ",
        "2 of 9 pages are here.",
    ] {
        let place = rest.find(wanted).unwrap_or_else(|| panic!("no {wanted} in {}", read.text));
        rest = &rest[place + wanted.len()..];
    }
    assert!(!read.failed);
    let none = agent.call("read_pages", json!({ "addresses": [at("gone")] }));
    assert!(none.failed && none.text.contains("no such page"), "{}", none.text);
}

#[test]
fn the_person_decides_about_many_pages_too() {
    let slow = Slow::new(2, Duration::from_secs(3), |request| match path(request) {
        "/robots.txt" => missing(),
        "/away" => redirect("302 Found", "http://127.0.0.4:1/"),
        path => owls(path),
    });
    let mut agent = agent!(&json!({}), None);
    let many = |count: usize| {
        let addresses = (0..count).map(|number| format!("{}{number}", slow.address));
        json!({ "addresses": addresses.collect::<Vec<_>>() })
    };
    // An agent can change its mind.
    let call = agent.begin("read_pages", many(20));
    thread::sleep(Duration::from_secs(1));
    let cancel = json!({ "requestId": call });
    agent.say(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": cancel }));
    let start = Instant::now();
    agent.call("read_open_page", json!({}));
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    thread::sleep(Duration::from_secs(4));
    let asked = slow.asked().len();
    assert!(asked <= 3, "{asked}");

    // So can the person.
    let call = agent.begin("read_pages", many(20));
    thread::sleep(Duration::from_secs(1));
    allow(&agent.folder, &json!({ "asks": false, "home": true, "allowed": false }));
    let start = Instant::now();
    let end = agent.end(call);
    assert!(end.failed && end.text.contains("turned agents off"), "{}", end.text);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());

    // Without the right for the home network, nothing from there arrives.
    allow(&agent.folder, &json!({ "asks": false, "home": false, "allowed": true }));
    let asked = slow.asked().len();
    let refused = agent.call("read_pages", many(2));
    assert!(refused.failed && refused.text.contains("under Agent"), "{}", refused.text);
    assert_eq!(slow.asked().len(), asked);
}
