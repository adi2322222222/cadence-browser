/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Hedgewren patch 36

use std::cell::Cell;
use std::sync::Arc;

use dom_struct::dom_struct;
use hedgewren_media::{self as media, Micros, Source};
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::reflect_dom_object_with_proto;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{
    EndOfStreamError, MediaSourceMethods, ReadyState,
};
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::html::htmlmediaelement::HTMLMediaElement;
use crate::dom::sourcebuffer::SourceBuffer;
use crate::dom::sourcebufferlist::SourceBufferList;
use crate::dom::window::Window;

/// As many as Chrome has.
const MOST_BUFFERS: usize = 16;

pub(crate) fn micros(seconds: f64) -> Micros {
    // The conversion keeps to the limits of the type, and nothing here is not a number.
    (seconds * media::SECOND as f64).round() as Micros
}

/// <https://w3c.github.io/media-source/#mediasource>
#[dom_struct]
pub(crate) struct MediaSource {
    eventtarget: EventTarget,
    /// What the player reads. It gets a new one each time it leaves an element.
    #[no_trace]
    #[ignore_malloc_size_of = "Arc"]
    source: DomRefCell<Arc<Source>>,
    ready_state: Cell<ReadyState>,
    duration: Cell<f64>,
    source_buffers: Dom<SourceBufferList>,
    active_source_buffers: Dom<SourceBufferList>,
    live_seekable_range: Cell<Option<(f64, f64)>>,
    element: MutNullableDom<HTMLMediaElement>,
}

impl MediaSource {
    fn new_inherited(
        source_buffers: &SourceBufferList,
        active_source_buffers: &SourceBufferList,
    ) -> Self {
        Self {
            eventtarget: EventTarget::new_inherited(),
            source: Default::default(),
            ready_state: Cell::new(ReadyState::Closed),
            duration: Cell::new(f64::NAN),
            source_buffers: Dom::from_ref(source_buffers),
            active_source_buffers: Dom::from_ref(active_source_buffers),
            live_seekable_range: Default::default(),
            element: Default::default(),
        }
    }

    pub(crate) fn source(&self) -> Arc<Source> {
        self.source.borrow().clone()
    }

    pub(crate) fn element(&self) -> Option<DomRoot<HTMLMediaElement>> {
        self.element.get()
    }

    fn is_open(&self) -> bool {
        self.ready_state.get() == ReadyState::Open
    }

    fn queue(&self, event: &str) {
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue_simple_event(self.upcast(), Atom::from(event));
    }

    /// <https://w3c.github.io/media-source/#mediasource-attach>
    pub(crate) fn attach(&self, element: &HTMLMediaElement) -> bool {
        if self.ready_state.get() != ReadyState::Closed {
            return false;
        }
        self.element.set(Some(element));
        self.ready_state.set(ReadyState::Open);
        self.queue("sourceopen");
        true
    }

    /// <https://w3c.github.io/media-source/#mediasource-detach>
    pub(crate) fn detach(&self) {
        self.element.set(None);
        self.ready_state.set(ReadyState::Closed);
        self.duration.set(f64::NAN);
        self.live_seekable_range.set(None);
        std::mem::take(&mut *self.source.borrow_mut()).close();
        for buffer in self.source_buffers.all() {
            buffer.remove_from_parent();
        }
        self.active_source_buffers.clear();
        self.source_buffers.clear();
        self.queue("sourceclose");
    }

    /// A website changes something after it said that this is all.
    pub(crate) fn reopen(&self) {
        if self.ready_state.get() == ReadyState::Ended {
            self.ready_state.set(ReadyState::Open);
            self.source().set_ended(false);
            self.queue("sourceopen");
        }
    }

    /// <https://w3c.github.io/media-source/#sourcebuffer-init-segment-received>
    pub(crate) fn has_first_head(&self, buffer: &SourceBuffer, length: Option<Micros>) {
        if self.duration.get().is_nan() {
            self.change_duration(length.map_or(f64::INFINITY, media::seconds));
        }
        self.active_source_buffers.add(buffer);
    }

    /// The last step of <https://w3c.github.io/media-source/#sourcebuffer-coded-frame-processing>.
    pub(crate) fn may_be_longer(&self) {
        if self.duration.get() < media::seconds(self.source().end()) {
            self.change_duration(self.duration.get());
        }
    }

    /// <https://w3c.github.io/media-source/#duration-change-algorithm>
    fn change_duration(&self, duration: f64) {
        // The film can't be shorter than what is there of it.
        let end = media::seconds(self.source().end());
        let duration = if duration < end { end } else { duration };
        if duration == self.duration.get() {
            return;
        }
        self.duration.set(duration);
        if let Some(element) = self.element.get() {
            element.media_source_duration_changed(duration);
        }
    }

    /// <https://w3c.github.io/media-source/#end-of-stream-algorithm>
    pub(crate) fn end_of_stream(&self, cx: &mut JSContext, error: Option<EndOfStreamError>) {
        self.ready_state.set(ReadyState::Ended);
        self.queue("sourceended");
        match error {
            None => {
                let source = self.source();
                let end = media::seconds(source.end());
                if !self.duration.get().is_nan() && self.duration.get() != end {
                    self.duration.set(end);
                    if let Some(element) = self.element.get() {
                        element.media_source_duration_changed(end);
                    }
                }
                source.set_ended(true);
            },
            Some(error) => {
                if let Some(element) = self.element.get() {
                    element.media_source_failed(cx, error == EndOfStreamError::Network);
                }
            },
        }
    }

