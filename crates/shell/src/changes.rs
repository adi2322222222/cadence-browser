//! Finds out which parts of the window look different, so that nobody has to draw the rest again.
//!
//! Everything in the window is made of triangles, painted one after the other. If the same ones are
//! still there in the same order, everything outside of the others looks the same. So this finds
//! the triangles that came, went or changed, and where they are.

use egui::epaint::{Mesh, Primitive};
use egui::{ClippedPrimitive, Rect, TextureId};

/// Parts of the window that are drawn on their own. With more than that, some lie together.
const MOST: usize = 4;
/// Longer lists than this aren't compared one by one.
const LONGEST: usize = 200;

/// Parts of the window, in whole pixels from the top left corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    parts: Vec<Rect>,
    is_everything: bool,
}

impl Parts {
    pub fn everything() -> Self {
        Self { parts: Vec::new(), is_everything: true }
    }

    pub fn is_empty(&self) -> bool {
        !self.is_everything && self.parts.is_empty()
    }

    /// Adds an area in pixels. It gets larger until its edges are between two pixels.
    pub fn add(&mut self, area: Rect) {
        let mut area = Rect::from_min_max(area.min.floor(), area.max.ceil());
        if self.is_everything || !area.is_positive() {
            return;
        }
        let growth = |part: &Rect, area: Rect| part.union(area).area() - part.area() - area.area();
        loop {
            let nearest = (0..self.parts.len()).min_by(|one, other| {
                growth(&self.parts[*one], area).total_cmp(&growth(&self.parts[*other], area))
            });
            let Some(nearest) = nearest else { break };
            let part = self.parts[nearest];
            // Two that lie close together are cheaper as one.
            let is_near = growth(&part, area) <= (part.area() + area.area()) / 4.0;
            if !is_near && self.parts.len() < MOST {
                break;
            }
            self.parts.swap_remove(nearest);
            area = area.union(part);
        }
        self.parts.push(area);
    }

    pub fn add_all(&mut self, other: &Self) {
        self.is_everything |= other.is_everything;
        other.parts.iter().for_each(|part| self.add(*part));
    }

    /// Everything that is inside of the window.
    pub fn within(&self, window: Rect) -> Vec<Rect> {
        if self.is_everything {
            return vec![window];
        }
        let parts = self.parts.iter().map(|part| part.intersect(window));
        parts.filter(|part| part.is_positive()).collect()
    }
}

