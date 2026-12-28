//! Loads a file in parts, over several connections at once.
//!
//! On some routes through the internet, data gets lost. Every loss makes a connection slower, until
//! little is left of a fast line. Several connections share the losses, and new ones start fast.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ureq::http::{Response, StatusCode, header};
use ureq::{Agent, Body, ResponseExt};

use crate::{Error, TIME_TO_LOAD};

/// As many as other browsers open to one server, and two more.
pub const CONNECTIONS: usize = 8;
/// In bytes. The last parts are on their way alone, so they shouldn't take long.
const PART: u64 = 1024 * 1024;
/// How often in a row a part may fail without a single byte.
const TRIES: u32 = 4;
/// How long to wait after such a failure. Each time, it is twice as long.
const PAUSE: Duration = Duration::from_millis(500);
/// How often to ask whether to go on while nothing arrives.
const PATIENCE: Duration = Duration::from_secs(1);

/// A piece of the file and where it belongs.
type Piece = (u64, Vec<u8>);

/// How it went with a part.
enum End {
    /// Everything is there that the server had.
    Done,
    /// Nobody wants the file any more.
    Unwanted,
    Failed {
        left: Range<u64>,
        error: Error,
    },
}

/// Loads the file at `address`, which should have `size` bytes, into `to`.
///
/// Returns how many bytes arrived, at most one more than `size`, or nothing once `may_go_on` says no.
/// The bytes can still be the wrong ones.
pub fn load(
    agent: &Agent,
    address: &str,
    size: u64,
    to: &mut File,
    may_go_on: impl Fn(u64) -> bool,
) -> Result<Option<u64>, Error> {
    let start = Instant::now();
    let first = 0..PART.min(size);
    let answer = ask(agent, address, &first)?;
    // GitHub sends everyone on to another server. The other parts go there directly.
    let source = Source {
        agent,
        address,
        moved: answer.get_uri().to_string(),
        size,
        // The last one comes first.
        parts: Mutex::new(parts(first.end, size).rev().collect()),
    };
    let in_parts = answer.status() == StatusCode::PARTIAL_CONTENT;
    if in_parts && !fits(&answer, &first, size) {
        return Err(Error::Setup);
    }
    let (sender, pieces) = sync_channel(4 * CONNECTIONS);
    thread::scope(|scope| {
        let (source, whole) = (&source, sender.clone());
        if in_parts {
            scope.spawn(move || source.work(Some((first, answer.into_body())), &whole));
            for _ in 1..CONNECTIONS.min(size.div_ceil(PART) as usize) {
                let sender = sender.clone();
                scope.spawn(move || source.work(None, &sender));
            }
        } else {
            // This server only gives the whole file. One more byte shows that it is too long.
            scope.spawn(move || {
                if let End::Failed { error, .. } = read(answer.into_body(), 0..size + 1, &whole) {
                    let _ = whole.send(Err(error));
                }
            });
        }
        drop(sender);

        // When this ends early, `pieces` is gone, and the others stop at their next piece.
        let pieces = pieces;
        let mut loaded = 0;
        loop {
            match pieces.recv_timeout(PATIENCE) {
                Ok(piece) => {
                    let (place, piece): Piece = piece?;
                    to.seek(SeekFrom::Start(place))?;
                    to.write_all(&piece)?;
                    loaded += piece.len() as u64;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(Some(loaded)),
            }
            if !may_go_on(loaded) {
                return Ok(None);
            }
            if start.elapsed() > TIME_TO_LOAD {
                return Err(io::Error::from(io::ErrorKind::TimedOut).into());
            }
        }
    })
}

struct Source<'a> {
    agent: &'a Agent,
    address: &'a str,
    /// Where the file really is. This address can stop working after a while.
    moved: String,
    size: u64,
    /// What nobody loads yet.
    parts: Mutex<Vec<Range<u64>>>,
}

