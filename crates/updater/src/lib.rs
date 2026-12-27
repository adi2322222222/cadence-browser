//! Finds new versions of Hedgewren and checks that they are genuine.
//!
//! Every release has three files at the same address: the setup program, a note about it
//! (`update.json`) and the signature of the note (`update.json.minisig2`). The key for the
//! signature is kept away from the server that builds and offers the files. So someone who
//! breaks into that server can keep a new version from people, but can't give them a false one.
//!
//! The requests say nothing about the person or the computer, not even which version runs here.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use aws_lc_rs::digest::{Context, SHA256};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

pub const NOTE: &str = "update.json";
pub const SIGNATURE: &str = "update.json.minisig2";
pub const SETUP: &str = "hedgewren-setup.exe";
/// An empty file from the last check that found nothing.
const CHECKED: &str = "checked";

/// How long to wait after a check that found nothing. Asking more often would tell the server more about when
/// Hedgewren is in use.
pub const BETWEEN_CHECKS: Duration = Duration::from_secs(24 * 60 * 60);

/// A signature of the kind that a quantum computer can't forge has about 10,700 characters.
const LONGEST_TEXT: u64 = 32 * 1024;
const LARGEST_SETUP: u64 = 500_000_000;
const TIME_TO_CONNECT: Duration = Duration::from_secs(30);
const TIME_TO_LOAD: Duration = Duration::from_secs(60 * 60);

/// What a release says about itself.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// Whether it is Hedgewren Dev. The same key signs both, and neither may turn into the other.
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
        let (size, sha256) = copy(&mut file, &mut io::sink(), || true)?;
        Ok(Self { dev, version, size, sha256 })
    }
}

/// Where new versions come from, and what they have to be newer than.
pub struct Updates {
    address: String,
    key: PublicKey,
    dev: bool,
    version: Version,
    /// Keeps a new version until it is installed, and the time of the last check.
    folder: PathBuf,
}

impl Updates {
    /// `key` is a minisign key in base64.
    pub fn new(
        address: &str,
        key: &str,
        dev: bool,
        version: &str,
        folder: PathBuf,
    ) -> Result<Self, Error> {
        Ok(Self {
            address: address.trim_end_matches('/').to_owned(),
            key: PublicKey::from_base64(key).map_err(|_| Error::Signature)?,
            dev,
            version: Version::parse(version).map_err(|_| Error::Note)?,
            folder,
        })
    }

    /// How long to wait before the next check, because the last one isn't long ago.
    pub fn wait(&self) -> Duration {
        let Some(last) = last_check(&self.folder) else { return Duration::ZERO };
        // A time in the future comes from a wrong clock. Then it is safer to check.
        let since = SystemTime::now().duration_since(last).unwrap_or(BETWEEN_CHECKS);
        BETWEEN_CHECKS.saturating_sub(since)
    }

