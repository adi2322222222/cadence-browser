//! Pictures of pages for agents: what is in sight, one element, or a page from top to bottom.
//!
//! What is higher than the window is scrolled through, and its picture is put together from strips.
//! That way it works in a tab of the person too, where the page has to keep its size.

use std::ops::Range;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hedgewren_agent::{Extent, Picture, Reference, TakeScreenshot};
use hedgewren_engine::{NoAnswer, Page};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::{FilterType, crop_imm, replace, resize};
use image::{DynamicImage, ExtendedColorType, ImageError, Rgba, RgbaImage};

use super::{ANSWERING, BRIEF, Done, ELSEWHERE, QUIET, Session, Stop, TICK, refusal};

/// A picture of what is in sight is never larger than this in an answer.
const IN_SIGHT: (u32, u32) = (1280, 800);
/// No side of another picture is longer than this in an answer. Many models don't see more.
const LONGEST: u32 = 1568;
/// A high picture is cut into as many columns as this at most, so that there is more to see in it.
const MOST_COLUMNS: u32 = 8;
const GAP: u32 = 12;
const GROUND: Rgba<u8> = Rgba([128, 128, 132, 255]);
/// How large a picture can be as a file in an answer. Some programs take one megabyte at most, and
/// the way through them makes it a third larger.
const MOST_IN_ANSWER: usize = 700_000;
/// How many lines a picture can have. The kind of file has a limit too.
const MOST_LINES: u32 = 16_000;
const MOST_PIXELS: u32 = 40_000_000;
/// How long to wait for pictures and fonts that the page still loads.
const PATIENCE: Duration = Duration::from_secs(5);
/// The same if it loads nothing. Once in a while, the engine never says that it is ready.
const SOON: Duration = Duration::from_secs(1);
/// How much of the window stays out at the top and at the bottom of each strip. Many pages have
/// something there that doesn't scroll, and it would come again in every strip.
const EDGE: f32 = 0.15;
/// How many strips a picture can have. A page could also scroll for ever.
const MOST_STRIPS: usize = 100;
/// No window is larger than this, whatever a page says.
const MOST_WINDOW: f32 = 16_000.0;

const DARK: [u8; 4] = [20, 20, 24, 255];
const LIGHT: [u8; 4] = [255, 255, 255, 255];
/// How large one dot of a letter is, and how many of them a letter has.
const DOT: u32 = 2;
const LETTER: (u32, u32) = (3, 5);

/// Where something is, in pixels of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// An element that can be clicked, and its number.
type Label = (u32, Place);

/// The window onto a part of the page that scrolls, and which lines of that part are wanted.
#[derive(Clone, Copy, Debug)]
struct View {
    window: Place,
    from: f32,
    to: f32,
    /// The first line that shows.
    now: f32,
    /// Whether this is only a part of the page, which itself doesn't scroll.
    is_part: bool,
}

impl View {
    /// The first line below the window.
    fn end(&self) -> f32 {
        self.now + self.window.bottom - self.window.top
    }

    /// Which line of the picture of the window shows this line.
    fn line_in_window(&self, line: f32) -> f32 {
        line - self.now + self.window.top
    }
}

