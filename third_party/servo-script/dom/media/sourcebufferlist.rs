/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Hedgewren patch 36

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::reflect_dom_object;
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::SourceBufferMethods;
use crate::dom::bindings::codegen::Bindings::SourceBufferListBinding::SourceBufferListMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::eventtarget::EventTarget;
use crate::dom::sourcebuffer::SourceBuffer;
use crate::dom::window::Window;

/// <https://w3c.github.io/media-source/#sourcebufferlist>
#[dom_struct]
pub(crate) struct SourceBufferList {
    eventtarget: EventTarget,
    buffers: DomRefCell<Vec<Dom<SourceBuffer>>>,
}

impl SourceBufferList {
    pub(crate) fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        let list = Self {
            eventtarget: EventTarget::new_inherited(),
            buffers: Default::default(),
        };
        reflect_dom_object(cx, Box::new(list), window)
    }

    fn queue(&self, event: &str) {
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue_simple_event(self.upcast(), Atom::from(event));
    }

    pub(crate) fn len(&self) -> usize {
        self.buffers.borrow().len()
    }

    pub(crate) fn all(&self) -> Vec<DomRoot<SourceBuffer>> {
        self.buffers
            .borrow()
            .iter()
            .map(|buffer| buffer.as_rooted())
            .collect()
    }

    pub(crate) fn contains(&self, wanted: &SourceBuffer) -> bool {
        self.buffers.borrow().iter().any(|buffer| &**buffer == wanted)
    }

    pub(crate) fn is_updating(&self) -> bool {
        self.buffers.borrow().iter().any(|buffer| buffer.Updating())
    }

    pub(crate) fn add(&self, buffer: &SourceBuffer) {
        self.buffers.borrow_mut().push(Dom::from_ref(buffer));
        self.queue("addsourcebuffer");
    }

    pub(crate) fn remove(&self, unwanted: &SourceBuffer) {
        if self.contains(unwanted) {
            self.buffers
                .borrow_mut()
                .retain(|buffer| &**buffer != unwanted);
            self.queue("removesourcebuffer");
        }
    }

    pub(crate) fn clear(&self) {
        if self.len() > 0 {
            self.buffers.borrow_mut().clear();
            self.queue("removesourcebuffer");
        }
    }
}

impl SourceBufferListMethods<crate::DomTypeHolder> for SourceBufferList {
    /// <https://w3c.github.io/media-source/#dom-sourcebufferlist-length>
    fn Length(&self) -> u32 {
        self.len() as u32
    }

    // https://w3c.github.io/media-source/#dom-sourcebufferlist-onaddsourcebuffer
    event_handler!(addsourcebuffer, GetOnaddsourcebuffer, SetOnaddsourcebuffer);

    // https://w3c.github.io/media-source/#dom-sourcebufferlist-onremovesourcebuffer
    event_handler!(
        removesourcebuffer,
        GetOnremovesourcebuffer,
        SetOnremovesourcebuffer
    );

    /// <https://w3c.github.io/media-source/#dfn-sourcebufferlist-getter>
    fn IndexedGetter(&self, index: u32) -> Option<DomRoot<SourceBuffer>> {
        self.buffers
            .borrow()
            .get(index as usize)
            .map(|buffer| buffer.as_rooted())
    }
}