impl Source<'_> {
    /// Loads parts until none is left, beginning with the one that is already on its way.
    fn work(&self, started: Option<(Range<u64>, Body)>, to: &SyncSender<Result<Piece, Error>>) {
        let mut started = started.map(|(part, body)| (part, Ok(body)));
        let mut failures = 0;
        loop {
            let Some((part, body)) = started.take().or_else(|| {
                let part = self.parts().pop()?;
                // After a failure, GitHub may know a better place.
                let address = if failures == 0 { &self.moved } else { self.address };
                let body = self.open(address, &part);
                Some((part, body))
            }) else {
                return;
            };
            let begin = part.start;
            let end = match body {
                Ok(body) => read(body, part, to),
                Err(error) => End::Failed { left: part, error },
            };
            match end {
                End::Done => failures = 0,
                End::Unwanted => return,
                End::Failed { left, error } => {
                    failures = if left.start > begin { 1 } else { failures + 1 };
                    if failures > TRIES {
                        let _ = to.send(Err(error));
                        return;
                    }
                    self.parts().push(left);
                    thread::sleep(PAUSE * 2_u32.pow(failures - 1));
                }
            }
        }
    }

    fn parts(&self) -> MutexGuard<'_, Vec<Range<u64>>> {
        self.parts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, address: &str, part: &Range<u64>) -> Result<Body, Error> {
        let answer = ask(self.agent, address, part)?;
        if answer.status() == StatusCode::PARTIAL_CONTENT && fits(&answer, part, self.size) {
            Ok(answer.into_body())
        } else {
            Err(Error::Setup)
        }
    }
}

/// Everything between `start` and `size`, in parts.
fn parts(start: u64, size: u64) -> impl DoubleEndedIterator<Item = Range<u64>> {
    let count = size.saturating_sub(start).div_ceil(PART);
    (0..count).map(move |number| {
        let start = start + number * PART;
        start..(start + PART).min(size)
    })
}

fn ask(agent: &Agent, address: &str, part: &Range<u64>) -> Result<Response<Body>, Error> {
    let range = format!("bytes={}-{}", part.start, part.end.saturating_sub(1));
    Ok(agent.get(address).header(header::RANGE, range).call().map_err(Box::new)?)
}

/// Whether this is the answer to the question for `part`.
fn fits(answer: &Response<Body>, part: &Range<u64>, size: u64) -> bool {
    let range = format!("bytes {}-{}/{size}", part.start, part.end.saturating_sub(1));
    answer
        .headers()
        .get(header::CONTENT_RANGE)
        .is_some_and(|found| found.as_bytes() == range.as_bytes())
}

