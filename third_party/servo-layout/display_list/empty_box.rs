/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 18: the background of an empty box, as a picture.
//!
//! SVG has no colours that go around a point. So drawings that need them, such as the logo of Google,
//! hold a `<foreignObject>` with an empty box of the page in it, whose background is a
//! `conic-gradient()`. `resvg` only knows drawings, and gets this picture instead.

use euclid::Size2D;
use style::Zero;
use style::properties::ComputedValues;
use style::values::computed::image::Image;
use webrender_api::units::{LayoutPoint, LayoutRect, LayoutSize};
use webrender_api::{ColorF, GradientStop};

use super::background::{get_cyclic, tile_size};
use super::gradient::{self, Description};
use super::mask::{place_in, stop_at};
use crate::replaced::NaturalSizes;

/// How many points the longer side has. Backgrounds without a picture have few details.
const LONGEST: f32 = 256.;

pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and alpha of each point.
    pub points: Vec<u8>,
}

enum Layer {
    Color(ColorF),
    Gradient(Description),
}

/// `None` if there is nothing to see, or something that this can't draw.
pub(crate) fn draw(style: &ComputedValues, size: LayoutSize) -> Option<Picture> {
    let has_size = |length: f32| length.is_finite() && length > 0.;
    if !has_size(size.width) || !has_size(size.height) {
        return None;
    }
    let border = style.get_border();
    let is_round = [
        &border.border_top_left_radius,
        &border.border_top_right_radius,
        &border.border_bottom_right_radius,
        &border.border_bottom_left_radius,
    ]
    .iter()
    .any(|corner| !corner.0.width.is_zero() && !corner.0.height.is_zero());
    if is_round {
        return None;
    }

    // The lowest one comes first.
    let background = style.get_background();
    let color = super::rgba(style.resolve_color(&background.background_color));
    let mut layers = Vec::new();
    if color.a > 0. {
        layers.push(Layer::Color(color));
    }
    let area = LayoutRect::from_origin_and_size(LayoutPoint::zero(), size);
    for (index, image) in background.background_image.0.iter().enumerate().rev() {
        let gradient = match image {
            Image::None => continue,
            Image::Gradient(gradient) => gradient,
            _ => return None,
        };
        let tile = tile_size(
            get_cyclic(&background.background_size.0, index),
            area,
            NaturalSizes::empty(),
        );
        let is_whole = (tile.width - size.width).abs() < 0.1 &&
            (tile.height - size.height).abs() < 0.1;
        if !is_whole {
            return None;
        }
        layers.push(Layer::Gradient(gradient::describe(style, gradient, size)));
    }
    if layers.is_empty() {
        return None;
    }

    let shrink = LONGEST / size.width.max(size.height);
    let side = |length: f32| (length * shrink).round().max(1.) as u32;
    let (width, height) = (side(size.width), side(size.height));
    let scale = Size2D::<f32, ()>::new(size.width / width as f32, size.height / height as f32);
    let opacity = style.get_effects().opacity;
    let mut points = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let point = LayoutPoint::new(
                (x as f32 + 0.5) * scale.width,
                (y as f32 + 0.5) * scale.height,
            );
            // These are multiplied with their alpha value.
            let mut seen = [0.; 4];
            for layer in &layers {
                let above = match layer {
                    Layer::Color(color) => multiplied(color),
                    Layer::Gradient(gradient) => color_at(gradient, point),
                };
                for (seen, part) in seen.iter_mut().zip(above) {
                    *seen = part + *seen * (1. - above[3]);
                }
            }
            let alpha = seen[3];
            let part = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
            let color = |index: usize| {
                if alpha > 0. {
                    part(seen[index] / alpha)
                } else {
                    0
                }
            };
            points.extend([color(0), color(1), color(2), part(alpha * opacity)]);
        }
    }
    Some(Picture {
        width,
        height,
        points,
    })
}

fn multiplied(color: &ColorF) -> [f32; 4] {
    [
        color.r * color.a,
        color.g * color.a,
        color.b * color.a,
        color.a,
    ]
}

fn color_at(gradient: &Description, point: LayoutPoint) -> [f32; 4] {
    let offset = |stop: &GradientStop| stop.offset;
    let place = place_in(&gradient.shape, point);
    let Some((before, after, share)) =
        stop_at(&gradient.stops, offset, place, gradient.extend_mode)
    else {
        return [0.; 4];
    };
    let (before, after) = (multiplied(&before.color), multiplied(&after.color));
    std::array::from_fn(|index| before[index] + (after[index] - before[index]) * share)
}
