/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Hedgewren patch 36

use std::cell::Cell;

use dom_struct::dom_struct;
use hedgewren_media::{self as media, Buffer, Micros, Refused};
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use stylo_atoms::Atom;

use crate::dom::bindings::buffer_source::get_buffer_source_slice;
use crate::dom::bindings::codegen::Bindings::HTMLMediaElementBinding::HTMLMediaElementMethods;
use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{
    EndOfStreamError, MediaSourceMethods, ReadyState,
};
use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::{
    AppendMode, SourceBufferMethods,
};
use crate::dom::bindings::codegen::UnionTypes::ArrayBufferViewOrArrayBuffer;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::mediasource::{MediaSource, micros};
use crate::dom::timeranges::{TimeRanges, TimeRangesContainer};
use crate::dom::window::Window;

/// What a buffer does after the script went on.
enum Work {
    Append(Vec<u8>),
    Remove(Micros, Micros),
}

/// <https://w3c.github.io/media-source/#sourcebuffer>
#[dom_struct]
pub(crate) struct SourceBuffer {
    eventtarget: EventTarget,
    /// `None` once the website has removed it.
    parent: MutNullableDom<MediaSource>,
    /// Its name in the source of the player.
    id: u32,
    updating: Cell<bool>,
    removing: Cell<bool>,
    /// Counts what was started, so that nothing goes on after `abort`.
    turn: Cell<u32>,
    append_window_start: Cell<f64>,
    append_window_end: Cell<f64>,
}

