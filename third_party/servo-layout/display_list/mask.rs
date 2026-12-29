/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 18: `mask-image`, which cuts an element to the shape of a picture.
//!
//! Many websites draw their icons with it: a box in the colour of the text, cut to the shape of an
//! SVG file. Servo leaves the property out, so these icons were plain boxes. WebRender can cut
//! things to one picture that doesn't repeat, so all layers of a mask are drawn into one here.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app_units::Au;
use euclid::{Point2D, Size2D};
use net_traits::image_cache::Image as CachedImage;
use paint_api::{CrossProcessPaintApi, ImageUpdate, SerializableImageData};
use pixels::{PixelFormat, RasterImage};
use servo_arc::Arc as ServoArc;
use servo_base::generic_channel::GenericSharedMemory;
use servo_base::id::WebViewId;
use style::computed_values::mask_composite::single_value::T as Composite;
use style::computed_values::mask_mode::single_value::T as Mode;
use style::dom::OpaqueNode;
use style::properties::ComputedValues;
use style::values::computed::image::Image;
use style::values::specified::background::{BackgroundClip, BackgroundOrigin, BackgroundRepeat};
use webrender_api::units::{
    DeviceIntSize, LayoutPoint, LayoutRect, LayoutSideOffsets, LayoutSize,
};
use webrender_api::{
    BorderRadius, ExtendMode, GradientStop, ImageDescriptor, ImageDescriptorFlags, ImageFormat,
    ImageKey,
};

use super::background::{Layout1DResult, get_cyclic, layout_1d, tile_size};
use super::gradient::{self, Shape};
use super::{BuilderForBoxFragment, DisplayListBuilder, offset_radii};
use crate::context::{ResolveImageError, ResolvedImage};
use crate::fragment_tree::BoxFragmentWithStyle;
use crate::geom::PhysicalPoint;
use crate::replaced::NaturalSizes;

/// Bigger masks are drawn in a lower resolution.
const MOST_PIXELS: f32 = 2048. * 2048.;

/// How long masks stay that nothing uses, because they can still be on the screen, and how many
/// bytes they may need until then.
const UNUSED: Duration = Duration::from_secs(1);
const MOST_UNUSED_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn has_mask(style: &ComputedValues) -> bool {
    style
        .get_svg()
        .mask_image
        .0
        .iter()
        .any(|image| !matches!(image, Image::None) && !is_element(image))
}

/// Whether this means a `<mask>` element of the page. These aren't supported, and showing all is
/// better than showing nothing. `stylo` only keeps the whole address, and that is the one of the page
/// or of the style sheet then.
fn is_element(image: &Image) -> bool {
    let Image::Url(url) = image else {
        return false;
    };
    url.url().is_some_and(|url| {
        url.fragment().is_some() && url.scheme() != "data" && !url.path().ends_with(".svg")
    })
}

/// The mask of one fragment. What it looks like is decided for each display list again, because its
/// pictures come later than the element.
pub(crate) struct Mask {
    style: ServoArc<ComputedValues>,
    node: Option<OpaqueNode>,
    border_rect: LayoutRect,
    padding_rect: LayoutRect,
    content_rect: LayoutRect,
    border_radius: BorderRadius,
}

impl Mask {
    pub(super) fn new(
        fragment: &BoxFragmentWithStyle<'_>,
        containing_block_origin: PhysicalPoint<Au>,
    ) -> Option<Self> {
        let style = fragment.style();
        if !has_mask(style) {
            return None;
        }
        let builder = BuilderForBoxFragment::new(fragment, containing_block_origin);
        Some(Self {
            style: style.clone(),
            node: fragment.base.tag.map(|tag| tag.node),
            border_rect: builder.border_rect,
            padding_rect: *builder.padding_rect(),
            content_rect: *builder.content_rect(),
            border_radius: builder.border_radius(),
        })
    }

    pub(super) fn rect(&self) -> LayoutRect {
        self.border_rect
    }

