/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 26: sends what a page uploads while it arrives from the page.
//!
//! Servo collected all of it first. The page heard nothing until the server had answered, and a large
//! file was in memory three times. Here the page process hands over one part after the other, and only
//! when the connection wants the next one. So it knows how much is on its way.

use std::pin::Pin;
use std::task::{Context, Poll};

use hedgewren_gate::Sending;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use ipc_channel::ipc::{self, IpcSender};
use ipc_channel::router::ROUTER;
use net_traits::request::{BodyChunkRequest, BodyChunkResponse};
use parking_lot::Mutex;
use servo_base::id::WebViewId;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// What a page sends, if its length is known.
pub struct Upload {
    /// One of its own: if the request is sent on elsewhere, the next one gets another sender, and this
    /// one must not take parts away from it.
    page: Mutex<IpcSender<BodyChunkRequest>>,
    parts: UnboundedReceiver<Bytes>,
    /// The first part, which is there before the request starts. So a short form goes out together with
    /// the request. Some servers answer and hang up without a look at the form, and if it came later, it
    /// would find nobody there, and the answer would be lost.
    first: Option<Bytes>,
    /// How much the server still expects. The page process says how long everything is, but nobody
    /// believes it: what is too much would look like the next request to the server.
    left: u64,
    /// Hedgewren patch 29: the tab doesn't fall asleep before everything is sent.
    _sending: Sending,
}

impl Upload {
    /// Waits for the first part. Returns nothing if the page is gone.
    pub async fn start(
        page: &Mutex<Option<IpcSender<BodyChunkRequest>>>,
        length: u64,
        tab: Option<WebViewId>,
    ) -> Option<Self> {
        let page = Mutex::new(page.lock().clone()?);
        let (to_us, from_page) = ipc::channel().ok()?;
        let (sender, parts) = unbounded_channel();
        // Without a sender, `parts` ends. If that is too early, the connection fails.
        let mut sender = Some(sender);
        ROUTER.add_typed_route(
            from_page,
            Box::new(move |message| match message {
                Ok(BodyChunkResponse::Chunk(part)) => {
                    if let Some(sender) = &sender {
                        // The page process can still change its own memory, so this is a copy.
                        let _ = sender.send(Bytes::copy_from_slice(&part));
                    }
                },
                Ok(BodyChunkResponse::Done | BodyChunkResponse::Error) | Err(_) => sender = None,
            }),
        );
        let mut upload = Self { page, parts, first: None, left: length, _sending: Sending::new(tab) };
        let is_there = upload.ask(BodyChunkRequest::Connect(to_us)) && upload.ask(BodyChunkRequest::Chunk);
        if !is_there {
            return None;
        }
        upload.first = Some(upload.parts.recv().await?);
        Some(upload)
    }

    fn ask(&self, what: BodyChunkRequest) -> bool {
        self.page.lock().send(what).is_ok()
    }
}

impl Body for Upload {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        if self.left == 0 {
            return Poll::Ready(None);
        }
        let part = match self.first.take() {
            Some(first) => Some(first),
            None => std::task::ready!(self.parts.poll_recv(cx)),
        };
        let Some(mut part) = part else {
            return Poll::Ready(None);
        };
        part.truncate(usize::try_from(self.left).unwrap_or(usize::MAX));
        self.left -= part.len() as u64;
        // This also tells the page that the connection took the part. After the last one, the page
        // hears it too, and says that it is done.
        self.ask(BodyChunkRequest::Chunk);
        Poll::Ready(Some(Ok(Frame::data(part))))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}