/// Adds everything that looks different in `after`, apart from the page. `scale` is the number of
/// pixels per point.
pub fn find(
    parts: &mut Parts,
    before: &[ClippedPrimitive],
    after: &[ClippedPrimitive],
    scale: f32,
) {
    let mut add = |area: Rect| parts.add(area * scale);
    let is_like = |(one, other): &(&ClippedPrimitive, &ClippedPrimitive)| is_like(one, other);
    let start = before.iter().zip(after).take_while(is_like).count();
    let (first, before) = before.split_at(start);
    let (first_after, after) = after.split_at(start);
    let end = before.iter().rev().zip(after.iter().rev()).take_while(is_like).count();
    let (before, last) = before.split_at(before.len() - end);
    let (after, last_after) = after.split_at(after.len() - end);
    for (one, other) in first.iter().zip(first_after).chain(last.iter().zip(last_after)) {
        compare(one, other, &mut add);
    }
    if before.len().max(after.len()) > LONGEST {
        before.iter().chain(after).for_each(|gone| add(bounds(gone)));
        return;
    }
    // How many of the rest can still be paired up, beginning with one from each list.
    let width = after.len() + 1;
    let mut pairs = vec![0_u16; (before.len() + 1) * width];
    for (i, one) in before.iter().enumerate().rev() {
        for (j, other) in after.iter().enumerate().rev() {
            pairs[i * width + j] = if is_like(&(one, other)) {
                pairs[(i + 1) * width + j + 1] + 1
            } else {
                pairs[(i + 1) * width + j].max(pairs[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < before.len() || j < after.len() {
        match (before.get(i), after.get(j)) {
            (Some(one), Some(other)) if is_like(&(one, other)) => {
                compare(one, other, &mut add);
                (i, j) = (i + 1, j + 1);
            }
            (Some(gone), other)
                if other.is_none() || pairs[(i + 1) * width + j] >= pairs[i * width + j + 1] =>
            {
                add(bounds(gone));
                i += 1;
            }
            (_, Some(new)) => {
                add(bounds(new));
                j += 1;
            }
            _ => return,
        }
    }
}

/// Everything that is made of this picture.
pub fn made_of(picture: &[ClippedPrimitive], texture: TextureId) -> impl Iterator<Item = Rect> {
    let uses = move |part: &&ClippedPrimitive| matches!(&part.primitive, Primitive::Mesh(mesh) if mesh.texture_id == texture);
    picture.iter().filter(uses).map(bounds)
}

/// Where the page is in the window.
pub fn page(picture: &[ClippedPrimitive]) -> impl Iterator<Item = Rect> {
    let is_page = |part: &&ClippedPrimitive| matches!(part.primitive, Primitive::Callback(_));
    picture.iter().filter(is_page).map(bounds)
}

/// Whether two of them can be the same thing, before and after something in it changed.
fn is_like(one: &ClippedPrimitive, other: &ClippedPrimitive) -> bool {
    one.clip_rect == other.clip_rect
        && match (&one.primitive, &other.primitive) {
            (Primitive::Mesh(one), Primitive::Mesh(other)) => one.texture_id == other.texture_id,
            (Primitive::Callback(one), Primitive::Callback(other)) => one.rect == other.rect,
            _ => false,
        }
}

/// Where it is, in points.
pub fn bounds(part: &ClippedPrimitive) -> Rect {
    let bounds = match &part.primitive {
        Primitive::Mesh(mesh) => mesh.calc_bounds(),
        Primitive::Callback(page) => page.rect,
    };
    bounds.intersect(part.clip_rect)
}

/// Adds everything between the first and the last triangle that is different.
fn compare(one: &ClippedPrimitive, other: &ClippedPrimitive, add: &mut impl FnMut(Rect)) {
    let (Primitive::Mesh(before), Primitive::Mesh(after)) = (&one.primitive, &other.primitive)
    else {
        return;
    };
    let same = |(one, other): &(usize, usize)| {
        let corner = |mesh: &Mesh, index| mesh.vertices[mesh.indices[index] as usize];
        corner(before, *one) == corner(after, *other)
    };
    let (long, long_after) = (before.indices.len(), after.indices.len());
    let start = (0..long).zip(0..long_after).take_while(same).count() / 3 * 3;
    if start == long && start == long_after {
        return;
    }
    let rest = (start..long).rev().zip((start..long_after).rev());
    let end = rest.take_while(same).count() / 3 * 3;
    let mut area = Rect::NOTHING;
    for (mesh, long) in [(before, long), (after, long_after)] {
        for index in &mesh.indices[start..long - end] {
            area.extend_with(mesh.vertices[*index as usize].pos);
        }
    }
    add(area.intersect(one.clip_rect));
}

/// Whether two pictures of the window look the same, apart from the page in them.
#[cfg(test)]
pub fn looks_same(one: &[ClippedPrimitive], other: &[ClippedPrimitive]) -> bool {
    let mut parts = Parts::default();
    find(&mut parts, one, other, 1.0);
    parts.is_empty()
}

#[cfg(test)]
pub mod painted {
    use std::hash::{DefaultHasher, Hash, Hasher};

    use egui::epaint::Vertex;
    use egui::{Pos2, pos2};

    use super::*;

    /// Paints both pictures and compares them, one of `every` by `every` pixels. Panics if they
    /// are different anywhere outside of what [`find`] says. Returns the share of the window that
    /// this is.
    pub fn check(
        before: &[ClippedPrimitive],
        after: &[ClippedPrimitive],
        window: Rect,
        every: usize,
    ) -> f32 {
        let mut parts = Parts::default();
        find(&mut parts, before, after, 1.0);
        let parts = parts.within(window);
        let (before, after) = (paint(before, window, every), paint(after, window, every));
        let columns = window.width() as usize / every + 1;
        for (index, _) in before.iter().zip(&after).enumerate().filter(|(_, (a, b))| a != b) {
            let place = place(index % columns, index / columns, every);
            let is_found = parts.iter().any(|part| part.contains(place));
            assert!(is_found, "{place} looks different, but only {parts:?} is drawn");
        }
        parts.iter().map(|part| part.area()).sum::<f32>() / window.area()
    }

    fn place(column: usize, row: usize, every: usize) -> Pos2 {
        pos2((column * every) as f32 + 0.5, (row * every) as f32 + 0.5)
    }

    /// Everything that is painted on each of the pixels, as one number.
    fn paint(picture: &[ClippedPrimitive], window: Rect, every: usize) -> Vec<u64> {
        let columns = window.width() as usize / every + 1;
        let rows = window.height() as usize / every + 1;
        let mut pixels = vec![0_u64; columns * rows];
        for part in picture {
            let Primitive::Mesh(mesh) = &part.primitive else { continue };
            for corners in mesh.indices.as_chunks::<3>().0 {
                let corners = corners.map(|corner| mesh.vertices[corner as usize]);
                let mut area = Rect::NOTHING;
                corners.iter().for_each(|corner| area.extend_with(corner.pos));
                let area = area.intersect(part.clip_rect).intersect(window);
                if !area.is_positive() {
                    continue;
                }
                let number = number(mesh.texture_id, &corners);
                let from = |from: f32| (from / every as f32) as usize;
                for row in from(area.top())..=from(area.bottom()).min(rows - 1) {
                    for column in from(area.left())..=from(area.right()).min(columns - 1) {
                        let place = place(column, row, every);
                        if area.contains(place) && is_inside(place, corners.map(|c| c.pos)) {
                            let pixel = &mut pixels[row * columns + column];
                            *pixel = pixel.wrapping_mul(31).wrapping_add(number);
                        }
                    }
                }
            }
        }
        pixels
    }

    fn number(texture: TextureId, corners: &[Vertex; 3]) -> u64 {
        let mut hasher = DefaultHasher::new();
        texture.hash(&mut hasher);
        for Vertex { pos, uv, color } in corners {
            [pos.x, pos.y, uv.x, uv.y].map(f32::to_bits).hash(&mut hasher);
            color.hash(&mut hasher);
        }
        hasher.finish()
    }

    fn is_inside(place: Pos2, [a, b, c]: [Pos2; 3]) -> bool {
        let side = |from: Pos2, to: Pos2| (to - from).rot90().dot(place - from);
        let sides = [side(a, b), side(b, c), side(c, a)];
        sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
    }
}

#[cfg(test)]
mod tests {
    use egui::{Color32, Pos2, pos2, vec2};

    use super::painted::check;
    use super::*;

    const WINDOW: Rect = Rect { min: Pos2::ZERO, max: pos2(400.0, 300.0) };

    fn boxes(clip: Rect, boxes: &[(f32, f32, Color32)]) -> ClippedPrimitive {
        let mut mesh = Mesh::default();
        for (left, top, color) in boxes {
            let area = Rect::from_min_size(pos2(*left, *top), vec2(20.0, 10.0));
            mesh.add_colored_rect(area, *color);
        }
        ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) }
    }

    const RED: Color32 = Color32::RED;
    const BLUE: Color32 = Color32::BLUE;

    #[test]
    fn only_what_changed_is_found() {
        let row = |colors: [Color32; 4]| {
            let boxes = colors.iter().enumerate();
            let boxes: Vec<_> = boxes.map(|(i, color)| (i as f32 * 50.0, 5.0, *color)).collect();
            self::boxes(WINDOW, &boxes)
        };
        let find = |before: &[_], after: &[_]| {
            check(before, after, WINDOW, 1);
            let mut parts = Parts::default();
            super::find(&mut parts, before, after, 1.0);
            parts.within(WINDOW)
        };
        let before = [row([RED; 4])];
        assert!(find(&before, &before).is_empty());
        let one = Rect::from_min_size(pos2(50.0, 5.0), vec2(20.0, 10.0));
        assert_eq!(find(&before, &[row([RED, BLUE, RED, RED])]), [one]);
        // Something new appears between two that stay, and goes again.
        let tip = boxes(
            Rect::from_min_size(pos2(200.0, 200.0), vec2(10.0, 50.0)),
            &[(195.0, 205.0, BLUE)],
        );
        let last = boxes(WINDOW, &[(300.0, 200.0, RED)]);
        let without = [before[0].clone(), last.clone()];
        let with = [before[0].clone(), tip, last];
        let place = Rect::from_min_size(pos2(200.0, 205.0), vec2(10.0, 10.0));
        assert_eq!(find(&without, &with), [place]);
        assert_eq!(find(&with, &without), [place]);
    }

    #[test]
    fn things_that_change_places_are_found() {
        // The one that is painted last covers the other.
        let (one, other) = ((10.0, 10.0, RED), (20.0, 15.0, BLUE));
        let clip = |right| WINDOW.with_max_x(right);
        let pictures = [
            vec![boxes(WINDOW, &[one, other])],
            vec![boxes(WINDOW, &[other, one])],
            vec![boxes(clip(100.0), &[one]), boxes(clip(200.0), &[other])],
            vec![boxes(clip(200.0), &[other]), boxes(clip(100.0), &[one])],
            vec![boxes(clip(25.0), &[one, other])],
            vec![],
        ];
        for before in &pictures {
            for after in &pictures {
                check(before, after, WINDOW, 1);
            }
        }
        assert!(check(&pictures[2], &pictures[3], WINDOW, 1) > 0.0);
    }

    #[test]
    fn parts_that_lie_together_become_one() {
        let area =
            |left, top, width, height| Rect::from_min_size(pos2(left, top), vec2(width, height));
        let mut parts = Parts::default();
        parts.add(area(10.2, 10.2, 9.5, 9.5));
        parts.add(area(20.0, 10.0, 10.0, 10.0));
        assert_eq!(parts.within(WINDOW), [area(10.0, 10.0, 20.0, 10.0)]);
        parts.add(area(300.0, 200.0, 500.0, 10.0));
        assert_eq!(parts.within(WINDOW)[1], area(300.0, 200.0, 100.0, 10.0));
        for number in 0..20 {
            parts.add(area(number as f32 * 20.0, number as f32 * 15.0, 2.0, 2.0));
        }
        let found = parts.within(WINDOW);
        assert!(found.len() <= MOST);
        for number in 0..20 {
            let place = pos2(number as f32 * 20.0 + 1.0, number as f32 * 15.0 + 1.0);
            assert!(found.iter().any(|part| part.contains(place)));
        }
        parts.add_all(&Parts::everything());
        assert_eq!(parts.within(WINDOW), [WINDOW]);
    }
}
