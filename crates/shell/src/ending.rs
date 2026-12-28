//! What the program does last: if a new version waits, it puts that in place, and opens it if the
//! person pressed "Update".
//!
//! A computer that is turned off with an open window skips this. So the next start does it too, before
//! it opens a window.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, PoisonError};

use hedgewren_updater::Version;

use crate::updates::{self, VERSION};

/// Whoever ends the program first does it, and the other one waits for that.
static END: Mutex<End> = Mutex::new(End { mark: None, starts_again: false });

struct End {
    /// As long as this is here, other programs know that a window is open.
    mark: Option<mark::Mark>,
    starts_again: bool,
}

/// Lets everyone know that this program has a window.
pub fn mark_window() {
    if let Ok(mark) = mark::Mark::new() {
        END.lock().unwrap_or_else(PoisonError::into_inner).mark = Some(mark);
    }
}

/// Opens the browser again once this one has ended.
pub fn start_again() {
    END.lock().unwrap_or_else(PoisonError::into_inner).starts_again = true;
}

/// Ends with this. The window is closed, and nothing is left to be saved.
pub fn finish() {
    let mut end = END.lock().unwrap_or_else(PoisonError::into_inner);
    end.mark = None;
    put_in();
    // Also if the new version didn't go in, or the person would have no window at all.
    if std::mem::take(&mut end.starts_again)
        && let Err(error) = program().and_then(|program| Command::new(program).spawn())
    {
        eprintln!("hedgewren: can't open the browser again: {error}");
    }
}

/// Puts in a version that has waited since the last time, and opens that one with `args` instead.
/// Returns whether it did.
pub fn give_way(args: &[String]) -> bool {
    put_in() && program().and_then(|program| Command::new(program).args(args).spawn()).is_ok()
}

/// Puts in the version that waits, unless another window is open.
fn put_in() -> bool {
    let Some(place) = updates::place().filter(|_| updates::is_installed()) else { return false };
    let Some(next) = place.next() else { return false };
    // Somebody can have installed one by hand in the meantime.
    if VERSION.parse().is_ok_and(|this: Version| next <= this) {
        let _ = place.forget_next();
        return false;
    }
    // Two versions at once could write the same files in two ways.
    let Ok(_alone) = mark::alone() else { return false };
    match place.put_in() {
        Ok(()) => true,
        Err(error) => {
            eprintln!("hedgewren: can't put in the new version: {error}");
            false
        }
    }
}

/// Where the program was at its start, which is where the new version is now.
fn program() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// The setup program finds out through the same file whether a window is open: it can't write to it as
/// long as a [`Mark`](mark::Mark) lives. Windows ends it together with the program.
#[cfg(windows)]
mod mark {
    use std::fs::{self, File};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    use hedgewren_core::NAME;

    const FILE_SHARE_READ: u32 = 1;

    pub struct Mark(#[expect(dead_code, reason = "it only has to be open")] File);

    impl Mark {
        pub fn new() -> io::Result<Self> {
            let path = path()?;
            if !path.exists() {
                File::create(&path)?;
            }
            File::options().read(true).share_mode(FILE_SHARE_READ).open(path).map(Self)
        }
    }

    /// Fails if a window is open.
    pub fn alone() -> io::Result<File> {
        File::options().write(true).create(true).truncate(false).share_mode(0).open(path()?)
    }

    fn path() -> io::Result<PathBuf> {
        let folder = dirs::data_local_dir().unwrap_or_default().join(NAME);
        fs::create_dir_all(&folder)?;
        Ok(folder.join("window"))
    }
}

/// Linux is there for development, and nobody installs Hedgewren there.
#[cfg(not(windows))]
mod mark {
    use std::io;

    pub struct Mark;

    impl Mark {
        pub fn new() -> io::Result<Self> {
            Ok(Self)
        }
    }

    pub fn alone() -> io::Result<()> {
        Ok(())
    }
}
