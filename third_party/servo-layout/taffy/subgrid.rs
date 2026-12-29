/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: `grid-template-rows: subgrid` and `grid-template-columns: subgrid`.
//!
//! Taffy lays out one grid at a time and doesn't know subgrids. So a grid with subgrids in it is
//! laid out several times, and in between the sizes of the tracks go from one to the other:
//!
//! 1. Columns: each subgrid first gets the same column rules as its parent, which shows how wide
//!    its content wants the columns. The parent's columns become at least that wide, and then each
//!    subgrid gets the finished columns.
//! 2. Rows: each subgrid is laid out with rows as high as its content. A row that several subgrids
//!    share becomes as high as the highest of them.
//!
//! Before that, each subgrid gets the names that the lines have in its parent.
//!
//! <https://drafts.csswg.org/css-grid-2/#subgrids>

use malloc_size_of_derive::MallocSizeOf;
use style::OwnedSlice;
use style::properties::ComputedValues;
use style::values::computed::{
    GridTemplateComponent, Length, LengthPercentage, TrackSize,
};
use style::values::CustomIdent;
use style::values::generics::grid::{
    GenericTrackList, LineNameListValue, RepeatCount, TrackBreadth, TrackListValue,
};
use style::values::specified::position::{GridTemplateAreas, TemplateAreas, TemplateAreasArc};
use style::values::specified::align::{AlignFlags, ContentDistribution};

use super::layout::TaffyContainerContext;
use super::{DUMMY_NODE_ID, SpecificTaffyGridInfo, TaffyContainer, TaffyItemBoxInner, stylo};
use crate::containing_block::ContainingBlock;
use crate::context::LayoutContext;
use crate::fragment_tree::SpecificLayoutInfo;
use crate::positioned::PositioningContext;

/// What a subgrid knows about the tracks of its parent.
#[derive(Clone, Debug, Default, MallocSizeOf)]
pub(crate) struct ParentTracks {
    rows: AxisTracks,
    columns: AxisTracks,
    #[ignore_malloc_size_of = "Short, and gone after the layout"]
    row_names: Names,
    #[ignore_malloc_size_of = "Short, and gone after the layout"]
    column_names: Names,
}

/// The names of each line, beginning with the one before the first track.
type Names = Vec<Vec<CustomIdent>>;

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Rows,
    Columns,
}

