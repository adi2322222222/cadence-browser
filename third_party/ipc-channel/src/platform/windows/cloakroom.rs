//! Hedgewren patch 6: how handles travel from one process to another.
//!
//! The published version lets every process open every other one with the right to copy its
//! handles. A hacked page could use that right to take over the browser. Here only the browser
//! copies handles, and it does so like a cloakroom:
//!
//! 1. The sender leaves its handles and gets a ticket for each.
//! 2. The message carries the tickets.
//! 3. The receiver trades them for handles that work in its own process.
//!
//! The browser runs the cloakroom. A page process talks to it through a desk: a pipe that it gets
//! when it starts. A ticket is a random number, so a page can't get at the handles of others.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{FromRawHandle, IntoRawHandle, OwnedHandle};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uuid::Uuid;
use windows::core::HRESULT;
use windows::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_CLOSE_SOURCE, DUPLICATE_HANDLE_OPTIONS, DUPLICATE_SAME_ACCESS,
    ERROR_INVALID_HANDLE, ERROR_NO_DATA, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Pipes::PeekNamedPipe;

use super::{
    dup_handle, make_pipe_id, make_pipe_name, open_pipe_receiver, open_pipe_sender, WinError,
    WinHandle, CURRENT_PROCESS_HANDLE,
};

pub(super) type Ticket = u128;

/// One thing in the cloakroom.
struct Coat {
    handle: WinHandle,
    /// The sending end of the pipe that carries the ticket. Once nobody can read that pipe any
    /// more, nobody will ever come for this handle.
    pipe: Arc<WinHandle>,
    since: Instant,
    /// Counts how many handles the same process has here.
    _of: Arc<()>,
}

type Coats = HashMap<Ticket, Coat>;

/// Everything that waits to be collected. Empty in a page process.
static COATS: Mutex<Option<Coats>> = Mutex::new(None);
static SOMETHING_WAITS: Condvar = Condvar::new();
static CLEANER: LazyLock<()> = LazyLock::new(|| {
    thread::Builder::new()
        .name("IpcCloakroom".to_owned())
        .spawn(clean)
        .expect("a thread for the cloakroom");
});

/// The page process's end of its desk. Not set in the browser.
static DESK: OnceLock<Mutex<Desk>> = OnceLock::new();

/// How long a handle waits before we check whether anybody still wants it.
const PATIENCE: Duration = Duration::from_secs(1);
/// The longest time between two checks. They get rarer while the same handles keep waiting.
const LONGEST_PAUSE: Duration = Duration::from_secs(32);
/// How many handles one request to the desk may be about.
const MOST_HANDLES: usize = 4096;
/// How many handles of one page process may wait at the same time. A hacked page could otherwise
/// leave more and more of them until the browser has no room for others.
const MOST_WAITING: usize = 4 * MOST_HANDLES;
/// Windows never gives out handles as large as this. Larger numbers have special meanings, such
/// as "the process that asks", which would be the browser.
const HANDLE_LIMIT: u64 = 1 << 28;

fn coats() -> MutexGuard<'static, Option<Coats>> {
    COATS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this is a page process, which has to ask the browser for every copy.
pub(super) fn is_page_process() -> bool {
    DESK.get().is_some()
}

/// Leaves handles for whoever reads the message that is about to go into `pipe`.
pub(super) fn leave(handles: Vec<WinHandle>, pipe: &WinHandle) -> Result<Vec<Ticket>, WinError> {
    if handles.is_empty() {
        return Ok(vec![]);
    }
    if let Some(desk) = DESK.get() {
        let mut desk = desk.lock().unwrap_or_else(PoisonError::into_inner);
        return desk.leave(handles, pipe).map_err(to_win_error);
    }
    Ok(keep(handles, dup_handle(pipe)?, &Arc::default()))
}

