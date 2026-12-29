/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: a click goes to what a person sees on top, also where that lies over a frame.
//!
//! WebRender only learns which page is under the pointer, and the page finds the element itself. So
//! everything that a page paints over one of its frames has to say that the page is on top again.

use servo_base::id::ScrollTreeNodeId;
use style::properties::ComputedValues;
use webrender_api::units::LayoutRect;
use webrender_api::{ClipChainId, CommonItemProperties, PipelineId};

use super::DisplayListBuilder;
use super::hit_test::takes_pointer;
use super::paint_traversal::TraversalState;
use crate::fragment_tree::Tag;

/// The marks around a frame that the pointer goes through. `through.rs` in the crate
/// `hedgewren-gate` reads them for the painter.
const START: u16 = 1;
const END: u16 = 2;

/// The frames that the page has painted so far, and where they are.
#[derive(Default)]
pub(super) struct FramesBelow(Vec<(ScrollTreeNodeId, LayoutRect)>);

impl FramesBelow {
    /// Whether something here can lie over a frame. In doubt it does.
    fn may_touch(&self, place: ScrollTreeNodeId, rect: LayoutRect) -> bool {
        self.0
            .iter()
            .any(|(other, frame)| *other != place || frame.intersects(&rect))
    }
}

impl DisplayListBuilder<'_> {
    /// Notes a frame. If the pointer shall go through it, `paint` is put between two marks, and
    /// the painter leaves out what lies between them.
    pub(super) fn paint_frame(
        &mut self,
        state: &TraversalState,
        style: &ComputedValues,
        rect: LayoutRect,
        pipeline: PipelineId,
        paint: impl FnOnce(&mut Self, &CommonItemProperties),
    ) {
        let common = self.common_properties(state, rect, style);
        if takes_pointer(style) {
            paint(self, &common);
            self.frames_below.0.push((state.spatial_id, rect));
            return;
        }
        let name = (u64::from(pipeline.0) << 32) | u64::from(pipeline.1);
        self.push_mark(&common, (name, END));
        paint(self, &common);
        self.push_mark(&common, (name, START));
    }

    fn push_mark(&mut self, common: &CommonItemProperties, mark: (u64, u16)) {
        self.wr().push_hit_test(
            common.clip_rect,
            common.clip_chain_id,
            common.spatial_id,
            common.flags,
            mark,
        );
    }

    /// Whether the page has to say that this lies over a frame.
    pub(super) fn covers_frame(
        &self,
        state: &TraversalState,
        style: &ComputedValues,
        tag: Option<Tag>,
        rect: LayoutRect,
    ) -> bool {
        tag.is_some() && takes_pointer(style) && self.frames_below.may_touch(state.spatial_id, rect)
    }

    /// Says that the page is on top here.
    pub(super) fn push_cover(
        &mut self,
        state: &TraversalState,
        style: &ComputedValues,
        rect: LayoutRect,
        round_clip: Option<ClipChainId>,
    ) {
        let mut common = self.common_properties(state, rect, style);
        if let Some(clip) = round_clip {
            common.clip_chain_id = clip;
        }
        let scrolls = self
            .paint_info
            .external_scroll_id_for_scroll_tree_node(state.spatial_id);
        self.push_mark(&common, (scrolls.0, 0));
    }
}