impl Session {
    pub(super) fn take_screenshot(&mut self, wanted: TakeScreenshot) -> Done {
        let TakeScreenshot { area, reference, labels } = wanted;
        self.settle(QUIET)?;
        if labels {
            // This gives a number to everything that has none yet.
            self.outline(false)?;
        }
        let is_in_sight = reference.is_none() && area == Extent::Visible;
        let (picture, labels) = if is_in_sight {
            let labels = if labels { self.labels()? } else { Vec::new() };
            (self.photo(true)?, labels)
        } else {
            self.photo_of(reference, labels)?
        };

        let (width, height) = picture.dimensions();
        let (columns, scale) = if is_in_sight {
            let (across, down) =
                (width as f32 / IN_SIGHT.0 as f32, height as f32 / IN_SIGHT.1 as f32);
            (1, across.max(down).max(1.0))
        } else if self.agent.is_command {
            // Nobody has to look at it through the eyes of a model.
            (1, 1.0)
        } else {
            best_columns(width, height)
        };
        let mut small = shrink(&picture, scale);
        // Only there, a place in the picture is a place in the window.
        let size = self.page(Page::size)?;
        self.known().picture = is_in_sight.then_some((small.dimensions(), scale, size));
        write_labels(&mut small, &labels, scale);
        if columns > 1 {
            small = in_columns(&small, columns);
            self.note(format!(
                "To fit, the picture is cut into {columns} columns. Read them from left to right."
            ))?;
        }
        let (is_smaller, mut file) = (scale > 1.0 || columns > 1, None);
        if is_smaller || self.agent.is_command {
            let mut picture = picture;
            write_labels(&mut picture, &labels, 1.0);
            let place = lossless(&picture)
                .map_err(|error| format!("Hedgewren couldn't write a file. {error}"))
                .and_then(|file| self.write_file("picture", "webp", &file));
            let percent = 100.0 / scale;
            self.note(match &place {
                Ok(place) => format!(
                    "The picture is shown at {percent:.0}% of its size. In full size, with {width} \
                     by {height} pixels, it is in this file: {place}"
                ),
                Err(why) => format!("The picture is shown at {percent:.0}% of its size. {why}"),
            })?;
            file = place.ok();
        }
        if let Some((number, _)) = labels.first() {
            self.note(format!(
                "The numbers in the picture are references: {number} there is e{number} in the \
                 other tools."
            ))?;
        }
        let mut answer = self.describe(None)?;
        if !self.agent.is_command {
            answer.picture = Some(for_answer(&small)?);
        }
        answer.file = file;
        Ok(answer)
    }

    /// Writes a file and says where it is.
    pub(super) fn write_file(&self, name: &str, kind: &str, file: &[u8]) -> Result<String, String> {
        let mut files = self.agent.files.lock().unwrap_or_else(PoisonError::into_inner);
        files.write(name, kind, file).map(|place| place.display().to_string())
    }

    /// Takes a picture of what is in sight. If `waits`, it has all pictures and fonts of the page,
    /// unless they take too long.
    fn photo(&mut self, waits: bool) -> Done<RgbaImage> {
        if waits {
            let later = self.hands(None, Page::photo)?;
            self.let_go()?;
            let (start, mut is_loading) = (Instant::now(), false);
            while start.elapsed() < if is_loading { PATIENCE } else { SOON } {
                match later.wait(TICK) {
                    Some(Ok(picture)) => return Ok(picture),
                    Some(Err(NoAnswer)) => break,
                    None => {}
                }
                let state = self.state()?;
                if state.has_message || state.has_crashed {
                    return Err(Stop::Look);
                }
                is_loading |= state.is_fetching();
            }
            if is_loading {
                self.note(
                    "Some pictures or fonts of the page can be missing here, because they take \
                     long to load.",
                )?;
            }
        }
        self.look()?.ok_or_else(|| "The page has no picture at the moment. Try again.".into())
    }

    /// What the page looks like right now.
    fn look(&mut self) -> Done<Option<RgbaImage>> {
        let look = self.ask_there(|browser, seat| browser.with_agent_sight(seat, Page::look))?;
        look.ok_or_else(|| ELSEWHERE.into())
    }

    fn labels(&mut self) -> Done<Vec<Label>> {
        let later = self.page(Page::labels)?;
        let labels = self.wait_for(&later, ANSWERING)?.into_iter();
        let place = |[left, top, right, bottom]: [f32; 4]| Place { left, top, right, bottom };
        Ok(labels.map(|(number, edges)| (number, place(edges))).collect())
    }

    /// Finds an element, or everything in the page, and scrolls there if necessary.
    fn area(&mut self, reference: Option<Reference>) -> Done<View> {
        let number = reference.map(|Reference(number)| number);
        let later = self.page(move |page| page.area(number))?;
        self.read_view(&later, number)
    }

    /// Scrolls to a line of what [`Self::area`] found, and waits until the page is ready there.
    fn move_to(&mut self, reference: Option<Reference>, line: f32) -> Done<View> {
        let number = reference.map(|Reference(number)| number);
        let later = self.page(move |page| page.move_to(number, line))?;
        self.read_view(&later, number)?;
        self.acts(Duration::ZERO);
        self.settle(BRIEF)?;
        // Some pages load more now, or become higher.
        let later = self.page(move |page| page.move_to(number, line))?;
        self.read_view(&later, number)
    }

