/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: text in columns (`column-count`, `column-width`).
//!
//! The contents are laid out once, as one long column. Then the places are found where that
//! column can be cut, and each piece moves up and to the side.
//!
//! <https://drafts.csswg.org/css-multicol/>

use app_units::{Au, MAX_AU, MIN_AU};
use style::Zero;
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::values::computed::length::NonNegativeLengthPercentageOrNormal;
use style::values::computed::{BreakBetween, BreakWithin};
use style::values::generics::column::ColumnCount;
use style::values::generics::length::LengthPercentageOrAuto;
use style::values::specified::box_::DisplayInside;
use style::values::specified::column::ColumnFill;

use crate::fragment_tree::{BoxFragment, Fragment, FragmentChildren};
use crate::geom::{PhysicalPoint, PhysicalRect};
use crate::sizing::{ContentSizes, SizeConstraint};
use crate::style_ext::ComputedValuesExt;

/// Boxes may overlap this much and still be cut apart. Heights of lines are rounded.
const OVERLAP: Au = Au(60);

/// How many lines of a paragraph have to be in a column before the next one begins. This is the
/// default for `orphans`. Browsers don't hold on to the one for `widows` in columns.
const LINES: usize = 2;

/// The columns of a box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Columns {
    pub count: usize,
    pub width: Au,
    gap: Au,
    /// No column is higher than this.
    highest: Option<Au>,
    /// Whether every column is filled before the next one begins.
    fill: bool,
    from_right: bool,
}

/// A part of the long column that can't be cut.
#[derive(Clone, Copy, Debug)]
struct Piece {
    top: Au,
    bottom: Au,
    /// Whether the piece has to begin a column.
    forced: bool,
    /// If the piece is a line: the number of its paragraph, and the line's place in it.
    line: Option<(usize, usize)>,
}

impl Columns {
    /// The columns that remain under something that goes across.
    pub(crate) fn below(&self, height: Au) -> Self {
        Self {
            highest: self.highest.map(|highest| (highest - height).max(Au::zero())),
            ..*self
        }
    }
}

fn gap(style: &ComputedValues, width: Au) -> Au {
    match &style.get_position().column_gap {
        NonNegativeLengthPercentageOrNormal::LengthPercentage(gap) => gap.0.to_used_value(width),
        NonNegativeLengthPercentageOrNormal::Normal => {
            style.get_font().font_size.computed_size().into()
        },
    }
}

fn wanted(style: &ComputedValues) -> Option<(Option<usize>, Option<Au>)> {
    let column = style.get_column();
    if !column.is_multicol() || !style.writing_mode.is_horizontal() {
        return None;
    }
    let count = match column.column_count {
        ColumnCount::Integer(count) => usize::try_from(count.0).ok(),
        ColumnCount::Auto => None,
    };
    let width = match &column.column_width {
        LengthPercentageOrAuto::LengthPercentage(width) => Some(Au::from(width.0)),
        LengthPercentageOrAuto::Auto => None,
    };
    Some((count, width))
}

/// The columns of a box with this style and size, if it has any.
pub(crate) fn columns(
    style: &ComputedValues,
    width: Au,
    height: SizeConstraint,
) -> Option<Columns> {
    let (count, wanted_width) = wanted(style)?;
    let gap = gap(style, width);
    let that_fit = wanted_width.map(|wanted| {
        let step = (wanted + gap).max(Au(1));
        usize::try_from((width + gap).0 / step.0).unwrap_or(1)
    });
    let count = match (count, that_fit) {
        (Some(count), Some(fit)) => count.min(fit),
        (Some(count), None) => count,
        (None, Some(fit)) => fit,
        (None, None) => 1,
    }
    .clamp(1, 1000);
    let (highest, definite) = match height {
        SizeConstraint::Definite(height) => (Some(height), true),
        SizeConstraint::MinMax(_, height) => (height, false),
    };
    let of = i32::try_from(count).unwrap_or(1);
    Some(Columns {
        count,
        width: ((width - gap * (of - 1)) / of).max(Au::zero()),
        gap,
        highest,
        fill: definite && style.get_column().column_fill == ColumnFill::Auto,
        from_right: !style.writing_mode.is_bidi_ltr(),
    })
}

