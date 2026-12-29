//! What makes the window look like the pictures: icons, corners and edges are made of dots too.

use std::ops::RangeInclusive;

use egui::epaint::{CircleShape, RectShape};
use egui::{
    Color32, Context, FullOutput, Mesh, Painter, Plugin, Pos2, Rect, Shape, Stroke, StrokeKind,
    pos2, vec2,
};

use crate::look::{ink, paper};

/// How wide a dot is, in egui's units.
pub const DOT: f32 = 2.0;
/// How many dots wide the edge is where the sidebar ends and a picture begins.
const EDGE: usize = 8;

/// A drawing with one letter for each dot. `#` is a dot, and everything else is empty.
pub type Icon = &'static [&'static str];

pub const SIDEBAR: Icon = &[".######.", "#..#...#", "#..#...#", "#..#...#", "#..#...#", ".######."];
pub const BACK: Icon = &["...#", "..#.", ".#..", "#...", ".#..", "..#.", "...#"];
pub const FORWARD: Icon = &["#...", ".#..", "..#.", "...#", "..#.", ".#..", "#..."];
pub const UP: Icon = &["...#...", "..#.#..", ".#...#.", "#.....#"];
pub const DOWN: Icon = &["#.....#", ".#...#.", "..#.#..", "...#..."];
pub const SMALL_DOWN: Icon = &["#...#", ".#.#.", "..#.."];
pub const SMALL_RIGHT: Icon = &["#.", ".#", "#."];
pub const RELOAD: Icon = &[
    "..####.#", ".#....##", "#....###", "#.......", "#......#", "#......#", ".#....#.", "..####..",
];
pub const LEAVE: Icon = &[
    "###.####", "#.....##", "#....#.#", "#...#..#", "#..#....", "#......#", "#......#", "########",
];
pub const CROSS: Icon = &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"];
pub const TICK: Icon = &["....#", "#..#.", ".##.."];
pub const PLUS: Icon = &["..#..", "..#..", "#####", "..#..", "..#.."];
pub const MINUS: Icon = &["#####"];
pub const RIBBON: Icon = &["#####", "#...#", "#...#", "#...#", "#...#", "##.##", "#...#"];
pub const FULL_RIBBON: Icon = &["#####", "#####", "#####", "#####", "#####", "##.##", "#...#"];
pub const BOLT: Icon =
    &["...##..", "..#.#..", ".#..##.", "#.....#", ".##..#.", "..#.#..", "..##..."];
pub const FULL_BOLT: Icon =
    &["....##.", "...##..", "..##...", ".#####.", "...##..", "..##...", ".##...."];
pub const MORE: Icon = &["##.##.##", "##.##.##"];
/// The corner of a sheet of paper that is folded over: what is missing of the sheet, and its back.
pub const FOLD_GAP: Icon = &["######", ".#####", "..####", "...###", "....##", ".....#"];
pub const FOLD: Icon = &["......", "#.....", "##....", "###...", "####..", "#####."];
/// A sheet of paper with a folded corner, which stands for a folio.
pub const FOLIO: Icon =
    &["#####..", "#...##.", "#...###", "#.....#", "#.....#", "#.....#", "#.....#", "#######"];
pub const SLIDERS: Icon =
    &[".....##.", "#####..#", ".....##.", "........", ".##.....", "#..#####", ".##....."];
pub const SEARCH: Icon = &[
    ".####...", "#....#..", "#....#..", "#....#..", "#....#..", ".#####..", "......#.", ".......#",
];
pub const BRUSH: Icon = &[
    "......##", ".....###", "....###.", "...###..", ".##.#...", "####....", "####....", "###.....",
];

pub const SHIELD: Icon =
    &["#######", "#.....#", "#.....#", "#.....#", "#.....#", ".#...#.", "..#.#..", "...#..."];
pub const SHIELD_OFF: Icon =
    &["#######", "#....##", "#...#.#", "#..#..#", "#.#...#", ".#...#.", "..#.#..", "...#..."];