    fn read_view(
        &mut self,
        later: &hedgewren_engine::Later<hedgewren_engine::Reply>,
        number: Option<u32>,
    ) -> Done<View> {
        let reply = self.wait_for(later, ANSWERING)?;
        let numbers: Vec<_> = reply.numbers.iter().map(|number| *number as f32).collect();
        match (reply.what.as_str(), &numbers[..]) {
            ("ok", &[ref edges @ .., from, to, now])
                if numbers.iter().all(|number| number.is_finite()) =>
            {
                let edges: [f32; 4] = edges.try_into().map_err(|_| "The page can't tell.")?;
                let [left, top, right, bottom] = edges.map(|edge| edge.clamp(0.0, MOST_WINDOW));
                let window = Place { left, top, right, bottom };
                Ok(View { window, from, to, now, is_part: reply.text == "part" })
            }
            (what, _) => Err(refusal(number.unwrap_or_default(), what, "").into()),
        }
    }

    /// Takes a picture of an element or of the whole page, and finds what can be clicked in there.
    fn photo_of(
        &mut self,
        reference: Option<Reference>,
        with_labels: bool,
    ) -> Done<(RgbaImage, Vec<Label>)> {
        let view = self.area(reference)?;
        self.acts(Duration::ZERO);
        self.settle(BRIEF)?;
        if reference.is_none() && view.is_part {
            self.note("The picture shows only the part of the page that scrolls.")?;
        }
        let result = self.strips(reference, view, with_labels);
        // The person may have been reading here.
        if self.area(reference).is_ok_and(|now| (now.now - view.now).abs() > 0.5) {
            self.move_to(reference, view.now)?;
        }
        result
    }

    fn strips(
        &mut self,
        reference: Option<Reference>,
        mut view: View,
        with_labels: bool,
    ) -> Done<(RgbaImage, Vec<Label>)> {
        let left = view.window.left.round() as u32;
        let width = (view.window.right.round() as u32).saturating_sub(left).max(1);
        let most = MOST_LINES.min(MOST_PIXELS / width) as f32;
        let from = view.from.round();
        // Up to this line, the picture is there.
        let mut done = from;
        let (mut pixels, mut labels) = (Vec::new(), Vec::new());
        if view.from < view.now || view.to > view.end() {
            view = self.move_to(reference, from)?;
        }
        let mut waits = true;
        for strip in 1.. {
            let found = if with_labels { self.labels()? } else { Vec::new() };
            let began = Instant::now();
            let photo = self.photo(waits)?;
            // It won't be faster the next time.
            waits &= began.elapsed() < SOON;
            let to = view.to.round().min(from + most);
            let (end, edge) = (view.end().floor(), (EDGE * (view.end() - view.now)).round());
            let mut until = if end >= to { to } else { end - edge };
            let next = if end >= to || strip >= MOST_STRIPS {
                None
            } else {
                Some(self.move_to(reference, until - edge)?)
            };
            // Some pages can't be scrolled to their end.
            let next = next.filter(|next| next.now > view.now + 0.5);
            if next.is_none() {
                until = end.min(to);
            }
            until = until.max(done);

            let shift = (view.window.top - view.now).round();
            let lines = (done + shift) as i64..(until + shift) as i64;
            copy_lines(&mut pixels, &photo, left..left + width, lines);
            for (number, Place { left: x, top, right, bottom }) in found {
                let line = f32::midpoint(top, bottom) - shift;
                let column = f32::midpoint(x, right) - left as f32;
                if (done..until).contains(&line) && (0.0..width as f32).contains(&column) {
                    let (across, down) = (left as f32, shift + from);
                    let place = Place {
                        left: x - across,
                        top: top - down,
                        right: right - across,
                        bottom: bottom - down,
                    };
                    labels.push((number, place));
                }
            }
            done = until;
            let Some(next) = next else { break };
            view = next;
            let part = 100.0 * (done - from) / (to - from);
            self.says(part as usize, 100, format!("Taking a picture of the page, {part:.0}%"))?;
        }
        if view.to > done + 1.0 {
            self.note(
                "There is more below, but no picture can be higher than this. Scroll down and take \
                 a picture of what is in sight there.",
            )?;
        }
        let height = pixels.len() / 4 / width as usize;
        let picture = RgbaImage::from_raw(width, height as u32, pixels);
        let picture = picture.filter(|picture| picture.height() > 0);
        let picture = picture.ok_or("There is nothing to see there.")?;
        Ok((picture, labels))
    }

