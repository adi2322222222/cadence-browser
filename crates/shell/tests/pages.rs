//! Opens real pages, served from this computer, in the finished browser program.

mod common;

use std::io::{BufRead, BufReader, Read};
use std::net::{TcpListener, ToSocketAddrs};
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
use std::{env, fs};

use hedgewren_core::NAME;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

use common::{
    Site, answer, hedgewren, lead_here, page, page_processes, path, redirect, run, stdout,
};

fn check(address: &str) -> Output {
    check_all(&[address])
}

fn check_all(addresses: &[&str]) -> Output {
    let temporary = tempfile::tempdir().unwrap();
    run(hedgewren(addresses, temporary.path()))
}

/// Opens a page with this script and returns the title that the script gave it.
fn title_from(script: &str) -> String {
    let site = Site::new(format!("<body><script>{script}</script>"));
    let output = check(&site.address());
    assert!(output.status.success());
    stdout(&output).lines().next().unwrap().rsplit('\t').next().unwrap().to_owned()
}

#[test]
fn each_site_gets_its_own_process() {
    let other = Site::new("<p>another site</p>");
    let site = Site::new(format!("<iframe src='http://localhost:{}/'></iframe>", other.port));
    let output = check(&site.address());
    assert!(output.status.success());
    assert_eq!(page_processes(&output).len(), 2);
}

/// The picture of such a page doesn't fit into a pipe. The browser once waited there for itself.
#[test]
fn a_page_with_thousands_of_boxes_doesnt_stop_the_browser() {
    let site = Site::new("<p style=overflow:hidden>box</p>".repeat(12_000));
    let next = Site::new("<p>the next page</p>");
    let output = check_all(&[&site.address(), &next.address()]);
    assert!(output.status.success(), "{}", stdout(&output));
}

/// The engine remembers the glyphs and widths of common letters. A wrong one would show another
/// letter, or put it in the wrong place.
#[test]
fn letters_come_from_the_right_font() {
    let font: String = include_bytes!("../fonts/Redaction35-Bold.ttf")
        .iter()
        .map(|byte| format!("%{byte:02x}"))
        .collect();
    // The font `few` is the same one, but only for three letters.
    let face = |name, letters| {
        format!("@font-face {{ font-family: {name}; src: url(data:font/ttf,{font}); {letters} }}")
    };
    let html = format!(
        "<meta charset=utf-8>
         <style>{}{} span {{ font-size: 50px; white-space: pre }}</style>
         <img src='/until-done'>
         <span id=text></span>
         <script>
           const width = (text, font) => {{
             const span = document.getElementById('text');
             span.style.fontFamily = font;
             span.textContent = text;
             return span.getBoundingClientRect().width;
           }};
           const same = (a, b) => Math.abs(a - b) < 0.1;
           const loads = setInterval(() => {{
             const fonts = ['all, monospace', 'few, monospace'];
             if (fonts.some(font => same(width('a', font), width('a', 'monospace')))) return;
             clearInterval(loads);
             // Letters with a place in the table, without one, and without a glyph in the font.
             const letters = [...'abcdefghijklmnopqrstuvwxyzABCWM 0189#*.,-', ...'éßøāŁǅΩж€中'];
             const wrong = new Set();
             // The second time, everything is in the table.
             for (const time of [1, 2]) {{
               for (const letter of letters) {{
                 const own = width(letter, 'all, monospace');
                 const other = width(letter, 'monospace');
                 const expected = 'abc'.includes(letter) ? own : other;
                 if (!same(width(letter, 'few, monospace'), expected)) wrong.add(letter);
                 // Other text around it, so that the engine measures the letter again.
                 const around = `${{letter}}|${{letter.repeat(time + 1)}}|`;
                 const bars = 2 * width('|', 'monospace');
                 const all = width(around, 'monospace');
                 if (!same(all, bars + (time + 2) * other)) wrong.add(letter + time);
               }}
             }}
             document.title = `wrong: ${{[...wrong].join(' ')}}.`;
             new Image().src = '/done';
           }}, 10);
         </script>",
        face("all", ""),
        face("few", "unicode-range: U+61-63"),
    );
    let output = check(&Site::new(html).address());
    assert!(stdout(&output).contains("wrong: ."), "{}", stdout(&output));
}