impl SourceBuffer {
    pub(crate) fn new(
        cx: &mut JSContext,
        window: &Window,
        parent: &MediaSource,
        id: u32,
    ) -> DomRoot<Self> {
        let buffer = Self {
            eventtarget: EventTarget::new_inherited(),
            parent: MutNullableDom::new(Some(parent)),
            id,
            updating: Cell::new(false),
            removing: Cell::new(false),
            turn: Cell::new(0),
            append_window_start: Cell::new(0.),
            append_window_end: Cell::new(f64::INFINITY),
        };
        reflect_dom_object(cx, Box::new(buffer), window)
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    fn queue(&self, event: &str) {
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue_simple_event(self.upcast(), Atom::from(event));
    }

    /// The source that it belongs to, if it may change now.
    fn idle(&self) -> Fallible<DomRoot<MediaSource>> {
        match self.parent.get() {
            Some(parent) if !self.updating.get() => Ok(parent),
            Some(_) => Err(Error::InvalidState(Some(
                "The buffer is still updating".into(),
            ))),
            None => Err(Error::InvalidState(Some("The buffer was removed".into()))),
        }
    }

    fn with<T>(&self, work: impl FnOnce(&mut Buffer) -> T) -> Option<T> {
        self.parent.get()?.source().with(self.id, work)
    }

    /// Changes something that has to stay the same within one piece.
    fn between_pieces(&self, change: impl FnOnce(&mut Buffer)) -> ErrorResult {
        let parent = self.idle()?;
        parent.reopen();
        let changed = parent.source().with(self.id, |buffer| {
            let is_between = buffer.is_between();
            if is_between {
                change(buffer);
            }
            is_between
        });
        match changed {
            Some(false) => Err(Error::InvalidState(Some(
                "A piece isn't complete yet".into(),
            ))),
            _ => Ok(()),
        }
    }

    /// Ends what it does, as `abort` and `removeSourceBuffer` do.
    fn stop(&self) {
        if self.updating.replace(false) {
            self.removing.set(false);
            self.turn.set(self.turn.get().wrapping_add(1));
            self.queue("abort");
            self.queue("updateend");
        }
    }

    pub(crate) fn remove_from_parent(&self) {
        self.stop();
        self.parent.set(None);
    }

    fn start(&self, work: Work) {
        self.updating.set(true);
        self.removing.set(matches!(work, Work::Remove(..)));
        let turn = self.turn.get().wrapping_add(1);
        self.turn.set(turn);
        self.queue("updatestart");
        let this = Trusted::new(self);
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue(task!(update_source_buffer: move |cx| {
                let this = this.root();
                if this.turn.get() == turn && this.updating.get() {
                    this.finish(cx, work);
                }
            }));
    }

    fn finish(&self, cx: &mut JSContext, work: Work) {
        let Some(parent) = self.parent.get() else {
            return;
        };
        let source = parent.source();
        let result = match work {
            Work::Append(data) => {
                // <https://w3c.github.io/media-source/#sourcebuffer-buffer-append>
                let was_started = self.with(|buffer| buffer.is_started()) == Some(true);
                let result = source.append(self.id, &data);
                let length = self.with(|buffer| (buffer.is_started(), buffer.length()));
                if let Some((true, length)) = length &&
                    !was_started
                {
                    parent.has_first_head(self, length);
                }
                parent.may_be_longer();
                result
            },
            Work::Remove(from, to) => {
                source.remove(self.id, from..to);
                Ok(())
            },
        };
        self.updating.set(false);
        self.removing.set(false);
        if let Err(error) = result {
            // <https://w3c.github.io/media-source/#sourcebuffer-append-error>
            log::debug!("A website put something broken into a film: {error:?}");
            source.reset(self.id);
            self.queue("error");
            self.queue("updateend");
            parent.end_of_stream(cx, Some(EndOfStreamError::Decode));
        } else {
            self.queue("update");
            self.queue("updateend");
        }
    }

    fn set_window(&self, start: f64, end: f64) {
        self.append_window_start.set(start);
        self.append_window_end.set(end);
        self.with(|buffer| buffer.window = micros(start)..micros(end));
    }
}

impl SourceBufferMethods<crate::DomTypeHolder> for SourceBuffer {
    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-mode>
    fn Mode(&self) -> AppendMode {
        if self.with(|buffer| buffer.sequence) == Some(true) {
            AppendMode::Sequence
        } else {
            AppendMode::Segments
        }
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-mode>
    fn SetMode(&self, value: AppendMode) -> ErrorResult {
        self.between_pieces(|buffer| {
            buffer.sequence = value == AppendMode::Sequence;
            if buffer.sequence {
                buffer.go_on_from_end();
            }
        })
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-updating>
    fn Updating(&self) -> bool {
        self.updating.get()
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-buffered>
    fn GetBuffered(&self, cx: &mut JSContext) -> Fallible<DomRoot<TimeRanges>> {
        let Some(parent) = self.parent.get() else {
            return Err(Error::InvalidState(Some("The buffer was removed".into())));
        };
        let mut ranges = TimeRangesContainer::default();
        for range in parent.source().buffered_in(self.id) {
            let _ = ranges.add(media::seconds(range.start), media::seconds(range.end));
        }
        Ok(TimeRanges::new(cx, self.global().as_window(), ranges))
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset>
    fn TimestampOffset(&self) -> Finite<f64> {
        let offset = self.with(|buffer| buffer.offset).unwrap_or(0);
        Finite::wrap(media::seconds(offset))
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-timestampoffset>
    fn SetTimestampOffset(&self, value: Finite<f64>) -> ErrorResult {
        self.between_pieces(|buffer| {
            buffer.offset = micros(*value);
            if buffer.sequence {
                buffer.start_group_at(micros(*value));
            }
        })
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart>
    fn AppendWindowStart(&self) -> Finite<f64> {
        Finite::wrap(self.append_window_start.get())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowstart>
    fn SetAppendWindowStart(&self, value: Finite<f64>) -> ErrorResult {
        self.idle()?;
        if *value < 0. || *value >= self.append_window_end.get() {
            return Err(Error::Type(
                c"The window has to start before its end".to_owned(),
            ));
        }
        self.set_window(*value, self.append_window_end.get());
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend>
    fn AppendWindowEnd(&self) -> f64 {
        self.append_window_end.get()
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendwindowend>
    fn SetAppendWindowEnd(&self, value: f64) -> ErrorResult {
        self.idle()?;
        if value.is_nan() || value <= self.append_window_start.get() {
            return Err(Error::Type(
                c"The window has to end after its start".to_owned(),
            ));
        }
        self.set_window(self.append_window_start.get(), value);
        Ok(())
    }

    // https://w3c.github.io/media-source/#dom-sourcebuffer-onupdatestart
    event_handler!(updatestart, GetOnupdatestart, SetOnupdatestart);

    // https://w3c.github.io/media-source/#dom-sourcebuffer-onupdate
    event_handler!(update, GetOnupdate, SetOnupdate);

    // https://w3c.github.io/media-source/#dom-sourcebuffer-onupdateend
    event_handler!(updateend, GetOnupdateend, SetOnupdateend);

    // https://w3c.github.io/media-source/#dom-sourcebuffer-onerror
    event_handler!(error, GetOnerror, SetOnerror);

    // https://w3c.github.io/media-source/#dom-sourcebuffer-onabort
    event_handler!(abort, GetOnabort, SetOnabort);

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-appendbuffer>
    fn AppendBuffer(
        &self,
        cx: &mut JSContext,
        data: ArrayBufferViewOrArrayBuffer,
    ) -> ErrorResult {
        // Step 1, "prepare append".
        let parent = self.idle()?;
        let element = parent.element();
        if element
            .as_ref()
            .is_some_and(|element| element.GetError().is_some())
        {
            return Err(Error::InvalidState(Some("The film is broken".into())));
        }
        parent.reopen();
        let data = get_buffer_source_slice(&data, cx.no_gc());
        let now = element.map_or(0., |element| *element.CurrentTime());
        match parent.source().make_room(self.id, data.len(), micros(now)) {
            Ok(()) => {},
            Err(Refused::Full) => {
                return Err(Error::QuotaExceeded {
                    quota: None,
                    requested: None,
                });
            },
            Err(Refused::Broken(_)) => return Err(Error::InvalidState(None)),
        }

        // Steps 2-5.
        self.start(Work::Append(data.to_vec()));
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-abort>
    fn Abort(&self) -> ErrorResult {
        let Some(parent) = self.parent.get() else {
            return Err(Error::InvalidState(Some("The buffer was removed".into())));
        };
        if parent.ReadyState() != ReadyState::Open || self.removing.get() {
            return Err(Error::InvalidState(None));
        }
        self.stop();
        parent.source().reset(self.id);
        self.set_window(0., f64::INFINITY);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-changetype>
    fn ChangeType(&self, type_: DOMString) -> ErrorResult {
        if type_.is_empty() {
            return Err(Error::Type(c"The type is empty".to_owned()));
        }
        let parent = self.idle()?;
        let Some(container) = media::can_play_in_pieces(&type_.str()) else {
            return Err(Error::NotSupported(Some(
                "This kind of film can't be played".into(),
            )));
        };
        parent.reopen();
        parent.source().change_type(self.id, container);
        Ok(())
    }

    /// <https://w3c.github.io/media-source/#dom-sourcebuffer-remove>
    fn Remove(&self, start: Finite<f64>, end: f64) -> ErrorResult {
        let parent = self.idle()?;
        let duration = parent.Duration();
        if duration.is_nan() || *start < 0. || *start > duration || end.is_nan() || end <= *start {
            return Err(Error::Type(c"There is no such part".to_owned()));
        }
        parent.reopen();
        self.start(Work::Remove(micros(*start), micros(end)));
        Ok(())
    }
}