/// The earth, for the way to the internet.
pub const GLOBE: Icon =
    &["..###..", ".#.#.#.", "#..#..#", "#######", "#..#..#", ".#.#.#.", "..###.."];
/// A mask, for a hidden window.
pub const MASK: Icon = &["#.......#", "#########", "#..###..#", "#..#.#..#", ".##...##."];
pub const KEY: Icon = &[".##.....", "#..#....", "#..#####", "#..#.#.#", ".##....."];
pub const CLOCK: Icon = &[
    "..####..", ".#....#.", "#..#...#", "#..#...#", "#..###.#", "#......#", ".#....#.", "..####..",
];
pub const HOURGLASS: Icon =
    &["#######", ".#...#.", "..###..", "...#...", "..#.#..", ".#.#.#.", "#######"];
pub const MOON: Icon = &[
    "..###...", ".##.....", "##......", "##......", "##.....#", ".##...##", "..#####.", "...###..",
];
pub const KEYBOARD: Icon =
    &["#########", "#.......#", "#.#.#.#.#", "#.......#", "#..###..#", "#########"];
/// A chip with its feet.
pub const CHIP: Icon =
    &["..#.#.#..", ".#######.", "##.....##", ".#.....#.", "##.....##", ".#######.", "..#.#.#.."];
pub const ARRIVE: Icon =
    &["...##...", "...##...", ".#.##.#.", "..####..", "#..##..#", "#......#", "########"];
/// A file on its way to where it stays.
pub const SAVE: Icon =
    &["...#...", "...#...", "...#...", ".#.#.#.", "..###..", "...#...", ".......", "#######"];
/// Two sheets that are the same.
pub const COPY: Icon =
    &["#####...", "#...#...", "#.######", "#.#....#", "###....#", "..#....#", "..######"];
/// A page that fills everything up to its corners.
pub const SCREEN: Icon =
    &["###..###", "#......#", "........", "........", "........", "#......#", "###..###"];
/// A square that turns over dot by dot.
pub const DISSOLVE: Icon = &[
    "####.#.#", "###.#.#.", "####.#..", "###.#...", "##.#.#..", "###.#...", "##.#....", "###.#.#.",
];
pub const LOUDSPEAKER: Icon =
    &["...#..#.", "..##...#", "####.#.#", "####.#.#", "####.#.#", "..##...#", "...#..#."];
pub const MUTED: Icon =
    &["...#....", "..##....", "####.#.#", "####..#.", "####.#.#", "..##....", "...#...."];
pub const ROBOT: Icon =
    &["...##...", ".######.", "########", "#..##..#", "########", ".##..##.", ".######."];
/// Where an agent points, and the line around it.
const POINTER: Icon =
    &["#.....", "##....", "###...", "####..", "#####.", "######", "####..", "#..##."];
const POINTER_LINE: Icon = &[
    "##......", "###.....", "####....", "#####...", "######..", "#######.", "########", "########",
    "########", "###.###.",
];
/// A wren, with its tail up.
pub const WREN: Icon = &[
    ".......#", "..##..##", ".#.#..##", "####.###", ".#######", ".######.", "..####..", "..#..#..",
];

pub const ROWS: Icon = &["##.#####", "........", "##.#####", "........", "##.#####"];
pub const FILM: Icon =
    &["########", "#.#..#.#", "###..###", "#.#..#.#", "###..###", "#.#..#.#", "########"];
pub const CODE: Icon = &["..#..#..", ".#....#.", "#......#", ".#....#.", "..#..#.."];
/// What a bird sings.
pub const NOTE: Icon = &["..##..", "..#.#.", "..#..#", "..#...", "###...", "###..."];

/// The size of a dot in pixels. All dots have the same size on every screen.
pub fn dot(scale: f32) -> f32 {
    (DOT * scale).round().max(1.0)
}

