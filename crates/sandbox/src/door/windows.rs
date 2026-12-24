use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Error, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;
use std::{mem, thread};

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, WriteFile,
};
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::CreateEventW;

use super::Connection;

/// Who may open the pipe: only the account that it belongs to. Without this, everyone on this
/// computer could read from it.
const ONLY_THE_OWNER: &str = "D:P(A;;FA;;;OW)";
/// How many bytes can be on their way.
const ROOM: u32 = 64 * 1024;
/// How often to try again while the door lets someone else in, and how long to wait in between.
const TRIES: u32 = 100;
const PAUSE: Duration = Duration::from_millis(20);

/// Always has one end of the pipe ready for the next program, or that would find no door.
pub struct Door(Pipe);

pub fn place(_: &Path, number: &str) -> io::Result<String> {
    Ok(format!(r"\\.\pipe\hedgewren-{number}"))
}

impl Door {
    pub fn open(place: &str) -> io::Result<Self> {
        Pipe::new(place).map(Self)
    }

    pub fn accept(&mut self, place: &str) -> io::Result<Connection> {
        loop {
            let result = self.0.wait_for_someone();
            let pipe = mem::replace(&mut self.0, Pipe::new(place)?);
            match result {
                Ok(()) => return Ok(pipe.connection()),
                // Whoever it was is gone again.
                Err(error) if is(&error, ERROR_NO_DATA) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub fn knock(place: &str) -> io::Result<Connection> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).custom_flags(FILE_FLAG_OVERLAPPED);
    // Whoever is at the other end learns who we are, but can't act in our name.
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    for _ in 0..TRIES {
        match options.open(place) {
            Err(error) if is(&error, ERROR_PIPE_BUSY) => thread::sleep(PAUSE),
            pipe => return Ok(Pipe(Arc::new(pipe?.into())).connection()),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn is(error: &Error, code: u32) -> bool {
    error.raw_os_error() == Some(code as i32)
}

/// One end of a pipe. One thread can read from it while another one writes, which Windows only
/// allows if nobody waits inside of `ReadFile` and `WriteFile`.
#[derive(Clone)]
struct Pipe(Arc<OwnedHandle>);

impl Pipe {
    fn new(place: &str) -> io::Result<Self> {
        let place: Vec<u16> = OsStr::new(place).encode_wide().chain([0]).collect();
        let owner = Descriptor::new(ONLY_THE_OWNER)?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: owner.0,
            bInheritHandle: 0,
        };
        // SAFETY: the name ends with a zero, and `security` is alive until the end.
        let pipe = unsafe {
            CreateNamedPipeW(
                place.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                ROOM,
                ROOM,
                0,
                &security,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        // SAFETY: Windows just gave us this handle.
        Ok(Self(Arc::new(unsafe { OwnedHandle::from_raw_handle(pipe) })))
    }

    fn connection(self) -> Connection {
        Connection { input: Box::new(self.clone()), output: Box::new(self) }
    }

    fn wait_for_someone(&self) -> io::Result<()> {
        // SAFETY: `finish` keeps `work` alive for as long as Windows uses it.
        match self.finish(|pipe, work| unsafe { ConnectNamedPipe(pipe, work) }) {
            // They were here before we asked.
            Err(error) if is(&error, ERROR_PIPE_CONNECTED) => Ok(()),
            result => result.map(drop),
        }
    }

    /// Starts something and waits until it is done. Returns how many bytes that moved.
    fn finish(&self, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> io::Result<usize> {
        // SAFETY: all arguments may be null or zero, which asks for an unnamed event that we reset.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(Error::last_os_error());
        }
        // SAFETY: Windows just gave us this handle.
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        let mut work = OVERLAPPED { hEvent: event.as_raw_handle(), ..Default::default() };
        let pipe = self.0.as_raw_handle();
        if start(pipe, &mut work) == 0 {
            let error = Error::last_os_error();
            if !is(&error, ERROR_IO_PENDING) {
                return Err(error);
            }
        }
        let mut count = 0;
        // SAFETY: `work` belongs to this pipe. This returns only when Windows is done with it.
        if unsafe { GetOverlappedResult(pipe, &work, &mut count, 1) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(count as usize)
    }
}

impl Read for Pipe {
    fn read(&mut self, room: &mut [u8]) -> io::Result<usize> {
        let (place, size) = (room.as_mut_ptr(), room.len().min(ROOM as usize) as u32);
        // SAFETY: `place` has room for `size` bytes, and `finish` returns only when Windows is done.
        let result =
            self.finish(|pipe, work| unsafe { ReadFile(pipe, place, size, null_mut(), work) });
        match result {
            // The other end is gone.
            Err(error) if is(&error, ERROR_BROKEN_PIPE) || is(&error, ERROR_PIPE_NOT_CONNECTED) => {
                Ok(0)
            }
            result => result,
        }
    }
}

impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let (place, size) = (bytes.as_ptr(), bytes.len().min(ROOM as usize) as u32);
        // SAFETY: `size` bytes are at `place`, and `finish` returns only when Windows is done.
        self.finish(|pipe, work| unsafe { WriteFile(pipe, place, size, null_mut(), work) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Says who may use something.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(text: &str) -> io::Result<Self> {
        let text: Vec<u16> = OsStr::new(text).encode_wide().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: the text ends with a zero, and `descriptor` is a valid place for the result.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if ok == 0 { Err(Error::last_os_error()) } else { Ok(Self(descriptor)) }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows made this for us, and nothing else frees it.
        unsafe { LocalFree(self.0) };
    }
}
