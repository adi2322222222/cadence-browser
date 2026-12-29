//! Videos and sound in real pages: the server has the small films of `hedgewren-media`, each with one
//! second of red, green and blue.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(40);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// What every page can use. `run` puts what a test says into the title.
const TOOLS: &str = "<!DOCTYPE html><style>body { margin: 0 } video { width: 400px; height: 300px }</style><body><script>
    const once = (target, name) => new Promise((done, fail) => {
        target.addEventListener(name, done, { once: true });
        target.addEventListener('error', () => fail('error before ' + name), { once: true });
        setTimeout(() => fail(`never came: ${name} at ${target.currentTime} after ${target.heard}`), 12000);
    });
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [16, 12];
    const colour = video => {
        const pen = canvas.getContext('2d', { willReadFrequently: true });
        pen.drawImage(video, 0, 0, 16, 12);
        const [red, green, blue] = pen.getImageData(8, 6, 1, 1).data;
        return red > 150 && green < 100 ? 'red' : green > 150 ? 'green' : blue > 150 ? 'blue' : [red, green, blue].join('/');
    };
    const near = (a, b, most = 0.12) => Math.abs(a - b) < most;
    const add = (kind, address) => {
        const film = document.createElement(kind);
        film.heard = [];
        for (const name of ['loadstart', 'loadedmetadata', 'loadeddata', 'canplay', 'canplaythrough', 'play', 'playing',
            'waiting', 'seeking', 'seeked', 'pause', 'ended', 'error', 'resize', 'durationchange'])
            film.addEventListener(name, () => film.heard.push(name));
        if (address) film.src = address;
        document.body.append(film);
        return film;
    };
    const run = async test => {
        const wrong = [];
        const check = (name, right, ...values) => { if (!right) wrong.push(name + ' ' + values.join(' ')); };
        try { await test(check); } catch (error) { wrong.push('stopped: ' + error + (error?.stack ?? '')); }
        document.title = wrong.length ? wrong.join('; ') : 'right';
    };
</script>";

/// Plays a film to its end, and jumps in it.
const FILM: &str = "<script>run(async check => {
    const film = add('video', ADDRESS);
    film.muted = true;
    await once(film, 'loadeddata');
    check('size', film.videoWidth === 160 && film.videoHeight === 120, film.videoWidth, film.videoHeight);
    check('length', KNOWN ? near(film.duration, 3) : true, film.duration);
    check('first picture', colour(film) === 'red', colour(film));
    check('starts at', film.currentTime === 0 && film.paused, film.currentTime);
    let seen = [];
    film.addEventListener('timeupdate', () => seen.push([film.currentTime, colour(film)]));
    const start = performance.now();
    await film.play();
    await once(film, 'ended');
    const took = (performance.now() - start) / 1000;
    check('took', took > 2.7 && took < 5, took);
    check('ends', film.ended && film.paused && near(film.currentTime, film.duration), film.currentTime, film.duration);
    check('pictures', seen.length > 7 && seen.every(([at, name]) =>
        [at - 0.2, at, at + 0.2].some(at => name === ['red', 'green', 'blue'][Math.min(2, Math.max(0, Math.floor(at)))])),
        JSON.stringify(seen));
    const order = film.heard.filter(name => name !== 'resize').join();
    check('events', order.startsWith('loadstart,durationchange,loadedmetadata,loadeddata,canplay,canplaythrough,play,playing')
        && order.endsWith('pause,ended'), order);
    for (const [at, wanted] of [[1.5, 'green'], [0.5, 'red'], [2.5, 'blue']]) {
        film.currentTime = at;
        await once(film, 'seeked');
        check('jump to ' + at, colour(film) === wanted && near(film.currentTime, at), colour(film), film.currentTime);
    }
    const all = film.buffered;
    check('buffered', all.length > 0 && all.end(all.length - 1) > 2.4, all.length && all.end(all.length - 1));
})</script>";

