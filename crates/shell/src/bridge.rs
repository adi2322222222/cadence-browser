//! What an AI program starts to use the browser: `hedgewren --agent`.
//!
//! It opens no pages. It only passes on what the program says to the window that the person has
//! open, and the answers back. If there is no window, it opens one. See `guest.rs` for the other
//! end.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use hedgewren_agent::{Answer, Call, Incoming};
use hedgewren_sandbox::{Connection, knock};
use serde_json::{Value, json};

use crate::{mode, programs};

/// The file in which a window says where its door is.
pub const DOOR: &str = "door";
/// How long a window may take to open.
const OPENING: Duration = Duration::from_secs(20);
const PAUSE: Duration = Duration::from_millis(100);
/// Someone who closes the window this soon after a call probably wants the agent to stop.
const RECENT: Duration = Duration::from_secs(120);

/// Works for the AI program until that closes the line.
pub fn run() -> ExitCode {
    // The AI program starts this again after an update, so this is a good moment.
    let guides = thread::spawn(programs::renew_guides);
    pass_on_all();
    // Otherwise, half a guide could stay.
    let _ = guides.join();
    ExitCode::SUCCESS
}

fn pass_on_all() {
    let mut bridge = Bridge {
        waiting: Arc::default(),
        program: "An AI program".to_owned(),
        window: None,
        used: None,
    };
    let mut input = io::stdin().lock();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if !matches!(input.read_until(b'\n', &mut bytes), Ok(1..)) {
            return;
        }
        let line = String::from_utf8_lossy(&bytes);
        let line = line.trim();
        if let Some(program) = hedgewren_agent::program(line) {
            bridge.program = program;
        }
        let is_heard = match hedgewren_agent::read(line) {
            Incoming::Reply(reply) => say(&reply),
            Incoming::Call(call) => bridge.pass_on(call, line),
            Incoming::Cancelled(id) => {
                lock(&bridge.waiting).remove(&id.to_string());
                bridge.tell(line);
                true
            }
            Incoming::Nothing => true,
        };
        if !is_heard {
            return;
        }
    }
}

/// Answers the AI program. Returns whether it still listens.
fn say(line: &str) -> bool {
    let mut output = io::stdout().lock();
    output.write_all(format!("{line}\n").as_bytes()).and_then(|()| output.flush()).is_ok()
}

fn refuse(call: &Call, why: &str) -> bool {
    let answer = Answer { text: why.to_owned(), failed: true, ..Answer::default() };
    say(&hedgewren_agent::answer(call, answer))
}

/// The calls that the program waits for, by their number.
type Waiting = Arc<Mutex<HashMap<String, Call>>>;

fn lock(waiting: &Waiting) -> MutexGuard<'_, HashMap<String, Call>> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Bridge {
    waiting: Waiting,
    /// What the AI program calls itself.
    program: String,
    /// The line to the window, and whether the window has closed it.
    window: Option<(Box<dyn Write + Send>, Arc<AtomicBool>)>,
    /// When the program last wanted something from this window.
    used: Option<Instant>,
}

impl Bridge {
    fn pass_on(&mut self, call: Call, line: &str) -> bool {
        let id = call.id.to_string();
        let before = self.used.replace(Instant::now());
        lock(&self.waiting).insert(id.clone(), call);
        if self.tell(line) {
            return true;
        }
        // The window is gone, or there was none.
        let was_open = self.window.take().is_some();
        let is_recent = before.is_some_and(|before| before.elapsed() < RECENT);
        let result = if was_open && is_recent {
            Err(CLOSED)
        } else {
            self.connect().map_err(|error| {
                eprintln!("hedgewren: there is no window: {error}");
                NO_WINDOW
            })
        };
        match result {
            Ok(()) if self.tell(line) => true,
            result => {
                let call = lock(&self.waiting).remove(&id);
                call.is_none_or(|call| refuse(&call, result.err().unwrap_or(CLOSED)))
            }
        }
    }

    /// Passes a line to the window. Returns whether there is one.
    fn tell(&mut self, line: &str) -> bool {
        let text = format!("{line}\n");
        self.window.as_mut().is_some_and(|(window, is_closed)| {
            window.write_all(text.as_bytes()).is_ok() && !is_closed.load(Ordering::SeqCst)
        })
    }

    fn connect(&mut self) -> io::Result<()> {
        let Connection { input, output } = find_window()?;
        let is_closed = Arc::new(AtomicBool::new(false));
        self.window = Some((output, is_closed.clone()));
        let hello = json!({ "program": self.program, "version": env!("CARGO_PKG_VERSION") });
        self.tell(&hello.to_string());
        let waiting = self.waiting.clone();
        thread::spawn(move || {
            listen(BufReader::new(input), &waiting);
            // Whoever adds a call after this finds out by themselves.
            is_closed.store(true, Ordering::SeqCst);
            let left: Vec<_> = lock(&waiting).drain().map(|(_, call)| call).collect();
            for call in left {
                refuse(&call, CLOSED);
            }
        });
        Ok(())
    }
}

/// Passes the answers of the window on until it closes.
fn listen(input: impl BufRead, waiting: &Waiting) {
    for line in input.lines().map_while(Result::ok) {
        let answer: Value = serde_json::from_str(&line).unwrap_or_default();
        // The program may not wait for it any more.
        let is_wanted = match hedgewren_agent::token(&answer) {
            Some(token) => lock(waiting).values().any(|call| call.progress.as_ref() == Some(token)),
            None => lock(waiting).remove(&answer["id"].to_string()).is_some(),
        };
        if is_wanted {
            say(&line);
        }
    }
}

/// Goes to the window of the person, and opens one if there is none.
pub fn find_window() -> io::Result<Connection> {
    let folder = mode::folder();
    if let Ok(connection) = knock_at(&folder) {
        return Ok(connection);
    }
    open_window()?;
    let start = Instant::now();
    loop {
        thread::sleep(PAUSE);
        match knock_at(&folder) {
            Err(error) if start.elapsed() > OPENING => return Err(error),
            Err(_) => {}
            connection => return connection,
        }
    }
}

fn knock_at(folder: &Path) -> io::Result<Connection> {
    knock(&fs::read_to_string(folder.join(DOOR))?)
}

/// Starts the browser as if the person had opened it.
///
/// On Windows, Explorer does it. Some AI programs come as a package, and everything they start gets
/// a copy of the person's files in place of the real ones. It would also end together with them.
fn open_window() -> io::Result<()> {
    let program = env::current_exe()?;
    let mut command = if cfg!(windows) && !mode::is_test() {
        let mut explorer = Command::new("explorer.exe");
        explorer.arg(program);
        explorer
    } else {
        Command::new(program)
    };
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

const CLOSED: &str = "The person closed the browser. Tell them how far you got, and don't go on \
                      unless they ask you to. Then open_page opens it again.";
pub const NO_WINDOW: &str =
    "The browser didn't open. Ask the person to open Hedgewren, and try again.";