    /// The part of the window where an element is.
    pub(super) fn place_of(&mut self, reference: Reference) -> Done<Place> {
        let view = self.area(Some(reference))?;
        self.acts(Duration::ZERO);
        self.settle(BRIEF)?;
        let Place { left, top, right, bottom } = view.window;
        Ok(Place {
            left,
            top: view.line_in_window(view.from).max(top),
            right,
            bottom: view.line_in_window(view.to).min(bottom),
        })
    }
}

/// Adds these lines of a picture to others. What is outside the picture stays white.
fn copy_lines(pixels: &mut Vec<u8>, from: &RgbaImage, columns: Range<u32>, lines: Range<i64>) {
    let row = from.width() as usize * 4;
    let (left, right) = (columns.start as usize * 4, columns.end as usize * 4);
    for line in lines {
        let line = usize::try_from(line).ok().map(|line| line * row);
        let line = line.and_then(|start| from.as_raw().get(start..start + row));
        let there = line.and_then(|line| line.get(left..right.min(row))).unwrap_or_default();
        pixels.extend_from_slice(there);
        pixels.resize(pixels.len() + right - left - there.len(), 255);
    }
}

/// Into how many columns to cut a picture, and how much smaller it has to be then, so that as much
/// as possible shows in the end.
fn best_columns(width: u32, height: u32) -> (u32, f32) {
    let scale = |columns: u32| {
        let across = (width * columns) as f32 / (LONGEST - GAP * (columns - 1)) as f32;
        across.max(height as f32 / columns as f32 / LONGEST as f32).max(1.0)
    };
    let mut best = (1, scale(1));
    for columns in 2..=MOST_COLUMNS {
        // It has to be worth the trouble.
        if scale(columns) < 0.9 * best.1 {
            best = (columns, scale(columns));
        }
    }
    best
}

/// Cuts a high picture into parts and puts them next to each other.
fn in_columns(picture: &RgbaImage, count: u32) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let least = height.div_ceil(count);
    let most = least.max((least + least / 12).min(LONGEST));
    let size = (width * count + GAP * (count - 1), most);
    let mut columns = RgbaImage::from_pixel(size.0, size.1, GROUND);
    let mut start = 0;
    for column in 0..count {
        let left = height - start;
        // How much of this column can stay empty, so that the ones after it still have room for
        // everything.
        let spare = most * (count - column) - left;
        let is_plain = |line: u32| {
            let mut pixels = (0..width).map(|x| picture.get_pixel(x, line));
            let first = pixels.next();
            pixels.all(|pixel| Some(pixel) == first)
        };
        let end = (start + most).min(height);
        // A line with only one colour is between two lines of text or two pictures.
        let mut lines = (end - spare.min(most / 8).min(end - start)..=end).rev();
        let plain = lines.find(|line| *line == height || is_plain(*line));
        let end = plain.unwrap_or(end);
        let part = crop_imm(picture, 0, start, width, end - start);
        replace(&mut columns, &*part, i64::from(column * (width + GAP)), 0);
        start = end;
    }
    columns
}

/// Cuts a part out of a picture.
pub(super) fn cut(picture: &RgbaImage, place: Place) -> RgbaImage {
    let [left, top] = [place.left, place.top].map(|edge| edge.round().max(0.0) as u32);
    let width = (place.right.round() as u32).saturating_sub(left).max(1);
    let height = (place.bottom.round() as u32).saturating_sub(top).max(1);
    crop_imm(picture, left, top, width, height).to_image()
}

/// Makes a picture smaller by this much.
pub(super) fn shrink(picture: &RgbaImage, scale: f32) -> RgbaImage {
    if scale <= 1.0 {
        return picture.clone();
    }
    let smaller = |length: u32| ((length as f32 / scale).round() as u32).max(1);
    resize(picture, smaller(picture.width()), smaller(picture.height()), FilterType::Triangle)
}

