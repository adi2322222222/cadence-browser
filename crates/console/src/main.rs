//! Hedgewren for the terminals of Windows, where the setup program installs it as `hedgewren.com`.
//!
//! `hedgewren.exe` is a program with windows. Windows gives such a program no console, and a terminal
//! doesn't wait for it. This one has a console. It starts the other one, passes on what that says, and
//! ends like it. A terminal finds it first if someone types `hedgewren`, because Windows looks for
//! `.com` before `.exe`.

use std::env;
use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::thread;

/// Tells the other program that someone can see what it writes. See `command.rs` there.
const TERMINAL: &str = "HEDGEWREN_TERMINAL";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("hedgewren: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<ExitCode> {
    let name = if cfg!(windows) { "hedgewren.exe" } else { "hedgewren" };
    let mut program = Command::new(env::current_exe()?.with_file_name(name));
    program.args(env::args_os().skip(1));
    let says = env::args().nth(1).is_some_and(|first| first == "do" || first.starts_with("--"));
    if !says {
        // This opens a window, which stays when the terminal closes.
        let nothing = Stdio::null;
        program.stdin(nothing()).stdout(nothing()).stderr(nothing()).spawn()?;
        return Ok(ExitCode::SUCCESS);
    }
    if io::stderr().is_terminal() {
        program.env(TERMINAL, "1");
    }
    let mut program = program.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (output, errors) = (program.stdout.take(), program.stderr.take());
    let errors = thread::spawn(move || pass_on(errors, io::stderr()));
    pass_on(output, io::stdout());
    let _ = errors.join();
    let code = program.wait()?.code().and_then(|code| u8::try_from(code).ok());
    Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
}

/// Writes at once what the other program says, until it closes the line or nobody listens any more.
fn pass_on(from: Option<impl Read>, mut to: impl Write) {
    let Some(mut from) = from else { return };
    let mut bytes = [0; 8192];
    while let Ok(count @ 1..) = from.read(&mut bytes) {
        if to.write_all(&bytes[..count]).and_then(|()| to.flush()).is_err() {
            return;
        }
    }
}