#[derive(Clone, Debug, Default, MallocSizeOf)]
enum AxisTracks {
    /// Nothing yet. The subgrid keeps its content in tracks of its own.
    #[default]
    Unknown,
    /// The rules of the parent, to find out how large the content wants the tracks.
    Rules(#[ignore_malloc_size_of = "Short, and gone after the layout"] Vec<TrackSize>, #[ignore_malloc_size_of = "Short"] stylo::Gap),
    /// The finished sizes in pixels.
    Sizes(Vec<f32>, #[ignore_malloc_size_of = "Short"] stylo::Gap),
}

fn is_subgrid(template: &GridTemplateComponent) -> bool {
    matches!(template, GridTemplateComponent::Subgrid(..))
}

fn pixels(size: f32) -> TrackBreadth<LengthPercentage> {
    TrackBreadth::Breadth(LengthPercentage::new_length(Length::new(size)))
}

fn template(tracks: impl Iterator<Item = TrackSize>, names: &Names) -> GridTemplateComponent {
    let values: Vec<_> = tracks.map(TrackListValue::TrackSize).collect();
    let line_names: Vec<OwnedSlice<_>> = (0..=values.len())
        .map(|line| names.get(line).cloned().unwrap_or_default().into())
        .collect();
    GridTemplateComponent::TrackList(Box::new(GenericTrackList {
        auto_repeat_index: usize::MAX,
        line_names: line_names.into(),
        values: values.into(),
    }))
}

impl AxisTracks {
    fn apply(
        &self,
        own_template: &mut GridTemplateComponent,
        own_gap: &mut stylo::Gap,
        alignment: &mut ContentDistribution,
        names: &Names,
    ) {
        let GridTemplateComponent::Subgrid(own_names) = &*own_template else {
            return;
        };
        let mut names = names.clone();
        add_names(&mut names, &own_names.line_names);
        let gap = match self {
            Self::Unknown => {
                *own_template = GridTemplateComponent::None;
                None
            },
            Self::Rules(rules, gap) => {
                *own_template = template(rules.iter().cloned(), &names);
                Some(gap)
            },
            Self::Sizes(sizes, gap) => {
                *own_template = template(
                    sizes
                        .iter()
                        .map(|size| TrackSize::Breadth(pixels(*size))),
                    &names,
                );
                Some(gap)
            },
        };
        if let Some(gap) = gap &&
            matches!(own_gap, stylo::Gap::Normal)
        {
            *own_gap = gap.clone();
        }
        // Tracks must not grow to fill the subgrid, neither while they are measured nor later.
        *alignment = ContentDistribution::new(AlignFlags::START);
    }

    /// The number of tracks, if it is known already.
    fn count(&self) -> Option<u32> {
        match self {
            Self::Unknown => None,
            Self::Rules(rules, _) => Some(rules.len() as u32),
            Self::Sizes(sizes, _) => Some(sizes.len() as u32),
        }
    }
}

fn add_names(names: &mut Names, own_names: &[LineNameListValue<i32>]) {
    let mut line = 0;
    let mut add = |own: &OwnedSlice<CustomIdent>| {
        if let Some(names) = names.get_mut(line) {
            names.extend(own.iter().cloned());
        }
        line += 1;
    };
    for value in own_names {
        match value {
            LineNameListValue::LineNames(own) => add(own),
            LineNameListValue::Repeat(repeat) => {
                if let RepeatCount::Number(times) = repeat.count {
                    for _ in 0..times {
                        repeat.line_names.iter().for_each(&mut add);
                    }
                }
            },
        }
    }
}

/// The names of all lines of a grid that isn't a subgrid (or not any more).
fn line_names(style: &ComputedValues, axis: Axis, count: usize) -> Names {
    let mut names = vec![Vec::new(); count + 1];
    let position = style.get_position();
    let template = match axis {
        Axis::Rows => &position.grid_template_rows,
        Axis::Columns => &position.grid_template_columns,
    };
    let GridTemplateComponent::TrackList(list) = template else {
        return names;
    };
    let mut line = 0;
    let mut add = |line: usize, names_of_lines: &[OwnedSlice<CustomIdent>]| {
        for (index, own) in names_of_lines.iter().enumerate() {
            if let Some(names) = names.get_mut(line + index) {
                names.extend(own.iter().cloned());
            }
        }
    };
    for (value, names_before) in list.values.iter().zip(list.line_names.iter()) {
        add(line, std::slice::from_ref(names_before));
        match value {
            TrackListValue::TrackSize(_) => line += 1,
            TrackListValue::TrackRepeat(repeat) => {
                let RepeatCount::Number(times) = repeat.count else {
                    return names;
                };
                for _ in 0..times {
                    add(line, &repeat.line_names);
                    line += repeat.track_sizes.len();
                }
            },
        }
    }
    if let Some(last) = list.line_names.get(list.values.len()) {
        add(line, std::slice::from_ref(last));
    }
    names
}

/// The names that the lines of a subgrid in `range` have in its parent. The areas of the parent
/// give names to lines, too, and an area that is only partly in the subgrid ends at its edge.
fn names_in_range(style: &ComputedValues, axis: Axis, range: &std::ops::Range<usize>) -> Names {
    let mut names = line_names(style, axis, range.end)[range.start.min(range.end)..].to_vec();
    if let GridTemplateAreas::Areas(areas) = &style.get_position().grid_template_areas {
        for area in areas.0.areas.iter() {
            let lines = match axis {
                Axis::Rows => &area.rows,
                Axis::Columns => &area.columns,
            };
            // Lines are counted from 1.
            let start = (lines.start as usize - 1).max(range.start);
            let end = (lines.end as usize - 1).min(range.end);
            if start >= end {
                continue;
            }
            for (line, edge) in [(start, "start"), (end, "end")] {
                let name = format!("{}-{edge}", area.name);
                names[line - range.start].push(CustomIdent(name.as_str().into()));
            }
        }
    }
    names
}

/// A subgrid can't have more tracks than its parent gives it, whatever its own areas say.
fn cut_areas(areas: &mut GridTemplateAreas, rows: Option<u32>, columns: Option<u32>) {
    let GridTemplateAreas::Areas(own) = &*areas else {
        return;
    };
    let rows = rows.unwrap_or(u32::MAX);
    let columns = columns.unwrap_or(u32::MAX);
    if own.0.strings.len() as u32 <= rows && own.0.width <= columns {
        return;
    }
    let kept: Vec<_> = own
        .0
        .areas
        .iter()
        .filter(|area| area.rows.start <= rows && area.columns.start <= columns)
        .map(|area| {
            let mut area = area.clone();
            area.rows.end = area.rows.end.min(rows.saturating_add(1));
            area.columns.end = area.columns.end.min(columns.saturating_add(1));
            area
        })
        .collect();
    let strings: Vec<_> = own.0.strings.iter().take(rows as usize).cloned().collect();
    *areas = match kept.is_empty() {
        true => GridTemplateAreas::None,
        false => GridTemplateAreas::Areas(TemplateAreasArc(servo_arc::Arc::new(TemplateAreas {
            areas: kept.into(),
            strings: strings.into(),
            width: own.0.width.min(columns),
        }))),
    };
}

impl TaffyContainer {
    /// The style that a subgrid is laid out with, or `None` if this grid isn't one.
    pub(super) fn style_as_subgrid(&self, style: &ComputedValues) -> Option<ComputedValues> {
        let position = style.get_position();
        if !is_subgrid(&position.grid_template_rows) && !is_subgrid(&position.grid_template_columns)
        {
            return None;
        }
        let tracks = self.parent_tracks.borrow();
        let mut style = style.clone();
        let position = style.mutate_position();
        tracks.rows.apply(
            &mut position.grid_template_rows,
            &mut position.row_gap,
            &mut position.align_content,
            &tracks.row_names,
        );
        tracks.columns.apply(
            &mut position.grid_template_columns,
            &mut position.column_gap,
            &mut position.justify_content,
            &tracks.column_names,
        );
        cut_areas(
            &mut position.grid_template_areas,
            tracks.rows.count(),
            tracks.columns.count(),
        );
        Some(style)
    }

    /// The places in `self.children` of all subgrids, each with its number among the items that
    /// Taffy reports, and whether it shares the rows and the columns.
    fn subgrids(&self) -> Vec<Subgrid> {
        let mut item = 0;
        let mut subgrids = Vec::new();
        for (child, child_box) in self.children.iter().enumerate() {
            let child_box = child_box.borrow();
            let TaffyItemBoxInner::InFlowBox(context) = &child_box.taffy_level_box else {
                continue;
            };
            if context.grid().is_some() {
                let position = context.style().get_position();
                let shares_rows = is_subgrid(&position.grid_template_rows);
                let shares_columns = is_subgrid(&position.grid_template_columns);
                if shares_rows || shares_columns {
                    subgrids.push(Subgrid {
                        child,
                        item,
                        shares_rows,
                        shares_columns,
                    });
                }
            }
            item += 1;
        }
        subgrids
    }

    fn tell_subgrid(&self, subgrid: &Subgrid, tell: impl FnOnce(&mut ParentTracks)) {
        let child_box = self.children[subgrid.child].borrow();
        if let TaffyItemBoxInner::InFlowBox(context) = &child_box.taffy_level_box &&
            let Some(grid) = context.grid()
        {
            tell(&mut grid.parent_tracks.borrow_mut());
            context.base.clear_fragments_and_dirty_fragment_cache();
            *context.base.cached_inline_content_size.borrow_mut() = None;
        }
    }

    /// Margin, border and padding before and after the tracks of a subgrid.
    fn edges(
        &self,
        subgrid: &Subgrid,
        axis: Axis,
        containing_block: &ContainingBlock,
    ) -> (f32, f32) {
        let child_box = self.children[subgrid.child].borrow();
        let TaffyItemBoxInner::InFlowBox(context) = &child_box.taffy_level_box else {
            return (0., 0.);
        };
        let pbm = context.layout_style().padding_border_margin(containing_block);
        let edges = pbm.padding + pbm.border;
        let margin = pbm.margin.map(|margin| margin.auto_is(app_units::Au::default));
        let (start, end) = match axis {
            Axis::Rows => (
                edges.block_start + margin.block_start,
                edges.block_end + margin.block_end,
            ),
            Axis::Columns => (
                edges.inline_start + margin.inline_start,
                edges.inline_end + margin.inline_end,
            ),
        };
        (start.to_f32_px(), end.to_f32_px())
    }

    /// By how much the gap between the columns of a subgrid is narrower than that of this grid.
    fn gap_difference(&self, subgrid: &Subgrid, gap: &stylo::Gap) -> f32 {
        let pixels = |gap: &stylo::Gap| match gap {
            stylo::Gap::LengthPercentage(gap) => gap.0.to_length().map(|length| length.px()),
            stylo::Gap::Normal => None,
        };
        let child_box = self.children[subgrid.child].borrow();
        let own_gap = &child_box.style.get_position().column_gap;
        match pixels(own_gap) {
            Some(own_gap) => pixels(gap).unwrap_or(0.) - own_gap,
            None => 0.,
        }
    }

    fn is_subgrid(&self, axis: Axis) -> bool {
        let position = self.style.get_position();
        is_subgrid(match axis {
            Axis::Rows => &position.grid_template_rows,
            Axis::Columns => &position.grid_template_columns,
        })
    }

    /// Whether there are more subgrids inside of a subgrid.
    fn has_subgrids(&self, subgrid: &Subgrid) -> bool {
        let child_box = self.children[subgrid.child].borrow();
        match &child_box.taffy_level_box {
            TaffyItemBoxInner::InFlowBox(context) => context
                .grid()
                .is_some_and(|grid| !grid.subgrids().is_empty()),
            _ => false,
        }
    }

    /// Whether something that isn't a subgrid is in several rows of this subgrid.
    fn fills_several_rows(&self, subgrid: &Subgrid) -> bool {
        let child_box = self.children[subgrid.child].borrow();
        let TaffyItemBoxInner::InFlowBox(context) = &child_box.taffy_level_box else {
            return false;
        };
        let Some(grid) = context.grid() else {
            return false;
        };
        let subgrids = grid.subgrids();
        if subgrids
            .iter()
            .any(|subgrid| subgrid.shares_rows && grid.fills_several_rows(subgrid))
        {
            return true;
        }
        grid.children.iter().enumerate().any(|(child, child_box)| {
            !subgrids
                .iter()
                .any(|subgrid| subgrid.child == child && subgrid.shares_rows) &&
                fills_several_rows(&child_box.borrow().style)
        })
    }

    fn has_areas(&self, subgrid: &Subgrid) -> bool {
        let child_box = self.children[subgrid.child].borrow();
        !matches!(
            child_box.style.get_position().grid_template_areas,
            GridTemplateAreas::None
        )
    }

    /// Finds the tracks that this grid shares with its subgrids and tells the subgrids. Returns the
    /// style that this grid has to be laid out with, if its own one doesn't fit any more.
    pub(super) fn share_tracks(
        &self,
        layout_context: &LayoutContext,
        content_box_size_override: &ContainingBlock,
        style: &ComputedValues,
        input: taffy::LayoutInput,
    ) -> Option<ComputedValues> {
        let subgrids = self.subgrids();
        if subgrids.is_empty() {
            return None;
        }

        let lay_out = |style: &ComputedValues| -> Option<Tracks> {
            let mut context = TaffyContainerContext {
                layout_context,
                positioning_context: &mut PositioningContext::default(),
                content_box_size_override,
                style,
                fragment_flags: self.fragment_flags,
                source_child_nodes: &self.children,
                specific_layout_info: None,
                child_specific_layout_infos: vec![None; self.children.len()],
            };
            taffy::compute_grid_layout(&mut context, DUMMY_NODE_ID, input);
            Some(Tracks {
                own: grid_info(context.specific_layout_info)?,
                subgrids: subgrids
                    .iter()
                    .map(|subgrid| {
                        grid_info(context.child_specific_layout_infos[subgrid.child].take())
                    })
                    .collect(),
            })
        };

        for subgrid in &subgrids {
            self.tell_subgrid(subgrid, |tracks| *tracks = ParentTracks::default());
        }

        let mut own_style: Option<ComputedValues> = None;
        if subgrids.iter().any(|subgrid| subgrid.shares_columns) {
            let gap = style.get_position().column_gap.clone();
            let mut tracks = lay_out(style)?;
            let implicit = tracks.own.info.columns.negative_implicit_tracks != 0;
            if let Some(rules) = all_tracks(style, Axis::Columns, tracks.own.info.columns.positions.len()) &&
                !implicit &&
                rules.iter().any(depends_on_content)
            {
                for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_columns) {
                    let range = subgrid.columns(&tracks);
                    let names = names_in_range(style, Axis::Columns, &range);
                    if let Some(rules) = rules.get(range) {
                        self.tell_subgrid(subgrid, |tracks| {
                            tracks.columns = AxisTracks::Rules(rules.to_vec(), gap.clone());
                            tracks.column_names = names;
                        });
                    }
                }
                tracks = lay_out(style)?;
                let mut wanted = vec![0_f32; rules.len()];
                for (subgrid, info) in subgrids.iter().zip(&tracks.subgrids) {
                    if let Some(info) = info &&
                        subgrid.shares_columns &&
                        let Some(wanted) = wanted.get_mut(subgrid.columns(&tracks))
                    {
                        let mut sizes: Vec<f32> = sizes(&info.info.columns).collect();
                        let (start, end) = self.edges(subgrid, Axis::Columns, content_box_size_override);
                        let less = self.gap_difference(subgrid, &gap);
                        for size in &mut sizes {
                            *size -= less;
                        }
                        change_edges(&mut sizes, start + less / 2., end + less / 2.);
                        raise(wanted, sizes.into_iter());
                    }
                }
                let names = line_names(style, Axis::Columns, rules.len());
                let rules = rules.into_iter().zip(wanted).map(|(rule, wanted)| {
                    match depends_on_content(&rule) {
                        true => at_least(rule, wanted),
                        false => rule,
                    }
                });
                let mut changed = style.clone();
                changed.mutate_position().grid_template_columns = template(rules, &names);
                tracks = lay_out(&changed)?;
                own_style = Some(changed);
            }
            let own_sizes: Vec<f32> = sizes(&tracks.own.info.columns).collect();
            for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_columns) {
                let range = subgrid.columns(&tracks);
                let names = names_in_range(style, Axis::Columns, &range);
                if let Some(sizes) = own_sizes.get(range) {
                    let mut sizes = sizes.to_vec();
                    // The padding of the subgrid is inside the outer columns, and a narrower gap of
                    // its own makes its columns wider.
                    let (start, end) = self.edges(subgrid, Axis::Columns, content_box_size_override);
                    let more = self.gap_difference(subgrid, &gap);
                    for size in &mut sizes {
                        *size += more;
                    }
                    change_edges(&mut sizes, -start - more / 2., -end - more / 2.);
                    self.tell_subgrid(subgrid, |tracks| {
                        tracks.columns = AxisTracks::Sizes(sizes, gap.clone());
                        tracks.column_names = names;
                    });
                }
            }
        }

        if subgrids.iter().any(|subgrid| subgrid.shares_rows) {
            let gap = style.get_position().row_gap.clone();
            let columns_style = own_style;
            let own_style = columns_style.as_ref().unwrap_or(style);
            let mut tracks = lay_out(own_style)?;
            // With areas or named lines, a subgrid has to know its place before it can put its
            // content into the right rows.
            let mut has_names = false;
            for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_rows) {
                let range = subgrid.rows(&tracks);
                let names = names_in_range(style, Axis::Rows, &range);
                if names.iter().any(|names| !names.is_empty()) || self.has_areas(subgrid) {
                    has_names = true;
                }
                let rules = vec![TrackSize::Breadth(TrackBreadth::Auto); range.len()];
                self.tell_subgrid(subgrid, |tracks| {
                    tracks.rows = AxisTracks::Rules(rules, gap.clone());
                    tracks.row_names = names;
                });
            }

            // Tells the subgrids how high the rows really are. Their padding is inside of them.
            let tell_finished_rows = |tracks: &Tracks| {
                let finished: Vec<f32> = sizes(&tracks.own.info.rows).collect();
                for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_rows) {
                    if let Some(sizes) = finished.get(subgrid.rows(tracks)) {
                        let mut sizes = sizes.to_vec();
                        let (start, end) =
                            self.edges(subgrid, Axis::Rows, content_box_size_override);
                        change_edges(&mut sizes, -start, -end);
                        self.tell_subgrid(subgrid, |tracks| {
                            tracks.rows = AxisTracks::Sizes(sizes, gap.clone())
                        });
                    }
                }
            };