pub fn draw(painter: &Painter, center: Pos2, color: Color32, icon: Icon) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let size = vec2(icon[0].len() as f32, icon.len() as f32) * dot;
    let corner = (center.to_vec2() * scale - size / 2.0).round();
    let mut mesh = Mesh::default();
    for (y, row) in icon.iter().enumerate() {
        for (x, _) in row.bytes().enumerate().filter(|(_, letter)| *letter == b'#') {
            let place = corner + vec2(x as f32, y as f32) * dot;
            add(&mut mesh, scale, [place.x, place.y, place.x + dot, place.y + dot], color);
        }
    }
    painter.add(mesh);
}

/// Draws an arrow whose tip is at `place`. It has to be easy to see on every page.
pub fn pointer(painter: &Painter, place: Pos2) {
    for (icon, color, edge) in [(POINTER_LINE, paper(), 1.0), (POINTER, ink(), 0.0)] {
        let size = vec2(icon[0].len() as f32, icon.len() as f32) * DOT;
        draw(painter, place + size / 2.0 - vec2(edge, edge) * DOT, color, icon);
    }
}

/// Lets `color` run out into the picture next to it, dot by dot. `from_left` says on which side of
/// `area` the colour is.
pub fn edge(painter: &Painter, area: Rect, from_left: bool, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let mut mesh = Mesh::default();
    let (left, right) = ((area.left() * scale).round(), (area.right() * scale).round());
    let (top, bottom) = ((area.top() * scale).round(), (area.bottom() * scale).round());
    for row in 0..((bottom - top) / dot).ceil() as usize {
        let y = top + row as f32 * dot;
        for column in 0..EDGE {
            let gone = (column as f32 + 0.5) / EDGE as f32;
            if threshold(column, row) <= gone {
                continue;
            }
            let x = column as f32 * dot;
            let x = if from_left { left + x } else { right - x - dot };
            add(&mut mesh, scale, [x, y, x + dot, (y + dot).min(bottom)], color);
        }
    }
    painter.add(mesh);
}

/// Lets `color`, which is below `area`, run out into the picture that is there.
pub fn rise(painter: &Painter, area: Rect, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let mut mesh = Mesh::default();
    let area = Rect::from_min_max((area.min * scale).round(), (area.max * scale).round());
    let rows = (area.height() / dot).ceil();
    for row in 0..rows as usize {
        let gone = (row as f32 + 0.5) / rows;
        let bottom = area.bottom() - row as f32 * dot;
        for column in 0..(area.width() / dot).ceil() as usize {
            if threshold(column, row) > gone {
                let left = area.left() + column as f32 * dot;
                let right = (left + dot).min(area.right());
                add(&mut mesh, scale, [left, bottom - dot, right, bottom], color);
            }
        }
    }
    painter.add(mesh);
}

/// Draws the way from one place to the next: every other dot of a line.
pub fn trail(painter: &Painter, from: Pos2, to: f32, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let mut mesh = Mesh::default();
    let (mut left, top) = ((from.x * scale).round(), (from.y * scale - dot / 2.0).round());
    while left + dot <= to * scale {
        add(&mut mesh, scale, [left, top, left + dot, top + dot], color);
        left += 2.0 * dot;
    }
    painter.add(mesh);
}

/// Draws a bar that is as long as the part that `count` is of `most`. Its end runs out in dots.
pub fn bar(painter: &Painter, area: Rect, count: u64, most: u64, color: Color32) {
    let part = count as f32 / most.max(1) as f32;
    let scale = painter.pixels_per_point();
    // Even the smallest one shows.
    let length = (area.width() * part.min(1.0)).max(2.0 * DOT);
    let end = area.left() + ((length * scale) / dot(scale)).round() * dot(scale) / scale;
    let soft = (EDGE as f32 * dot(scale) / scale).min(end - area.left());
    let solid = area.with_max_x(end - soft);
    if solid.is_positive() {
        painter.rect_filled(solid, 0.0, color);
    }
    if soft > 2.0 * DOT {
        edge(painter, area.with_min_x(end - soft), true, color);
    } else {
        painter.rect_filled(area.with_min_x(end - soft).with_max_x(end), 0.0, color);
    }
}

