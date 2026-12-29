/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 29: animations that scripts make now play. All times in here are in
//! milliseconds.

use std::cell::Cell;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::AnimationBinding::{
    AnimationPlayState, AnimationReplaceState,
};
use script_bindings::codegen::GenericBindings::CSSStyleDeclarationBinding::CSSStyleDeclarationMethods;
use script_bindings::codegen::GenericBindings::DocumentBinding::DocumentMethods;
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::error::{Error, ErrorResult};
use script_bindings::inheritance::Castable;
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;

use crate::dom::animationeffect::AnimationEffect;
use crate::dom::bindings::codegen::Bindings::AnimationBinding::AnimationMethods;
use crate::dom::bindings::codegen::Bindings::HTMLElementBinding::HTMLElementMethods;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::document::Document;
use crate::dom::eventtarget::EventTarget;
use crate::dom::globalscope::GlobalScope;
use crate::dom::html::htmlelement::HTMLElement;
use crate::dom::keyframeeffect::KeyframeEffect;
use crate::dom::node::NodeTraits;
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use crate::dom::types::AnimationTimeline;
use crate::dom::window::Window;

/// What an animation still has to tell its script.
#[derive(Clone, Copy, JSTraceable, MallocSizeOf, PartialEq)]
pub(crate) enum AnimationNews {
    Ready,
    Finished,
    Canceled,
}

/// <https://drafts.csswg.org/web-animations-1/#pending-animation-event-queue>
#[derive(Clone, Copy, Debug, JSTraceable, MallocSizeOf, PartialEq)]
enum PendingTask {
    None,
    Play,
    Pause,
}

/// <https://drafts.csswg.org/web-animations-1/#animation>
#[dom_struct]
pub(crate) struct Animation {
    event_target: EventTarget,

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    id: DomRefCell<DOMString>,

    /// Which animation this is in its document. Animations that were made later win.
    number: Cell<u64>,

    /// <https://drafts.csswg.org/web-animations-1/#timeline>
    timeline: MutNullableDom<AnimationTimeline>,

    /// <https://drafts.csswg.org/web-animations-1/#animation-associated-effect>
    associated_effect: MutNullableDom<AnimationEffect>,

    /// <https://drafts.csswg.org/web-animations-1/#animation-start-time>
    start_time: Cell<Option<f64>>,

    /// <https://drafts.csswg.org/web-animations-1/#animation-hold-time>
    hold_time: Cell<Option<f64>>,

    /// <https://drafts.csswg.org/web-animations-1/#playback-rate>
    playback_rate: Cell<f64>,

    pending: Cell<PendingTask>,

    /// Whether the script knows that the animation has finished.
    has_told_finished: Cell<bool>,

    /// <https://drafts.csswg.org/web-animations-1/#current-ready-promise>
    ready: DomRefCell<Option<TracedPromise>>,

    /// <https://drafts.csswg.org/web-animations-1/#current-finished-promise>
    finished: DomRefCell<Option<TracedPromise>>,
}

impl Animation {
    pub(crate) fn new_inherited() -> Self {
        Self {
            event_target: EventTarget::new_inherited(),
            id: Default::default(),
            number: Cell::new(0),
            timeline: Default::default(),
            associated_effect: Default::default(),
            start_time: Cell::new(None),
            hold_time: Cell::new(None),
            playback_rate: Cell::new(1.),
            pending: Cell::new(PendingTask::None),
            has_told_finished: Cell::new(false),
            ready: Default::default(),
            finished: Default::default(),
        }
    }

    fn new_with_proto(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(cx, Box::new(Self::new_inherited()), global, proto)
    }

    pub(crate) fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<Self> {
        Self::new_with_proto(cx, global, None)
    }

    pub(crate) fn set_id(&self, id: DOMString) {
        *self.id.borrow_mut() = id;
    }

    pub(crate) fn number(&self) -> u64 {
        self.number.get()
    }

    pub(crate) fn keyframe_effect(&self) -> Option<DomRoot<KeyframeEffect>> {
        self.associated_effect
            .get()
            .and_then(DomRoot::downcast::<KeyframeEffect>)
    }

    /// The document whose clock the animation follows.
    fn document(&self) -> DomRoot<Document> {
        self.keyframe_effect()
            .and_then(|effect| effect.target())
            .map_or_else(
                || self.global().as_window().Document(),
                |target| target.owner_document(),
            )
    }

    /// <https://drafts.csswg.org/web-animations-1/#animation-set-the-timeline-of-an-animation>
    fn set_the_timeline(&self, timeline: Option<&AnimationTimeline>) {
        self.timeline.set(timeline);
    }