const SOUND: &str = "<script>run(async check => {
    const sound = add('audio', ADDRESS);
    await once(sound, 'canplaythrough');
    check('length', near(sound.duration, 3), sound.duration);
    const start = performance.now();
    await sound.play();
    await once(sound, 'ended');
    const took = (performance.now() - start) / 1000;
    check('took', took > 2.7 && took < 4.5, took);
    sound.playbackRate = 2;
    sound.currentTime = 1;
    await once(sound, 'seeked');
    sound.play();
    const again = performance.now();
    await once(sound, 'ended');
    const short = (performance.now() - again) / 1000;
    check('twice as fast', short > 0.8 && short < 2, short);
})</script>";

const BROKEN: &str = "<script>run(async check => {
    for (const address of ['/ranges/none.mp4', '/not-a-film', '/broken']) {
        const film = add('video', address);
        await new Promise(done => film.addEventListener('error', done, { once: true }));
        check(address, film.error?.code === 4 || film.error?.code === 3, film.error?.code);
    }
    const source = document.createElement('source');
    const film = document.createElement('video');
    [source.src, source.type] = ['/ranges/start.mp4', 'video/mp4; codecs=\"hvc1.1.6.L93.B0\"'];
    const good = document.createElement('source');
    [good.src, good.type] = ['/ranges/vp9.webm', 'video/webm; codecs=\"vp9, opus\"'];
    film.append(source, good);
    document.body.append(film);
    await once(film, 'loadeddata');
    check('the second one', film.currentSrc.endsWith('vp9.webm'), film.currentSrc);
    check('types', film.canPlayType('video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"') === 'probably'
        && film.canPlayType('video/quicktime') === '');
})</script>";

/// A website that makes and changes sound itself.
const MUSIC: &str = "<script>run(async check => {
    const context = new AudioContext();
    check('rate', context.sampleRate === 48000, context.sampleRate);
    const file = await (await fetch('/ranges/sound.mp3')).arrayBuffer();
    const music = await context.decodeAudioData(file);
    check('length', near(music.duration, 3) && music.sampleRate === 48000, music.duration, music.sampleRate);
    const samples = music.getChannelData(0);
    let turns = 0;
    for (let place = 24001; place < 40001; place++) turns += samples[place - 1] < 0 && samples[place] >= 0;
    check('note', near(turns * 3, 440, 6), turns * 3);
    const player = context.createBufferSource();
    player.buffer = music;
    const ear = context.createAnalyser();
    player.connect(ear);
    ear.connect(context.destination);
    await context.resume();
    player.start();
    const start = [performance.now(), context.currentTime];
    await new Promise(done => setTimeout(done, 1000));
    const gone = (performance.now() - start[0]) / 1000, heard = context.currentTime - start[1];
    check('clock', near(gone, heard, 0.15), gone, heard);
    const wave = new Float32Array(ear.fftSize);
    ear.getFloatTimeDomainData(wave);
    check('loud', wave.some(sample => Math.abs(sample) > 0.1));
    await context.suspend();
})</script>";

fn answer(mut stream: &TcpStream, status: &str, kind: &str, body: &[u8]) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(body);
}

fn film(name: &str) -> Option<Vec<u8>> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/files").join(name)).ok()
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("ogg" | "opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        _ => "audio/aac",
    }
}