/// How many dots there are from one thorn to the next.
const THORN_STEP: usize = 9;
/// A thorn that points up. The ones that point down are its reflection.
const THORN: Icon = &["...#.", "...#.", "..##.", ".###.", "#####"];
/// A leaf without a thorn.
const LEAF: Icon = &[".##.", "####", "###.", "#..."];

/// How many thorns a branch of this width has room for.
pub fn most_thorns(width: f32) -> usize {
    (width / DOT) as usize / THORN_STEP
}

/// Draws a branch across the middle of `area`, with this many thorns from the left on. Where there
/// is no thorn yet, it has leaves.
pub fn branch(painter: &Painter, area: Rect, thorns: usize, color: Color32, thorn_color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let corner = (area.left_center().to_vec2() * scale).round();
    // The branch bends a little, in whole dots.
    let height = |column: usize| (2.2 * (column as f32 * 0.09).sin()).round();
    let mut mesh = Mesh::default();
    let mut put = |column: usize, row: f32, color| {
        let place = corner + vec2(column as f32, row) * dot;
        add(&mut mesh, scale, [place.x, place.y, place.x + dot, place.y + dot], color);
    };
    for column in 0..(area.width() * scale / dot) as usize {
        for row in 0..2 {
            put(column, height(column) + row as f32, color);
        }
    }
    for index in 0..most_thorns(area.width()) {
        let left = index * THORN_STEP + 2;
        let is_up = index % 2 == 0;
        let (icon, color) = if index < thorns { (THORN, thorn_color) } else { (LEAF, color) };
        // Leaves are fewer than thorns, or the branch would look the same everywhere.
        if index >= thorns && index % 3 != 0 {
            continue;
        }
        let base = height(left + 2);
        for (row, dots) in icon.iter().rev().enumerate() {
            let row = row as f32;
            let row = if is_up { base - 1.0 - row } else { base + 2.0 + row };
            for (column, _) in dots.bytes().enumerate().filter(|(_, letter)| *letter == b'#') {
                put(left + column, row, color);
            }
        }
    }
    painter.add(mesh);
}

/// Draws a hedge from the top to the bottom, with its left side at `left`. Leaves are only on the
/// other side, where nobody comes from.
pub fn hedge(painter: &Painter, left: f32, height: RangeInclusive<f32>, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let corner = (vec2(left, *height.start()) * scale).round();
    let rows = ((height.end() - height.start()) * scale / dot) as usize;
    let mut mesh = Mesh::default();
    let mut put = |column: usize, row: usize| {
        let place = corner + vec2(column as f32, row as f32) * dot;
        add(&mut mesh, scale, [place.x, place.y, place.x + dot, place.y + dot], color);
    };
    for row in 0..rows {
        put(0, row);
        put(1, row);
    }
    for top in (4..rows.saturating_sub(4)).step_by(18) {
        for (row, dots) in LEAF.iter().enumerate() {
            for (column, _) in dots.bytes().enumerate().filter(|(_, letter)| *letter == b'#') {
                put(2 + column, top + row);
            }
        }
    }
    painter.add(mesh);
}

/// Draws a thorn that points to the left, with the middle of its base at `base`.
pub fn thorn(painter: &Painter, base: Pos2, color: Color32) {
    let scale = painter.pixels_per_point();
    let dot = dot(scale);
    let middle = (base.to_vec2() * scale).round() - vec2(THORN.len() as f32, 2.0) * dot;
    let mut mesh = Mesh::default();
    for (column, dots) in THORN.iter().enumerate() {
        for (row, _) in dots.bytes().enumerate().filter(|(_, letter)| *letter == b'#') {
            let place = middle + vec2(column as f32, row as f32) * dot;
            add(&mut mesh, scale, [place.x, place.y, place.x + dot, place.y + dot], color);
        }
    }
    painter.add(mesh);
}

/// The order in which the dots of 4 by 4 turn over, from 0 to 1. The pictures use a pattern like it.
pub fn threshold(x: usize, y: usize) -> f32 {
    const ORDER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    (f32::from(ORDER[y % 4][x % 4]) + 0.5) / 16.0
}