/// How wide a box with columns wants to be, from how wide its contents want to be.
pub(crate) fn content_sizes(style: &ComputedValues, sizes: ContentSizes) -> ContentSizes {
    let Some((count, width)) = wanted(style) else {
        return sizes;
    };
    let count = i32::try_from(count.unwrap_or(1)).unwrap_or(1);
    let gaps = gap(style, Au::zero()) * (count - 1);
    let width = width.unwrap_or_default();
    ContentSizes {
        min_content: if width.is_zero() {
            sizes.min_content * count + gaps
        } else {
            sizes.min_content.min(width)
        },
        max_content: sizes.max_content.max(width) * count + gaps,
    }
}

/// Moves the contents into their columns. Returns how high the columns are.
pub(crate) fn fill(columns: &Columns, fragments: &mut FragmentChildren, height: Au) -> Au {
    let FragmentChildren::Logical(children) = fragments;
    let even = height / i32::try_from(columns.count).unwrap_or(1);
    let mut pieces = Vec::new();
    let placed: Vec<_> = children
        .iter()
        .map(|child| (&child.fragment, child.logical_rect.start_corner.block))
        .collect();
    collect_children(&placed, even, &mut pieces);
    if let Some(last) = pieces.last_mut() {
        last.0.bottom = last.0.bottom.max(height);
    }
    let pieces = join(pieces);
    let (starts, highest) = divide(columns, &pieces);

    let places = Places {
        columns,
        starts: &starts,
        height: highest,
        even,
    };
    for child in children {
        let start = &mut child.logical_rect.start_corner;
        let top = start.block;
        let (right, up) = places.shift(border_top(&child.fragment, top));
        start.inline += right;
        start.block -= up;
        if let Fragment::Box(inner) = &child.fragment {
            child.logical_rect.size.block =
                places.cut(top, up, inner.base.home_rect().size.height);
        }
        places.move_children(&child.fragment, top, (right, up));
    }
    highest
}

fn is_line(fragment: &Fragment) -> bool {
    matches!(fragment, Fragment::Positioning(line)
        if line.is_line_box() && !line.base.home_rect().size.height.is_zero())
}

fn is_marker(fragment: &Fragment) -> bool {
    fragment.base().and_then(|base| base.tag).is_some_and(|tag| {
        tag.pseudo_element_chain.innermost() == Some(PseudoElement::Marker)
    })
}

/// Where the border of a fragment begins if its contents begin at `top`.
fn border_top(fragment: &Fragment, top: Au) -> Au {
    match fragment {
        Fragment::Box(inner) | Fragment::Float(inner) => {
            top - inner.sides.padding.top - inner.sides.border.top
        },
        _ => top,
    }
}

/// Whether the long column can be cut right above this fragment.
fn may_cut(fragment: &Fragment, before: Option<&Fragment>) -> bool {
    let avoids = |value: BreakBetween| {
        matches!(value, BreakBetween::Avoid | BreakBetween::AvoidColumn)
    };
    if let Fragment::Box(inner) = fragment &&
        avoids(inner.style().get_box().break_before)
    {
        return false;
    }
    if let Some(Fragment::Box(before)) = before &&
        avoids(before.style().get_box().break_after)
    {
        return false;
    }
    true
}

fn is_out_of_flow(fragment: &Fragment) -> bool {
    match fragment {
        Fragment::Box(inner) => inner.style().get_box().position.is_absolutely_positioned(),
        Fragment::LayoutRoot(..) | Fragment::AbsoluteOrFixedPositionedPlaceholder(..) => true,
        _ => false,
    }
}

/// The contents of a box that can be cut, or nothing if it stays in one piece.
fn contents<'a>(fragment: &'a Fragment, even: Au) -> Option<&'a [Fragment]> {
    match fragment {
        Fragment::Positioning(other) if !other.is_line_box() => Some(&other.children),
        Fragment::Box(inner) => is_cut(inner, even).then_some(&inner.children),
        _ => None,
    }
}