            let own_rows = &tracks.own.info.rows;
            let mut rules = all_tracks(own_style, Axis::Rows, own_rows.positions.len());
            if own_rows.negative_implicit_tracks != 0 {
                rules = None;
            }
            if let Some(rules) = &rules &&
                !rules.iter().any(row_depends_on_content)
            {
                // The rows are finished already, as in a subgrid of a subgrid.
                tell_finished_rows(&tracks);
                return columns_style;
            }
            // Rows like `0fr` are only as high as the free space, which would squeeze the subgrids. To
            // find out how high the subgrids want to be, these rows are as high as their content.
            let mut without_flexible = None;
            if let Some(rules) = &rules &&
                rules.iter().any(is_flexible)
            {
                let names = line_names(own_style, Axis::Rows, rules.len());
                let rules = rules.iter().map(|rule| match is_flexible(rule) {
                    true => TrackSize::Breadth(TrackBreadth::Auto),
                    false => rule.clone(),
                });
                let mut changed = own_style.clone();
                let position = changed.mutate_position();
                position.grid_template_rows = template(rules, &names);
                position.align_content = ContentDistribution::new(AlignFlags::START);
                without_flexible = Some(changed);
            }
            let style_for_measuring = without_flexible.as_ref().unwrap_or(own_style);
            if has_names || without_flexible.is_some() {
                tracks = lay_out(style_for_measuring)?;
            }
            // What is in several rows only makes them higher if the content of the single rows
            // doesn't already. That content can be in another subgrid.
            let (late, early): (Vec<_>, Vec<_>) = subgrids
                .iter()
                .enumerate()
                .filter(|(_, subgrid)| subgrid.shares_rows)
                .partition(|(_, subgrid)| self.fills_several_rows(subgrid));
            if !late.is_empty() && !early.is_empty() {
                let mut wanted = vec![0_f32; tracks.own.info.rows.positions.len()];
                for (index, subgrid) in early {
                    if let Some(info) = &tracks.subgrids[index] &&
                        let Some(wanted) = wanted.get_mut(subgrid.rows(&tracks))
                    {
                        let mut sizes: Vec<f32> = sizes(&info.info.rows).collect();
                        let (start, end) =
                            self.edges(subgrid, Axis::Rows, content_box_size_override);
                        change_edges(&mut sizes, start, end);
                        raise(wanted, sizes.into_iter());
                    }
                }
                for (_, subgrid) in late {
                    let Some(sizes) = wanted.get(subgrid.rows(&tracks)) else {
                        continue;
                    };
                    let mut sizes = sizes.to_vec();
                    let (start, end) = self.edges(subgrid, Axis::Rows, content_box_size_override);
                    change_edges(&mut sizes, -start, -end);
                    let rules = sizes
                        .into_iter()
                        .map(|size| at_least(TrackSize::Breadth(TrackBreadth::Auto), size))
                        .collect();
                    self.tell_subgrid(subgrid, |tracks| {
                        tracks.rows = AxisTracks::Rules(rules, gap.clone())
                    });
                }
                tracks = lay_out(style_for_measuring)?;
            }
            // How high the subgrids want the rows, with or without their own padding.
            let wanted_by_subgrids = |with_edges: bool| {
                let mut wanted = vec![0_f32; tracks.own.info.rows.positions.len()];
                for (subgrid, info) in subgrids.iter().zip(&tracks.subgrids) {
                    if let Some(info) = info &&
                        subgrid.shares_rows &&
                        let Some(wanted) = wanted.get_mut(subgrid.rows(&tracks))
                    {
                        let mut sizes: Vec<f32> = sizes(&info.info.rows).collect();
                        if with_edges {
                            let (start, end) =
                                self.edges(subgrid, Axis::Rows, content_box_size_override);
                            change_edges(&mut sizes, start, end);
                        }
                        raise(wanted, sizes.into_iter());
                    }
                }
                wanted
            };
            // Subgrids that don't all begin and end in the same rows only fit beside each other if
            // the rows of the parent are really as high as the subgrids want them. The same goes for
            // other items in these rows.
            let mut ranges = subgrids
                .iter()
                .filter(|subgrid| subgrid.shares_rows)
                .map(|subgrid| subgrid.rows(&tracks));
            let first = ranges.next();
            let is_beside = |(index, item): (usize, &taffy::DetailedGridItemsInfo)| {
                !subgrids.iter().any(|subgrid| subgrid.shares_rows && subgrid.item == index) &&
                    first.as_ref().is_some_and(|rows| {
                        (item.row_start as usize) <= rows.end && item.row_end as usize - 1 > rows.start
                    })
            };
            let fits = ranges.all(|range| Some(range) == first) &&
                !tracks.own.info.items.iter().enumerate().any(is_beside) &&
                !self.is_subgrid(Axis::Rows) &&
                !rules.iter().flatten().any(is_flexible) &&
                !subgrids.iter().any(|subgrid| self.has_subgrids(subgrid));
            let mut wanted;
            if !fits && let Some(rules) = rules {
                wanted = wanted_by_subgrids(true);
                if subgrids.iter().filter(|subgrid| subgrid.shares_rows).count() <
                    tracks.own.info.items.len()
                {
                    // What the other items want: the rows with empty subgrids.
                    for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_rows) {
                        let sizes = vec![0.; subgrid.rows(&tracks).len()];
                        self.tell_subgrid(subgrid, |tracks| {
                            tracks.rows = AxisTracks::Sizes(sizes, gap.clone())
                        });
                    }
                    let mut without_subgrids = style_for_measuring.clone();
                    without_subgrids.mutate_position().align_content =
                        ContentDistribution::new(AlignFlags::START);
                    raise(&mut wanted, sizes(&lay_out(&without_subgrids)?.own.info.rows));
                }

