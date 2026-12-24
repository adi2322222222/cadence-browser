//! A way for other programs of the same person to reach the open window.
//!
//! On Windows it is a named pipe that only this person's programs may open, and no page process
//! can. On Linux it is a socket. There is no port, so nobody on the network and no website gets
//! there.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io::{self, Read, Write};
use std::path::Path;

#[cfg(target_os = "linux")]
#[path = "door/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "door/windows.rs"]
mod system;

/// Lets one program in after the other, until this is dropped.
pub struct Door {
    place: String,
    door: system::Door,
}

/// The two directions of a connection. Each can be used on a thread of its own.
pub struct Connection {
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
}

impl Door {
    /// Opens a door at a place that nobody can guess. On Linux, that is in `folder`.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let number = || RandomState::new().hash_one(folder);
        let place = system::place(folder, &format!("{:016x}{:016x}", number(), number()))?;
        let door = system::Door::open(&place)?;
        Ok(Self { place, door })
    }

    /// What another program needs for [`knock`].
    pub fn place(&self) -> &str {
        &self.place
    }

    /// Waits for the next program.
    pub fn accept(&mut self) -> io::Result<Connection> {
        self.door.accept(&self.place)
    }
}

/// Connects to the program that has its door at `place`.
pub fn knock(place: &str) -> io::Result<Connection> {
    system::knock(place)
}