#[test]
fn an_unreachable_page_counts_as_a_failure() {
    // Nothing listens on this port once the listener is dropped.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let output = check(&format!("http://127.0.0.1:{port}/"));
    assert!(!output.status.success());
    assert!(stdout(&output).contains("NoAnswer"));
    assert!(stdout(&output).contains("0 of 1 pages loaded"));
}

#[test]
fn a_page_that_breaks_off_before_it_starts_is_a_failure() {
    for (start, arrives) in [("", false), ("<title>a start</title>", true)] {
        let site = Site::answering(move |_| {
            // The site promises more than it sends.
            answer(&["Content-Type: text/html"], start)
                .replace(&format!("Content-Length: {}", start.len()), "Content-Length: 999")
        });
        let output = check(&site.address());
        assert_eq!(output.status.success(), arrives);
        assert_eq!(stdout(&output).contains("NoAnswer"), !arrives);
    }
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
    let mut browser = hedgewren(&[&format!("http://site.test:{port}/")], temporary.path());
    lead_here(&mut browser, temporary.path(), &["site.test"]);
    assert!(!run(browser).status.success());

    // An encrypted connection starts with the byte 22, and a plain request with a letter.
    let first_bytes: Vec<_> = first_bytes.try_iter().collect();
    assert!(!first_bytes.is_empty());
    assert!(first_bytes.iter().all(|&byte| byte == 22), "{first_bytes:?}");
}

#[test]
fn risky_features_are_off() {
    let script = "document.title = [
            'WebAssembly', 'RTCPeerConnection', 'Notification', 'GPU',
            'indexedDB', 'caches', 'cookieStore',
        ].filter(name => name in window).concat([
            'getGamepads', 'xr', 'geolocation', 'bluetooth',
            'serviceWorker', 'storage', 'locks',
        ].filter(name => name in navigator)).join(' ') || 'nothing'";
    assert_eq!(title_from(script), "nothing");
}

#[test]
fn a_page_learns_nothing_about_the_screen() {
    let script = "document.title = [
            screen.width, screen.availWidth, outerWidth, screen.height, screen.availHeight,
            outerHeight, screenX, screenY,
        ].join() === [
            innerWidth, innerWidth, innerWidth, innerHeight, innerHeight, innerHeight, 0, 0,
        ].join() && innerWidth > 0";
    assert_eq!(title_from(script), "true");
}

