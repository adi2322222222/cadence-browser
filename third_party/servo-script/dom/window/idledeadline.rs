/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: a page can ask for a moment in which nothing else happens. Servo has nothing like
//! it, and scripts that use it without looking stopped with an error.

use std::time::{Duration, Instant};

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::callback::TracedCallback;
use script_bindings::codegen::GenericBindings::IdleDeadlineBinding::IdleDeadlineMethods;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::callback::ExceptionHandling;
use crate::dom::bindings::codegen::Bindings::IdleDeadlineBinding::IdleRequestCallback;
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::root::DomRoot;
use crate::dom::globalscope::GlobalScope;

/// How long a script may work at such a moment, so that nobody notices it.
const MOMENT: Duration = Duration::from_millis(50);

/// <https://w3c.github.io/requestidlecallback/#the-idledeadline-interface>
#[dom_struct]
pub(crate) struct IdleDeadline {
    reflector_: Reflector,
    #[ignore_malloc_size_of = "It is only a number"]
    end: Instant,
}

impl IdleDeadline {
    fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<IdleDeadline> {
        let deadline = IdleDeadline {
            reflector_: Reflector::new(),
            end: Instant::now() + MOMENT,
        };
        reflect_dom_object(cx, Box::new(deadline), global)
    }
}

impl IdleDeadlineMethods<crate::DomTypeHolder> for IdleDeadline {
    /// <https://w3c.github.io/requestidlecallback/#the-timeremaining-method>
    fn TimeRemaining(&self) -> Finite<f64> {
        let left = self.end.saturating_duration_since(Instant::now());
        // Whole milliseconds, so that nobody can use this as an exact clock.
        Finite::wrap(left.as_millis() as f64)
    }

    /// <https://w3c.github.io/requestidlecallback/#the-didtimeout-attribute>
    fn DidTimeout(&self) -> bool {
        // The moment comes soon, so nobody has to be told that it took too long.
        false
    }
}

/// What a script wants to do at such a moment.
#[derive(JSTraceable, MallocSizeOf)]
pub(crate) struct IdleCallback(TracedCallback<IdleRequestCallback>);

impl IdleCallback {
    pub(crate) fn new(callback: TracedCallback<IdleRequestCallback>) -> Self {
        Self(callback)
    }

    /// <https://w3c.github.io/requestidlecallback/#invoke-idle-callbacks-algorithm>
    pub(crate) fn invoke(self, cx: &mut JSContext, global: &GlobalScope) {
        let deadline = IdleDeadline::new(cx, global);
        let _ = self.0.Call__(cx, &deadline, ExceptionHandling::Report);
    }
}