                let names = line_names(own_style, Axis::Rows, rules.len());
                let rules = rules.into_iter().zip(&wanted).map(|(rule, wanted)| {
                    match row_depends_on_content(&rule) {
                        true => at_least(rule, *wanted),
                        false => rule,
                    }
                });
                let mut changed = own_style.clone();
                changed.mutate_position().grid_template_rows = template(rules, &names);
                tracks = lay_out(&changed)?;
                tell_finished_rows(&tracks);
                return Some(changed);
            }
            let wanted = wanted_by_subgrids(false);
            for subgrid in subgrids.iter().filter(|subgrid| subgrid.shares_rows) {
                if let Some(sizes) = wanted.get(subgrid.rows(&tracks)) {
                    self.tell_subgrid(subgrid, |tracks| {
                        tracks.rows = AxisTracks::Sizes(sizes.to_vec(), gap.clone())
                    });
                }
            }
            return columns_style;
        }
        own_style
    }
}

struct Subgrid {
    child: usize,
    item: usize,
    shares_rows: bool,
    shares_columns: bool,
}

impl Subgrid {
    fn rows(&self, tracks: &Tracks) -> std::ops::Range<usize> {
        let Some(place) = tracks.own.info.items.get(self.item) else {
            return 0..0;
        };
        // Lines are counted from 1.
        place.row_start as usize - 1..place.row_end as usize - 1
    }