/// A page process can't ask Windows for fonts, so it depends on the browser for them.
#[test]
fn a_page_can_use_the_fonts_of_the_computer() {
    let script = "document.body.innerHTML = ['serif', 'sans-serif', 'monospace']
            .map(font => `<span style='font: 40px ${font}'>iiiiiWW</span><br>`).join('');
        const widths = [...document.querySelectorAll('span')].map(span => span.offsetWidth);
        document.title = widths.every(width => width > 50) && new Set(widths).size";
    assert_eq!(title_from(script), "3");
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
fn a_tracker_behind_a_redirect_is_never_contacted() {
    let site = Site::answering(|request| match path(request) {
        "/" => page("<script src='/to-ads'></script><script src='/to-story'></script>"),
        "/to-ads" => redirect("302 Found", "/bottomads.js"),
        "/to-story" => redirect("302 Found", "/story.js"),
        _ => page(""),
    });
    assert!(check(&site.address()).status.success());
    let paths = site.paths();
    assert!(paths.contains(&"/to-ads".to_owned()), "{paths:?}");
    assert!(paths.contains(&"/story.js".to_owned()), "{paths:?}");
    assert!(!paths.contains(&"/bottomads.js".to_owned()), "{paths:?}");
}

#[test]
fn only_the_person_can_open_the_page_of_a_tracker() {
    // The block lists have this address, but only for whole pages.
    let tracker = "zclkredirect?to=shop";
    let site = Site::answering(move |request| {
        page(match path(request) {
            "/" => "<img src='/wait'><script>location = '/zclkredirect?to=shop'</script>",
            "/redirect" => "<img src='/wait'><script>location = '/to-tracker'</script>",
            "/to-tracker" => return redirect("302 Found", "/zclkredirect?to=shop"),
            _ => "<title>a tracker</title>",
        })
    });
    let address = site.address();
    for start in ["", "redirect"] {
        let output = check(&format!("{address}{start}"));
        assert!(!output.status.success());
        assert!(stdout(&output).contains("Blocked"));
        let paths = site.paths();
        assert!(!paths.iter().any(|path| path.contains(tracker)), "{paths:?}");
    }

    let output = check(&format!("{address}{tracker}"));
    assert!(output.status.success());
    assert!(stdout(&output).contains("a tracker"));
}

#[test]
fn a_page_with_a_film_finishes_loading() {
    // The start of a film. The rest never comes.
    let film = "data:video/mp4;base64,AAAAIGZ0eXBpc29tAAACAGlzb21pc28yYXZjMW1wNDE=";
    let site = Site::answering(move |request| match path(request) {
        "/" => page(&format!("<video src='/film' muted autoplay></video><video src='{film}'>")),
        _ => answer(&["Content-Type: video/mp4"], "\0\0\0 ftypisom\0\0\x02\0isomiso2avc1mp41"),
    });
    assert!(check(&site.address()).status.success());
    assert_eq!(site.paths(), ["/", "/film"]);
}

/// Servo asks for the icon of every page that names none, even of the empty one in place of a
/// blocked page.
#[test]
fn a_blocked_page_asks_for_nothing() {
    let tracker = Site::new("");
    let to_tracker =
        format!("<script>location = '{}zclkredirect?to=shop'</script>", tracker.address());
    let site = Site::answering(move |request| {
        page(match path(request) {
            "/" => &to_tracker,
            // Keeps the browser open for a while.
            "/later" => {
                "<img src='/until-done'>
                <script>setTimeout(() => { new Image().src = '/done'; }, 500)</script>"
            }
            _ => "",
        })
    });
    let temporary = tempfile::tempdir().unwrap();
    let addresses = [site.address(), format!("{}later", site.address())];
    let output = run(hedgewren(&addresses.each_ref().map(String::as_str), temporary.path()));
    assert!(stdout(&output).contains("Blocked"));
    let mut paths = site.paths();
    paths.sort();
    assert_eq!(paths, ["/", "/done", "/later", "/until-done"]);
    assert_eq!(tracker.all_paths(), [""; 0]);
}

#[test]
fn a_website_reaches_no_program_on_this_computer() {
    let program = Site::new("<title>a program</title>");
    let there = format!("127.0.0.1:{}", program.port);
    // This page belongs to no site, so it isn't from this computer either.
    let from_outside = |html: &str| {
        let output = check(&format!("data:text/html,{html}"));
        (stdout(&output), program.paths())
    };

    let (_, paths) = from_outside(&format!(
        "<img src='http://{there}/image'><iframe src='http://{there}/frame'></iframe>
         <script>
             fetch('http://{there}/fetch', {{ method: 'POST', mode: 'no-cors', body: 'x' }});
             new WebSocket('ws://{there}/socket');
         </script>"
    ));
    assert!(paths.is_empty(), "{paths:?}");

    // It can't take the person there either. They can still open the page themselves.
    let to_form = format!(
        "<form method='post' action='http://{there}/form'></form>
         <script>document.forms[0].submit()</script>"
    );
    for html in [to_form, format!("<script>location = 'http://{there}/visit'</script>")] {
        let (said, paths) = from_outside(&html);
        assert!(said.contains("Blocked"), "{said}");
        assert!(paths.is_empty(), "{paths:?}");
    }
    assert!(check(&program.address()).status.success());
    assert!(!program.paths().is_empty());
}

/// The name has to be in the computer's own list of hosts, because the browser sees no difference
/// to a name on the internet then. `.github/workflows/ci.yml` puts it there.
#[test]
fn a_website_reaches_no_device_with_a_name_on_the_internet() {
    let name = "nas.hedgewren.example";
    if (name, 443).to_socket_addrs().is_err() {
        assert!(env::var_os("CI").is_none(), "{name} is missing in the list of hosts");
        println!("skipped, because {name} leads nowhere");
        return;
    }
    let device = Site::new("");
    let there = format!("{name}:{}", device.port);
    let from_outside = |html: &str| {
        let output = check(&format!("data:text/html,{html}"));
        // The device doesn't speak HTTPS, so there are no paths. Any connection counts.
        (stdout(&output), device.requests.try_iter().count())
    };

    // Many at once, so that some are on their way while the browser looks up the name.
    let (_, connections) = from_outside(&format!(
        "<img src='https://{there}/image'><iframe src='https://{there}/frame'></iframe>
         <script>
             fetch('https://{there}/fetch', {{ method: 'POST', mode: 'no-cors', body: 'x' }});
             new WebSocket('wss://{there}/socket');
             for (let i = 0; i < 50; i++) new Image().src = 'https://{there}/' + i;
         </script>"
    ));
    assert_eq!(connections, 0);
    let (said, connections) =
        from_outside(&format!("<script>location = 'https://{there}/visit'</script>"));
    assert!(said.contains("Blocked"), "{said}");
    assert_eq!(connections, 0);
    // The person can go there.
    check(&format!("https://{there}/"));
    assert_ne!(device.requests.try_iter().count(), 0);
}

#[test]
fn a_frame_that_moves_on_by_itself_is_still_checked() {
    let site = Site::answering(|request| {
        page(match path(request) {
            "/" => {
                "<img src='/until-done'><iframe src='/to-ads'></iframe>
                 <iframe src='/to-story'></iframe>"
            }
            "/to-ads" => "<script>location = '/topad.html'</script>",
            "/to-story" => "<script>location = '/story'</script>",
            "/story" => "<script>new Image().src = '/done'</script>",
            _ => "",
        })
    });
    assert!(check(&site.address()).status.success());
    let paths = site.paths();
    assert!(paths.contains(&"/to-ads".to_owned()), "{paths:?}");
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

/// What the browser says about the files it got from `address`, apart from the time.
fn files_from(address: &str) -> Vec<String> {
    let temporary = tempfile::tempdir().unwrap();
    let output = run(hedgewren(&[address], temporary.path()));
    // Nobody wanted to keep them.
    assert_eq!(left_behind(temporary.path()), Vec::<String>::new());
    let output = stdout(&output);
    let lines = output.lines().filter(|line| line.starts_with("file\t"));
    lines.map(|line| line.splitn(4, '\t').last().unwrap().replace('\t', ", ")).collect()
}

#[test]
fn files_go_to_the_person_and_not_to_the_page() {
    let site = Site::answering(|request| match path(request) {
        "/text" => answer(&["Content-Type: text/markdown", "Content-Disposition: inline"], "# Hi"),
        "/page" => {
            // Even a page is only a file if the site says so.
            let script = "<script>new Image().src = '/ran'</script>";
            answer(&["Content-Type: text/html", "Content-Disposition: attachment"], script)
        }
        "/report" => answer(
            &[
                "Content-Type: application/octet-stream",
                "Content-Disposition: attachment; filename=\"../../r\u{e9}port.pdf\"",
            ],
            "12345",
        ),
        "/film.zip" => answer(&["Content-Type: application/zip"], &"x".repeat(3_000_000)),
        "/film.mp4" => answer(&["Content-Type: video/mp4"], "x"),
        "/unknown" => answer(&["Content-Type: application/x-something"], "123"),
        "/missing" => "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\
                       Content-Disposition: attachment\r\n\r\nno"
            .to_owned(),
        "/cut" => "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nConnection: close\r\n\
                   Content-Length: 100\r\n\r\nonly this"
            .to_owned(),
        _ => page(""),
    });
    let files = |path: &str| files_from(&format!("{}{path}", site.address()));
    assert_eq!(files("report"), ["r\u{e9}port.pdf, 5 bytes, Complete"]);
    assert_eq!(files("film.zip"), ["film.zip, 3000000 bytes, Complete"]);
    assert_eq!(files("unknown"), ["unknown, 3 bytes, Complete"]);
    assert_eq!(files("page"), ["page.html, 41 bytes, Complete"]);
    assert_eq!(files("cut"), ["cut.zip, 9 bytes, Broken"]);
    for shown in ["text", "missing", "film.mp4"] {
        assert_eq!(files(shown), Vec::<String>::new());
    }
    assert!(!site.paths().contains(&"/ran".to_owned()));
}

#[test]
fn a_page_goes_on_after_it_sent_files() {
    // The picture keeps the page loading until it asked for everything.
    let site = Site::answering(|request| match path(request) {
        "/" => page(
            "<img src='/until-done'><iframe src='/a.zip'></iframe><script>
                const made = new Blob(['a,b'], { type: 'text/csv' });
                const frame = document.createElement('iframe');
                frame.src = URL.createObjectURL(made);
                document.body.append(frame);
                setTimeout(() => new Image().src = '/done', 500);
            </script>",
        ),
        path if path.ends_with(".zip") => answer(&["Content-Type: application/zip"], "1234"),
        _ => page(""),
    });
    let mut files = files_from(&site.address());
    files.sort();
    assert_eq!(files, ["a.zip, 4 bytes, Complete", "download.csv, 3 bytes, Complete"]);
}

#[test]
fn a_link_to_a_file_leaves_the_page_in_the_tab() {
    let site = Site::answering(|request| match path(request) {
        "/" => page(
            "<title>still here</title><img src='/wait'>
             <script>setTimeout(() => location = '/a.zip', 200)</script>",
        ),
        _ => answer(&["Content-Type: application/zip"], "1234"),
    });
    let output = stdout(&check(&site.address()));
    assert!(output.contains("a.zip\t4 bytes") && output.contains("\tstill here"), "{output}");
}

#[test]
fn a_site_that_cant_prove_who_it_is_gets_no_request() {
    let file = include_bytes!("certificate/untrusted.pem");
    let certificate = CertificateDer::from_pem_slice(file).unwrap();
    let key = PrivateKeyDer::from_pem_slice(file).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    let config = Arc::new(config);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, results) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let connection = ServerConnection::new(config.clone()).unwrap();
            let mut stream = StreamOwned::new(connection, stream.unwrap());
            let _ = sender.send(stream.read(&mut [0]).unwrap_or(0));
        }
    });

    let output = check(&format!("https://127.0.0.1:{port}/"));
    assert!(!output.status.success());
    assert!(stdout(&output).contains("Certificate"));
    let results: Vec<_> = results.try_iter().collect();
    assert!(!results.is_empty() && results.iter().all(|&length| length == 0), "{results:?}");
}