    /// Asks the server for a newer version and loads it.
    ///
    /// Returns nothing if there is none, if another Hedgewren is taking care of it, or once `may_go_on`
    /// says no. Loading can take minutes, and in between someone can turn updates off or go behind a
    /// proxy.
    pub fn check(&self, may_go_on: impl Fn() -> bool) -> Result<Option<Update>, Error> {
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

        let agent = self.agent();
        let note = self.read(&agent, NOTE)?;
        let signature = self.read(&agent, SIGNATURE)?;
        let note = self.understand(&note, &signature)?;
        if note.version <= self.version {
            // After finding a new one, the next check comes at once if this one isn't installed.
            File::create(self.folder.join(CHECKED))?;
            return Ok(None);
        }

        let mut body = self.ask(&agent, SETUP)?;
        // One more byte than it should have shows that it is too long.
        let mut body = body.as_reader().take(note.size + 1);
        let found = match copy(&mut body, &mut File::create(&setup)?, may_go_on) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                fs::remove_file(&setup)?;
                return Ok(None);
            }
            found => found?,
        };
        if found != (note.size, note.sha256.clone()) {
            fs::remove_file(&setup)?;
            return Err(Error::Setup);
        }
        Ok(Some(Update { version: note.version, setup, sha256: note.sha256, _turn: turn }))
    }

    /// Reads a note, but only if the right key signed it.
    fn understand(&self, note: &[u8], signature: &[u8]) -> Result<Note, Error> {
        let signature = str::from_utf8(signature).map_err(|_| Error::Signature)?;
        let signature = Signature::decode(signature).map_err(|_| Error::Signature)?;
        self.key.verify(note, &signature, false).map_err(|_| Error::Signature)?;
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
            .timeout_global(Some(TIME_TO_LOAD))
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

/// A newer version that is on this computer and genuine.
#[derive(Debug)]
pub struct Update {
    pub version: Version,
    setup: PathBuf,
    sha256: String,
    /// Keeps other browsers from replacing the file.
    _turn: File,
}

impl Update {
    /// Starts the setup program. It waits until this browser has ended.
    ///
    /// With `start_again`, it opens the new version when it is done.
    pub fn install(&self, start_again: bool) -> io::Result<()> {
        // The file can have been there for days. Nobody can change it from here on.
        let mut file = open_alone(&self.setup)?;
        let (_, sha256) = copy(&mut file, &mut io::sink(), || true)?;
        if sha256 != self.sha256 {
            return Err(io::Error::other("somebody changed the setup program"));
        }
        let mut setup = Command::new(&self.setup);
        setup.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
        if start_again {
            setup.arg("/STARTAGAIN");
        }
        setup.spawn().map(drop)
    }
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

/// Copies everything, and returns its size and SHA-256. The error is `Interrupted` once `may_go_on`
/// says no.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    may_go_on: impl Fn() -> bool,
) -> io::Result<(u64, String)> {
    let mut hash = Context::new(&SHA256);
    let mut size = 0;
    let mut part = vec![0; 64 * 1024];
    loop {
        let length = from.read(&mut part)?;
        if length == 0 {
            break;
        }
        if !may_go_on() {
            return Err(io::ErrorKind::Interrupted.into());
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
    /// The note about the new version isn't signed with our key.
    Signature,
    /// The note is genuine, but this version doesn't understand it.
    Note,
    /// The setup program isn't the one that the note is about.
    Setup,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Network(error) => {
                write!(formatter, "The update server can't be reached: {error}")
            }
            Self::File(error) => write!(formatter, "The update can't be saved: {error}"),
            Self::Signature => {
                formatter.write_str("The update isn't from the makers of Hedgewren.")
            }
            Self::Note => formatter.write_str("This version can't read the update."),
            Self::Setup => formatter.write_str("The update is damaged or was changed."),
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

    use minisign::{KeyAlgorithm, KeyPair};
    use tempfile::TempDir;

    use super::*;

    const PROGRAM: &[u8] = b"the new setup program";

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn sign(note: &[u8], keys: &KeyPair) -> Vec<u8> {
        minisign::sign(Some(&keys.pk), &keys.sk, note, None, None).unwrap().to_bytes()
    }

    /// A server with a release of `version`, and a Hedgewren 0.2.0 that trusts its key.
    struct Release {
        keys: KeyPair,
        note: Vec<u8>,
        signature: Vec<u8>,
        setup: Vec<u8>,
        folder: TempDir,
    }

    impl Release {
        fn new(number: &str) -> Self {
            Self::signed_with(KeyAlgorithm::Ed25519, number)
        }

        fn signed_with(kind: KeyAlgorithm, number: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("program");
            fs::write(&program, PROGRAM).unwrap();
            let note =
                serde_json::to_vec(&Note::new(false, version(number), &program).unwrap()).unwrap();
            let keys = KeyPair::generate_unencrypted_keypair(kind).unwrap();
            let signature = sign(&note, &keys);
            Self { keys, note, signature, setup: PROGRAM.to_vec(), folder }
        }

        /// Returns what the check says, and the requests that it sent.
        fn check(&self) -> (Result<Option<Update>, Error>, Vec<String>) {
            let (address, requests) = serve([
                (NOTE, self.note.clone()),
                (SIGNATURE, self.signature.clone()),
                (SETUP, self.setup.clone()),
            ]);
            let key = self.keys.pk.to_base64();
            let updates = Updates::new(&address, &key, false, "0.2.0", self.saved()).unwrap();
            (updates.check(|| true), requests.try_iter().collect())
        }

        fn saved(&self) -> PathBuf {
            self.folder.path().join("update")
        }
    }

    fn serve(files: [(&'static str, Vec<u8>); 3]) -> (String, Receiver<String>) {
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
        assert_eq!(fs::read(&update.setup).unwrap(), PROGRAM);
        // Another browser leaves it alone.
        assert!(release.check().0.unwrap().is_none());
        assert!(update.setup.exists());
    }

    #[test]
    fn someone_can_stop_it() {
        let release = Release::new("0.3.0");
        let files =
            [(NOTE, &release.note), (SIGNATURE, &release.signature), (SETUP, &release.setup)];
        let (address, _requests) = serve(files.map(|(name, file)| (name, file.clone())));
        let key = release.keys.pk.to_base64();
        let updates = Updates::new(&address, &key, false, "0.2.0", release.saved()).unwrap();
        assert!(updates.check(|| false).unwrap().is_none());
        assert!(!release.saved().join(SETUP).exists());
    }

    #[test]
    fn a_setup_program_that_changed_later_never_starts() {
        let release = Release::new("0.3.0");
        let update = release.check().0.unwrap().unwrap();
        fs::write(&update.setup, b"something else").unwrap();
        let error = update.install(false).unwrap_err();
        assert_eq!(error.to_string(), "somebody changed the setup program");
    }

    #[test]
    fn a_key_can_be_safe_from_quantum_computers() {
        let release = Release::signed_with(KeyAlgorithm::SlhDsa, "0.3.0");
        assert!(release.check().0.unwrap().is_some());
    }

    #[test]
    fn the_same_or_an_older_version_is_not_loaded() {
        for number in ["0.2.0", "0.1.9", "0.2.0-preview.1"] {
            let release = Release::new(number);
            let (answer, requests) = release.check();
            assert!(answer.unwrap().is_none(), "{number}");
            assert_eq!(requests.len(), 2, "it doesn't need the setup program");
            assert!(!release.saved().join(SETUP).exists());
        }
    }

    #[test]
    fn neither_build_turns_into_the_other() {
        let mut release = Release::new("0.3.0");
        let note = String::from_utf8(release.note).unwrap();
        release.note = note.replace(r#""dev":false"#, r#""dev":true"#).into();
        release.signature = sign(&release.note, &release.keys);
        assert!(matches!(release.check().0, Err(Error::Note)));
        assert!(!release.saved().join(SETUP).exists());
        // The first versions wrote notes that say nothing about it.
        release.note = note.replace(r#""dev":false,"#, "").into();
        release.signature = sign(&release.note, &release.keys);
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
    fn a_changed_note_is_refused() {
        let mut release = Release::new("0.1.0");
        release.note = String::from_utf8(release.note).unwrap().replace("0.1.0", "0.3.0").into();
        assert!(matches!(release.check().0, Err(Error::Signature)));

        let mut release = Release::new("0.3.0");
        release.signature = Vec::new();
        assert!(matches!(release.check().0, Err(Error::Signature)));

        let mut release = Release::new("0.3.0");
        release.signature = sign(
            &release.note,
            &KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap(),
        );
        assert!(matches!(release.check().0, Err(Error::Signature)), "another key signed it");
    }

    #[test]
    fn an_endless_note_is_refused() {
        let mut release = Release::new("0.3.0");
        release.note.resize(1_000_000, b' ');
        release.signature = sign(&release.note, &release.keys);
        assert!(matches!(release.check().0, Err(Error::Network(_))));
    }

    #[test]
    fn requests_say_nothing_about_the_person() {
        let (_, requests) = Release::new("0.3.0").check();
        assert_eq!(requests.len(), 3);
        for (request, file) in requests.iter().zip([NOTE, SIGNATURE, SETUP]) {
            let mut lines: Vec<_> =
                request.lines().filter(|line| !line.starts_with("host: 127.0.0.1:")).collect();
            lines.sort();
            let first = format!("GET /{file} HTTP/1.1");
            assert_eq!(lines, [&first, "accept: */*", "user-agent: Hedgewren"]);
        }
    }

    #[test]
    fn one_check_a_day() {
        let release = Release::new("0.2.0");
        let key = release.keys.pk.to_base64();
        let updates =
            Updates::new("http://localhost", &key, false, "0.2.0", release.saved()).unwrap();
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
