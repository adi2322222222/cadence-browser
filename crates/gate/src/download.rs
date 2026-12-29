//! Files that arrive. They stay in the temporary folder of the browser until the person wants
//! them, and are deleted if not.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hedgewren_core::{Url, file_name, is_attachment, keep, keep_as};
use http::header::{CONTENT_DISPOSITION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE};
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use mime::Mime;
use net_traits::NetworkError;
use net_traits::fetch::headers::extract_mime_type_as_mime;
use net_traits::mime_classifier::{MediaType, MimeClassifier};
use net_traits::request::{Destination, Origin, Request};
use net_traits::response::{Response, ResponseBody};
use uuid::Uuid;

use crate::errand::{self, Errand};
use crate::news::{self, Failure, News};
use crate::page_file::Contents;

/// How far a file has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Arriving,
    Complete,
    /// The connection or the disk failed, so a part is missing.
    Broken,
    /// The website has no such file, or doesn't answer.
    Missing,
    /// It is on a block list, or a website had no business asking for it.
    Refused,
    /// The person doesn't want it.
    Stopped,
}

/// A file that a website sends. Dropping it stops and deletes it.
pub struct Download {
    /// Where it comes from.
    pub address: Url,
    /// How to ask for it once more, if that makes sense.
    pub again: Option<Box<Errand>>,
    file: Arriving,
}

impl Download {
    /// Makes room for a file that the browser is about to ask for.
    pub(crate) fn ask_for(errand: Errand) -> Option<(Self, Arriving)> {
        let name = file_name(&errand.address, None, errand.name.as_deref(), None);
        let file = Arriving::new(name, false)?;
        let mut part = file.part();
        part.page_name.clone_from(&errand.name);
        part.is_answered = false;
        drop(part);
        let address = errand.address.clone();
        Some((Self { address, again: Some(Box::new(errand)), file: file.clone() }, file))
    }

    /// A file that the browser made itself. `address` is the page that it is about. Returns nothing if
    /// there is no room for it.
    pub fn of_page(address: Url, name: &str, contents: &[u8]) -> Option<Self> {
        let file = Arriving::new(file_name(&address, None, Some(name), None), false)?;
        file.write(contents);
        file.end(true);
        file.part().size = Some(contents.len() as u64);
        Some(Self { address, again: None, file })
    }

    /// Tells this file apart from every other one, even from the same address.
    pub fn id(&self) -> &Arc<Path> {
        &self.file.path
    }

    /// A safe name, based on what the website called it. It can change until the website answers.
    pub fn name(&self) -> String {
        self.file.part().name.clone()
    }

    /// How many bytes it will have, if the website said so.
    pub fn size(&self) -> Option<u64> {
        self.file.part().size
    }

    /// Whether the website answered, so that the name stays as it is from now on.
    pub fn is_answered(&self) -> bool {
        let part = self.file.part();
        part.is_answered || part.progress != Progress::Arriving
    }

    /// How far it is and how many bytes of it are here.
    pub fn progress(&self) -> (Progress, u64) {
        let part = self.file.part();
        (part.progress, part.length)
    }

    /// Moves the complete file to `folder` and returns where it is.
    pub fn keep(self, folder: &Path) -> io::Result<PathBuf> {
        keep(&self.file.path, folder, &self.name())
    }

    /// Moves the complete file to this place, whatever is there now.
    pub fn keep_as(self, place: &Path) -> io::Result<()> {
        keep_as(&self.file.path, place)
    }

    /// Returns what is in the complete file, unless that is more than `most` bytes.
    pub fn read(self, most: u64) -> io::Result<Vec<u8>> {
        if self.progress().1 > most {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        fs::read(&self.file.path)
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        let mut part = self.file.part();
        // Windows deletes only files that are closed.
        part.file = None;
        part.progress = Progress::Stopped;
        let _ = fs::remove_file(&self.file.path);
    }
}

/// The network's end of a [`Download`] or a [`PageFile`](crate::PageFile).
#[derive(Clone)]
pub struct Arriving {
    path: Arc<Path>,
    part: Arc<Mutex<Part>>,
    in_tab: bool,
}

/// The part of the file that is here already.
struct Part {
    name: String,
    /// What the page calls the file.
    page_name: Option<String>,
    is_answered: bool,
    size: Option<u64>,
    file: Option<File>,
    length: u64,
    progress: Progress,
    /// In place of the file, if this is for reading and stays in memory.
    contents: Option<Contents>,
}

impl Arriving {
    /// For what is read right away.
    pub(crate) fn in_memory() -> Self {
        let part = Part {
            name: String::new(),
            page_name: None,
            is_answered: false,
            size: None,
            file: None,
            length: 0,
            progress: Progress::Arriving,
            contents: Some(Contents::default()),
        };
        Self { path: Path::new("").into(), part: Arc::new(Mutex::new(part)), in_tab: false }
    }