    /// The picture to cut the fragment to, or `None` if nothing of it is to be seen.
    pub(super) fn image(&self, builder: &DisplayListBuilder) -> Option<ImageKey> {
        let size = self.border_rect.size();
        if !(size.width > 0. && size.height > 0.) {
            return None;
        }
        let ratio = builder.device_pixel_ratio.get();
        let pixels = size.width * size.height * ratio * ratio;
        let ratio = ratio * (MOST_PIXELS / pixels).sqrt().min(1.);
        let canvas = DeviceIntSize::new(
            (size.width * ratio).round().max(1.) as i32,
            (size.height * ratio).round().max(1.) as i32,
        );
        let layers: Vec<_> = (0..self.style.get_svg().mask_image.0.len())
            .map(|index| self.layer(index, canvas, builder))
            .collect();
        if layers.iter().all(Option::is_none) {
            return None;
        }

        // Everything that the picture depends on, so that it is drawn once only.
        let mut name = vec![canvas.width as u64, canvas.height as u64];
        for layer in &layers {
            match layer {
                Some(layer) => layer.name(&mut name),
                None => name.push(0),
            }
        }
        let mut masks = builder.image_resolver.masks.lock();
        if let Some(image) = masks.get(&name) {
            return Some(image);
        }
        let image = builder.image_resolver.image_cache.get_image_key()?;
        masks.add(name, image, canvas, draw(canvas, &layers));
        Some(image)
    }

    /// `None` for one that hides everything, such as one whose picture isn't there yet.
    fn layer(
        &self,
        index: usize,
        canvas: DeviceIntSize,
        builder: &DisplayListBuilder,
    ) -> Option<Layer> {
        let svg = self.style.get_svg();
        if is_element(&svg.mask_image.0[index]) {
            return Some(Layer::everything(canvas));
        }
        let resolver = &builder.image_resolver;
        let image = resolver.resolve_image(self.node, &svg.mask_image.0[index]);
        let sizes = match &image {
            Ok(ResolvedImage::Image { size, .. }) => {
                NaturalSizes::from_width_and_height(size.width, size.height)
            },
            Ok(_) => NaturalSizes::empty(),
            Err(ResolveImageError::NotImplementedYet) => return Some(Layer::everything(canvas)),
            Err(_) => return None,
        };

        let positioning_area = match get_cyclic(&svg.mask_origin.0, index) {
            BackgroundOrigin::ContentBox => self.content_rect,
            BackgroundOrigin::PaddingBox => self.padding_rect,
            BackgroundOrigin::BorderBox => self.border_rect,
        };
        let painting_area = match get_cyclic(&svg.mask_clip.0, index) {
            BackgroundClip::ContentBox => self.content_rect,
            BackgroundClip::PaddingBox => self.padding_rect,
            _ => self.border_rect,
        };
        let mut tile = tile_size(
            get_cyclic(&svg.mask_size.0, index),
            positioning_area,
            sizes,
        );
        if !(tile.width > 0. && tile.height > 0.) {
            return None;
        }
        let BackgroundRepeat(repeat_x, repeat_y) = *get_cyclic(&svg.mask_repeat.0, index);
        let x = layout_1d(
            &mut tile.width,
            repeat_x,
            get_cyclic(&svg.mask_position_x.0, index),
            painting_area.min.x - positioning_area.min.x,
            painting_area.width(),
            positioning_area.width(),
        );
        let y = layout_1d(
            &mut tile.height,
            repeat_y,
            get_cyclic(&svg.mask_position_y.0, index),
            painting_area.min.y - positioning_area.min.y,
            painting_area.height(),
            positioning_area.height(),
        );
        let scale = LayoutPoint::new(
            canvas.width as f32 / self.border_rect.width(),
            canvas.height as f32 / self.border_rect.height(),
        );
        let origin = (positioning_area.min - self.border_rect.min).to_point();
        let area = painting_area.translate(-self.border_rect.min.to_vector());
        let corners = Corners::new(
            offset_radii(
                self.border_radius,
                LayoutSideOffsets::new(
                    self.border_rect.min.y - painting_area.min.y,
                    painting_area.max.x - self.border_rect.max.x,
                    painting_area.max.y - self.border_rect.max.y,
                    self.border_rect.min.x - painting_area.min.x,
                ),
            ),
            scale,
        );
        let x = Axis::new(x, tile.width, origin.x, (area.min.x, area.max.x), scale.x);
        let y = Axis::new(y, tile.height, origin.y, (area.min.y, area.max.y), scale.y);
        // A tile can be bigger than the element, such as a picture from which it shows one part.
        // `resvg` draws all of it, so that has to end somewhere.
        let shrink = (MOST_PIXELS / (x.tile * y.tile)).sqrt().min(1.);
        let pixels = DeviceIntSize::new(
            (x.tile * shrink).round().max(1.) as i32,
            (y.tile * shrink).round().max(1.) as i32,
        );

        let source = match image.ok()? {
            ResolvedImage::Image {
                image: CachedImage::Raster(image),
                ..
            } => Source::Picture(image),
            ResolvedImage::Image {
                image: CachedImage::Vector(image),
                ..
            } => {
                let image = resolver.rasterize_vector_image(
                    image.id,
                    pixels,
                    self.node?,
                    image.svg_id,
                )?;
                Source::Picture(Arc::new(image))
            },
            ResolvedImage::Gradient(gradient) => {
                Source::Gradient(gradient::describe(&self.style, gradient, tile), tile)
            },
            ResolvedImage::Color(color) => {
                Source::Color(super::rgba(self.style.resolve_color(color)))
            },
        };
        Some(Layer {
            source,
            pixels,
            x,
            y,
            corners,
            is_luminance: *get_cyclic(&svg.mask_mode.0, index) == Mode::Luminance,
            composite: *get_cyclic(&svg.mask_composite.0, index),
        })
    }
}

