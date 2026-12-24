use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use super::Connection;

pub struct Door(UnixListener);

pub fn place(folder: &Path, number: &str) -> io::Result<String> {
    let place = folder.join(number).into_os_string().into_string();
    place.map_err(|_| io::ErrorKind::InvalidFilename.into())
}

impl Door {
    pub fn open(place: &str) -> io::Result<Self> {
        let door = UnixListener::bind(place)?;
        fs::set_permissions(place, Permissions::from_mode(0o600))?;
        Ok(Self(door))
    }

    pub fn accept(&mut self, _: &str) -> io::Result<Connection> {
        connection(self.0.accept()?.0)
    }
}

pub fn knock(place: &str) -> io::Result<Connection> {
    connection(UnixStream::connect(place)?)
}

fn connection(stream: UnixStream) -> io::Result<Connection> {
    Ok(Connection { input: Box::new(stream.try_clone()?), output: Box::new(stream) })
}
