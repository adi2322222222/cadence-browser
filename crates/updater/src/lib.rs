//! Finds new versions of Hedgewren over HTTPS and checks their size and SHA-256.
//!
//! Every release has two files at the same address: the setup program (`hedgewren-setup.exe`) and
//! a note about it (`update.json`).
//!
//! The requests say nothing about the person or the computer, not even which version runs here.

mod load;
mod place;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use aws_lc_rs::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

pub use place::Place;
pub use semver::Version;

pub const NOTE: &str = "update.json";
pub const SETUP: &str = "hedgewren-setup.exe";
/// An empty file from the last check that found nothing.
const CHECKED: &str = "checked";

/// How long to wait after a check that found nothing. Asking more often would tell the server more about when
/// Hedgewren is in use.
pub const BETWEEN_CHECKS: Duration = Duration::from_secs(24 * 60 * 60);

const LONGEST_TEXT: u64 = 32 * 1024;
const LARGEST_SETUP: u64 = 500_000_000;
const TIME_TO_CONNECT: Duration = Duration::from_secs(30);
const TIME_TO_LOAD: Duration = Duration::from_secs(60 * 60);
/// How long the new version may take to say its name.
const TIME_TO_TRY: Duration = Duration::from_secs(30);
/// How long a server may say nothing in the middle of a file.
const TIME_TO_READ: Duration = Duration::from_secs(15);

/// What a release says about itself.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// Whether it is Hedgewren Dev, so neither build turns into the other.
    #[serde(default)]
    pub dev: bool,
    pub version: Version,
    /// In bytes.
    pub size: u64,
    pub sha256: String,
}

impl Note {
    /// Describes the setup program at `path`.
    pub fn new(dev: bool, version: Version, path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let (size, sha256) = copy(&mut file, &mut io::sink())?;
        Ok(Self { dev, version, size, sha256 })
    }
}

/// Where new versions come from, and what they have to be newer than.
pub struct Updates {
    address: String,
    dev: bool,
    version: Version,
    /// Keeps a new version until it is installed, and the time of the last check.
    folder: PathBuf,
    place: Place,
    /// Starts a setup program that unpacks its version into this folder.
    unpack: fn(&Path, &Path) -> io::Result<()>,
    /// Starts the new version for a moment, before anyone needs it.
    try_out: fn(&Path),
}

/// How far a new version is.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// In bytes.
    Loading {
        version: Version,
        loaded: u64,
        all: u64,
    },
    Unpacking {
        version: Version,
    },
}

impl Updates {
    /// `folder` is for the updater alone, and `place` is where the browser is installed.
    pub fn new(
        address: &str,
        dev: bool,
        version: &str,
        folder: PathBuf,
        place: Place,
    ) -> Result<Self, Error> {
        Ok(Self {
            address: address.trim_end_matches('/').to_owned(),
            dev,
            version: Version::parse(version).map_err(|_| Error::Note)?,
            folder,
            place,
            unpack,
            try_out,
        })
    }

    /// How long to wait before the next check, because the last one isn't long ago.
    pub fn wait(&self) -> Duration {
        let Some(last) = last_check(&self.folder) else { return Duration::ZERO };
        // A time in the future comes from a wrong clock. Then it is safer to check.
        let since = SystemTime::now().duration_since(last).unwrap_or(BETWEEN_CHECKS);
        BETWEEN_CHECKS.saturating_sub(since)
    }