/// Where the tiles are in one direction, in pixels of the canvas.
struct Axis {
    tile: f32,
    start: f32,
    /// From one tile to the next. 0 if there is one only.
    stride: f32,
    /// What isn't between these two stays empty.
    area: (f32, f32),
}

impl Axis {
    fn new(
        layout: Layout1DResult,
        tile: f32,
        origin: f32,
        area: (f32, f32),
        scale: f32,
    ) -> Self {
        Self {
            tile: tile * scale,
            start: (origin + layout.bounds_origin) * scale,
            stride: if layout.repeat {
                (tile + layout.tile_spacing) * scale
            } else {
                0.
            },
            area: (area.0 * scale, area.1 * scale),
        }
    }

    /// Which part of the tile each pixel of the canvas shows.
    fn parts(&self, canvas: i32, pixels: i32) -> Vec<Option<usize>> {
        (0..canvas)
            .map(|pixel| {
                let place = pixel as f32 + 0.5;
                if place < self.area.0 || place >= self.area.1 {
                    return None;
                }
                let mut place = place - self.start;
                if self.stride > 0. {
                    place = place.rem_euclid(self.stride);
                }
                let part = (place / self.tile * pixels as f32).floor();
                (part >= 0. && part < pixels as f32).then_some(part as usize)
            })
            .collect()
    }

    fn name(&self, name: &mut Vec<u64>) {
        let numbers = [
            self.tile,
            self.start,
            self.stride,
            self.area.0,
            self.area.1,
        ];
        name.extend(numbers.map(|number| u64::from(number.to_bits())));
    }
}

/// How round the corners of what a layer covers are, clockwise from the top left one.
#[derive(Default)]
struct Corners([LayoutPoint; 4]);

impl Corners {
    fn new(radii: BorderRadius, scale: LayoutPoint) -> Self {
        let corners = [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ];
        Self(corners.map(|radii| {
            LayoutPoint::new(radii.width * scale.x, radii.height * scale.y)
        }))
    }

    fn are_sharp(&self) -> bool {
        self.0
            .iter()
            .all(|corner| corner.x < 0.5 || corner.y < 0.5)
    }