/// Trades tickets for handles that work in this process.
pub(super) fn collect(tickets: &[Ticket]) -> Result<Vec<WinHandle>, WinError> {
    if tickets.is_empty() {
        return Ok(vec![]);
    }
    if let Some(desk) = DESK.get() {
        let mut desk = desk.lock().unwrap_or_else(PoisonError::into_inner);
        return desk.collect(tickets).map_err(to_win_error);
    }
    take(tickets).ok_or_else(|| ERROR_INVALID_HANDLE.into())
}

fn to_win_error(error: io::Error) -> WinError {
    let code = error.raw_os_error().map_or(ERROR_NO_DATA.0, |code| code as u32);
    WinError::from_hresult(HRESULT::from_win32(code))
}

fn keep(handles: Vec<WinHandle>, pipe: WinHandle, of: &Arc<()>) -> Vec<Ticket> {
    LazyLock::force(&CLEANER);
    let pipe = Arc::new(pipe);
    let since = Instant::now();
    let mut coats = coats();
    let room = coats.get_or_insert_default();
    let tickets = handles
        .into_iter()
        .map(|handle| {
            let ticket = Uuid::new_v4().as_u128();
            room.insert(
                ticket,
                Coat {
                    handle,
                    pipe: pipe.clone(),
                    since,
                    _of: of.clone(),
                },
            );
            ticket
        })
        .collect();
    SOMETHING_WAITS.notify_one();
    tickets
}

/// Takes all of them or, if one is missing, none.
fn take(tickets: &[Ticket]) -> Option<Vec<WinHandle>> {
    let mut coats = coats();
    let room = coats.as_mut()?;
    let taken: Vec<_> = tickets
        .iter()
        .filter_map(|ticket| room.remove(ticket))
        .collect();
    // Closing the pipes can take a moment, so let others in first.
    drop(coats);
    (taken.len() == tickets.len()).then(|| taken.into_iter().map(|coat| coat.handle).collect())
}