    /// Asks the server for a newer version, loads it and unpacks it next to this one. Then
    /// [`Place::put_in`] takes a moment.
    ///
    /// Returns nothing if there is none, if another Hedgewren is taking care of it, or once `may_go_on`
    /// says no. Loading can take minutes, and in between someone can turn updates off or go behind a
    /// proxy.
    pub fn check(&self, may_go_on: impl Fn(Step) -> bool) -> Result<Option<Update>, Error> {
        fs::create_dir_all(&self.folder)?;
        let turn = File::create(self.folder.join("turn"))?;
        if turn.try_lock().is_err() {
            return Ok(None);
        }
        // It could be from an earlier time, and is needed no more or incomplete.
        let setup = self.folder.join(SETUP);
        match fs::remove_file(&setup) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        self.place.delete_earlier();

        let agent = self.agent();
        let note = self.read(&agent, NOTE)?;
        let note = self.understand(&note)?;
        if note.version <= self.version {
            // After finding a new one, the next check comes at once if this one isn't installed.
            File::create(self.folder.join(CHECKED))?;
            return Ok(None);
        }
        let version = note.version.clone();
        if self.place.next().as_ref() == Some(&version) {
            return Ok(Some(Update { version, _turn: turn }));
        }

        let may_load =
            |loaded| may_go_on(Step::Loading { version: version.clone(), loaded, all: note.size });
        let address = format!("{}/{SETUP}", self.address);
        let mut file = File::create(&setup)?;
        let loaded = load::load(&agent, &address, note.size, &mut file, may_load);
        drop(file);
        if !matches!(loaded, Ok(Some(_))) {
            fs::remove_file(&setup)?;
            return loaded.map(|_| None);
        }
        // The parts arrived in any order, so only the whole file shows whether it is the right one.
        if copy(&mut File::open(&setup)?, &mut io::sink())? != (note.size, note.sha256.clone()) {
            fs::remove_file(&setup)?;
            return Err(Error::Setup);
        }
        if !may_go_on(Step::Unpacking { version: version.clone() }) {
            fs::remove_file(&setup)?;
            return Ok(None);
        }
        let unpacked =
            self.start(&setup, &note.sha256).and_then(|()| self.place.set_ready(&version));
        if unpacked.is_ok() {
            (self.try_out)(&self.place.next_program());
        }
        // Windows can still be closing it. The next check deletes it too.
        let _ = fs::remove_file(&setup);
        if let Err(error) = unpacked {
            // It would hardly work an hour later, so don't load it again and again.
            File::create(self.folder.join(CHECKED))?;
            return Err(Error::Unpacking(error));
        }
        Ok(Some(Update { version, _turn: turn }))
    }

    /// Lets the setup program unpack the new version, if it is still the one with this SHA-256.
    fn start(&self, setup: &Path, sha256: &str) -> io::Result<()> {
        // Nobody can change it from here on.
        let mut file = open_alone(setup)?;
        if copy(&mut file, &mut io::sink())?.1 != sha256 {
            return Err(io::Error::other("somebody changed the setup program"));
        }
        self.place.forget_next()?;
        (self.unpack)(setup, self.place.folder())
    }

    /// Reads and checks a release note.
    fn understand(&self, note: &[u8]) -> Result<Note, Error> {
        let note: Note = serde_json::from_slice(note).map_err(|_| Error::Note)?;
        if note.size > LARGEST_SETUP || note.dev != self.dev {
            return Err(Error::Note);
        }
        Ok(note)
    }

    fn agent(&self) -> Agent {
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        Agent::config_builder()
            .tls_config(tls)
            .https_only(self.address.starts_with("https:"))
            .user_agent("Hedgewren")
            .timeout_connect(Some(TIME_TO_CONNECT))
            .timeout_recv_response(Some(TIME_TO_CONNECT))
            .timeout_per_read(Some(TIME_TO_READ))
            .timeout_global(Some(TIME_TO_LOAD))
            .max_idle_connections(2 * load::CONNECTIONS)
            .max_idle_connections_per_host(load::CONNECTIONS)
            .build()
            .into()
    }

    fn ask(&self, agent: &Agent, file: &str) -> Result<Body, Error> {
        let answer = agent.get(format!("{}/{file}", self.address)).call();
        Ok(answer.map_err(Box::new)?.into_body())
    }

    fn read(&self, agent: &Agent, file: &str) -> Result<Vec<u8>, Error> {
        let mut body = self.ask(agent, file)?;
        Ok(body.with_config().limit(LONGEST_TEXT).read_to_vec().map_err(Box::new)?)
    }
}

/// When a check last found nothing new. `folder` is the one that `Updates` got.
pub fn last_check(folder: &Path) -> Option<SystemTime> {
    fs::metadata(folder.join(CHECKED)).and_then(|file| file.modified()).ok()
}

/// A newer version that was checked against its release note and waits in its [`Place`].
#[derive(Debug)]
pub struct Update {
    pub version: Version,
    /// Keeps other browsers from replacing it.
    _turn: File,
}