/// A picture as a file that keeps every pixel.
fn lossless(picture: &RgbaImage) -> Result<Vec<u8>, ImageError> {
    let mut file = Vec::new();
    let (width, height) = picture.dimensions();
    let kind = ExtendedColorType::Rgba8;
    WebPEncoder::new_lossless(&mut file).encode(picture.as_raw(), width, height, kind)?;
    Ok(file)
}

/// A picture as a part of an answer. It loses a bit if it is too large otherwise.
pub(super) fn for_answer(picture: &RgbaImage) -> Result<Picture, String> {
    const GOOD: u8 = 85;
    let encode = || {
        let file = lossless(picture)?;
        if file.len() <= MOST_IN_ANSWER {
            return Ok(("image/webp", file));
        }
        let mut file = Vec::new();
        let picture = DynamicImage::from(picture.clone()).into_rgb8();
        picture.write_with_encoder(JpegEncoder::new_with_quality(&mut file, GOOD))?;
        Ok(("image/jpeg", file))
    };
    let (kind, file) =
        encode().map_err(|error: ImageError| format!("There is no picture. {error}"))?;
    Ok(Picture { kind, data: BASE64_STANDARD.encode(file) })
}

/// Draws a line around everything that has a number, and writes that on it.
fn write_labels(picture: &mut RgbaImage, labels: &[Label], scale: f32) {
    let (width, height) = picture.dimensions();
    let before = picture.clone();
    let edges = |place: &Place| {
        let edge =
            |edge: f32, most: u32| ((edge / scale).round() as i64).clamp(-2, i64::from(most) + 2);
        let (left, right) = (edge(place.left, width), edge(place.right, width));
        [left, edge(place.top, height), right, edge(place.bottom, height)]
    };
    for (_, place) in labels {
        let [left, top, right, bottom] = edges(place);
        // Two lines, so that one of them shows on every background.
        for (out, colour) in [(1, LIGHT), (0, DARK)] {
            let (left, top, right, bottom) =
                (left - out, top - out, right - 1 + out, bottom - 1 + out);
            for x in left..=right {
                set(picture, x, top, colour);
                set(picture, x, bottom, colour);
            }
            for y in top..=bottom {
                set(picture, left, y, colour);
                set(picture, right, y, colour);
            }
        }
    }
    let mut taken: Vec<[i64; 4]> = Vec::new();
    for (number, place) in labels {
        // Without the e, because that looks like a digit when it is this small.
        let text = number.to_string();
        let (across, down) = size_of(&text);
        let [left, top, _, bottom] = edges(place);
        // Always at its beginning, so that one can tell what it belongs to.
        let middle = i64::midpoint(top, bottom) - down / 2;
        let spots = [(left, top - down), (left - across, middle), (left, bottom), (left, top)];
        let is_free = |&(x, y): &(i64, i64)| {
            let fits =
                x >= 0 && y >= 0 && x + across <= i64::from(width) && y + down <= i64::from(height);
            fits && !taken.iter().any(|other| meet([x, y, x + across, y + down], *other))
        };
        // How much of the page it would hide there. On something else it would seem to belong to
        // that.
        let hides = |&(x, y): &(i64, i64)| {
            let tag = [x, y, x + across, y + down];
            let others = labels.iter().filter(|(other, _)| other != number);
            let is_on_other = others.map(|(_, place)| edges(place)).any(|other| meet(tag, other));
            let pixel = |x: i64, y: i64| before.get_pixel(x as u32, y as u32);
            let pixels = (y..y + down).flat_map(|y| (x..x + across).map(move |x| (x, y)));
            let hidden = pixels.filter(|&(at_x, at_y)| pixel(at_x, at_y) != pixel(x, y)).count();
            (is_on_other, hidden)
        };
        let spot = spots.into_iter().filter(is_free).min_by_key(hides);
        let (x, y) = spot.unwrap_or((left.max(0), top.max(0)));
        taken.push([x, y, x + across, y + down]);
        write(picture, x, y, &text);
    }
}

/// Whether two boxes have something in common. Each has a left, top, right and bottom edge.
fn meet(one: [i64; 4], other: [i64; 4]) -> bool {
    one[0] < other[2] && other[0] < one[2] && one[1] < other[3] && other[1] < one[3]
}