    /// Notes why the browser doesn't even ask for it.
    pub(crate) fn refuse(&self, why: Failure) {
        if let Some(contents) = &mut self.part().contents {
            contents.failure = Some(why);
        }
    }

    pub(crate) fn take_contents(&self) -> Contents {
        self.part().contents.take().unwrap_or_default()
    }

    /// Nobody needs the rest.
    pub(crate) fn stop(&self) {
        let mut part = self.part();
        if part.progress == Progress::Arriving {
            part.progress = Progress::Stopped;
        }
    }

    /// Makes an empty file in the temporary folder of the browser.
    fn new(name: String, in_tab: bool) -> Option<Self> {
        let path = news::folder()?.join(Uuid::new_v4().simple().to_string());
        // A page must not get the file just because there is no room for it on the disk.
        let file = File::create_new(&path).ok();
        let progress = if file.is_some() { Progress::Arriving } else { Progress::Broken };
        let part = Part {
            name,
            page_name: None,
            is_answered: true,
            size: None,
            file,
            length: 0,
            progress,
            contents: None,
        };
        let part = Arc::new(Mutex::new(part));
        Some(Self { path: path.into(), part, in_tab })
    }

    /// Takes over the answer to `request` and tells the browser, if the answer is a file and not
    /// a page.
    pub fn start(request: &Request, response: &Response) -> Option<Self> {
        if let Some(asked_for) = errand::take(request) {
            asked_for.answer(request, response);
            return Some(asked_for);
        }
        let in_tab = request.destination == Destination::Document;
        if !in_tab && !matches!(request.destination, Destination::IFrame | Destination::Frame) {
            return None;
        }
        let answer = response.actual_response();
        if response.is_network_error() || !answer.status.is_success() {
            return None;
        }
        let kind = extract_mime_type_as_mime(&answer.headers);
        let disposition = text(&answer.headers, CONTENT_DISPOSITION);
        let is_file = disposition.as_deref().is_some_and(is_attachment)
            || kind.as_ref().is_some_and(|kind| !can_show(kind));
        let tab = request.target_webview_id?;
        if !is_file {
            return None;
        }

        let address = request.current_url().into_url();
        let kind = kind.as_ref().map(|kind| kind.essence_str());
        let name = file_name(&address, disposition.as_deref(), None, kind);
        let arriving = Self::new(name, in_tab)?;
        arriving.part().size = length(&answer.headers);
        let again = (request.method == Method::GET).then(|| {
            Box::new(Errand {
                address: request.url_list.first().map_or(&address, |first| first.as_url()).clone(),
                page: asked_by(request),
                is_picture: false,
                name: None,
            })
        });
        let download = Download { address, again, file: arriving.clone() };
        news::tell(tab, News::File { download, in_tab });
        Some(arriving)
    }

    /// Takes over the answer to what the browser asked for itself, whatever it is.
    fn answer(&self, request: &Request, response: &Response) {
        let mut part = self.part();
        if let Some(contents) = &mut part.contents {
            contents.answer(request, response);
            if contents.failure.is_some() {
                part.progress = Progress::Missing;
            }
            return;
        }
        let answer = response.actual_response();
        let problem = match response.get_network_error() {
            // The rules of the browser do this.
            Some(NetworkError::LoadCancelled) => Some(Progress::Refused),
            Some(_) => Some(Progress::Missing),
            None if !answer.status.is_success() => Some(Progress::Missing),
            None => None,
        };
        if let Some(problem) = problem {
            part.file = None;
            if part.progress == Progress::Arriving {
                part.progress = problem;
            }
            return;
        }
        let kind = extract_mime_type_as_mime(&answer.headers);
        let kind = kind.as_ref().map(|kind| kind.essence_str());
        let disposition = text(&answer.headers, CONTENT_DISPOSITION);
        let address = request.current_url().into_url();
        part.size = length(&answer.headers);
        let page_name = part.page_name.take();
        part.name = file_name(&address, disposition.as_deref(), page_name.as_deref(), kind);
        part.is_answered = true;
        drop(part);
        news::wake();
    }