/// Runs the setup program beside the open browser. It finds the folder by itself, because Windows
/// knows where this browser is installed.
fn unpack(setup: &Path, _: &Path) -> io::Result<()> {
    let mut command = Command::new(setup);
    command.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/AHEAD"]);
    be_quiet(&mut command);
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("the setup program ended with {status}")))
    }
}

/// Lets the new version say its name. Windows and the virus scanner check a program as a whole before it
/// starts for the first time, and that takes longer than the start itself. This way it's over
/// before someone opens the new version.
fn try_out(program: &Path) {
    let mut command = Command::new(program);
    command.arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    be_quiet(&mut command);
    // A version that doesn't do this isn't broken because of it.
    let Ok(mut child) = command.spawn() else { return };
    let end = Instant::now() + TIME_TO_TRY;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Someone is using the browser meanwhile.
fn be_quiet(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        command.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Opens a file for reading. On Windows, nobody can write to it or put another one in its place
/// as long as it is open.
fn open_alone(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// Copies everything, and returns its size and SHA-256.
fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<(u64, String)> {
    let mut hash = Context::new(&SHA256);
    let mut size = 0;
    let mut part = vec![0; 64 * 1024];
    loop {
        let length = from.read(&mut part)?;
        if length == 0 {
            break;
        }
        hash.update(&part[..length]);
        to.write_all(&part[..length])?;
        size += length as u64;
    }
    let hash = hash.finish();
    Ok((size, hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()))
}

/// Why there is no new version.
#[derive(Debug)]
pub enum Error {
    Network(Box<ureq::Error>),
    File(io::Error),
    /// This version doesn't understand the release note.
    Note,
    /// The setup program isn't the one that the note is about.
    Setup,
    /// The setup program is the right one, but it didn't work.
    Unpacking(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Network(error) => {
                write!(formatter, "The update server can't be reached: {error}")
            }
            Self::File(error) => write!(formatter, "The update can't be saved: {error}"),
            Self::Note => formatter.write_str("This version can't read the update."),
            Self::Setup => formatter.write_str("The update is damaged or was changed."),
            Self::Unpacking(error) => write!(formatter, "The update can't be unpacked: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Box<ureq::Error>> for Error {
    fn from(error: Box<ureq::Error>) -> Self {
        Self::Network(error)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;

    use tempfile::TempDir;

    use super::*;

    const PROGRAM: &[u8] = b"the new setup program";

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    /// A server with a release of `version`, and a Hedgewren 0.2.0.
    struct Release {
        note: Vec<u8>,
        setup: Vec<u8>,
        folder: TempDir,
    }

    /// Stands in for a setup program: the new version is the program itself.
    fn unpack(setup: &Path, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder.join("next"))?;
        fs::copy(setup, folder.join("next/hedgewren.exe")).map(drop)
    }

    impl Release {
        fn new(number: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("program");
            fs::write(&program, PROGRAM).unwrap();
            let note =
                serde_json::to_vec(&Note::new(false, version(number), &program).unwrap()).unwrap();
            Self { note, setup: PROGRAM.to_vec(), folder }
        }

        /// Returns what the check says, and the requests that it sent.
        fn check(&self) -> (Result<Option<Update>, Error>, Vec<String>) {
            let (address, requests) =
                serve([(NOTE, self.note.clone()), (SETUP, self.setup.clone())]);
            (self.updates(&address).check(|_| true), requests.try_iter().collect())
        }

        fn updates(&self, address: &str) -> Updates {
            let updates = Updates::new(address, false, "0.2.0", self.saved(), self.place());
            // Trying it out leaves a trace.
            let try_out = |program: &Path| fs::write(program.with_extension("tried"), "").unwrap();
            Updates { unpack, try_out, ..updates.unwrap() }
        }

        fn place(&self) -> Place {
            Place::new(self.folder.path().join("installed"))
        }

        /// The program that waits to go in.
        fn next(&self) -> Option<Vec<u8>> {
            self.place().next()?;
            fs::read(self.place().folder().join("next/hedgewren.exe")).ok()
        }

        fn saved(&self) -> PathBuf {
            self.folder.path().join("update")
        }
    }

    fn serve(files: [(&'static str, Vec<u8>); 2]) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (sender, requests) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let name = request[0].split(' ').nth(1).unwrap().trim_start_matches('/');
                let (_, file) = files.iter().find(|(other, _)| *other == name).unwrap();
                let _ = sender.send(request.join("\n"));
                let length = file.len();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(file));
            }
        });
        (address, requests)
    }

    #[test]
    fn a_newer_version_is_loaded() {
        let release = Release::new("0.10.0");
        let update = release.check().0.unwrap().unwrap();
        assert_eq!(update.version, version("0.10.0"));
        assert_eq!(release.next().unwrap(), PROGRAM);
        assert!(!release.saved().join(SETUP).exists(), "nobody needs it any more");
        assert!(release.place().folder().join("next/hedgewren.tried").exists());
        // Another browser leaves it alone.
        assert!(release.check().0.unwrap().is_none());
        assert_eq!(release.next().unwrap(), PROGRAM);
    }

    #[test]
    fn a_version_that_waits_is_not_loaded_again() {
        let release = Release::new("0.3.0");
        drop(release.check().0.unwrap().unwrap());
        let (update, requests) = release.check();
        assert_eq!(update.unwrap().unwrap().version, version("0.3.0"));
        assert_eq!(requests.len(), 1, "it asked only for the note");
        // An even newer one replaces it.
        let newer = Release { folder: release.folder, ..Release::new("0.4.0") };
        drop(newer.check().0.unwrap().unwrap());
        assert_eq!(newer.place().next(), Some(version("0.4.0")));
    }

    #[test]
    fn a_setup_program_that_fails_leaves_nothing() {
        let release = Release::new("0.3.0");
        let (address, _requests) =
            serve([(NOTE, release.note.clone()), (SETUP, release.setup.clone())]);
        let mut updates = release.updates(&address);
        updates.unpack = |_, _| Err(io::Error::other("no"));
        assert!(matches!(updates.check(|_| true), Err(Error::Unpacking(_))));
        updates.unpack = |_, folder| fs::create_dir_all(folder.join("next"));
        assert!(matches!(updates.check(|_| true), Err(Error::Unpacking(_))));
        assert_eq!(release.next(), None);
        assert!(!updates.wait().is_zero(), "it would load it again every hour");
    }

    #[test]
    fn it_says_how_far_it_is() {
        let release = Release::new("0.3.0");
        let (address, _requests) =
            serve([(NOTE, release.note.clone()), (SETUP, release.setup.clone())]);
        let steps = std::cell::RefCell::new(Vec::new());
        let note = |step| {
            steps.borrow_mut().push(step);
            true
        };
        release.updates(&address).check(note).unwrap().unwrap();
        let all = PROGRAM.len() as u64;
        let version = version("0.3.0");
        let last = [
            Step::Loading { version: version.clone(), loaded: all, all },
            Step::Unpacking { version },
        ];
        assert!(steps.into_inner().ends_with(&last));
    }

    /// GitHub answers like this after an account or a repository got a new name. Copies that are
    /// installed still ask at the old address.
    #[test]
    fn an_address_that_moved_is_followed() {
        let release = Release::new("0.3.0");
        let (files, requests) =
            serve([(NOTE, release.note.clone()), (SETUP, release.setup.clone())]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let github = address.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let path = request[0].split(' ').nth(1).unwrap();
                let (_, file) = path.rsplit_once('/').unwrap();
                // The account moved, then the repository, and the files are on another server.
                let (status, to) = match path.trim_end_matches(file) {
                    "/old/cadence/" => {
                        ("301 Moved Permanently", format!("{github}/new/cadence/{file}"))
                    }
                    "/new/cadence/" => {
                        ("301 Moved Permanently", format!("{github}/new/hedgewren/{file}"))
                    }
                    "/new/hedgewren/" => ("302 Found", format!("{files}/{file}")),
                    other => panic!("nobody should ask for {other}"),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes());
            }
        });
        let address = format!("{address}/old/cadence");
        let update = release.updates(&address).check(|_| true).unwrap().unwrap();
        assert_eq!(update.version, version("0.3.0"));
        assert_eq!(release.next().unwrap(), PROGRAM);
        assert_eq!(requests.try_iter().count(), 2);
    }

    #[test]
    fn someone_can_stop_it() {
        let release = Release::new("0.3.0");
        let (address, _requests) =
            serve([(NOTE, release.note.clone()), (SETUP, release.setup.clone())]);
        assert!(release.updates(&address).check(|_| false).unwrap().is_none());
        assert!(!release.saved().join(SETUP).exists());
        // Also at the last moment.
        let is_loading = |step| matches!(step, Step::Loading { .. });
        assert!(release.updates(&address).check(is_loading).unwrap().is_none());
        assert!(!release.saved().join(SETUP).exists());
        assert_eq!(release.next(), None);
    }

    #[test]
    fn a_setup_program_that_changed_later_never_starts() {
        let release = Release::new("0.3.0");
        let note: Note = serde_json::from_slice(&release.note).unwrap();
        let setup = release.folder.path().join("setup");
        fs::write(&setup, b"something else").unwrap();
        let error = release.updates("http://localhost").start(&setup, &note.sha256).unwrap_err();
        assert_eq!(error.to_string(), "somebody changed the setup program");
        assert!(!release.place().folder().exists());
    }

    #[test]
    fn the_same_or_an_older_version_is_not_loaded() {
        for number in ["0.2.0", "0.1.9", "0.2.0-preview.1"] {
            let release = Release::new(number);
            let (answer, requests) = release.check();
            assert!(answer.unwrap().is_none(), "{number}");
            assert_eq!(requests.len(), 1, "it doesn't need the setup program");
            assert!(!release.saved().join(SETUP).exists());
        }
    }

    #[test]
    fn neither_build_turns_into_the_other() {
        let mut release = Release::new("0.3.0");
        let note = String::from_utf8(release.note).unwrap();
        release.note = note.replace(r#""dev":false"#, r#""dev":true"#).into();
        assert!(matches!(release.check().0, Err(Error::Note)));
        assert!(!release.saved().join(SETUP).exists());
        // The first versions wrote notes that say nothing about it.
        release.note = note.replace(r#""dev":false,"#, "").into();
        assert!(release.check().0.unwrap().is_some());
    }

    #[test]
    fn a_changed_setup_program_is_deleted() {
        let mut other = PROGRAM.to_vec();
        other[0] ^= 1;
        for setup in [other, [PROGRAM, b"!"].concat(), PROGRAM[1..].to_vec(), Vec::new()] {
            let mut release = Release::new("0.3.0");
            release.setup = setup;
            assert!(matches!(release.check().0, Err(Error::Setup)));
            assert!(!release.saved().join(SETUP).exists());
        }
    }

    #[test]
    fn an_unreadable_note_is_refused() {
        let mut release = Release::new("0.3.0");
        release.note = b"not json".to_vec();
        assert!(matches!(release.check().0, Err(Error::Note)));
    }

    #[test]
    fn an_endless_note_is_refused() {
        let mut release = Release::new("0.3.0");
        release.note.resize(1_000_000, b' ');
        assert!(matches!(release.check().0, Err(Error::Network(_))));
    }

    #[test]
    fn requests_say_nothing_about_the_person() {
        let (_, requests) = Release::new("0.3.0").check();
        assert_eq!(requests.len(), 2);
        for (request, file) in requests.iter().zip([NOTE, SETUP]) {
            let mut lines: Vec<_> =
                request.lines().filter(|line| !line.starts_with("host: 127.0.0.1:")).collect();
            lines.sort();
            let first = format!("GET /{file} HTTP/1.1");
            let mut expected = vec![first.as_str(), "accept: */*", "user-agent: Hedgewren"];
            if file == SETUP {
                expected.insert(2, "range: bytes=0-20");
            }
            assert_eq!(lines, expected);
        }
    }

    #[test]
    fn one_check_a_day() {
        let release = Release::new("0.2.0");
        let updates = release.updates("http://localhost");
        assert_eq!(updates.wait(), Duration::ZERO);
        release.check().0.unwrap();
        assert!(updates.wait() > BETWEEN_CHECKS - Duration::from_secs(60));
        let past = SystemTime::now() - BETWEEN_CHECKS;
        File::options()
            .write(true)
            .open(updates.folder.join(CHECKED))
            .unwrap()
            .set_modified(past)
            .unwrap();
        assert_eq!(updates.wait(), Duration::ZERO);
    }
}
