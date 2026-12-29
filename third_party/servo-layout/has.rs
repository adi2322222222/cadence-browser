/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 29: `:has()`.
//!
//! The style system knows this selector, but it only looks downwards by itself when a class, an
//! attribute or a state changes. With `:has()`, the elements above and before the changed one can get
//! another style, too. This finds them and marks them. For elements that come or go, that is
//! `Element::note_change_for_has` in `servo-script`.

use std::cell::Cell;

use stylo_dom::ElementState;
use layout_api::LayoutElement;
use script::layout_dom::{ServoDangerousStyleElement, ServoLayoutElement};
use selectors::matching::QuirksMode;
use style::dom::TElement;
use style::invalidation::element::element_wrapper::{ElementSnapshot, Snapshots};
use style::invalidation::element::invalidator::{InvalidationResult, SiblingTraversalMap};
use style::invalidation::element::relative_selector::RelativeSelectorInvalidator;
use style::selector_parser::SnapshotMap;
use style::stylist::Stylist;
use style::values::AtomIdent;

thread_local! {
    /// Whether the change that is looked at has marked anything.
    static MARKED: Cell<bool> = const { Cell::new(false) };
}

/// Marks everything that these changed elements mean for a `:has()` somewhere else. Returns whether
/// there was anything.
#[expect(unsafe_code)]
pub(crate) fn mark_changed(
    stylist: &Stylist,
    quirks_mode: QuirksMode,
    changed: &[ServoLayoutElement<'_>],
    snapshots: &SnapshotMap,
) -> bool {
    MARKED.set(false);
    let before = Snapshots::new(snapshots);
    for element in changed {
        // SAFETY: no styles are made yet, so no other thread looks at the page.
        let element = unsafe { element.dangerous_style_element() };
        let Some(snapshot) = snapshots.get(&element) else {
            continue;
        };
        if !element.has_data() {
            continue;
        }
        let state = snapshot
            .state
            .map_or(ElementState::empty(), |before| before ^ element.state());
        let invalidator = RelativeSelectorInvalidator {
            element,
            quirks_mode,
            snapshots: Some(&before),
            invalidated: mark,
            sibling_traversal_map: SiblingTraversalMap::default(),
        };
        invalidator.invalidate_relative_selectors_for_this(
            stylist,
            |element, scope, data, quirks_mode, collector| {
                let map = data.relative_selector_invalidation_map();
                if snapshot.class_changed || snapshot.id_changed {
                    // Which of its classes are new doesn't matter here. `add_dependency` leaves out
                    // everything that has the same answer as before.
                    let id_before = snapshot.id_attr();
                    for id in id_before.into_iter().chain(element.id()) {
                        for dependency in map.id_to_selector.get(id, quirks_mode).into_iter().flatten() {
                            collector.add_dependency(dependency, *element, scope);
                        }
                    }
                    let mut look = |class: &AtomIdent| {
                        for dependency in
                            map.class_to_selector.get(class, quirks_mode).into_iter().flatten()
                        {
                            collector.add_dependency(dependency, *element, scope);
                        }
                    };
                    snapshot.each_class(&mut look);
                    element.each_class(&mut look);
                }
                snapshot.each_attr_changed(|name| {
                    for dependency in
                        map.other_attribute_affecting_selectors.get(name).into_iter().flatten()
                    {
                        collector.add_dependency(dependency, *element, scope);
                    }
                });
                if !state.is_empty() {
                    map.state_affecting_selectors.lookup_with_additional(
                        *element,
                        quirks_mode,
                        None,
                        &[],
                        ElementState::empty(),
                        |dependency| {
                            if dependency.state.intersects(state) {
                                collector.add_dependency(&dependency.dep, *element, scope);
                            }
                            true
                        },
                    );
                }
            },
        );
    }
    MARKED.get()
}

/// Makes sure that the style system comes by here.
#[expect(unsafe_code)]
fn mark(element: ServoDangerousStyleElement<'_>, found: &InvalidationResult) {
    if !found.has_invalidated_self() &&
        !found.has_invalidated_descendants() &&
        !found.has_invalidated_siblings()
    {
        return;
    }
    MARKED.set(true);
    let mut above = Some(element);
    while let Some(element) = above {
        // SAFETY: as in `mark_changed`.
        unsafe { element.set_dirty_descendants() };
        above = element.traversal_parent();
    }
}
