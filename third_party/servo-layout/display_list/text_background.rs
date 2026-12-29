/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 33: `background-clip: text`, which paints a background only where letters are.
//!
//! WebRender has no way to cut anything out along letters. So this looks up the color that the
//! background has at a place, and paints the letters there in that color, in cells that are small
//! enough that nobody sees them.

use app_units::Au;
use euclid::Point2D;
use servo_arc::Arc as ServoArc;
use style::computed_values::background_clip::single_value::T as Clip;
use style::computed_values::background_origin::single_value::T as Origin;
use style::properties::ComputedValues;
use style::values::specified::background::BackgroundRepeat as RepeatXY;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{ColorF, CommonItemProperties, ExtendMode, FontInstanceKey, GlyphInstance};

use super::background::{layout_1d, tile_size};
use super::conversions::ToWebRender;
use super::gradient::{self, Description, Shape};
use super::{DisplayListBuilder, rgba};
use crate::context::ResolvedImage;
use crate::fragment_tree::BoxFragmentWithStyle;
use crate::geom::PhysicalVec;
use crate::replaced::NaturalSizes;

/// How many steps a color takes from one end of a gradient to the other.
const STEPS: f32 = 64.;
/// The smallest cell, in CSS pixels.
const SMALLEST: f32 = 2.;
/// No text gets more cells than this. Longer ones get bigger cells.
const MOST_CELLS: f32 = 3000.;

/// A box whose background is only painted where its text is.
#[derive(Debug)]
pub(crate) struct TextBackground {
    style: ServoArc<ComputedValues>,
    border_rect: LayoutRect,
    padding_rect: LayoutRect,
    content_rect: LayoutRect,
}

/// Whether a background layer with this number shows only where text is.
pub(super) fn is_for_text(style: &ComputedValues, layer: usize) -> bool {
    let clips = &style.get_background().background_clip.0;
    clips[layer % clips.len()] == Clip::Text
}

struct Layer {
    colors: Colors,
    bounds: LayoutRect,
    tile_size: LayoutSize,
    tile_spacing: LayoutSize,
}

enum Colors {
    One(ColorF),
    Gradient(Description),
}

impl TextBackground {
    pub(crate) fn of(fragment: &BoxFragmentWithStyle<'_>, origin: PhysicalVec<Au>) -> Option<Self> {
        let style = fragment.style();
        let clips = &style.get_background().background_clip.0;
        clips.contains(&Clip::Text).then(|| Self {
            style: style.clone(),
            border_rect: fragment.border_rect().translate(origin).to_webrender(),
            padding_rect: fragment.padding_rect().translate(origin).to_webrender(),
            content_rect: fragment.content_rect().translate(origin).to_webrender(),
        })
    }

    /// Paints these letters, which are inside of `area`, in the colors of this background.
    pub(super) fn paint(
        &self,
        builder: &mut DisplayListBuilder,
        common: &CommonItemProperties,
        area: LayoutRect,
        glyphs: &[GlyphInstance],
        largest_advance: f32,
        font: FontInstanceKey,
    ) {
        let (color, layers) = self.layers(builder);
        let mut cell = area.size();
        for layer in &layers {
            let (width, height) = layer.cell();
            cell.width = cell.width.min(width);
            cell.height = cell.height.min(height);
        }
        if cell.width <= 0. || cell.height <= 0. {
            return;
        }
        let too_many = (area.width() / cell.width).ceil() * (area.height() / cell.height).ceil() /
            MOST_CELLS;
        if too_many > 1. {
            cell.width = (cell.width * too_many).min(area.width());
        }

        let mut left = area.min.x;
        while left < area.max.x {
            let right = (left + cell.width).min(area.max.x);
            let near: Vec<_> = glyphs
                .iter()
                .filter(|glyph| {
                    glyph.point.x < right + largest_advance &&
                        glyph.point.x > left - largest_advance * 2.
                })
                .copied()
                .collect();
            let mut top = area.min.y;
            while !near.is_empty() && top < area.max.y {
                let bottom = (top + cell.height).min(area.max.y);
                let middle = Point2D::new((left + right) / 2., (top + bottom) / 2.);
                let color = layers.iter().fold(color, |below, layer| {
                    layer.color_at(middle).map_or(below, |color| over(color, below))
                });
                if color.a > 0. {
                    let mut common = *common;
                    let rect =
                        LayoutRect::new(Point2D::new(left, top), Point2D::new(right, bottom));
                    if let Some(clip_rect) = common.clip_rect.intersection(&rect) {
                        common.clip_rect = clip_rect;
                        builder.wr().push_text(&common, rect, &near, font, color, None);
                    }
                }
                top = bottom;
            }
            left = right;
        }
    }

