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
use hedgewren_engine::{Engine, EventLoopWaker, Page, PageEvent, Surface};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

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
    // A person clicks into the page.
    const person = async () => {
        document.title = 'click';
        await once(window, 'click');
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
    // Again, while it plays.
    setTimeout(() => film.play(), 200);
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
    const why = await sound.play().then(() => 'it played', error => error.name);
    check('silent at first', why === 'NotAllowedError' && sound.paused, why);
    await person();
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
    // With preload=none it waits until someone asks for the film, also when it has moved in the page.
    const waiting = add('video');
    waiting.preload = 'none';
    waiting.src = '/ranges/start.mp4';
    const box = document.createElement('div');
    document.body.append(box);
    await new Promise(done => setTimeout(done, 300));
    box.append(waiting);
    await new Promise(done => setTimeout(done, 300));
    check('waits', waiting.readyState === 0 && waiting.networkState === 1, waiting.readyState, waiting.networkState);
    waiting.muted = true;
    waiting.play();
    await once(waiting, 'playing');
    waiting.src = '/ranges/vp9.webm';
    waiting.load();
    document.body.append(waiting);
    await once(waiting, 'loadeddata');
    check('asked for', waiting.currentSrc.endsWith('vp9.webm'), waiting.currentSrc);
    // An empty type says nothing.
    const nameless = document.createElement('source');
    [nameless.src, nameless.type] = ['/ranges/start.mp4', ''];
    const other = document.createElement('video');
    other.append(nameless);
    await once(other, 'loadeddata');
    check('types', film.canPlayType('video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\"') === 'probably'
        && film.canPlayType('video/quicktime') === '');
    // Players ask beforehand how well a film would play.
    const ask = async (width, codec, more) => {
        const video = { contentType: `video/mp4; codecs=\"${codec}\"`, width, height: width * 9 / 16, bitrate: 1e6, framerate: 30 };
        const said = await navigator.mediaCapabilities.decodingInfo({ type: 'media-source', video, ...more });
        return `${said.supported} ${said.smooth} ${said.powerEfficient} ${said.keySystemAccess}`;
    };
    const audio = { contentType: 'audio/mp4; codecs=\"mp4a.40.2\"', channels: '2' };
    const answers = [await ask(1280, 'avc1.64001F', { audio }), await ask(3840, 'av01.0.12M.08'),
        await ask(1280, 'hvc1.1.6.L93.B0'), await ask(1280, 'avc1.64001F', { keySystemConfiguration: { keySystem: 'a' } }),
        await ask(0, '', { video: undefined }).catch(error => error.name)];
    check('beforehand', answers.join() === 'true true true null,true false false null,false false false null,'
        + 'false false false null,TypeError', answers);
    // Pages print things that can't be printed. The next promise that failed ended the whole page then.
    const no = () => { throw new Error('no'); };
    const shy = [
        Object.defineProperty(new Error('a'), 'name', { get: no }),
        { toString: no, get inside() { return no(); } },
        new Proxy({}, { get: no, ownKeys: no }),
    ];
    const lost = document.createElement('video');
    [lost.muted, lost.src] = [true, '/broken'];
    for (const thing of shy) {
        console.log(thing);
        console.log('%s', thing);
        await lost.play().catch(error => check('a failed film', error.name === 'NotSupportedError', error));
        let said = '';
        onerror = message => said = message;
        reportError(thing);
        onerror = null;
        check('an odd error', said !== '');
    }
})</script>";

/// A website that makes and changes sound itself.
const MUSIC: &str = "<script>run(async check => {
    const context = new AudioContext();
    let has_started = false;
    context.resume().then(() => has_started = true);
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
    check('silent at first', context.state === 'suspended' && !has_started, context.state);
    await person();
    player.start();
    await new Promise(done => setTimeout(done, 100));
    check('starts by itself', context.state === 'running' && has_started, context.state);
    const start = [performance.now(), context.currentTime];
    await new Promise(done => setTimeout(done, 1000));
    const gone = (performance.now() - start[0]) / 1000, heard = context.currentTime - start[1];
    check('clock', near(gone, heard, 0.15), gone, heard);
    const wave = new Float32Array(ear.fftSize);
    ear.getFloatTimeDomainData(wave);
    check('loud', wave.some(sample => Math.abs(sample) > 0.1));
    await context.suspend();
})</script>";