    fn columns(&self, tracks: &Tracks) -> std::ops::Range<usize> {
        let Some(place) = tracks.own.info.items.get(self.item) else {
            return 0..0;
        };
        place.column_start as usize - 1..place.column_end as usize - 1
    }
}

struct Tracks {
    own: SpecificTaffyGridInfo,
    subgrids: Vec<Option<SpecificTaffyGridInfo>>,
}

fn grid_info(info: Option<SpecificLayoutInfo>) -> Option<SpecificTaffyGridInfo> {
    match info? {
        SpecificLayoutInfo::Grid(info) => Some(*info),
        _ => None,
    }
}

fn sizes(tracks: &taffy::DetailedGridTracksInfo<style::Atom>) -> impl Iterator<Item = f32> + '_ {
    tracks
        .positions
        .iter()
        .map(|track| (track.end - track.start).max(0.))
}

fn change_edges(sizes: &mut [f32], start: f32, end: f32) {
    if let Some(first) = sizes.first_mut() {
        *first = (*first + start).max(0.);
    }
    if let Some(last) = sizes.last_mut() {
        *last = (*last + end).max(0.);
    }
}

fn raise(wanted: &mut [f32], sizes: impl Iterator<Item = f32>) {
    for (wanted, size) in wanted.iter_mut().zip(sizes) {
        *wanted = wanted.max(size);
    }
}