    /// <https://drafts.csswg.org/web-animations-1/#animation-set-the-associated-effect-of-an-animation>
    fn set_the_associated_effect(&self, effect: Option<&AnimationEffect>) {
        if let Some(old) = self.keyframe_effect() {
            self.document()
                .animation_manager()
                .remove_script_effect(&old, self.number());
            old.upcast::<AnimationEffect>().set_animation(None);
        }
        self.associated_effect.set(effect);
        if let Some(effect) = effect {
            effect.set_animation(Some(self));
        }
    }

    fn timeline_time(&self) -> Option<f64> {
        self.timeline.get()?;
        Some(self.document().current_animation_timeline_value() * 1000.)
    }

    /// <https://drafts.csswg.org/web-animations-1/#associated-effect-end>
    fn end(&self) -> f64 {
        self.associated_effect
            .get()
            .map_or(0., |effect| effect.end_time())
    }

    /// <https://drafts.csswg.org/web-animations-1/#animation-current-time>
    fn current_time(&self) -> Option<f64> {
        if let Some(hold_time) = self.hold_time.get() {
            return Some(hold_time);
        }
        Some((self.timeline_time()? - self.start_time.get()?) * self.playback_rate.get())
    }

    /// <https://drafts.csswg.org/web-animations-1/#play-state>
    fn play_state(&self) -> AnimationPlayState {
        let pending = self.pending.get();
        let current_time = self.current_time();
        if current_time.is_none() && pending == PendingTask::None {
            return AnimationPlayState::Idle;
        }
        if pending == PendingTask::Pause ||
            (self.start_time.get().is_none() && pending == PendingTask::None)
        {
            return AnimationPlayState::Paused;
        }
        let rate = self.playback_rate.get();
        if current_time
            .is_some_and(|time| (rate > 0. && time >= self.end()) || (rate < 0. && time <= 0.))
        {
            return AnimationPlayState::Finished;
        }
        AnimationPlayState::Running
    }

    /// Whether time changes something about this animation.
    pub(crate) fn needs_ticks(&self) -> bool {
        self.pending.get() != PendingTask::None ||
            self.play_state() == AnimationPlayState::Running
    }

    /// Whether the document has to remember the animation, even if the script doesn't.
    pub(crate) fn is_relevant(&self) -> bool {
        self.needs_ticks() ||
            self.play_state() == AnimationPlayState::Paused ||
            self.progress().is_some()
    }

    fn progress(&self) -> Option<f64> {
        self.associated_effect
            .get()?
            .progress(self.current_time()?, self.playback_rate.get())
    }

    /// Called whenever the clock of the document has moved.
    pub(crate) fn tick(&self) {
        let Some(now) = self.timeline_time() else {
            return;
        };
        let rate = self.playback_rate.get();
        match self.pending.replace(PendingTask::None) {
            PendingTask::None => {},
            // <https://drafts.csswg.org/web-animations-1/#playing-an-animation-section>, step 12
            PendingTask::Play => {
                if let Some(hold_time) = self.hold_time.get() {
                    if rate == 0. {
                        self.start_time.set(Some(now));
                    } else {
                        self.start_time.set(Some(now - hold_time / rate));
                        self.hold_time.set(None);
                    }
                }
                self.tell(AnimationNews::Ready);
            },
            // <https://drafts.csswg.org/web-animations-1/#pausing-an-animation-section>, step 9
            PendingTask::Pause => {
                self.hold_time.set(self.current_time());
                self.start_time.set(None);
                self.tell(AnimationNews::Ready);
            },
        }
        self.update_finished_state(false);
        self.update_effect();
    }

    /// <https://drafts.csswg.org/web-animations-1/#update-an-animations-finished-state>
    fn update_finished_state(&self, did_seek: bool) {
        let rate = self.playback_rate.get();
        let end = self.end();
        // Without the hold time, unless the script has just set the time.
        let time = if did_seek {
            self.current_time()
        } else {
            self.timeline_time()
                .zip(self.start_time.get())
                .map(|(now, start)| (now - start) * rate)
        };
        if let Some(time) = time &&
            self.start_time.get().is_some() &&
            self.pending.get() == PendingTask::None
        {
            if rate > 0. && time >= end {
                self.hold_time.set(Some(if did_seek { time } else { end }));
            } else if rate < 0. && time <= 0. {
                self.hold_time.set(Some(if did_seek { time } else { 0. }));
            } else if rate != 0. {
                if did_seek &&
                    let Some(hold_time) = self.hold_time.get() &&
                    let Some(now) = self.timeline_time()
                {
                    self.start_time.set(Some(now - hold_time / rate));
                }
                self.hold_time.set(None);
            }
        }

        if self.play_state() == AnimationPlayState::Finished {
            if !self.has_told_finished.replace(true) {
                self.tell(AnimationNews::Finished);
            }
        } else if self.has_told_finished.replace(false) {
            self.forget_kept_promise();
        }
    }