    /// What the page gets in place of the file. A page in a tab stays as it is. A frame becomes
    /// empty, because the page around it waits forever for a frame that stays as it is.
    pub fn answer_for_page(&self, request: &Request, response: &Response) -> Response {
        let timing = response.get_resource_timing().inner().clone();
        let mut empty = Response::new(request.current_url(), timing);
        if self.in_tab {
            empty.status = StatusCode::NO_CONTENT.into();
        } else {
            empty.headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
            *empty.body.lock() = ResponseBody::Done(Vec::new());
        }
        empty
    }

    pub fn write(&self, bytes: &[u8]) {
        let mut part = self.part();
        if let Some(contents) = &mut part.contents {
            if !contents.write(bytes) && part.progress == Progress::Arriving {
                // The start is enough.
                part.progress = Progress::Complete;
            }
            return;
        }
        let Some(file) = &mut part.file else { return };
        if file.write_all(bytes).is_ok() {
            part.length += bytes.len() as u64;
        } else {
            part.file = None;
            part.progress = Progress::Broken;
            drop(part);
            news::wake();
        }
    }

    /// Has to be called once nothing more will come.
    pub fn end(&self, is_complete: bool) {
        let mut part = self.part();
        part.file = None;
        if part.progress == Progress::Arriving {
            part.progress = if is_complete { Progress::Complete } else { Progress::Broken };
        }
        let is_for_window = part.contents.is_none();
        drop(part);
        if is_for_window {
            news::wake();
        }
    }

    /// Whether the rest of the file is still of use.
    pub fn is_wanted(&self) -> bool {
        self.part().progress == Progress::Arriving
    }

    fn part(&self) -> MutexGuard<'_, Part> {
        self.part.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How long the file is, if the website said so.
fn length(headers: &HeaderMap) -> Option<u64> {
    // The length of a compressed answer isn't the length of the file.
    let length = text(headers, CONTENT_LENGTH).filter(|_| !headers.contains_key(CONTENT_ENCODING));
    length?.trim().parse().ok()
}

/// The page that asked, unless the person did.
fn asked_by(request: &Request) -> Option<Url> {
    let client = request.client.as_ref()?;
    client.network_partition_key.as_ref()?;
    let Origin::Origin(origin) = &client.origin else { return None };
    Url::parse(&origin.ascii_serialization()).ok()
}

/// A header as text. Letters that aren't UTF-8 are lost, which only makes a file name ugly.
fn text(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    Some(String::from_utf8_lossy(headers.get(name)?.as_bytes()).into_owned())
}

/// Whether a tab can show something of this type.
fn can_show(kind: &Mime) -> bool {
    match MimeClassifier::get_media_type(kind) {
        Some(MediaType::Font) => false,
        Some(_) => true,
        // The website may not know the type either, and then Servo looks at the contents.
        None => {
            is_for_reading(kind)
                || matches!(kind.essence_str(), "unknown/unknown" | "application/unknown" | "*/*")
        }
    }
}

/// Whether this is text for people. Some kinds of text are for other programs.
fn is_for_reading(kind: &Mime) -> bool {
    let for_programs = [
        "calendar",
        "csv",
        "directory",
        "richtext",
        "rtf",
        "tab-separated-values",
        "vcard",
        "x-vcalendar",
        "x-vcard",
    ];
    kind.type_() == mime::TEXT && !for_programs.contains(&kind.subtype().as_str())
}

/// Servo shows text only if its type is exactly `text/plain`, or that with `charset=utf-8`. This
/// makes other text, such as `text/markdown`, look like that.
pub fn show_text(request: &Request, response: &mut Response) {
    if !matches!(
        request.destination,
        Destination::Document | Destination::IFrame | Destination::Frame
    ) {
        return;
    }
    let headers = &mut response.actual_response_mut().headers;
    let kind = extract_mime_type_as_mime(headers);
    if kind.is_some_and(|kind| {
        MimeClassifier::get_media_type(&kind).is_none() && is_for_reading(&kind)
    }) {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    }
}

#[cfg(test)]
mod tests {
    use hedgewren_core::{Request, Verdict};
    use net_traits::{ResourceFetchTiming, ResourceTimingType};
    use servo_base::id::TEST_WEBVIEW_ID;