fn is_cut(inner: &BoxFragment, even: Au) -> bool {
    let style = inner.style();
    let box_style = style.get_box();
    if box_style.display.inside() != DisplayInside::Flow ||
        matches!(box_style.break_inside, BreakWithin::Avoid | BreakWithin::AvoidColumn) ||
        style.establishes_block_formatting_context(inner.base.flags)
    {
        return false;
    }
    // The border and the background of a box aren't cut, so a small box stays whole.
    let border = inner.sides.border;
    let background = style.get_background();
    let is_decorated = !border.top.is_zero() ||
        !border.bottom.is_zero() ||
        !border.left.is_zero() ||
        !border.right.is_zero() ||
        !style
            .resolve_color(&background.background_color)
            .alpha
            .is_zero() ||
        background
            .background_image
            .0
            .iter()
            .any(|image| !matches!(image, style::values::computed::Image::None));
    !is_decorated || inner.base.home_rect().size.height > even
}

fn collect_children(children: &[(&Fragment, Au)], even: Au, pieces: &mut Vec<(Piece, bool)>) {
    let mut before: Option<&Fragment> = None;
    let paragraph = pieces.len();
    let mut lines = 0;
    for (child, top) in children {
        if is_out_of_flow(child) || is_marker(child) {
            continue;
        }
        let may_cut = may_cut(child, before) && before.is_some();
        let forced_after = matches!(before, Some(Fragment::Box(before))
            if is_forced(before.style().get_box().break_after));
        let from = pieces.len();
        collect(child, *top, may_cut || forced_after, even, pieces);
        if forced_after && let Some((piece, _)) = pieces.get_mut(from) {
            piece.forced = true;
        }
        if is_line(child) && let Some((piece, _)) = pieces.get_mut(from) {
            piece.line = Some((paragraph, lines));
            lines += 1;
        }
        before = Some(child);
    }
}

fn is_forced(value: BreakBetween) -> bool {
    matches!(value, BreakBetween::Always | BreakBetween::Column)
}

fn collect(
    fragment: &Fragment,
    top: Au,
    cut: bool,
    even: Au,
    pieces: &mut Vec<(Piece, bool)>,
) {
    let height = fragment
        .base()
        .map(|base| base.home_rect().size.height)
        .unwrap_or_default();
    let begins = border_top(fragment, top);
    let ends = match fragment {
        Fragment::Box(inner) | Fragment::Float(inner) => {
            top + height + inner.sides.padding.bottom + inner.sides.border.bottom
        },
        _ => top + height,
    };
    let forced_before = matches!(fragment, Fragment::Box(inner)
        if is_forced(inner.style().get_box().break_before));
    let piece = |top, bottom, forced| Piece {
        top,
        bottom,
        forced,
        line: None,
    };
    let Some(children) = contents(fragment, even) else {
        pieces.push((piece(begins, ends, forced_before), cut || forced_before));
        return;
    };
    pieces.push((piece(begins, begins, forced_before), cut || forced_before));
    let placed: Vec<_> = children
        .iter()
        .filter_map(|child| Some((child, top + child.base()?.home_rect().origin.y)))
        .collect();
    collect_children(&placed, even, pieces);
    pieces.push((piece(ends, ends, false), false));
}

/// Joins what can't be cut apart.
fn join(pieces: Vec<(Piece, bool)>) -> Vec<Piece> {
    let mut joined: Vec<Piece> = Vec::new();
    let mut bottom = MIN_AU;
    for (piece, cut) in pieces {
        match joined.last_mut() {
            Some(last) if !cut || (piece.top + OVERLAP < bottom && !piece.forced) => {
                last.bottom = last.bottom.max(piece.bottom);
            },
            _ => joined.push(piece),
        }
        bottom = bottom.max(piece.bottom);
    }
    joined
}

/// Finds the lowest height with which everything fits. Returns where each column begins in the
/// long one, and how high the columns are.
fn divide(columns: &Columns, pieces: &[Piece]) -> (Vec<Au>, Au) {
    let Some(last) = pieces.last() else {
        return (vec![Au::zero()], Au::zero());
    };
    let mut enough = last.bottom.max(Au::zero());
    let mut too_low = Au::zero();
    if !columns.fill {
        while enough.0 - too_low.0 > 1 {
            let middle = Au(too_low.0 + (enough.0 - too_low.0) / 2);
            let (starts, highest) = cut_at(pieces, middle, columns.count);
            if starts.len() <= columns.count && highest <= middle {
                enough = middle;
            } else {
                too_low = middle;
            }
        }
    }
    if let Some(highest) = columns.highest {
        enough = if columns.fill { highest } else { enough.min(highest) };
    }
    cut_at(pieces, enough, usize::MAX)
}