    /// The next one who asks for the finished promise gets a new one.
    fn forget_kept_promise(&self) {
        let mut finished = self.finished.borrow_mut();
        if finished.as_ref().is_some_and(|promise| !promise.is_pending()) {
            *finished = None;
        }
    }

    fn tell(&self, news: AnimationNews) {
        let document = self.document();
        document
            .animation_manager()
            .add_script_news(document.window(), self, news);
    }

    /// Runs right before a frame, when the script may be told something.
    pub(crate) fn send(&self, cx: &mut JSContext, news: AnimationNews) {
        match news {
            AnimationNews::Ready => {
                if self.pending.get() == PendingTask::None {
                    self.keep_promise(cx, &self.ready);
                }
            },
            AnimationNews::Finished => {
                // The script may have started it again.
                if self.play_state() != AnimationPlayState::Finished {
                    return;
                }
                self.keep_promise(cx, &self.finished);
                self.upcast::<EventTarget>()
                    .fire_event(cx, "finish".into());
            },
            AnimationNews::Canceled => {
                self.upcast::<EventTarget>()
                    .fire_event(cx, "cancel".into());
            },
        }
    }

    fn keep_promise(&self, cx: &mut JSContext, promise: &DomRefCell<Option<TracedPromise>>) {
        let promise = promise.borrow().as_ref().map(|promise| promise.root(cx));
        if let Some(promise) = promise &&
            promise.is_pending()
        {
            promise.resolve_native(cx, self);
        }
    }

    fn promise(
        &self,
        cx: &mut JSContext,
        promise: &DomRefCell<Option<TracedPromise>>,
        is_kept: bool,
    ) -> RootedPromise {
        if let Some(promise) = &*promise.borrow() {
            return promise.root(cx);
        }
        let new = Promise::new(cx, &self.global());
        *promise.borrow_mut() = Some(new.to_traced());
        if is_kept {
            new.resolve_native(cx, self);
        }
        new
    }

    /// Tells the style of the element how far the animation is.
    pub(crate) fn update_effect(&self) {
        let Some(effect) = self.keyframe_effect() else {
            return;
        };
        let document = self.document();
        let progress = self.progress();
        let is_over = self.play_state() == AnimationPlayState::Finished;
        document
            .animation_manager()
            .set_script_effect(&effect, self.number(), progress, is_over);
    }

    /// Makes sure that the document counts the time for this animation, and shows its state.
    fn update(&self) {
        let document = self.document();
        if self.number.get() == 0 {
            self.number
                .set(document.animation_manager().next_script_animation_number());
        }
        self.update_effect();
        document
            .animation_manager()
            .follow_script_animation(document.window(), self);
    }

    /// Called when the keyframes or the timing of the effect have changed.
    pub(crate) fn effect_changed(&self) {
        self.update_finished_state(false);
        self.update();
    }

    /// <https://drafts.csswg.org/web-animations-1/#play-an-animation>
    fn play(&self, auto_rewind: bool) -> ErrorResult {
        let rate = self.playback_rate.get();
        let end = self.end();
        let time = self.current_time();
        let was_pausing = self.pending.get() == PendingTask::Pause;
        let mut seek = None;
        if auto_rewind {
            if rate >= 0. && time.is_none_or(|time| time < 0. || time >= end) {
                seek = Some(0.);
            } else if rate < 0. && time.is_none_or(|time| time <= 0. || time > end) {
                if end.is_infinite() {
                    return Err(Error::InvalidState(None));
                }
                seek = Some(end);
            }
        }
        if seek.is_none() && self.start_time.get().is_none() && time.is_none() {
            seek = Some(0.);
        }
        if seek.is_none() && time.is_none() {
            return Ok(());
        }
        if let Some(seek) = seek {
            self.hold_time.set(Some(seek));
        } else if self.hold_time.get().is_none() {
            if !was_pausing && self.start_time.get().is_some() {
                // It plays already.
                return Ok(());
            }
            self.hold_time.set(time);
        }
        self.start_time.set(None);
        self.set_pending(PendingTask::Play);
        self.update_finished_state(false);
        self.update();
        Ok(())
    }

    fn set_pending(&self, pending: PendingTask) {
        self.pending.set(pending);
        let mut ready = self.ready.borrow_mut();
        if ready.as_ref().is_some_and(|promise| !promise.is_pending()) {
            *ready = None;
        }
    }