    use super::*;
    use crate::headers_with_asker;
    use crate::news::{Failure, Mailbox, listen, report_failure};
    use crate::test_requests::{request, url};

    const ADDRESS: &str = "https://files.example/report.pdf";

    fn answer(kind: &'static str, disposition: &'static str) -> Response {
        let timing = ResourceFetchTiming::new(ResourceTimingType::Navigation);
        let mut answer = Response::new(url(ADDRESS), timing);
        answer.headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
        answer.headers.insert(CONTENT_DISPOSITION, HeaderValue::from_static(disposition));
        answer.headers.insert(CONTENT_LENGTH, HeaderValue::from_static("10"));
        answer
    }

    fn start(destination: Destination, kind: &'static str, disposition: &'static str) -> bool {
        let request = request(ADDRESS, destination, ADDRESS).build();
        Arriving::start(&request, &answer(kind, disposition)).is_some()
    }

    fn only_download(mailbox: &Mailbox) -> Download {
        match mailbox.take().pop() {
            Some(News::File { download, in_tab: true }) => download,
            _ => panic!("there should be a file"),
        }
    }

    // Everything is in one test, because there is one browser in every process.
    #[test]
    fn files_wait_for_the_person() {
        let folder = tempfile::tempdir().unwrap();
        let files = || fs::read_dir(folder.path()).unwrap().count();
        listen(folder.path(), Arc::new(|_: &Request| Verdict::Allow), || {});
        let page = request(ADDRESS, Destination::Document, ADDRESS).build();
        let pdf = answer("application/pdf", "inline");

        // Without a tab, nobody can be asked.
        drop(Arriving::start(&page, &pdf).unwrap());
        assert_eq!(files(), 0);

        let mailbox = Mailbox::new(TEST_WEBVIEW_ID);
        let network = Arriving::start(&page, &pdf).unwrap();
        let download = only_download(&mailbox);
        assert_eq!((download.name().as_str(), download.size()), ("report.pdf", Some(10)));
        network.write(b"01234");
        network.write(b"56789");
        assert_eq!(download.progress(), (Progress::Arriving, 10));
        network.end(true);
        assert_eq!(download.progress(), (Progress::Complete, 10));
        let kept = download.keep(&folder.path().join("Downloads")).unwrap();
        assert_eq!(fs::read(kept).unwrap(), b"0123456789");
        fs::remove_dir_all(folder.path().join("Downloads")).unwrap();
        assert_eq!(files(), 0);

        let network = Arriving::start(&page, &pdf).unwrap();
        network.write(b"01234");
        network.end(false);
        assert_eq!(only_download(&mailbox).progress(), (Progress::Broken, 5));
        assert_eq!(files(), 0);

        let network = Arriving::start(&page, &pdf).unwrap();
        assert!(network.is_wanted());
        drop(only_download(&mailbox));
        assert!(!network.is_wanted());
        network.write(b"01234");
        network.end(true);
        assert_eq!(files(), 0);

        // What the browser asks for itself is a file whatever it is, and has an end in any case.
        let ask_for = |is_picture, name: Option<&str>| {
            let errand = Errand {
                address: Url::parse(ADDRESS).unwrap(),
                page: None,
                is_picture,
                name: name.map(str::to_owned),
            };
            let (download, arriving) = Download::ask_for(errand).unwrap();
            let kind = if is_picture { Destination::Image } else { Destination::Document };
            let request = request(ADDRESS, kind, ADDRESS).build();
            errand::expect(&request, arriving);
            (download, request)
        };
        let (download, picture) = ask_for(true, None);
        let network = Arriving::start(&picture, &answer("text/html", "inline")).unwrap();
        network.write(b"0123456789");
        assert_eq!(download.progress(), (Progress::Arriving, 10));
        network.end(true);
        assert_eq!(download.progress(), (Progress::Complete, 10));
        assert_eq!((download.name().as_str(), download.size()), ("report.pdf", Some(10)));
        assert_eq!(download.read(10).unwrap(), b"0123456789");
        assert_eq!(files(), 0);

        let (download, page) = ask_for(false, Some("mine"));
        assert_eq!(download.name(), "mine");
        Arriving::start(&page, &answer("text/html", "inline")).unwrap().end(true);
        assert_eq!(download.name(), "mine.html");
        drop(download);
        // Nobody has to answer questions about it.
        assert!(mailbox.take().is_empty());

        let (download, page) = ask_for(false, None);
        assert!(headers_with_asker(&page).contains_key("hedgewren-errand"));
        let mut missing = answer("text/html", "inline");
        missing.status = StatusCode::NOT_FOUND.into();
        Arriving::start(&page, &missing).unwrap().end(true);
        assert_eq!(download.progress().0, Progress::Missing);
        assert!(!headers_with_asker(&page).contains_key("hedgewren-errand"));
        drop(download);
        for (error, progress) in [
            (NetworkError::LoadCancelled, Progress::Refused),
            (NetworkError::ConnectionFailure, Progress::Missing),
        ] {
            let (download, page) = ask_for(false, None);
            let network = Arriving::start(&page, &Response::network_error(error)).unwrap();
            assert!(!network.is_wanted());
            network.end(true);
            assert_eq!(download.progress().0, progress);
        }
        let (download, page) = ask_for(false, None);
        drop(download);
        assert!(!Arriving::start(&page, &pdf).unwrap().is_wanted());
        assert!(mailbox.take().is_empty());
        assert_eq!(files(), 0);

        // Closing the tab answers the question too.
        let network = Arriving::start(&page, &pdf).unwrap();
        assert_eq!(files(), 1);
        drop(mailbox);
        assert!(!network.is_wanted());
        assert_eq!(files(), 0);

        let mailbox = Mailbox::new(TEST_WEBVIEW_ID);
        let error = |error| Response::network_error(error);
        report_failure(&page, &error(NetworkError::LoadCancelled));
        let picture = request(ADDRESS, Destination::Image, ADDRESS).build();
        report_failure(&picture, &error(NetworkError::ConnectionFailure));
        assert!(mailbox.take().is_empty());
        let certificate = NetworkError::SslValidation(String::new(), Vec::new());
        for (error, reason) in [
            (error(NetworkError::ConnectionFailure), Failure::NoAnswer),
            (error(NetworkError::TooManyRedirects), Failure::Circles),
            (error(certificate), Failure::Certificate),
        ] {
            report_failure(&page, &error);
            let Some(News::Failed { address, why }) = mailbox.take().pop() else {
                panic!("there should be a failure");
            };
            assert_eq!((address, why), (url(ADDRESS), reason));
        }

        let is_file = |kind, disposition| start(Destination::Document, kind, disposition);
        for kind in [
            "text/html",
            "text/plain; charset=latin1",
            "text/x-rust",
            "image/png",
            "video/mp4",
            "*/*",
        ] {
            assert!(!is_file(kind, "inline"), "{kind}");
            assert!(is_file(kind, "attachment"), "{kind}");
        }
        for kind in ["application/zip", "font/woff2", "text/csv", "text/calendar"] {
            assert!(is_file(kind, "inline"), "{kind}");
        }
        assert!(start(Destination::IFrame, "application/zip", ""));
        for other in [Destination::Image, Destination::Script, Destination::None] {
            assert!(!start(other, "application/zip", "attachment"));
        }
    }

    #[test]
    fn text_for_people_is_shown_as_text() {
        let shown = |kind| {
            let mut answer = answer(kind, "inline");
            show_text(&request(ADDRESS, Destination::Document, ADDRESS).build(), &mut answer);
            answer.headers[CONTENT_TYPE].to_str().unwrap().to_owned()
        };
        for kind in ["text/markdown", "text/plain; charset=iso-8859-1", "text/x-python"] {
            assert_eq!(shown(kind), "text/plain");
        }
        for kind in ["text/html", "text/plain", "text/css", "text/csv", "application/pdf"] {
            assert_eq!(shown(kind), kind);
        }
    }
}
