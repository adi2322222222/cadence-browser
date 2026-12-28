/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 27: styles that depend on the size of a box around them
//! (`container-type`, `@container` and units such as `cqw`).
//!
//! Such a style needs a size that only the layout knows, and the layout needs the styles first. So
//! after a layout, this compares each of these boxes with the size that the styles in it were made
//! for. If one is different, the styles in it are made again, and then the layout runs once more.

use app_units::Au;
use euclid::default::Size2D;
use layout_api::{DangerousStyleElement, LayoutElement, LayoutNode};
use script::layout_dom::{ServoLayoutElement, ServoLayoutNode};
use style::dom::TElement;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::properties::ComputedValues;
use style::traversal::clear_descendant_data;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::dom::NodeExt;

/// How often the layout may run again. Boxes like these can lie in each other, and each one needs the
/// size of the one around it first.
pub(crate) const MOST_LAYOUTS: usize = 6;

/// Whether styles can ask for the size of a box with this style.
pub(crate) fn is_container(style: &ComputedValues) -> bool {
    style.get_box().container_type.is_size_container_type()
}

/// Looks at every container on the page. Returns whether one has another size now, and marks the
/// styles in it.
pub(crate) fn mark_changed(root: ServoLayoutNode<'_>) -> bool {
    let mut any = false;
    let mut coming = vec![root];
    while let Some(node) = coming.pop() {
        if let Some(element) = node.as_element() {
            // Without a style, nothing in it has one either.
            if element.style_data().is_none() {
                continue;
            }
            let (is_container, is_hidden) = {
                let data = element.element_data();
                let Some(style) = data.styles.get_primary() else {
                    continue;
                };
                (is_container(style), style.get_box().display.is_none())
            };
            if is_hidden {
                continue;
            }
            if is_container && renew(node, element) {
                any = true;
                // What is in here gets another layout first.
                continue;
            }
        }
        coming.extend(node.flat_tree_children());
    }
    any
}

/// Returns whether this container has another size now.
#[expect(unsafe_code)]
fn renew(node: ServoLayoutNode<'_>, element: ServoLayoutElement<'_>) -> bool {
    let now = size(node, element);
    let before = element.container_size();
    if now == before {
        return false;
    }
    element.set_container_size(now);
    // SAFETY: the layout is over, so no other thread looks at the page.
    let element = unsafe { element.dangerous_style_element() };
    if before.is_none() {
        // The styles made without a size were never on the screen. If they stayed as the old ones,
        // everything with a `transition` would move from there to its place.
        // SAFETY: as above.
        unsafe { clear_descendant_data(element) };
    }
    if let Some(mut data) = element.mutate_data() {
        data.hint.insert(RestyleHint::restyle_subtree());
    }
    let mut above = Some(element);
    while let Some(element) = above {
        // SAFETY: as above.
        unsafe { element.set_dirty_descendants() };
        above = element.traversal_parent();
    }
    true
}

/// The size of what is inside of this box, or nothing if it has none that counts.
fn size(node: ServoLayoutNode<'_>, element: ServoLayoutElement<'_>) -> Option<Size2D<Au>> {
    let display = element.element_data().styles.primary().get_box().display;
    if display.outside() == DisplayOutside::Inline && display.inside() == DisplayInside::Flow {
        return None;
    }
    node.with_fragments(|fragments| {
        let fragment = fragments.first()?.retrieve_box_fragment()?;
        Some(fragment.content_rect().size.to_untyped())
    })
    .flatten()
}