    /// The first steps of `element.animate()`.
    pub(crate) fn begin(&self) -> ErrorResult {
        self.play(true)
    }

    fn seek(&self, time: f64) {
        // <https://drafts.csswg.org/web-animations-1/#silently-set-the-current-time>
        let rate = self.playback_rate.get();
        if self.hold_time.get().is_some() ||
            self.start_time.get().is_none() ||
            self.timeline_time().is_none() ||
            rate == 0.
        {
            self.hold_time.set(Some(time));
        } else if let Some(now) = self.timeline_time() {
            self.start_time.set(Some(now - time / rate));
        }
        if self.pending.get() == PendingTask::Pause {
            self.hold_time.set(Some(time));
            self.start_time.set(None);
            self.pending.set(PendingTask::None);
            self.tell(AnimationNews::Ready);
        }
        self.update_finished_state(true);
        self.update();
    }

    fn set_rate(&self, rate: f64) {
        let time = self.current_time();
        self.playback_rate.set(rate);
        if let Some(time) = time {
            self.seek(time);
        }
    }
}

impl AnimationMethods<crate::DomTypeHolder> for Animation {
    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-animation>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        _object: Option<HandleObject>,
        effect: Option<&AnimationEffect>,
        timeline: Option<Option<&AnimationTimeline>>,
    ) -> DomRoot<Self> {
        // Step 1. Let animation be a new Animation object.
        let animation = Animation::new(cx, window.upcast());

        // Step 2. Run the procedure to set the timeline of an animation on animation passing timeline
        // as the new timeline; or, if the timeline argument is missing, passing the default document
        // timeline of the Document associated with the Window that is the current global object.
        if let Some(timeline) = timeline {
            animation.set_the_timeline(timeline);
        } else {
            let document = window.document_unrooted(cx.no_gc());
            let timeline = document.Timeline();
            animation.set_the_timeline(Some(timeline.upcast()));
        }

        // Step 3. Run the procedure to set the associated effect of an animation on animation passing
        // source as the new effect.
        animation.set_the_associated_effect(effect);

        animation
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    fn Id(&self) -> DOMString {
        self.id.borrow().clone()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-id>
    fn SetId(&self, id: DOMString) {
        self.set_id(id);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-effect>
    fn GetEffect(&self) -> Option<DomRoot<AnimationEffect>> {
        self.associated_effect.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-effect>
    fn SetEffect(&self, _cx: &mut JSContext, effect: Option<&AnimationEffect>) {
        // > Setting this attribute updates the object’s associated effect using
        // > the procedure to set the associated effect of an animation.
        self.set_the_associated_effect(effect);
        self.effect_changed();
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-animation-effect-timeline-timeline>
    fn GetTimeline(&self) -> Option<DomRoot<AnimationTimeline>> {
        self.timeline.get()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-animation-effect-timeline-timeline>
    fn SetTimeline(&self, _cx: &mut JSContext, timeline: Option<&AnimationTimeline>) {
        // > Setting this attribute updates the object’s timeline using the procedure
        // > to set the timeline of an animation.
        self.set_the_timeline(timeline);
        self.effect_changed();
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-starttime>
    fn GetStartTime(&self) -> Option<Finite<f64>> {
        self.start_time.get().and_then(Finite::new)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-starttime>
    fn SetStartTime(&self, _cx: &mut JSContext, time: Option<Finite<f64>>) {
        let before = self.current_time();
        self.start_time.set(time.map(|time| *time));
        if time.is_some() {
            if self.playback_rate.get() != 0. {
                self.hold_time.set(None);
            }
        } else {
            self.hold_time.set(before);
        }
        if self.pending.replace(PendingTask::None) != PendingTask::None {
            self.tell(AnimationNews::Ready);
        }
        self.update_finished_state(true);
        self.update();
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-currenttime>
    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        self.current_time().and_then(Finite::new)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-currenttime>
    fn SetCurrentTime(&self, _cx: &mut JSContext, time: Option<Finite<f64>>) {
        if let Some(time) = time {
            self.seek(*time);
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-playbackrate>
    fn PlaybackRate(&self) -> Finite<f64> {
        Finite::wrap(self.playback_rate.get())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-playbackrate>
    fn SetPlaybackRate(&self, _cx: &mut JSContext, rate: Finite<f64>) {
        self.set_rate(*rate);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-updateplaybackrate>
    fn UpdatePlaybackRate(&self, _cx: &mut JSContext, rate: Finite<f64>) {
        self.set_rate(*rate);
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-playstate>
    fn PlayState(&self) -> AnimationPlayState {
        self.play_state()
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-replacestate>
    fn ReplaceState(&self) -> AnimationReplaceState {
        AnimationReplaceState::Active
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-pending>
    fn Pending(&self) -> bool {
        self.pending.get() != PendingTask::None
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-ready>
    fn Ready(&self, cx: &mut JSContext) -> RootedPromise {
        self.promise(cx, &self.ready, self.pending.get() == PendingTask::None)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-finished>
    fn Finished(&self, cx: &mut JSContext) -> RootedPromise {
        self.promise(
            cx,
            &self.finished,
            self.play_state() == AnimationPlayState::Finished,
        )
    }

    // <https://drafts.csswg.org/web-animations-1/#dom-animation-onfinish>
    event_handler!(finish, GetOnfinish, SetOnfinish);

    // <https://drafts.csswg.org/web-animations-1/#dom-animation-oncancel>
    event_handler!(cancel, GetOncancel, SetOncancel);

    // <https://drafts.csswg.org/web-animations-1/#dom-animation-onremove>
    event_handler!(remove, GetOnremove, SetOnremove);

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-cancel>
    fn Cancel(&self, cx: &mut JSContext) {
        if self.play_state() != AnimationPlayState::Idle {
            if self.pending.replace(PendingTask::None) != PendingTask::None {
                self.keep_promise(cx, &self.ready);
            }
            let finished = self.finished.borrow_mut().take();
            if let Some(finished) = finished.map(|finished| finished.root(cx)) &&
                finished.is_pending()
            {
                finished.set_promise_is_handled(cx);
                finished.reject_error(cx, Error::Abort(None));
            }
            self.tell(AnimationNews::Canceled);
        }
        self.has_told_finished.set(false);
        self.hold_time.set(None);
        self.start_time.set(None);
        self.update();
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-finish>
    fn Finish(&self, cx: &mut JSContext) -> ErrorResult {
        let rate = self.playback_rate.get();
        let end = self.end();
        if rate == 0. || (rate > 0. && end.is_infinite()) {
            return Err(Error::InvalidState(None));
        }
        let limit = if rate > 0. { end } else { 0. };
        let was_pending = self.pending.replace(PendingTask::None) != PendingTask::None;
        self.hold_time.set(Some(limit));
        if self.start_time.get().is_none() &&
            let Some(now) = self.timeline_time()
        {
            self.start_time.set(Some(now - limit / rate));
        }
        if was_pending {
            self.keep_promise(cx, &self.ready);
        }
        self.update_finished_state(true);
        self.keep_promise(cx, &self.finished);
        self.update();
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-play>
    fn Play(&self, _cx: &mut JSContext) -> ErrorResult {
        self.play(true)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-pause>
    fn Pause(&self, _cx: &mut JSContext) -> ErrorResult {
        if self.pending.get() == PendingTask::Pause ||
            self.play_state() == AnimationPlayState::Paused
        {
            return Ok(());
        }
        if self.current_time().is_none() {
            let rate = self.playback_rate.get();
            let end = self.end();
            if rate < 0. && end.is_infinite() {
                return Err(Error::InvalidState(None));
            }
            self.hold_time.set(Some(if rate >= 0. { 0. } else { end }));
        }
        self.set_pending(PendingTask::Pause);
        self.update_finished_state(false);
        self.update();
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-reverse>
    fn Reverse(&self, _cx: &mut JSContext) -> ErrorResult {
        let rate = self.playback_rate.get();
        self.set_rate(-rate);
        self.play(true).inspect_err(|_| self.set_rate(rate))
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-persist>
    fn Persist(&self) {}

    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-commitstyles>
    fn CommitStyles(&self, cx: &mut JSContext) -> ErrorResult {
        let Some(effect) = self.keyframe_effect() else {
            return Ok(());
        };
        let Some(target) = effect.target() else {
            return Ok(());
        };
        let Some(element) = target
            .downcast::<HTMLElement>()
            .filter(|_| effect.pseudo_element().is_none())
        else {
            return Err(Error::NoModificationAllowed(None));
        };
        let window = target.owner_window();
        let computed = window.GetComputedStyle(cx, &target, None);
        let style = element.Style(cx);
        let values: Vec<_> = effect
            .property_names()
            .into_iter()
            .map(|name| {
                let name = DOMString::from(name);
                let value = computed.GetPropertyValue(cx, name.clone());
                (name, value)
            })
            .collect();
        for (name, value) in values {
            style.SetProperty(cx, name, value, DOMString::new())?;
        }
        Ok(())
    }
}