    /// The part of "HTMLMediaElement Extensions" about `seekable`.
    /// <https://w3c.github.io/media-source/#htmlmediaelement-extensions>
    pub(crate) fn seekable(&self) -> Option<(f64, f64)> {
        let duration = self.duration.get();
        if duration.is_nan() {
            return None;
        }
        if duration.is_finite() {
            return Some((0., duration));
        }
        let end = self
            .source()
            .buffered()
            .last()
            .map(|range| media::seconds(range.end));
        match (self.live_seekable_range.get(), end) {
            (Some((from, to)), Some(end)) => Some((from, to.max(end))),
            (Some(range), None) => Some(range),
            (None, Some(end)) => Some((0., end)),
            (None, None) => None,
        }
    }
}

impl MediaSourceMethods<crate::DomTypeHolder> for MediaSource {
    /// <https://w3c.github.io/media-source/#dom-mediasource-constructor>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<MediaSource> {
        let source_buffers = SourceBufferList::new(cx, window);
        let active_source_buffers = SourceBufferList::new(cx, window);
        reflect_dom_object_with_proto(
            cx,
            Box::new(MediaSource::new_inherited(
                &source_buffers,
                &active_source_buffers,
            )),
            window,
            proto,
        )
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-sourcebuffers>
    fn SourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.source_buffers)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-activesourcebuffers>
    fn ActiveSourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.active_source_buffers)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-readystate>
    fn ReadyState(&self) -> ReadyState {
        self.ready_state.get()
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-duration>
    fn Duration(&self) -> f64 {
        self.duration.get()
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-duration>
    fn SetDuration(&self, value: f64) -> ErrorResult {
        if value.is_nan() || value < 0. {
            return Err(Error::Type(c"The duration can't be negative".to_owned()));
        }
        if !self.is_open() || self.source_buffers.is_updating() {
            return Err(Error::InvalidState(None));
        }
        // What is there has to be removed first.
        if value < media::seconds(self.source().last_start()) {
            return Err(Error::InvalidState(Some(
                "The film has more than that already".into(),
            )));
        }
        self.change_duration(value);
        Ok(())
    }

    // https://w3c.github.io/media-source/#dom-mediasource-onsourceopen
    event_handler!(sourceopen, GetOnsourceopen, SetOnsourceopen);

    // https://w3c.github.io/media-source/#dom-mediasource-onsourceended
    event_handler!(sourceended, GetOnsourceended, SetOnsourceended);

    // https://w3c.github.io/media-source/#dom-mediasource-onsourceclose
    event_handler!(sourceclose, GetOnsourceclose, SetOnsourceclose);

    /// <https://w3c.github.io/media-source/#dom-mediasource-canconstructindedicatedworker>
    fn CanConstructInDedicatedWorker(_: &Window) -> bool {
        false
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-addsourcebuffer>
    fn AddSourceBuffer(
        &self,
        cx: &mut JSContext,
        type_: DOMString,
    ) -> Fallible<DomRoot<SourceBuffer>> {
        // Step 1.
        if type_.is_empty() {
            return Err(Error::Type(c"The type is empty".to_owned()));
        }
        // Step 2.
        let Some(container) = media::can_play_in_pieces(&type_.str()) else {
            return Err(Error::NotSupported(Some(
                "This kind of film can't be played".into(),
            )));
        };
        // Step 3.
        if self.source_buffers.len() >= MOST_BUFFERS {
            return Err(Error::QuotaExceeded {
                quota: None,
                requested: None,
            });
        }
        // Step 4.
        if !self.is_open() {
            return Err(Error::InvalidState(None));
        }
        // Steps 5-9.
        let id = self.source().add(container);
        let global = self.global();
        let buffer = SourceBuffer::new(cx, global.as_window(), self, id);
        self.source_buffers.add(&buffer);
        Ok(buffer)
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-removesourcebuffer>
    fn RemoveSourceBuffer(&self, buffer: &SourceBuffer) -> ErrorResult {
        if !self.source_buffers.contains(buffer) {
            return Err(Error::NotFound(None));
        }
        self.source().take_out(buffer.id());
        buffer.remove_from_parent();
        self.active_source_buffers.remove(buffer);
        self.source_buffers.remove(buffer);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-endofstream>
    fn EndOfStream(&self, cx: &mut JSContext, error: Option<EndOfStreamError>) -> ErrorResult {
        if !self.is_open() || self.source_buffers.is_updating() {
            return Err(Error::InvalidState(None));
        }
        self.end_of_stream(cx, error);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-setliveseekablerange>
    fn SetLiveSeekableRange(&self, start: Finite<f64>, end: Finite<f64>) -> ErrorResult {
        if !self.is_open() {
            return Err(Error::InvalidState(None));
        }
        if *start < 0. || *start > *end {
            return Err(Error::Type(c"The range is the wrong way around".to_owned()));
        }
        self.live_seekable_range.set(Some((*start, *end)));
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-clearliveseekablerange>
    fn ClearLiveSeekableRange(&self) -> ErrorResult {
        if !self.is_open() {
            return Err(Error::InvalidState(None));
        }
        self.live_seekable_range.set(None);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-mediasource-istypesupported>
    fn IsTypeSupported(_: &Window, type_: DOMString) -> bool {
        media::can_play_in_pieces(&type_.str()).is_some()
    }
}
