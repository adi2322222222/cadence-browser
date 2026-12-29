/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 29: `text-box`, which takes away the empty space above the first and below
//! the last line of a box, so that its letters sit exactly in the middle of a button.

use app_units::Au;
use fonts::FontMetrics;
use style::properties::ComputedValues;
use style::values::computed::text::{TextBoxEdge, TextBoxTrim};
use style::values::specified::text::{TextEdge, TextEdgeKeyword};

fn edges(style: &ComputedValues) -> TextEdge {
    match style.get_inherited_text().text_box_edge {
        TextBoxEdge::TextEdge(edges) => edges,
        TextBoxEdge::Auto => TextEdge {
            over: TextEdgeKeyword::Text,
            under: TextEdgeKeyword::Text,
        },
    }
}

/// How much goes away above the letters. `line` is the space between the start of the line and
/// its baseline.
pub(super) fn above_letters(style: &ComputedValues, font: &FontMetrics, line: Au) -> Au {
    if !style.get_text().text_box_trim.intersects(TextBoxTrim::TRIM_START) {
        return Au(0);
    }
    line - match edges(style).over {
        TextEdgeKeyword::Cap => font.cap_height,
        TextEdgeKeyword::Ex => font.x_height,
        _ => font.ascent,
    }
}

/// How much goes away below the letters. `line` is the space between the baseline and the end of
/// the line.
pub(super) fn below_letters(style: &ComputedValues, font: &FontMetrics, line: Au) -> Au {
    if !style.get_text().text_box_trim.intersects(TextBoxTrim::TRIM_END) {
        return Au(0);
    }
    line - match edges(style).under {
        TextEdgeKeyword::Alphabetic => Au(0),
        _ => font.descent,
    }
}