fn serve(stream: &TcpStream) {
    let mut reader = BufReader::new(stream);
    let mut path = String::new();
    let mut from = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        let small = line.to_ascii_lowercase();
        if path.is_empty() {
            path = line.split(' ').nth(1).unwrap_or("/").to_owned();
        } else if let Some(range) = small.strip_prefix("range: bytes=") {
            from = range.split('-').next().and_then(|from| from.parse::<usize>().ok());
        }
    }
    let page = |script: &str, address: &str| {
        let is_known = if address.contains("live") || address.ends_with("/pieces.mp4") { "false" } else { "true" };
        let script = script.replace("ADDRESS", &format!("'{address}'")).replace("KNOWN", is_known);
        answer(stream, "200 OK", "text/html", format!("{TOOLS}{script}").as_bytes());
    };
    if let Some(address) = path.strip_prefix("/film") {
        page(FILM, address);
    } else if let Some(address) = path.strip_prefix("/sound") {
        page(SOUND, address);
    } else if let Some(name) = path.strip_prefix("/ranges/") {
        let Some(film) = film(name) else { return answer(stream, "404 Not found", "text/html", b"") };
        let from = from.unwrap_or(0).min(film.len());
        let size = film.len();
        let status = format!("206 Partial\r\nContent-Range: bytes {from}-{}/{size}", size - 1);
        answer(stream, &status, kind(name), &film[from..]);
    } else if let Some(name) = path.strip_prefix("/whole/") {
        answer(stream, "200 OK", kind(name), &film(name).unwrap_or_default());
    } else {
        match &*path {
            "/broken-page" => page(BROKEN, ""),
            "/music" => page(MUSIC, ""),
            "/broken" => answer(stream, "200 OK", "video/mp4", &[7; 5000]),
            "/not-a-film" => answer(stream, "200 OK", "text/html", b"<p>an owl</p>"),
            _ => answer(stream, "404 Not found", "text/html", b""),
        }
    }
}

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            thread::spawn(move || serve(&stream));
        }
    });

    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine =
        Engine::start(Box::new(Waker(sender)), folder.path(), Arc::new(|_: &Request| Verdict::Allow));
    let surface = Surface::offscreen(SIZE).unwrap();
    let open = |path: &str| {
        let url = Url::parse(&format!("http://127.0.0.1:{port}{path}")).unwrap();
        let page = engine.open(url, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    // Waits until all pages have said what they saw.
    let all_right = |paths: &[String]| {
        let pages: Vec<(&String, Page)> = paths.iter().map(|path| (path, open(path))).collect();
        let end = Instant::now() + TIME_LIMIT;
        let title = |page: &Page| page.title().filter(|title| !title.contains("127.0.0.1"));
        while pages.iter().any(|(_, page)| title(page).is_none()) && Instant::now() < end {
            engine.work();
            for (_, page) in &pages {
                page.take_events();
                page.paint();
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
        let wrong: Vec<_> = pages.iter().filter(|(_, page)| title(page).as_deref() != Some("right")).collect();
        for (path, page) in &wrong {
            println!("{path}: {:?}", page.title());
        }
        assert!(wrong.is_empty(), "{} pages went wrong", wrong.len());
    };
    let only = std::env::args().nth(1).filter(|name| !name.starts_with('-'));
    let test = |name: &str, paths: &[String]| {
        if only.as_ref().is_none_or(|only| name.contains(only)) {
            all_right(paths);
            println!("test {name} ... ok");
        }
    };

    let with = |start: &str, names: &[&str]| names.iter().map(|name| format!("{start}/{name}")).collect::<Vec<_>>();
    test("films_play_and_jump", &with("/film/ranges", &["start.mp4", "end.mp4", "vp9.webm"]));
    test("films_in_pieces_play", &with("/film/ranges", &["pieces.mp4", "pieces-with-list.mp4", "live.webm"]));
    test("newer_and_older_films_play", &with("/film/ranges", &["av1.mp4", "av1.webm", "vp8.webm"]));
    test("films_play_from_simple_servers", &with("/film/whole", &["start.mp4", "end.mp4", "vp9.webm"]));
    test("sound_plays", &with("/sound/ranges", &["sound.mp3", "sound.flac", "sound.ogg", "sound.opus", "sound.wav"]));
    test("broken_films_say_so", &["/broken-page".to_owned()]);
    test("websites_make_music", &["/music".to_owned()]);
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