/// A website that puts a film together itself, from pictures and sound that come apart.
const PIECES: &str = r#"<script>run(async check => {
    const PICTURES = 'video/mp4; codecs="avc1.64000c"', SOUND = 'audio/webm; codecs="opus"';
    check('types', MediaSource.isTypeSupported(PICTURES) && MediaSource.isTypeSupported(SOUND)
        && !MediaSource.isTypeSupported('video/mp4; codecs="hvc1.1.6.L93.B0"') && !MediaSource.isTypeSupported(''));
    const load = async name => new Uint8Array(await (await fetch('/ranges/' + name)).arrayBuffer());
    const [pictures, sound] = [await load('only-pictures.mp4'), await load('only-sound.webm')];
    const source = new MediaSource();
    check('closed', source.readyState === 'closed' && Number.isNaN(source.duration));
    const film = add('video');
    film.muted = true;
    const address = URL.createObjectURL(source);
    film.src = address;
    await once(source, 'sourceopen');
    URL.revokeObjectURL(address);
    const [first, second] = [source.addSourceBuffer(PICTURES), source.addSourceBuffer(SOUND)];
    check('buffers', source.sourceBuffers.length === 2 && source.sourceBuffers[1] === second && first.mode === 'segments');
    const heard = [];
    for (const name of ['updatestart', 'update', 'updateend', 'error', 'abort']) first.addEventListener(name, () => heard.push(name));
    const put = async (buffer, data) => {
        buffer.appendBuffer(data);
        check('updating', buffer.updating);
        await once(buffer, 'updateend');
    };
    // Where the second half of the pictures starts.
    const text = new TextDecoder('latin1').decode(pictures);
    const half = text.indexOf('moof', text.indexOf('moof') + 4) - 4;
    await put(first, pictures.subarray(0, 1000));
    check('one piece', heard.join() === 'updatestart,update,updateend', heard);
    let refused = '';
    try { first.timestampOffset = 1; } catch (error) { refused = error.name; }
    check('not between', refused === 'InvalidStateError', refused);
    source.duration = 3;
    await put(first, pictures.subarray(1000, half).slice().buffer);
    check('not yet', film.readyState === 0, film.readyState);
    for (let at = 0; at < sound.length; at += 3000) await put(second, sound.subarray(at, at + 3000));
    if (film.readyState < 2) await once(film, 'loadeddata');
    check('size', film.videoWidth === 160 && near(film.duration, 3) && film.duration === source.duration, film.videoWidth, film.duration);
    check('active', source.activeSourceBuffers.length === 2);
    check('first picture', colour(film) === 'red', colour(film));
    check('there', film.buffered.length === 1 && near(film.buffered.end(0), 1.6, 0.2), film.buffered.length && film.buffered.end(0));
    check('sound is there', near(second.buffered.end(0), 3), second.buffered.end(0));

    // It plays until something is missing, and goes on by itself.
    await film.play();
    await once(film, 'waiting');
    check('stands still', near(film.currentTime, film.buffered.end(0), 0.2) && !film.paused && film.readyState === 2,
        film.currentTime, film.readyState);
    const on = once(film, 'playing');
    await put(first, pictures.subarray(half));
    await on;
    source.endOfStream();
    check('ended', source.readyState === 'ended' && near(source.duration, 3) && film.duration === source.duration, film.duration);
    if (!film.ended) await once(film, 'ended');
    check('at the end', film.currentTime === film.duration && colour(film) === 'blue', film.currentTime, colour(film));
    const { totalVideoFrames, droppedVideoFrames } = film.getVideoPlaybackQuality();
    check('pictures', totalVideoFrames >= 74 && totalVideoFrames < 80 && droppedVideoFrames < 40, totalVideoFrames, droppedVideoFrames);

    // Takes something out, jumps there, and puts it in again.
    first.remove(0, 1);
    await once(first, 'updateend');
    check('open again', source.readyState === 'open');
    check('taken out', film.buffered.start(0) > 0.9, film.buffered.start(0));
    film.currentTime = 0.5;
    await new Promise(done => setTimeout(done, 300));
    check('waits', film.seeking && film.readyState === 1, film.seeking, film.readyState);
    first.appendBuffer(pictures.subarray(0, half));
    await once(film, 'seeked');
    check('jump', colour(film) === 'red' && film.currentTime === 0.5, colour(film), film.currentTime);

    // Moves the same film to later, and loses its patience.
    if (first.updating) await once(first, 'updateend');
    first.timestampOffset = 5;
    first.appendBuffer(pictures.subarray(0, half));
    first.abort();
    check('abort', heard.slice(-1)[0] !== 'abort' && !first.updating);
    await once(first, 'updateend');
    await put(first, pictures.subarray(0, half));
    check('moved', near(first.buffered.end(first.buffered.length - 1), 6.6, 0.2) && source.duration > 6, source.duration);
    try { first.appendBuffer(new Uint8Array(100 << 20)); } catch (error) { refused = error.name; }
    check('full', refused === 'QuotaExceededError', refused);
    const closed = once(source, 'sourceclose');
    film.removeAttribute('src');
    film.load();
    await closed;
    check('closed again', source.readyState === 'closed' && source.sourceBuffers.length === 0);
})</script>"#;