/// Whether `grid-row` puts a box into more than one row.
fn fills_several_rows(style: &ComputedValues) -> bool {
    let position = style.get_position();
    let (start, end) = (&position.grid_row_start, &position.grid_row_end);
    if start.is_span || end.is_span {
        return (start.is_span && start.line_num > 1) || (end.is_span && end.line_num > 1);
    }
    start.line_num != 0 && end.line_num != 0 && (start.line_num - end.line_num).abs() != 1
}

fn is_flexible(size: &TrackSize) -> bool {
    matches!(size, TrackSize::Breadth(TrackBreadth::Flex(..)))
}

/// `1fr` means `minmax(auto, 1fr)`, and the height of the rows seldom has a limit.
fn row_depends_on_content(size: &TrackSize) -> bool {
    is_flexible(size) || depends_on_content(size)
}

fn depends_on_content(size: &TrackSize) -> bool {
    let depends = |breadth: &TrackBreadth<LengthPercentage>| {
        matches!(
            breadth,
            TrackBreadth::Auto | TrackBreadth::MinContent | TrackBreadth::MaxContent
        )
    };
    match size {
        TrackSize::Breadth(breadth) => depends(breadth),
        TrackSize::Minmax(least, most) => depends(least) && !matches!(most, TrackBreadth::Flex(..)),
        TrackSize::FitContent(..) => true,
    }
}