/// How much room a short text takes that [`write`] writes.
fn size_of(text: &str) -> (i64, i64) {
    let count = text.len() as u32;
    let across = (count * (LETTER.0 + 1) + 1) * DOT;
    (i64::from(across), i64::from((LETTER.1 + 2) * DOT))
}

/// Writes a number or a time in dots, on a dark ground.
pub(super) fn write(picture: &mut RgbaImage, left: i64, top: i64, text: &str) {
    let (across, down) = size_of(text);
    for y in top..top + down {
        for x in left..left + across {
            set(picture, x, y, DARK);
        }
    }
    let dot = i64::from(DOT);
    for (index, letter) in text.chars().enumerate() {
        let start = left + dot + index as i64 * i64::from(LETTER.0 + 1) * dot;
        for (row, dots) in dots(letter).into_iter().enumerate() {
            for column in 0..LETTER.0 {
                if dots >> (LETTER.0 - 1 - column) & 1 == 0 {
                    continue;
                }
                for part in 0..dot * dot {
                    let x = start + i64::from(column) * dot + part % dot;
                    let y = top + dot + row as i64 * dot + part / dot;
                    set(picture, x, y, LIGHT);
                }
            }
        }
    }
}

/// The dots of a letter, line by line.
fn dots(letter: char) -> [u8; LETTER.1 as usize] {
    match letter {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        _ => [0; LETTER.1 as usize],
    }
}

fn set(picture: &mut RgbaImage, x: i64, y: i64, colour: [u8; 4]) {
    let place = u32::try_from(x).ok().zip(u32::try_from(y).ok());
    if let Some(pixel) = place.and_then(|(x, y)| picture.get_pixel_mut_checked(x, y)) {
        pixel.0 = colour;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_high_picture_becomes_columns() {
        for (size, columns) in [
            ((1280, 900), 1),
            ((300, 1200), 1),
            ((1280, 4000), 2),
            ((1280, 9000), 3),
            ((1280, 16_000), 3),
            ((200, 16_000), 8),
        ] {
            let (found, scale) = best_columns(size.0, size.1);
            assert_eq!(found, columns, "{size:?}");
            let [across, down] = [size.0 * columns, size.1.div_ceil(columns)];
            assert!(across.max(down) as f32 / scale < 1569.0, "{size:?}: {scale}");
        }

        // Every tenth line is plain, and each line has a number that it shows.
        let shade = |line: u32| [(line % 256) as u8, (line / 256) as u8, 0, 255];
        let high = RgbaImage::from_fn(50, 3000, |x, y| match y % 10 {
            0 => Rgba([255; 4]),
            _ if x == 0 => Rgba([0; 4]),
            _ => Rgba(shade(y)),
        });
        let columns = in_columns(&high, 3);
        assert_eq!(columns.width(), 50 * 3 + 2 * GAP);
        let mut lines = Vec::new();
        for column in 0..3 {
            let left = column * (50 + GAP);
            // Each column begins with a plain line.
            assert_eq!(columns.get_pixel(left + 1, 0).0, [255; 4]);
            let all = (0..columns.height()).map(|y| *columns.get_pixel(left + 1, y));
            lines.extend(all.filter(|pixel| *pixel != GROUND));
        }
        assert!(lines.iter().eq((0..3000).map(|y| high.get_pixel(1, y))));
    }

    #[test]
    fn a_page_cant_make_a_picture_endless() {
        let photo = RgbaImage::from_pixel(10, 10, Rgba([1; 4]));
        let mut pixels = Vec::new();
        copy_lines(&mut pixels, &photo, 5..15, -5..12);
        assert_eq!(pixels.len(), 10 * 17 * 4);
        assert_eq!(pixels.iter().filter(|part| **part == 1).count(), 5 * 10 * 4);

        let mut picture = photo.clone();
        let far = Place { left: -1e30, top: f32::NAN, right: 1e30, bottom: f32::INFINITY };
        write_labels(&mut picture, &[(u32::MAX, far), (1, far)], 1.0);
        assert_eq!(picture.dimensions(), (10, 10));
        assert_eq!(cut(&photo, far).dimensions(), (10, 10));
    }
}