    /// How much of a pixel is inside, from 0 to 1.
    fn inside(&self, x: usize, y: usize, columns: (f32, f32), rows: (f32, f32)) -> f32 {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (left, right) = (x - columns.0, columns.1 - x);
        let (top, bottom) = (y - rows.0, rows.1 - y);
        let places = [(left, top), (right, top), (right, bottom), (left, bottom)];
        for ((x, y), radii) in places.into_iter().zip(&self.0) {
            if x < radii.x && y < radii.y {
                let (x, y) = (1. - x / radii.x, 1. - y / radii.y);
                let distance = x.hypot(y);
                // About how long a step of one pixel is here.
                let step = (x / radii.x).hypot(y / radii.y) / distance.max(f32::EPSILON);
                return ((1. - distance) / step + 0.5).clamp(0., 1.);
            }
        }
        1.
    }
}

enum Source {
    Picture(Arc<RasterImage>),
    Gradient(gradient::Description, LayoutSize),
    Color(webrender_api::ColorF),
}

struct Layer {
    source: Source,
    /// The size in which the source is drawn.
    pixels: DeviceIntSize,
    x: Axis,
    y: Axis,
    corners: Corners,
    is_luminance: bool,
    composite: Composite,
}

impl Layer {
    fn everything(canvas: DeviceIntSize) -> Self {
        let axis = |length: i32| Axis {
            tile: length as f32,
            start: 0.,
            stride: 0.,
            area: (0., length as f32),
        };
        Self {
            source: Source::Color(webrender_api::ColorF::WHITE),
            pixels: DeviceIntSize::new(1, 1),
            x: axis(canvas.width),
            y: axis(canvas.height),
            corners: Corners::default(),
            is_luminance: false,
            composite: Composite::Add,
        }
    }

    fn name(&self, name: &mut Vec<u64>) {
        let bits = |number: f32| u64::from(number.to_bits());
        name.extend([
            self.pixels.width as u64,
            self.pixels.height as u64,
            u64::from(self.is_luminance),
            self.composite as u64,
        ]);
        self.x.name(name);
        self.y.name(name);
        name.extend(self.corners.0.iter().flat_map(|corner| [bits(corner.x), bits(corner.y)]));
        match &self.source {
            // Its bytes stay where they are for as long as the image cache has it, and the key of
            // the picture is never used for another one.
            Source::Picture(image) => {
                let key = image.id.map(|key| (key.0.0, key.1));
                let (space, number) = key.unwrap_or_default();
                name.extend([1, u64::from(space), u64::from(number)]);
            },
            Source::Gradient(gradient, _) => {
                name.push(match gradient.extend_mode {
                    ExtendMode::Clamp => 2,
                    ExtendMode::Repeat => 3,
                });
                match gradient.shape {
                    Shape::Linear { start, end } => {
                        name.push(1);
                        name.extend([start.x, start.y, end.x, end.y].map(bits));
                    },
                    Shape::Radial { center, radii } => {
                        name.push(2);
                        name.extend([center.x, center.y, radii.width, radii.height].map(bits));
                    },
                    Shape::Conic { center, angle } => {
                        name.push(3);
                        name.extend([center.x, center.y, angle].map(bits));
                    },
                }
                name.push(gradient.stops.len() as u64);
                for stop in &gradient.stops {
                    let color = stop.color;
                    name.extend([stop.offset, color.r, color.g, color.b, color.a].map(bits));
                }
            },
            Source::Color(color) => {
                name.push(4);
                name.extend([color.r, color.g, color.b, color.a].map(bits));
            },
        }
    }

    /// How much each pixel in this part of the tile lets through.
    fn draw(&self, part: &Part) -> Vec<u8> {
        match &self.source {
            Source::Picture(image) => draw_picture(image, self.pixels, part, self.is_luminance),
            Source::Gradient(gradient, size) => {
                draw_gradient(gradient, *size, self.pixels, part, self.is_luminance)
            },
            Source::Color(color) => {
                let value = (value(*color, self.is_luminance) * 255.).round() as u8;
                vec![value; part.columns.len() * part.rows.len()]
            },
        }
    }
}

/// The part of a tile that is to be seen. The whole one can be much bigger than the element.
struct Part {
    columns: Range<usize>,
    rows: Range<usize>,
}