fn at_least(rule: TrackSize, wanted: f32) -> TrackSize {
    match rule {
        TrackSize::Breadth(most) | TrackSize::Minmax(_, most) => {
            TrackSize::Minmax(pixels(wanted), most)
        },
        TrackSize::FitContent(..) => TrackSize::Breadth(pixels(wanted)),
    }
}

/// The rules of all rows or columns, including those that the template doesn't mention. `None`
/// if their number depends on the space.
fn all_tracks(style: &ComputedValues, axis: Axis, count: usize) -> Option<Vec<TrackSize>> {
    let position = style.get_position();
    let mut tracks = Vec::new();
    let (template, automatic) = match axis {
        Axis::Rows => (&position.grid_template_rows, &position.grid_auto_rows.0),
        Axis::Columns => (&position.grid_template_columns, &position.grid_auto_columns.0),
    };
    if let GridTemplateComponent::TrackList(list) = template {
        for value in list.values.iter() {
            match value {
                TrackListValue::TrackSize(size) => tracks.push(size.clone()),
                TrackListValue::TrackRepeat(repeat) => {
                    let RepeatCount::Number(times) = repeat.count else {
                        return None;
                    };
                    for _ in 0..times {
                        tracks.extend(repeat.track_sizes.iter().cloned());
                    }
                },
            }
        }
    }
    let explicit = tracks.len();
    while tracks.len() < count {
        tracks.push(match automatic.len() {
            0 => TrackSize::Breadth(TrackBreadth::Auto),
            length => automatic[(tracks.len() - explicit) % length].clone(),
        });
    }
    (tracks.len() == count).then_some(tracks)
}