/// Draws all round corners and circles of the window in steps.
///
/// It works on what egui is about to draw, so that menus, fields, buttons and choices look alike
/// without a word about it in the code that shows them.
pub struct Steps;

impl Plugin for Steps {
    fn debug_name(&self) -> &'static str {
        "steps"
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        for shape in &mut output.shapes {
            take_steps(&mut shape.shape, output.pixels_per_point);
        }
    }
}

fn take_steps(shape: &mut Shape, scale: f32) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| take_steps(shape, scale)),
        Shape::Rect(rect) => {
            // Shadows and pictures stay as they are.
            let is_plain = rect.blur_width == 0.0 && rect.brush.is_none() && rect.angle == 0.0;
            if is_plain && rect.corner_radius != egui::CornerRadius::ZERO {
                *shape = stepped(rect, scale);
            }
        }
        Shape::Circle(CircleShape { center, radius, fill, stroke }) => {
            let rect = Rect::from_center_size(*center, egui::Vec2::splat(*radius * 2.0));
            let rect = RectShape::new(rect, *radius, *fill, *stroke, StrokeKind::Middle);
            *shape = stepped(&rect, scale);
        }
        _ => {}
    }
}

fn stepped(shape: &RectShape, scale: f32) -> Shape {
    let Stroke { width, color } = shape.stroke;
    let width = if width > 0.0 && color.a() > 0 { (width * scale).round().max(1.0) } else { 0.0 };
    let outside = match shape.stroke_kind {
        StrokeKind::Inside => 0.0,
        StrokeKind::Middle => (width / 2.0).round(),
        StrokeKind::Outside => width,
    };
    let radius = shape.corner_radius;
    let radius =
        [radius.nw, radius.ne, radius.sw, radius.se].map(|radius| f32::from(radius) * scale);
    let rect = shape.rect * scale;
    let whole = Outline::new(rect, outside, radius, dot(scale));
    let inside = Outline::new(rect, outside - width, radius, dot(scale));

    let mut mesh = Mesh::default();
    let mut rows = whole.rows();
    rows.extend(inside.rows());
    rows.sort_by(f32::total_cmp);
    rows.dedup();
    for band in rows.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let Some((left, right)) = whole.span(top) else { continue };
        let Some((from, to)) = inside.span(top) else {
            add(&mut mesh, scale, [left, top, right, bottom], color);
            continue;
        };
        add(&mut mesh, scale, [from, top, to, bottom], shape.fill);
        add(&mut mesh, scale, [left, top, from, bottom], color);
        add(&mut mesh, scale, [to, top, right, bottom], color);
    }
    Shape::mesh(mesh)
}

/// A rectangle with corners made of dots, in pixels.
struct Outline {
    rect: Rect,
    /// The size of the corners in dots: top left, top right, bottom left, bottom right.
    corners: [usize; 4],
    dot: f32,
}

impl Outline {
    fn new(rect: Rect, grow: f32, radius: [f32; 4], dot: f32) -> Self {
        let rect = Rect::from_min_max(rect.min.round(), rect.max.round()).expand(grow);
        let most = (rect.width().min(rect.height()) / 2.0 / dot).max(0.0) as usize;
        let corners = radius.map(|radius| {
            // A square corner stays one, and a round one stays at least a little round.
            let dots = ((radius + grow).max(0.0) / dot).round() as usize;
            if radius > 0.0 { dots.max(1).min(most) } else { 0 }
        });
        Self { rect, corners, dot }
    }

    /// The heights at which the outline changes.
    fn rows(&self) -> Vec<f32> {
        let [nw, ne, sw, se] = self.corners;
        let top = (0..=nw.max(ne)).map(|row| self.rect.top() + row as f32 * self.dot);
        let bottom = (0..=sw.max(se)).map(|row| self.rect.bottom() - row as f32 * self.dot);
        top.chain(bottom).collect()
    }