/// Makes the numbers start at 0, and returns between which ones they were.
fn move_to_start(places: &mut [Option<usize>]) -> Range<usize> {
    let start = places.iter().flatten().min().copied().unwrap_or(0);
    let end = places.iter().flatten().max().map_or(0, |last| last + 1);
    for place in places.iter_mut().flatten() {
        *place -= start;
    }
    start..end
}

fn value(color: webrender_api::ColorF, is_luminance: bool) -> f32 {
    let light = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    (if is_luminance { light * color.a } else { color.a }).clamp(0., 1.)
}

/// Puts all layers together, the last one lowest.
fn draw(canvas: DeviceIntSize, layers: &[Option<Layer>]) -> Vec<u8> {
    let mut result = vec![0; canvas.width as usize * canvas.height as usize];
    for (index, layer) in layers.iter().enumerate().rev() {
        let is_lowest = index + 1 == layers.len();
        let Some(layer) = layer else {
            continue;
        };
        let mut columns = layer.x.parts(canvas.width, layer.pixels.width);
        let mut rows = layer.y.parts(canvas.height, layer.pixels.height);
        let part = Part {
            columns: move_to_start(&mut columns),
            rows: move_to_start(&mut rows),
        };
        let source = layer.draw(&part);
        let width = part.columns.len();
        let is_sharp = layer.corners.are_sharp();
        // Most masks are one picture that covers all of the element.
        let is_whole = |places: &[Option<usize>]| {
            places.iter().enumerate().all(|(index, place)| *place == Some(index))
        };
        if is_lowest && is_sharp && is_whole(&columns) && is_whole(&rows) {
            result = source;
            continue;
        }
        for (y, line) in result
            .chunks_exact_mut(canvas.width as usize)
            .enumerate()
        {
            for (x, below) in line.iter_mut().enumerate() {
                let mut above = match (rows[y], columns[x]) {
                    (Some(row), Some(column)) => source[row * width + column],
                    _ => 0,
                };
                if !is_sharp && above > 0 {
                    let inside = layer.corners.inside(x, y, layer.x.area, layer.y.area);
                    above = (f32::from(above) * inside).round() as u8;
                }
                *below = match layer.composite {
                    _ if is_lowest => above,
                    Composite::Add => above + times(*below, 255 - above),
                    Composite::Subtract => times(above, 255 - *below),
                    Composite::Intersect => times(above, *below),
                    Composite::Exclude => {
                        times(above, 255 - *below).saturating_add(times(*below, 255 - above))
                    },
                };
            }
        }
    }
    result
}

fn times(one: u8, other: u8) -> u8 {
    ((u32::from(one) * u32::from(other) + 127) / 255) as u8
}