/// The buttons that the browser itself puts below a film, and a slider in a component of a website. Each
/// title says where to click next.
const BUTTONS: &str = "<!DOCTYPE html><title>wait</title><link rel=icon href=data:,><body style='margin:0'>
    <video src=/ranges/start.mp4 controls muted style='display:block;width:400px;height:200px'></video>
    <x-slider style='display:block;height:40px'></x-slider><script>
    const [film, slider] = [document.querySelector('video'), document.querySelector('x-slider')];
    const root = slider.attachShadow({ mode: 'open' });
    root.innerHTML = `<input type=range value=0 style='width:200px;height:40px;margin:0'>`;
    film.onloadeddata = () => { document.title = 'click 100 180'; };
    film.onseeked = () => {
        const at = film.currentTime;
        document.title = at > 0.6 && at < 2.4 ? 'click 376 180' : `jumped to ${at}`;
    };
    film.onfullscreenchange = () => {
        if (document.fullscreenElement === film) document.exitFullscreen();
        else document.title = 'click 200 80';
    };
    // A click on the film itself.
    film.onplay = () => document.title = 'click 200 81';
    film.onpause = () => document.title = film.ended ? 'the film went on' : 'click 150 220';
    root.firstChild.oninput = event => {
        const value = event.target.value;
        document.title = value > 60 && value < 90 ? 'right' : `the slider is at ${value}`;
    };
    </script>";

fn answer(mut stream: &TcpStream, status: &str, kind: &str, body: &[u8]) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(body);
}