/// Sends on what arrives of `part`.
fn read(body: Body, mut part: Range<u64>, to: &SyncSender<Result<Piece, Error>>) -> End {
    let mut body = body.into_reader().take(part.end - part.start);
    let mut piece = vec![0; 64 * 1024];
    loop {
        match body.read(&mut piece) {
            Ok(0) => return End::Done,
            Ok(length) => {
                if to.send(Ok((part.start, piece[..length].to_vec()))).is_err() {
                    return End::Unwanted;
                }
                part.start += length as u64;
            }
            Err(error) => {
                let error = Error::Network(Box::new(ureq::Error::from(error)));
                return End::Failed { left: part, error };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Not a whole number of parts.
    const SIZE: usize = 5 * PART as usize + 12_345;

    fn content() -> Vec<u8> {
        (0..SIZE).map(|number| (number / 7 % 251) as u8).collect()
    }

    /// The first and the last byte that a question asks for, and where the answer goes.
    struct Question<'a> {
        path: &'a str,
        range: (usize, usize),
        stream: &'a mut TcpStream,
    }

    impl Question<'_> {
        fn head(&mut self, status: &str, more: &str) {
            write!(self.stream, "HTTP/1.1 {status}\r\n{more}\r\n\r\n").unwrap();
        }

        /// Answers as a server does that knows parts.
        fn answer(&mut self, content: &[u8]) {
            let (from, to) = self.range;
            self.announce(content.len());
            let _ = self.stream.write_all(&content[from..=to]);
        }

        fn announce(&mut self, size: usize) {
            let (from, to) = self.range;
            let length = to - from + 1;
            let more =
                format!("Content-Length: {length}\r\nContent-Range: bytes {from}-{to}/{size}");
            self.head("206 Partial Content", &more);
        }
    }

    /// Returns the address, and how many connections were opened. `answer` returns whether the
    /// connection stays open.
    fn serve(
        answer: impl Fn(Question) -> bool + Send + Sync + 'static,
    ) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/setup", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let (count, answer) = (connections.clone(), Arc::new(answer));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, answer) = (stream.unwrap(), answer.clone());
                count.fetch_add(1, Ordering::Relaxed);
                thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    loop {
                        let question: Vec<_> = lines
                            .by_ref()
                            .map_while(Result::ok)
                            .take_while(|line| !line.is_empty())
                            .collect();
                        let Some(first) = question.first() else { return };
                        let path = first.split(' ').nth(1).unwrap();
                        let range =
                            question.iter().find_map(|line| line.strip_prefix("range: bytes="));
                        let (from, to) = range.unwrap().split_once('-').unwrap();
                        let range = (from.parse().unwrap(), to.parse().unwrap());
                        if !answer(Question { path, range, stream: &mut stream }) {
                            return;
                        }
                    }
                });
            }
        });
        (address, connections)
    }

    fn agent() -> Agent {
        Agent::config_builder().max_idle_connections_per_host(CONNECTIONS).build().into()
    }

    fn load_all(address: &str) -> Result<Vec<u8>, Error> {
        let mut file = tempfile::tempfile().unwrap();
        let loaded = load(&agent(), address, SIZE as u64, &mut file, |_| true)?;
        file.rewind()?;
        let mut found = Vec::new();
        file.read_to_end(&mut found)?;
        assert_eq!(loaded, Some(found.len() as u64));
        Ok(found)
    }

    #[test]
    fn parts_cover_everything_once() {
        assert_eq!(parts(PART, PART).count(), 0);
        assert!(parts(PART, PART + 1).eq(std::iter::once(PART..PART + 1)));
        assert_eq!(parts(PART, 3 * PART).collect::<Vec<_>>(), [PART..2 * PART, 2 * PART..3 * PART]);
    }

    #[test]
    fn several_connections_share_the_file() {
        let (address, connections) = serve(|mut question| {
            // So slow that no connection gets a second part before the others have their first.
            thread::sleep(Duration::from_millis(300));
            question.answer(&content());
            true
        });
        assert!(load_all(&address).unwrap() == content());
        // The first one can be done with its part before the others come.
        assert!(connections.load(Ordering::Relaxed) >= 5);
    }

    #[test]
    fn a_connection_that_breaks_goes_on_where_it_stopped() {
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        let (address, _) = serve(move |mut question| {
            let (from, to) = question.range;
            // Breaks once in every part, after half of it.
            if from % PART as usize == 0 {
                let half = (to - from) / 2;
                question.announce(SIZE);
                question.stream.write_all(&content()[from..from + half]).unwrap();
                count.fetch_add(half, Ordering::Relaxed);
                return false;
            }
            question.answer(&content());
            count.fetch_add(to - from + 1, Ordering::Relaxed);
            true
        });
        assert!(load_all(&address).unwrap() == content());
        assert_eq!(sent.load(Ordering::Relaxed), SIZE, "it loaded something twice");
    }

    #[test]
    fn a_server_that_always_breaks_is_given_up() {
        let (address, connections) = serve(|mut question| {
            if question.range.0 == 0 {
                question.answer(&content());
            }
            false
        });
        assert!(matches!(load_all(&address), Err(Error::Network(_))));
        assert!(connections.load(Ordering::Relaxed) <= 1 + CONNECTIONS * (TRIES as usize + 1));
    }

    /// GitHub sends everyone on to an address that works for an hour.
    #[test]
    fn an_address_that_ran_out_is_asked_for_again() {
        let ways = Arc::new(AtomicUsize::new(0));
        let count = ways.clone();
        let (address, _) = serve(move |mut question| {
            match question.path {
                "/setup" => {
                    let way = count.fetch_add(1, Ordering::Relaxed);
                    question
                        .head("302 Found", &format!("Location: /way-{way}\r\nContent-Length: 0"));
                }
                "/way-0" if question.range.0 > 0 => {
                    question.head("403 Forbidden", "Content-Length: 0");
                }
                _ => question.answer(&content()),
            }
            true
        });
        assert!(load_all(&address).unwrap() == content());
        assert!(ways.load(Ordering::Relaxed) > 1);
    }

    #[test]
    fn a_file_with_another_size_is_refused() {
        let (address, _) = serve(|mut question| {
            question.answer(&[content(), vec![0]].concat());
            true
        });
        assert!(matches!(load_all(&address), Err(Error::Setup)));
    }

    #[test]
    fn a_server_without_parts_gives_the_whole_file() {
        let (address, connections) = serve(|mut question| {
            question.head("200 OK", &format!("Content-Length: {SIZE}"));
            let _ = question.stream.write_all(&content());
            true
        });
        assert!(load_all(&address).unwrap() == content());
        assert_eq!(connections.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn it_stops_when_nobody_wants_the_file_any_more() {
        let (address, _) = serve(|mut question| {
            question.answer(&content());
            true
        });
        let mut file = tempfile::tempfile().unwrap();
        let answer = load(&agent(), &address, SIZE as u64, &mut file, |loaded| loaded < PART);
        assert_eq!(answer.unwrap(), None);
    }
}