    /// The color below everything, and the layers from the lowest to the highest one.
    fn layers(&self, builder: &DisplayListBuilder) -> (ColorF, Vec<Layer>) {
        let style = &*self.style;
        let background = style.get_background();
        let count = background.background_image.0.len();
        let mut lowest = ColorF::TRANSPARENT;
        if is_for_text(style, count - 1) {
            lowest = rgba(style.resolve_color(&background.background_color));
        }
        let mut layers = Vec::new();
        for (index, image) in background.background_image.0.iter().enumerate().rev() {
            if !is_for_text(style, index) {
                continue;
            }
            let Ok(image) = builder.image_resolver.resolve_image(None, image) else {
                continue;
            };
            let origins = &background.background_origin.0;
            let area = match origins[index % origins.len()] {
                Origin::ContentBox => self.content_rect,
                Origin::PaddingBox => self.padding_rect,
                Origin::BorderBox => self.border_rect,
            };
            let sizes = &background.background_size.0;
            let mut tile_size = tile_size(&sizes[index % sizes.len()], area, NaturalSizes::empty());
            if tile_size.width <= 0. || tile_size.height <= 0. {
                continue;
            }
            let repeats = &background.background_repeat.0;
            let RepeatXY(repeat_x, repeat_y) = repeats[index % repeats.len()];
            let positions_x = &background.background_position_x.0;
            let positions_y = &background.background_position_y.0;
            let x = layout_1d(
                &mut tile_size.width,
                repeat_x,
                &positions_x[index % positions_x.len()],
                self.border_rect.min.x - area.min.x,
                self.border_rect.width(),
                area.width(),
            );
            let y = layout_1d(
                &mut tile_size.height,
                repeat_y,
                &positions_y[index % positions_y.len()],
                self.border_rect.min.y - area.min.y,
                self.border_rect.height(),
                area.height(),
            );
            let start = LayoutPoint::new(area.min.x + x.bounds_origin, area.min.y + y.bounds_origin);
            layers.push(Layer {
                colors: match image {
                    ResolvedImage::Gradient(gradient) => {
                        Colors::Gradient(gradient::describe(style, gradient, tile_size))
                    },
                    ResolvedImage::Color(color) => Colors::One(rgba(style.resolve_color(color))),
                    // The colors of a picture aren't known here. This can be read on light and on
                    // dark pages.
                    ResolvedImage::Image { .. } => Colors::One(ColorF::new(0.5, 0.5, 0.5, 1.)),
                },
                bounds: LayoutRect::from_origin_and_size(
                    start,
                    LayoutSize::new(x.bounds_size, y.bounds_size),
                ),
                tile_size,
                tile_spacing: LayoutSize::new(x.tile_spacing, y.tile_spacing),
            });
        }
        (lowest, layers)
    }
}

impl Layer {
    fn color_at(&self, point: LayoutPoint) -> Option<ColorF> {
        if !self.bounds.contains(point) {
            return None;
        }
        let description = match &self.colors {
            Colors::One(color) => return Some(*color),
            Colors::Gradient(description) => description,
        };
        let point = LayoutPoint::new(
            (point.x - self.bounds.min.x) % (self.tile_size.width + self.tile_spacing.width),
            (point.y - self.bounds.min.y) % (self.tile_size.height + self.tile_spacing.height),
        );
        if point.x > self.tile_size.width || point.y > self.tile_size.height {
            return None;
        }
        color_in(description, point)
    }