fn film(name: &str) -> Option<Vec<u8>> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/files").join(name))
        .ok()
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
        let is_known = if address.contains("live") || address.ends_with("/pieces.mp4") {
            "false"
        } else {
            "true"
        };
        let script = script.replace("ADDRESS", &format!("'{address}'")).replace("KNOWN", is_known);
        answer(stream, "200 OK", "text/html", format!("{TOOLS}{script}").as_bytes());
    };
    if let Some(address) = path.strip_prefix("/film") {
        page(FILM, address);
    } else if let Some(address) = path.strip_prefix("/sound") {
        page(SOUND, address);
    } else if let Some(name) = path.strip_prefix("/ranges/") {
        let Some(film) = film(name) else {
            return answer(stream, "404 Not found", "text/html", b"");
        };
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
            "/pieces" => page(PIECES, ""),
            "/buttons" => answer(stream, "200 OK", "text/html", BUTTONS.as_bytes()),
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
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let open = |path: &str| {
        let url = Url::parse(&format!("http://127.0.0.1:{port}{path}")).unwrap();
        let page = engine.open(url, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    let click_at = |page: &Page, at: (f32, f32)| {
        page.pointer_moved(at);
        page.mouse_button(MouseButton::Left, ElementState::Pressed, at);
        page.mouse_button(MouseButton::Left, ElementState::Released, at);
    };
    let click = |page: &Page| click_at(page, (200.0, 280.0));
    // Waits until all pages have said what they saw.
    let all_right = |paths: &[String]| {
        let pages: Vec<(&String, Page)> = paths.iter().map(|path| (path, open(path))).collect();
        let end = Instant::now() + TIME_LIMIT;
        let title = |page: &Page| page.title().filter(|title| !title.contains("127.0.0.1"));
        let is_done = |page: &Page| title(page).is_some_and(|title| title != "click");
        let mut clicking = None;
        while !pages.iter().all(|(_, page)| is_done(page)) && Instant::now() < end {
            engine.work();
            for (path, page) in &pages {
                if title(page).as_deref() != Some("click") {
                    continue;
                }
                // Only the page in front can be clicked, and it may take a moment to get there.
                let front = *clicking.get_or_insert_with(|| {
                    page.show();
                    (*path, Instant::now())
                });
                if front.0 == *path && front.1.elapsed() > Duration::from_millis(300) {
                    clicking = None;
                    click(page);
                }
            }
            for (_, page) in &pages {
                page.take_events();
                page.paint();
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
        let wrong: Vec<_> =
            pages.iter().filter(|(_, page)| title(page).as_deref() != Some("right")).collect();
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

    let with = |start: &str, names: &[&str]| {
        names.iter().map(|name| format!("{start}/{name}")).collect::<Vec<_>>()
    };
    test("films_play_and_jump", &with("/film/ranges", &["start.mp4", "end.mp4", "vp9.webm"]));
    test(
        "films_in_pieces_play",
        &with("/film/ranges", &["pieces.mp4", "pieces-with-list.mp4", "live.webm"]),
    );
    test("newer_and_older_films_play", &with("/film/ranges", &["av1.mp4", "av1.webm", "vp8.webm"]));
    test(
        "films_play_from_simple_servers",
        &with("/film/whole", &["start.mp4", "end.mp4", "vp9.webm"]),
    );
    // These want a click, so they have to be in front.
    for path in
        with("/sound/ranges", &["sound.mp3", "sound.flac", "sound.ogg", "sound.opus", "sound.wav"])
    {
        test("sound_plays", &[path]);
    }
    if only.as_ref().is_none_or(|only| "tabs_tell_of_their_sound".contains(only)) {
        let page = open("/sound/ranges/sound.mp3");
        let wait_until = |what: &str, done: &dyn Fn() -> bool| {
            let end = Instant::now() + TIME_LIMIT;
            while !done() {
                assert!(Instant::now() < end, "{what}: {:?}", page.title());
                engine.work();
                page.paint();
                let _ = wakeups.recv_timeout(Duration::from_millis(16));
            }
        };
        let has_news =
            || page.take_events().iter().any(|event| matches!(event, PageEvent::Changed));
        wait_until("it wants a click", &|| page.title().as_deref() == Some("click"));
        page.take_events();
        assert!(!page.is_sounding(), "it sounds before the click");
        click(&page);
        wait_until("it sounds", &|| has_news() && page.is_sounding());
        assert!(!page.is_muted());
        page.mute(true);
        page.fall_asleep();
        wait_until("it plays to its end", &|| page.title().as_deref() == Some("right"));
        assert!(
            page.is_muted() && !page.sleeps(),
            "muted: {}, asleep: {}",
            page.is_muted(),
            page.sleeps()
        );
        page.take_events();
        wait_until("it is quiet again", &|| has_news() && !page.is_sounding());
        println!("test tabs_tell_of_their_sound ... ok");
    }
    if only.as_ref().is_none_or(|only| "buttons_below_a_film_work".contains(only)) {
        let page = open("/buttons");
        let mut last = String::new();
        let end = Instant::now() + TIME_LIMIT;
        while last != "right" {
            assert!(Instant::now() < end, "{last}");
            engine.work();
            page.take_events();
            page.paint();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
            let Some(title) = page.title().filter(|title| *title != last) else { continue };
            last = title;
            if let Some(place) = last.strip_prefix("click ") {
                let mut place = place.split(' ').map(|number| number.parse().unwrap());
                // It has to be on the screen.
                for _ in 0..20 {
                    engine.work();
                    page.paint();
                    thread::sleep(Duration::from_millis(16));
                }
                click_at(&page, (place.next().unwrap(), place.next().unwrap()));
            }
        }
        println!("test buttons_below_a_film_work ... ok");
    }
    test("broken_films_say_so", &["/broken-page".to_owned()]);
    test("websites_put_films_together", &["/pieces".to_owned()]);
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