/// Closes handles that nobody can collect any more. Otherwise whoever waits for the other end of
/// such a pipe would wait forever.
fn clean() {
    let mut pause = PATIENCE;
    loop {
        let mut coats = coats();
        while coats.as_ref().is_none_or(HashMap::is_empty) {
            pause = PATIENCE;
            coats = SOMETHING_WAITS
                .wait(coats)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(coats);
        thread::sleep(pause);
        pause = LONGEST_PAUSE.min(pause * 2);

        let old: Vec<_> = self::coats()
            .iter()
            .flatten()
            .filter(|(_, coat)| coat.since.elapsed() >= PATIENCE)
            .map(|(ticket, coat)| (*ticket, coat.pipe.clone()))
            .collect();
        let unwanted: Vec<_> = old
            .into_iter()
            .filter(|(_, pipe)| !someone_can_read(pipe))
            .collect();
        for (ticket, _) in unwanted {
            pause = PATIENCE;
            // Closing a handle can wake others who then need the room, so unlock it first.
            let coat = self::coats().as_mut().and_then(|room| room.remove(&ticket));
            drop(coat);
        }
    }
}

/// Whether the receiving end of `pipe` is still open somewhere.
pub(super) fn someone_can_read(pipe: &WinHandle) -> bool {
    // SAFETY: `pipe` is a valid handle, and leaving out every buffer is allowed.
    unsafe { PeekNamedPipe(pipe.as_raw(), None, 0, None, None, None).is_ok() }
}

/// What a page process can ask for at its desk.
const LEAVE: u8 = 0;
const COLLECT: u8 = 1;

/// The page process's end of its desk. Every question gets one answer, in order.
///
/// - Leave: `0`, the number of handles, the pipe that will carry the tickets, the handles.
///   The answer is `1` and the tickets.
/// - Collect: `1`, the number of tickets, the tickets. The answer is `1` and the handles.
///
/// If the browser refuses, the answer is `0` and nothing else.
struct Desk(File);

impl Desk {
    fn leave(&mut self, handles: Vec<WinHandle>, pipe: &WinHandle) -> io::Result<Vec<Ticket>> {
        let mut question = question(LEAVE, handles.len());
        question.extend((pipe.as_raw().0 as u64).to_le_bytes());
        for mut handle in handles {
            // From here on the handle belongs to the browser, which moves it out of this process.
            question.extend((handle.take_raw().0 as u64).to_le_bytes());
        }
        let count = (question.len() - 5) / 8 - 1;
        let answer = self.ask::<16>(&question, count)?;
        Ok(answer.into_iter().map(u128::from_le_bytes).collect())
    }

    fn collect(&mut self, tickets: &[Ticket]) -> io::Result<Vec<WinHandle>> {
        let mut question = question(COLLECT, tickets.len());
        question.extend(tickets.iter().flat_map(|ticket| ticket.to_le_bytes()));
        let answer = self.ask::<8>(&question, tickets.len())?;
        Ok(answer
            .into_iter()
            .map(|handle| WinHandle::new(HANDLE(u64::from_le_bytes(handle) as _)))
            .collect())
    }

    /// Returns `count` numbers of `N` bytes.
    fn ask<const N: usize>(&mut self, question: &[u8], count: usize) -> io::Result<Vec<[u8; N]>> {
        self.0.write_all(question)?;
        let mut agreed = [0];
        self.0.read_exact(&mut agreed)?;
        if agreed != [1] {
            return Err(io::Error::from_raw_os_error(ERROR_INVALID_HANDLE.0 as i32));
        }
        read_numbers(&mut self.0, count)
    }
}

fn question(kind: u8, count: usize) -> Vec<u8> {
    let mut question = vec![kind];
    question.extend((count as u32).to_le_bytes());
    question
}

fn read_numbers<const N: usize>(from: &mut File, count: usize) -> io::Result<Vec<[u8; N]>> {
    let mut numbers = vec![[0; N]; count];
    from.read_exact(numbers.as_flattened_mut())?;
    Ok(numbers)
}

/// The browser's end of a desk.
pub struct Counter {
    desk: File,
    /// Every handle that this page process has in the cloakroom holds a copy.
    waiting: Arc<()>,
}

/// Opens a desk for a page process that is about to start. The first part belongs in that
/// process, which has to pass it to [`use_desk`].
pub fn open_desk() -> io::Result<(OwnedHandle, Counter)> {
    let name = make_pipe_name(&make_pipe_id());
    // Questions and answers take turns, so there is no need for overlapped reading and writing.
    let ours = open_pipe_receiver(&name, FILE_FLAGS_AND_ATTRIBUTES(0))?;
    let theirs = open_pipe_sender(&name, FILE_ATTRIBUTE_NORMAL)?;
    let desk = File::from(OwnedHandle::from(ours));
    let waiting = Arc::default();
    Ok((theirs.into(), Counter { desk, waiting }))
}

/// Makes this a page process: from now on it asks the browser for every copy of a handle.
///
/// # Panics
///
/// If the process already has a desk.
pub fn use_desk(desk: OwnedHandle) {
    let desk = Mutex::new(Desk(File::from(desk)));
    assert!(DESK.set(desk).is_ok(), "this process already has a desk");
}

impl Counter {
    /// Answers the questions of `page` in a thread of its own until that process ends.
    ///
    /// `page` needs the right to copy handles. `token` is the one for connecting to a one-shot
    /// server. If the process ends without using it, the server hears that nobody will come.
    pub fn serve(mut self, page: OwnedHandle, token: &str) -> io::Result<()> {
        let token = Uuid::parse_str(token).map_err(io::Error::other)?;
        let page = WinHandle::from(page);
        thread::Builder::new()
            .name("IpcDesk".to_owned())
            .spawn(move || {
                // This ends with an error once the page process is gone.
                while self.answer(&page).is_ok() {}
                drop(take(&[token.as_u128()]));
            })?;
        Ok(())
    }

    /// The page can be hostile, so nothing in a question can be trusted.
    fn answer(&mut self, page: &WinHandle) -> io::Result<()> {
        let mut start = [0; 5];
        self.desk.read_exact(&mut start)?;
        let count = u32::from_le_bytes([start[1], start[2], start[3], start[4]]) as usize;
        if count > MOST_HANDLES {
            return Err(io::Error::other("too many handles at once"));
        }
        let numbers = match start[0] {
            LEAVE => {
                let numbers = read_numbers::<8>(&mut self.desk, count + 1)?;
                let mut numbers = numbers.into_iter().map(u64::from_le_bytes);
                let pipe = numbers.next().and_then(|pipe| copy_from(page, pipe));
                // Moves all of them, even if one doesn't work, so that none stays behind.
                let moved: Vec<_> = numbers.map(|handle| move_from(page, handle)).collect();
                let moved: Option<Vec<_>> = moved.into_iter().collect();
                let has_room = Arc::strong_count(&self.waiting) + count <= MOST_WAITING;
                pipe.zip(moved).filter(|_| has_room).map(|(pipe, handles)| {
                    let tickets = keep(handles, pipe, &self.waiting).into_iter();
                    tickets.flat_map(u128::to_le_bytes).collect::<Vec<u8>>()
                })
            },
            COLLECT => {
                let tickets = read_numbers::<16>(&mut self.desk, count)?;
                let tickets: Vec<_> = tickets.into_iter().map(u128::from_le_bytes).collect();
                take(&tickets).and_then(|handles| {
                    let handles: Vec<_> = handles
                        .into_iter()
                        .map(|handle| move_to(page, handle))
                        .collect::<Option<_>>()?;
                    Some(handles.into_iter().flat_map(u64::to_le_bytes).collect())
                })
            },
            _ => return Err(io::Error::other("an unknown question")),
        };
        let mut answer = vec![numbers.is_some() as u8];
        answer.extend(numbers.unwrap_or_default());
        self.desk.write_all(&answer)
    }
}

fn copy_from(page: &WinHandle, handle: u64) -> Option<WinHandle> {
    copy(page, handle, &CURRENT_PROCESS_HANDLE, DUPLICATE_SAME_ACCESS)
}

fn move_from(page: &WinHandle, handle: u64) -> Option<WinHandle> {
    let options = DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE;
    copy(page, handle, &CURRENT_PROCESS_HANDLE, options)
}

/// Returns the number that the handle has in the page process.
fn move_to(page: &WinHandle, mut handle: WinHandle) -> Option<u64> {
    let handle = handle.take_raw().0 as u64;
    let options = DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE;
    let mut there = copy(&CURRENT_PROCESS_HANDLE, handle, page, options)?;
    Some(there.take_raw().0 as u64)
}

fn copy(
    from: &WinHandle,
    handle: u64,
    to: &WinHandle,
    options: DUPLICATE_HANDLE_OPTIONS,
) -> Option<WinHandle> {
    if handle == 0 || handle >= HANDLE_LIMIT || handle % 4 != 0 {
        return None;
    }
    let mut copy = INVALID_HANDLE_VALUE;
    // SAFETY: both processes are valid handles, and the check above leaves out the numbers that
    // don't stand for a handle of `from`.
    let result = unsafe {
        DuplicateHandle(
            from.as_raw(),
            HANDLE(handle as _),
            to.as_raw(),
            &mut copy,
            0,
            false,
            options,
        )
    };
    result.ok().map(|()| WinHandle::new(copy))
}

impl From<WinHandle> for OwnedHandle {
    fn from(mut handle: WinHandle) -> Self {
        // SAFETY: `take_raw` gives up the only owner of this handle.
        unsafe { Self::from_raw_handle(handle.take_raw().0) }
    }
}

impl From<OwnedHandle> for WinHandle {
    fn from(handle: OwnedHandle) -> Self {
        Self::new(HANDLE(handle.into_raw_handle()))
    }
}