/// Fills columns of this height one after the other, and gives up after `count` of them.
fn cut_at(pieces: &[Piece], height: Au, count: usize) -> (Vec<Au>, Au) {
    let mut starts = vec![Au::zero()];
    let mut highest = Au::zero();
    let mut first = 0;
    let mut start = Au::zero();
    while starts.len() <= count {
        let full = (first + 1..pieces.len())
            .find(|index| pieces[*index].forced || pieces[*index].bottom - start > height);
        let cut = full.map(|full| {
            if pieces[full].forced {
                return Some(full);
            }
            (first + 1..=full)
                .rev()
                .find(|cut| leaves_lines(pieces, first, *cut))
        });
        let next = match cut {
            None => pieces.len(),
            Some(Some(cut)) => cut,
            // Too few lines fit. A higher column is better, if it can be higher.
            Some(None) if count < usize::MAX => return (starts, MAX_AU),
            Some(None) => full.unwrap_or(pieces.len()),
        };
        for piece in &pieces[first..next] {
            highest = highest.max(piece.bottom - start);
        }
        let Some(piece) = pieces.get(next) else {
            break;
        };
        first = next;
        start = piece.top;
        starts.push(start);
    }
    (starts, highest)
}

/// Whether a column that begins with one piece can end before another one.
fn leaves_lines(pieces: &[Piece], first: usize, cut: usize) -> bool {
    let Some((paragraph, line)) = pieces[cut].line else {
        return true;
    };
    let first_line = match pieces[first].line {
        Some((same, line)) if same == paragraph => line,
        _ => 0,
    };
    line - first_line >= LINES
}

struct Places<'a> {
    columns: &'a Columns,
    starts: &'a [Au],
    height: Au,
    even: Au,
}

impl Places<'_> {
    /// How far to the side and up something goes that begins here in the long column.
    fn shift(&self, top: Au) -> (Au, Au) {
        let column = self
            .starts
            .iter()
            .rposition(|start| *start <= top)
            .unwrap_or(0);
        let right = (self.columns.width + self.columns.gap) * i32::try_from(column).unwrap_or(0);
        (right, self.starts[column])
    }

    /// The height of a box, which ends where its column ends.
    fn cut(&self, top: Au, up: Au, height: Au) -> Au {
        height.min((self.height - (top - up)).max(Au::zero()))
    }

    /// Moves the contents of a box that itself went `moved` to the side and up.
    fn move_children(&self, fragment: &Fragment, top: Au, moved: (Au, Au)) {
        let children = match fragment {
            Fragment::Positioning(other) if !other.is_line_box() => &other.children,
            Fragment::Box(inner)
                if inner.style().get_box().display.inside() == DisplayInside::Flow &&
                    !inner
                        .style()
                        .establishes_block_formatting_context(inner.base.flags) =>
            {
                &inner.children
            },
            _ => return,
        };
        let is_whole = contents(fragment, self.even).is_none();
        for child in children {
            let Some(base) = child.base() else { continue };
            let home = base.home_rect();
            let child_top = top + home.origin.y;
            let (right, up) = if is_whole || is_out_of_flow(child) || is_marker(child) {
                moved
            } else {
                self.shift(border_top(child, child_top))
            };
            let side = if self.columns.from_right {
                moved.0 - right
            } else {
                right - moved.0
            };
            let mut size = home.size;
            if !is_whole && matches!(child, Fragment::Box(..)) && !is_out_of_flow(child) {
                size.height = self.cut(child_top, up, size.height);
            }
            base.move_from_home(PhysicalRect::new(
                PhysicalPoint::new(home.origin.x + side, home.origin.y - (up - moved.1)),
                size,
            ));
            child.clear_scrollable_overflow();
            self.move_children(child, child_top, (right, up));
        }
        fragment.clear_scrollable_overflow();
    }
}