#[test]
fn a_site_that_leads_in_circles_is_a_failure() {
    let site = Site::answering(|_| {
        "HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .to_owned()
    });
    let output = check(&site.address());
    assert!(!output.status.success());
    assert!(stdout(&output).contains("Circles"));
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
    let entries = [temporary.to_owned(), temporary.join(NAME)];
    let entries = entries.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name != NAME && name != "turn").collect()
}

/// Servo keeps no note there of which website a file belongs to, so a widget could find its own
/// marked file again on every website.
#[test]
fn the_cache_is_never_on_the_disk() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path().to_owned();
    let (sender, names) = channel();
    let site = Site::answering(move |_| {
        for folder in fs::read_dir(folder.join(NAME)).unwrap() {
            for entry in fs::read_dir(folder.unwrap().path()).into_iter().flatten() {
                let _ = sender.send(entry.unwrap().file_name().into_string().unwrap());
            }
        }
        page("")
    });
    assert!(run(hedgewren(&[&site.address()], temporary.path())).status.success());
    let names: Vec<_> = names.try_iter().collect();
    assert!(!names.iter().any(|name| name.contains("cache")), "{names:?}");
}

#[test]
fn nothing_stays_on_disk_after_closing() {
    let temporary = tempfile::tempdir().unwrap();
    // The picture keeps the page loading until it stored everything.
    let site = Site::new(format!("{STORE_MARKER}<img src='/until-done'>"));
    assert!(run(hedgewren(&[&site.address()], temporary.path())).status.success());
    assert_eq!(left_behind(temporary.path()), Vec::<String>::new());
}

#[test]
fn the_next_start_deletes_what_a_killed_browser_left() {
    let temporary = tempfile::tempdir().unwrap();
    let site = Site::new(format!("{STORE_MARKER}<img src='/wait'>"));
    let mut browser = hedgewren(&[&site.address()], temporary.path())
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
    assert!(run(hedgewren(&[&next.address()], temporary.path())).status.success());
    assert_eq!(left_behind(temporary.path()), Vec::<String>::new());
}

#[test]
fn page_processes_end_when_the_browser_is_killed() {
    let temporary = tempfile::tempdir().unwrap();
    let site = Site::new("<img src='/wait'>");
    let mut browser = hedgewren(&[&site.address()], temporary.path())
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