    /// How big a part of this layer can be so that its color looks the same everywhere.
    fn cell(&self) -> (f32, f32) {
        let description = match &self.colors {
            Colors::One(_) => return (f32::MAX, f32::MAX),
            Colors::Gradient(description) => description,
        };
        // Colors that change from one place to the next need the smallest cells.
        let stops = &description.stops;
        let sudden = stops
            .windows(2)
            .any(|pair| pair[1].offset - pair[0].offset < 0.01 && pair[0].color != pair[1].color);
        let range = match description.extend_mode {
            ExtendMode::Repeat => stops
                .last()
                .zip(stops.first())
                .map_or(1., |(last, first)| last.offset - first.offset),
            ExtendMode::Clamp => 1.,
        };
        let steps = if sudden { f32::MAX } else { STEPS };
        let (x, y) = match description.shape {
            Shape::Linear { start, end } => {
                let line = end - start;
                let length = line.square_length();
                ((line.x / length).abs(), (line.y / length).abs())
            },
            Shape::Radial { radii, .. } => (1. / radii.width, 1. / radii.height),
            Shape::Conic { .. } => (4. / self.tile_size.width, 4. / self.tile_size.height),
        };
        let size = |change: f32| {
            // Less than one step over the whole tile.
            if change * self.tile_size.width.max(self.tile_size.height) < 0.01 {
                return f32::MAX;
            }
            (range / steps / change).max(SMALLEST)
        };
        (size(x), size(y))
    }
}

fn color_in(description: &Description, point: LayoutPoint) -> Option<ColorF> {
    let place = match description.shape {
        Shape::Linear { start, end } => {
            let line = end - start;
            (point - start).dot(line) / line.square_length()
        },
        Shape::Radial { center, radii } => {
            let from_center = point - center;
            (from_center.x / radii.width).hypot(from_center.y / radii.height)
        },
        Shape::Conic { center, angle } => {
            let from_center = point - center;
            let turned = from_center.x.atan2(-from_center.y) - angle;
            (turned / std::f32::consts::TAU).rem_euclid(1.)
        },
    };
    let stops = &description.stops;
    let (first, last) = (stops.first()?, stops.last()?);
    let place = match description.extend_mode {
        ExtendMode::Repeat if last.offset > first.offset => {
            first.offset + (place - first.offset).rem_euclid(last.offset - first.offset)
        },
        _ => place,
    };
    // This is also right for places that aren't a number.
    if !(place > first.offset) {
        return Some(first.color);
    }
    let Some(after) = stops.iter().position(|stop| stop.offset >= place) else {
        return Some(last.color);
    };
    let (before, after) = (&stops[after.saturating_sub(1)], &stops[after]);
    let distance = after.offset - before.offset;
    let share = if distance > 0. {
        (place - before.offset) / distance
    } else {
        1.
    };
    let mix = |from: f32, to: f32| from + (to - from) * share;
    let (from, to) = (before.color, after.color);
    let alpha = mix(from.a, to.a);
    if alpha <= 0. {
        return Some(ColorF::TRANSPARENT);
    }
    let premultiplied = |from_channel, to_channel| {
        mix(from_channel * from.a, to_channel * to.a) / alpha
    };
    Some(ColorF::new(
        premultiplied(from.r, to.r),
        premultiplied(from.g, to.g),
        premultiplied(from.b, to.b),
        alpha,
    ))
}

fn over(above: ColorF, below: ColorF) -> ColorF {
    let alpha = above.a + below.a * (1. - above.a);
    if alpha <= 0. {
        return ColorF::TRANSPARENT;
    }
    let mix = |above_channel, below_channel| {
        (above_channel * above.a + below_channel * below.a * (1. - above.a)) / alpha
    };
    ColorF::new(
        mix(above.r, below.r),
        mix(above.g, below.g),
        mix(above.b, below.b),
        alpha,
    )
}