    /// Where the outline begins and ends in the row of pixels below `top`.
    fn span(&self, top: f32) -> Option<(f32, f32)> {
        let Rect { min, max } = self.rect;
        if top < min.y || top >= max.y || min.x >= max.x {
            return None;
        }
        let from_top = ((top - min.y) / self.dot) as usize;
        let from_bottom = ((max.y - top) / self.dot).ceil() as usize - 1;
        let [nw, ne, sw, se] = self.corners;
        let left = missing(nw, from_top).max(missing(sw, from_bottom)) as f32 * self.dot;
        let right = missing(ne, from_top).max(missing(se, from_bottom)) as f32 * self.dot;
        Some((min.x + left, max.x - right))
    }
}

/// How many dots a round corner of `size` dots leaves out in one of its rows.
fn missing(size: usize, row: usize) -> usize {
    if row >= size {
        return 0;
    }
    // A corner of one dot would otherwise be no corner at all.
    if size == 1 {
        return 1;
    }
    let (size, up) = (size as f32, (size - row) as f32 - 0.5);
    (size - (size * size - up * up).sqrt()).round() as usize
}

fn add(mesh: &mut Mesh, scale: f32, [left, top, right, bottom]: [f32; 4], color: Color32) {
    if right > left && bottom > top && color.a() > 0 {
        let rect = Rect::from_min_max(pos2(left, top) / scale, pos2(right, bottom) / scale);
        mesh.add_colored_rect(rect, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_rows_of_the_same_length() {
        for icon in [
            SIDEBAR,
            BACK,
            FORWARD,
            UP,
            DOWN,
            SMALL_DOWN,
            SMALL_RIGHT,
            RELOAD,
            LEAVE,
            CROSS,
            TICK,
            PLUS,
            MINUS,
            SAVE,
            SCREEN,
            RIBBON,
            FULL_RIBBON,
            BOLT,
            FULL_BOLT,
            MORE,
            FOLD_GAP,
            FOLD,
            FOLIO,
            SLIDERS,
            SEARCH,
            BRUSH,
            SHIELD,
            SHIELD_OFF,
            GLOBE,
            KEY,
            CLOCK,
            HOURGLASS,
            KEYBOARD,
            ARRIVE,
            DISSOLVE,
            LOUDSPEAKER,
            MUTED,
            ROBOT,
            WREN,
            NOTE,
            MASK,
            MOON,
            ROWS,
            CODE,
        ] {
            assert!(icon.iter().all(|row| row.len() == icon[0].len()), "{icon:?}");
        }
    }

    #[test]
    fn corners_get_steps() {
        assert_eq!([0, 1, 2, 3].map(|row| missing(4, row)), [2, 1, 0, 0]);
        assert_eq!([0, 1].map(|row| missing(1, row)), [1, 0]);
        assert_eq!(missing(0, 0), 0);
    }

    /// The mesh covers what the outline says: nothing twice, and nothing outside.
    #[test]
    fn a_line_goes_around_the_whole_shape() {
        let rect = Rect::from_min_size(pos2(3.0, 5.0), vec2(40.0, 30.0));
        let area = |shape: RectShape| {
            let Shape::Mesh(mesh) = stepped(&shape, 1.5) else { panic!("it should be a mesh") };
            let place = shape.rect.expand(1.0);
            assert!(mesh.vertices.iter().all(|corner| place.contains(corner.pos)));
            let sizes = mesh.vertices.as_chunks::<4>().0.iter();
            sizes.map(|corner| corner[3].pos - corner[0].pos).map(|v| v.x * v.y).sum::<f32>()
        };
        let filled = area(RectShape::filled(rect, 8, Color32::RED));
        let line = Stroke::new(2.0, Color32::BLUE);
        let kind = StrokeKind::Inside;
        let both = area(RectShape::new(rect, 8, Color32::RED, line, kind));
        assert!((filled - both).abs() < 0.01, "{filled} {both}");
        let only_line = area(RectShape::stroke(rect, 8, line, kind));
        assert!(only_line > 200.0 && only_line < filled / 2.0, "{only_line}");
        // Small and empty shapes don't break anything.
        let empty = Rect::from_min_size(rect.min, vec2(1.0, 0.0));
        assert_eq!(area(RectShape::filled(empty, 8, Color32::RED)), 0.0);
    }
}