/// Shrinks a picture by taking the average of what falls into a pixel, and stretches it by repeating
/// pixels. The ones that `resvg` draws have the right size already.
fn draw_picture(
    image: &RasterImage,
    pixels: DeviceIntSize,
    part: &Part,
    is_luminance: bool,
) -> Vec<u8> {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    let mut result = vec![0; part.columns.len() * part.rows.len()];
    if result.is_empty() {
        return result;
    }
    let Some(frame) = image.frames.first() else {
        return result;
    };
    // Hedgewren patch 31
    let bytes = image.bytes.get();
    let Some(bytes) = bytes.get(frame.byte_range.clone()) else {
        return result;
    };
    let (from_width, from_height) = (frame.width as usize, frame.height as usize);
    let length = match image.format {
        PixelFormat::K8 => 1,
        PixelFormat::KA8 => 2,
        PixelFormat::RGB8 => 3,
        PixelFormat::RGBA8 | PixelFormat::BGRA8 => 4,
    };
    if from_width == 0 || from_height == 0 || bytes.len() < from_width * from_height * length {
        return result;
    }
    // Servo keeps the colours multiplied with the alpha value.
    let light = |red: u8, green: u8, blue: u8| {
        (54 * u32::from(red) + 183 * u32::from(green) + 19 * u32::from(blue)) / 256
    };
    let read = |x: usize, y: usize| -> u32 {
        let start = (y * from_width + x) * length;
        let pixel = &bytes[start..start + length];
        match (image.format, is_luminance) {
            (PixelFormat::K8, true) | (PixelFormat::KA8, true) => pixel[0].into(),
            (PixelFormat::K8, false) | (PixelFormat::RGB8, false) => 255,
            (PixelFormat::KA8, false) => pixel[1].into(),
            (PixelFormat::RGBA8, false) | (PixelFormat::BGRA8, false) => pixel[3].into(),
            (PixelFormat::RGB8, true) | (PixelFormat::RGBA8, true) => {
                light(pixel[0], pixel[1], pixel[2])
            },
            (PixelFormat::BGRA8, true) => light(pixel[2], pixel[1], pixel[0]),
        }
    };
    let lines = part
        .rows
        .clone()
        .zip(result.chunks_exact_mut(part.columns.len()));
    if (from_width, from_height) == (width, height) {
        for (y, line) in lines {
            for (x, value) in part.columns.clone().zip(line) {
                *value = read(x, y) as u8;
            }
        }
        return result;
    }
    let range = |index: usize, to: usize, from: usize| {
        let start = index * from / to;
        let end = ((index + 1) * from).div_ceil(to).max(start + 1).min(from);
        start..end
    };
    for (y, line) in lines {
        let rows = range(y, height, from_height);
        for (x, value) in part.columns.clone().zip(line) {
            let columns = range(x, width, from_width);
            let count = (rows.len() * columns.len()) as u64;
            let sum: u64 = rows
                .clone()
                .flat_map(|row| columns.clone().map(move |column| (column, row)))
                .map(|(column, row)| u64::from(read(column, row)))
                .sum();
            *value = (sum / count.max(1)) as u8;
        }
    }
    result
}

fn draw_gradient(
    gradient: &gradient::Description,
    size: LayoutSize,
    pixels: DeviceIntSize,
    part: &Part,
    is_luminance: bool,
) -> Vec<u8> {
    let stops: Vec<(f32, f32)> = gradient
        .stops
        .iter()
        .map(|stop: &GradientStop| (stop.offset, value(stop.color, is_luminance)))
        .collect();
    let scale = Size2D::<f32, ()>::new(
        size.width / pixels.width as f32,
        size.height / pixels.height as f32,
    );
    // Most gradients go straight to one side, and then all lines or all pixels of a line are equal.
    // The end of the line can be off by a tiny bit, because it comes from an angle.
    let (is_across, is_down) = match gradient.shape {
        Shape::Linear { start, end } => {
            let line = end - start;
            let length = line.square_length();
            let is_flat = |line: f32, size: f32| (line * size).abs() < length / 4096.;
            (
                is_flat(line.y, size.height),
                is_flat(line.x, size.width),
            )
        },
        _ => (false, false),
    };
    let columns = part.columns.clone().take(if is_down { 1 } else { usize::MAX });
    let rows = part.rows.clone().take(if is_across { 1 } else { usize::MAX });
    let mut result = Vec::with_capacity(columns.len() * rows.len());
    for y in rows {
        for x in columns.clone() {
            let point = Point2D::new(
                (x as i32 as f32 + 0.5) * scale.width,
                (y as i32 as f32 + 0.5) * scale.height,
            );
            let value = value_at(&stops, place_in(&gradient.shape, point), gradient.extend_mode);
            result.push((value * 255.).round() as u8);
        }
    }
    if is_down {
        result = result
            .iter()
            .flat_map(|value| std::iter::repeat_n(*value, part.columns.len()))
            .collect();
    }
    if is_across {
        result = result.repeat(part.rows.len());
    }
    result
}

/// How far along the gradient this point is. The gradient goes from 0 to 1.
pub(super) fn place_in(shape: &Shape, point: LayoutPoint) -> f32 {
    match *shape {
        Shape::Linear { start, end } => {
            let line = end - start;
            let length = line.square_length();
            if length > 0. {
                (point - start).dot(line) / length
            } else {
                1.
            }
        },
        Shape::Radial { center, radii } => {
            let point = point - center;
            if radii.width > 0. && radii.height > 0. {
                (point.x / radii.width).hypot(point.y / radii.height)
            } else {
                f32::MAX
            }
        },
        Shape::Conic { center, angle } => {
            let point = point - center;
            let turn = point.x.atan2(-point.y) - angle;
            (turn / std::f32::consts::TAU).rem_euclid(1.)
        },
    }
}

