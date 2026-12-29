/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: texts that end in three dots, because the line is too short
//! (`text-overflow: ellipsis`) or because only the first lines are shown (`-webkit-line-clamp`).
//!
//! Only the picture changes. The boxes stay as long as the whole text, because scripts compare
//! their `scrollWidth` and `scrollHeight` to find out whether something is hidden.

use std::sync::Arc;

use app_units::Au;
use malloc_size_of_derive::MallocSizeOf;
use style::Zero;
use style::properties::ComputedValues;
use style::values::computed::Overflow;
use style::values::specified::box_::DisplayInside;
use style::values::specified::text::TextOverflowSide;

use crate::flow::inline::text_run::FontInfo;
use crate::fragment_tree::{Fragment, PositioningFragment, TextFragment};
use crate::layout_box_base::IndependentFormattingContextLayoutResult;
use crate::style_ext::ComputedValuesExt;

/// What is painted of a text that doesn't show all of itself.
#[derive(Debug, MallocSizeOf)]
pub(crate) struct TextCut {
    /// Letters that end behind this place aren't painted.
    pub shown: Au,
    /// The dots behind the last letter, with how wide each is. Empty in everything behind them.
    pub dots: Vec<(u32, Au)>,
    /// Whether this counts only inside a box that shows its first lines. That box can lose its
    /// `-webkit-line-clamp` while the texts in it stay as they are.
    pub for_first_lines: bool,
}

/// Whether lines in a box with this style end in dots when they are too long.
pub(crate) fn ends_with_dots(style: &ComputedValues) -> bool {
    style.get_text().text_overflow.second != TextOverflowSide::Clip &&
        style.get_box().overflow_x != Overflow::Visible &&
        style.writing_mode.is_horizontal() &&
        style.writing_mode.is_bidi_ltr()
}

/// How many lines a box with this style shows, if not all of them.
pub(crate) fn shown_lines(style: &ComputedValues) -> Option<usize> {
    let style = style.get_box();
    if style.display.inside() != DisplayInside::WebkitBox {
        return None;
    }
    let lines = style.line_clamp.max_lines.lines_value()?;
    usize::try_from(lines.0).ok().filter(|lines| *lines > 0)
}

/// Ends the line in dots if it is wider than its box.
pub(crate) fn cut_long_line(line: &PositioningFragment) {
    cut_line(line, false);
}

/// Makes a box as high as its first lines, and ends the last one of them in dots.
pub(crate) fn show_first_lines(
    result: &mut IndependentFormattingContextLayoutResult,
    count: usize,
) {
    let mut lines = Vec::new();
    for (fragment, top) in result.fragments.fragments_and_block_starts() {
        collect_lines(fragment, top, &mut lines);
    }
    for (index, (line, bottom)) in lines.iter().enumerate() {
        let last = index + 1 == count && lines.len() > count;
        if last {
            result.content_block_size = *bottom;
            cut_line(line, true);
        } else {
            for (text, _) in texts(line) {
                let mut cut = text.cut.borrow_mut();
                if cut.as_ref().is_some_and(|cut| cut.for_first_lines) {
                    *cut = None;
                }
            }
        }
    }
}

/// All lines of a box from top to bottom, with where each one ends.
fn collect_lines(fragment: &Fragment, top: Au, lines: &mut Vec<(Arc<PositioningFragment>, Au)>) {
    let children = match fragment {
        Fragment::Positioning(line) if line.is_line_box() => {
            let height = line.base.rect().size.height;
            if !height.is_zero() {
                lines.push((line.clone(), top + height));
            }
            return;
        },
        Fragment::Positioning(other) => &other.children,
        Fragment::Box(inner) => {
            let style = inner.style();
            if style.get_box().display.inside() != DisplayInside::Flow ||
                style.establishes_block_formatting_context(inner.base.flags)
            {
                return;
            }
            &inner.children
        },
        _ => return,
    };
    for child in children {
        if let Some(place) = child.base().map(|base| base.rect().origin.y) {
            collect_lines(child, top + place, lines);
        }
    }
}

/// The texts of a line from left to right, with where each one begins.
fn texts(line: &PositioningFragment) -> Vec<(Arc<TextFragment>, Au)> {
    fn collect(children: &[Fragment], left: Au, found: &mut Vec<(Arc<TextFragment>, Au)>) {
        for child in children {
            match child {
                Fragment::Text(text) => {
                    found.push((text.clone(), left + text.base.rect().origin.x));
                },
                Fragment::Box(inner)
                    if inner.style().is_inline_box(inner.base.flags) => collect(
                    &inner.children,
                    left + inner.base.rect().origin.x,
                    found,
                ),
                _ => {},
            }
        }
    }
    let mut found = Vec::new();
    collect(&line.children, Au::zero(), &mut found);
    found.sort_by_key(|(_, left)| *left);
    found
}

fn cut_line(line: &PositioningFragment, for_first_lines: bool) {
    let width = line.base.rect().size.width;
    let texts = texts(line);
    // Text from right to left would need its dots on the other side.
    if texts.iter().any(|(text, _)| text.font_info.bidi_level.is_rtl()) {
        return;
    }
    let too_long = texts
        .iter()
        .any(|(text, left)| *left + text.visible_advance() > width);
    if !too_long && !for_first_lines {
        return;
    }

    let mut done = false;
    for (index, (text, left)) in texts.iter().enumerate() {
        let mut cut = TextCut {
            shown: Au::zero(),
            dots: Vec::new(),
            for_first_lines,
        };
        if !done {
            let dots = dots(&text.font_info);
            let room = width - *left - dots.iter().map(|(_, advance)| *advance).sum();
            let advance = text.visible_advance();
            let is_last = index + 1 == texts.len();
            if advance <= room && !(is_last && for_first_lines) {
                continue;
            }
            // The first letter of a line always stays.
            let first = text.glyphs.iter().flat_map(|slice| slice.glyphs()).next();
            if index == 0 && first.is_some_and(|first| first.advance() > room) {
                return;
            }
            cut.shown = advance.min(room).max(Au::zero());
            cut.dots = dots;
            done = true;
        }
        *text.cut.borrow_mut() = Some(cut);
    }
}

/// "…" in this font, or three dots if it has none.
fn dots(info: &FontInfo) -> Vec<(u32, Au)> {
    let glyph = |letter| {
        let index = info.font.glyph_index(letter)?;
        Some((index, Au::from_f64_px(info.font.glyph_h_advance(index))))
    };
    glyph('…')
        .map(|dots| vec![dots])
        .or_else(|| glyph('.').map(|dot| vec![dot; 3]))
        .unwrap_or_default()
}
