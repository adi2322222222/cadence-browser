//! A connection from the internet, as the process sees it: messages from the browser with its bytes.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use bytes::{Buf, Bytes};
use hyper::rt::{Read, ReadBufCursor, Write};
use ipc_channel::ipc::IpcSender;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::message::{FromDesk, Visitor};

pub struct Stream {
    visitor: Visitor,
    arrives: UnboundedReceiver<Vec<u8>>,
    /// What arrived and nobody read yet.
    left: Bytes,
    /// Whether the browser is to send more. It never does without that, so nobody can fill the memory.
    has_asked: bool,
    browser: IpcSender<FromDesk>,
}

impl Stream {
    pub fn new(
        visitor: Visitor,
        arrives: UnboundedReceiver<Vec<u8>>,
        browser: IpcSender<FromDesk>,
    ) -> Self {
        Self { visitor, arrives, left: Bytes::new(), has_asked: false, browser }
    }

    fn tell(&self, message: FromDesk) -> io::Result<()> {
        self.browser.send(message).map_err(io::Error::other)
    }
}

impl Read for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context,
        mut buffer: ReadBufCursor,
    ) -> Poll<io::Result<()>> {
        while self.left.is_empty() {
            if !self.has_asked {
                self.tell(FromDesk::More(self.visitor))?;
                self.has_asked = true;
            }
            let Some(bytes) = ready!(self.arrives.poll_recv(context)) else {
                // They hung up.
                return Poll::Ready(Ok(()));
            };
            self.left = bytes.into();
            self.has_asked = false;
        }
        let count = self.left.len().min(buffer.remaining());
        buffer.put_slice(&self.left[..count]);
        self.left.advance(count);
        Poll::Ready(Ok(()))
    }
}

impl Write for Stream {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.tell(FromDesk::Bytes(self.visitor, bytes.to_vec()))?;
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The whole process ends if there is no browser any more.
        let _ = self.tell(FromDesk::Close(self.visitor));
    }
}