/// The two stops that this place is between, and how much of the second one it has.
pub(super) fn stop_at<Stop>(
    stops: &[Stop],
    offset: impl Fn(&Stop) -> f32,
    mut place: f32,
    extend_mode: ExtendMode,
) -> Option<(&Stop, &Stop, f32)> {
    let (first, last) = (stops.first()?, stops.last()?);
    let (start, end) = (offset(first), offset(last));
    if extend_mode == ExtendMode::Repeat && end > start {
        place = start + (place - start).rem_euclid(end - start);
    }
    if place < start {
        return Some((first, first, 0.));
    }
    let next = stops.partition_point(|stop| offset(stop) <= place);
    let (Some(before), Some(after)) = (stops.get(next.wrapping_sub(1)), stops.get(next)) else {
        return Some((last, last, 0.));
    };
    let share = (place - offset(before)) / (offset(after) - offset(before));
    Some((before, after, share))
}

fn value_at(stops: &[(f32, f32)], place: f32, extend_mode: ExtendMode) -> f32 {
    stop_at(stops, |stop| stop.0, place, extend_mode)
        .map_or(0., |(before, after, share)| before.1 + (after.1 - before.1) * share)
}

/// The masks of a page that WebRender has.
pub(crate) struct Masks {
    paint_api: CrossProcessPaintApi,
    webview_id: WebViewId,
    images: HashMap<Vec<u64>, Drawn>,
    /// Counts the display lists.
    now: u64,
}

struct Drawn {
    image: ImageKey,
    bytes: usize,
    used: u64,
    used_at: Instant,
}

impl Masks {
    pub(crate) fn new(paint_api: CrossProcessPaintApi, webview_id: WebViewId) -> Self {
        Self {
            paint_api,
            webview_id,
            images: HashMap::new(),
            now: 0,
        }
    }

    fn get(&mut self, name: &Vec<u64>) -> Option<ImageKey> {
        let drawn = self.images.get_mut(name)?;
        drawn.used = self.now;
        Some(drawn.image)
    }

    fn add(&mut self, name: Vec<u64>, image: ImageKey, size: DeviceIntSize, pixels: Vec<u8>) {
        let descriptor = ImageDescriptor::new(
            size.width,
            size.height,
            ImageFormat::R8,
            ImageDescriptorFlags::empty(),
        );
        let data = SerializableImageData::Raw(GenericSharedMemory::from_bytes(&pixels));
        self.paint_api.add_image(image, descriptor, data, false);
        self.images.insert(
            name,
            Drawn {
                image,
                bytes: pixels.len(),
                used: self.now,
                used_at: Instant::now(),
            },
        );
    }

    /// Call this once WebRender has a new display list.
    pub(crate) fn forget_unused(&mut self) {
        let now = Instant::now();
        let mut unused = 0;
        let mut forgotten = Vec::new();
        for drawn in self.images.values_mut() {
            if drawn.used == self.now {
                drawn.used_at = now;
            } else {
                unused += drawn.bytes;
            }
        }
        self.images.retain(|_, drawn| {
            let stays = drawn.used == self.now ||
                now - drawn.used_at < UNUSED &&
                    (unused <= MOST_UNUSED_BYTES || drawn.used + 1 == self.now);
            if !stays {
                forgotten.push(ImageUpdate::DeleteImage(drawn.image));
            }
            stays
        });
        self.now += 1;
        self.delete(forgotten);
    }

    fn delete(&self, images: Vec<ImageUpdate>) {
        if !images.is_empty() {
            self.paint_api
                .update_images(self.webview_id.into(), images.into());
        }
    }
}

impl Drop for Masks {
    fn drop(&mut self) {
        let images = self.images.values();
        self.delete(
            images
                .map(|drawn| ImageUpdate::DeleteImage(drawn.image))
                .collect(),
        );
    }
}
