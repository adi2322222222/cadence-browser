//! Films of pages for agents, to see what moves and what a click does.
//!
//! While a film runs, whatever waits for the page also takes a picture of it now and then. A thread
//! of its own turns them into a file, and into one picture with the moments that differ most.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hedgewren_agent::{Answer, MOST_FILM, RecordPage};
use hedgewren_engine::Page;
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, ImageError, RgbaImage, imageops};

use super::picture::{Place, cut, for_answer, shrink, write};
use super::{Done, QUIET, Session, State};

/// How long a film is, if the agent doesn't say it.
const USUAL: f32 = 3.0;
/// How often to take a picture at most.
const PACE: Duration = Duration::from_millis(100);
/// How large the pictures of a film are at most.
const SIZE: (u32, u32) = (640, 640);
/// How many pictures can wait for the thread. If there are more, it leaves some out.
const WAITING: usize = 6;
/// How many moments the agent sees at once, and how many are kept to choose from.
const MOST_MOMENTS: usize = 9;
const MOST_KEPT: usize = 24;
/// No picture with all the moments is larger than this.
const SHEET: u32 = 1560;
const GAP: u32 = 8;
const GROUND: [u8; 4] = [128, 128, 132, 255];

/// A film that runs.
pub(super) struct Film {
    start: Instant,
    end: Instant,
    /// When it took its last picture.
    last: Option<Instant>,
    pictures: SyncSender<(Duration, RgbaImage)>,
    thread: JoinHandle<Result<Developed, ImageError>>,
}

/// A film that is done.
struct Developed {
    /// As a GIF file.
    file: Vec<u8>,
    /// How many pictures it has.
    count: usize,
    moments: Vec<Moment>,
}

struct Moment {
    at: Duration,
    picture: RgbaImage,
    /// How much is different from the moment before.
    change: u64,
}

impl Film {
    /// Begins a film of this part of the window, or of all of it.
    fn new(place: Option<Place>) -> Self {
        let (sender, pictures) = sync_channel(WAITING);
        let start = Instant::now();
        Self {
            start,
            end: start + Duration::from_secs_f32(MOST_FILM),
            last: None,
            pictures: sender,
            thread: thread::spawn(move || develop(&pictures, place)),
        }
    }
}

impl Session {
    pub(super) fn record_page(&mut self, wanted: RecordPage) -> Done {
        let RecordPage { seconds, reference, steps } = wanted;
        let seconds = seconds.filter(|seconds| seconds.is_finite()).unwrap_or(USUAL);
        let length = Duration::from_secs_f32(seconds.clamp(1.0, MOST_FILM));
        self.settle(QUIET)?;
        let place = reference.map(|reference| self.place_of(reference)).transpose()?;
        self.film = Some(Film::new(place));
        self.state()?;
        let done = steps.map(|steps| self.do_steps(steps.0)).transpose()?;
        // It goes on for as long as the steps need, but not much longer than the agent wants.
        let end = self.film.as_mut().map(|film| {
            film.end = film.end.min((film.start + length).max(Instant::now()));
            film.end
        });
        if let Some(end) = end {
            self.rest_until(end)?;
        }
        let film = self.film.take().ok_or("There is no film.")?;
        let length = film.end - film.start;
        drop(film.pictures);
        let film = film.thread.join().map_err(|_| "Hedgewren couldn't make a film.")?;
        let film = film.map_err(|error| format!("Hedgewren couldn't make a film. {error}"))?;

        let mut answer = match done {
            Some(answer) => answer,
            None => self.describe(None)?,
        };
        self.add_film(&mut answer, &film, length)?;
        Ok(answer)
    }

    fn add_film(&self, answer: &mut Answer, film: &Developed, length: Duration) -> Done<()> {
        let length = length.as_secs_f32();
        let words = match &film.moments[..] {
            [] => "There is no film, because the page was not in front of the person.".to_owned(),
            [_] => format!("Nothing moved in {length:.1} seconds, so there is only one picture."),
            [first, ..] => {
                let times = film.moments.iter().map(|moment| written(moment.at));
                let times = times.collect::<Vec<_>>().join(", ");
                let (width, height) = first.picture.dimensions();
                let place = match self.write_file("film", "gif", &film.file) {
                    Ok(place) => {
                        let words = format!("The film is in this file: {place}");
                        answer.file = Some(place);
                        words
                    }
                    Err(why) => why,
                };
                format!(
                    "The film has {length:.1} seconds and {} pictures that differ, with {width} by \
                     {height} pixels. You see {} of them, after {times} seconds. {place}",
                    film.count,
                    film.moments.len(),
                )
            }
        };
        answer.text = format!("{}\n{words}", answer.text);
        answer.picture = sheet(&film.moments).map(|sheet| for_answer(&sheet)).transpose()?;
        Ok(())
    }

    /// Takes a picture for the film, if one runs and there is something new.
    pub(super) fn film_on(&mut self, state: &State) -> Done<()> {
        let now = Instant::now();
        let Some(film) = &mut self.film else { return Ok(()) };
        let is_due = |last| now - last >= PACE && state.drew_after(last);
        if now > film.end || !film.last.is_none_or(is_due) {
            return Ok(());
        }
        film.last = Some(now);
        let look = self.ask_there(|browser, seat| browser.with_agent_sight(seat, Page::look))?;
        if let (Some(Some(picture)), Some(film)) = (look, &self.film) {
            // If the thread is behind, there is one picture less.
            let _ = film.pictures.try_send((now - film.start, picture));
        }
        Ok(())
    }
}

/// Makes a file of all pictures that differ from the one before.
fn develop(
    pictures: &Receiver<(Duration, RgbaImage)>,
    place: Option<Place>,
) -> Result<Developed, ImageError> {
    let mut file = Vec::new();
    let mut film = GifEncoder::new(&mut file);
    film.set_repeat(Repeat::Infinite)?;
    let mut moments: Vec<Moment> = Vec::new();
    let mut last: Option<(Duration, RgbaImage)> = None;
    let mut count = 0;
    let mut add = |picture: RgbaImage, time: Duration| {
        count += 1;
        film.encode_frame(Frame::from_parts(picture, 0, 0, Delay::from_saturating_duration(time)))
    };
    for (at, picture) in pictures {
        let picture = place.map_or_else(|| picture.clone(), |place| cut(&picture, place));
        let (width, height) = picture.dimensions();
        let scale = (width as f32 / SIZE.0 as f32).max(height as f32 / SIZE.1 as f32);
        let picture = shrink(&picture, scale);
        let change = match &last {
            Some((_, last)) if last.dimensions() == picture.dimensions() => {
                let parts = last.as_raw().iter().zip(picture.as_raw());
                parts.map(|(before, after)| u64::from(before.abs_diff(*after))).sum()
            }
            Some(_) => continue,
            None => 0,
        };
        if last.is_some() && change == 0 {
            continue;
        }
        if let Some((since, last)) = last.replace((at, picture.clone())) {
            add(last, at - since)?;
        }
        moments.push(Moment { at, picture, change });
        choose(&mut moments, MOST_KEPT);
    }
    if let Some((_, last)) = last {
        // The end stays for a moment before the film begins again.
        add(last, Duration::from_secs(1))?;
    }
    drop(film);
    choose(&mut moments, MOST_MOMENTS);
    Ok(Developed { file, count, moments })
}

/// Leaves out the moments that differ least from the one before, but never the first and the last.
fn choose(moments: &mut Vec<Moment>, most: usize) {
    while moments.len() > most {
        let between = 1..moments.len() - 1;
        let Some(least) = between.min_by_key(|index| moments[*index].change) else { return };
        // So a slow change counts as much as a sudden one in the end.
        moments[least + 1].change += moments[least].change;
        moments.remove(least);
    }
}

/// Puts the moments next to each other, with their times. One alone stays as it is.
fn sheet(moments: &[Moment]) -> Option<RgbaImage> {
    let (width, height) = moments.first()?.picture.dimensions();
    let columns = match moments.len() {
        1 => return moments.first().map(|moment| moment.picture.clone()),
        2..=4 => 2,
        _ => 3,
    };
    let rows = (moments.len() as u32).div_ceil(columns);
    let room = |count: u32| (SHEET - GAP * (count + 1)) as f32 / count as f32;
    let scale = (width as f32 / room(columns)).max(height as f32 / room(rows)).max(1.0);
    let pictures: Vec<_> =
        moments.iter().map(|moment| (moment.at, shrink(&moment.picture, scale))).collect();
    let (width, height) = pictures.first()?.1.dimensions();
    let size = |length: u32, count: u32| count * (length + GAP) + GAP;
    let (across, down) = (size(width, columns), size(height, rows));
    let mut sheet = RgbaImage::from_pixel(across, down, image::Rgba(GROUND));
    for (index, (at, picture)) in pictures.iter().enumerate() {
        let (column, row) = (index as u32 % columns, index as u32 / columns);
        let left = i64::from(GAP + column * (width + GAP));
        let top = i64::from(GAP + row * (height + GAP));
        imageops::replace(&mut sheet, picture, left, top);
        write(&mut sheet, left, top, &written(*at));
    }
    Some(sheet)
}

/// A time in seconds.
fn written(at: Duration) -> String {
    format!("{:.1}", at.as_secs_f32())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(tenths: u64, change: u64) -> Moment {
        let picture = RgbaImage::from_pixel(64, 40, image::Rgba([tenths as u8, 0, 0, 255]));
        Moment { at: Duration::from_millis(tenths * 100), picture, change }
    }

    #[test]
    fn the_moments_that_differ_most_are_left() {
        let times = |moments: &[Moment]| -> Vec<_> {
            moments.iter().map(|moment| written(moment.at)).collect()
        };
        let mut moments: Vec<_> = [0, 1, 50, 1, 2, 60, 1]
            .iter()
            .zip(0..)
            .map(|(change, at)| moment(at, *change))
            .collect();
        choose(&mut moments, 4);
        assert_eq!(times(&moments), ["0.0", "0.2", "0.5", "0.6"]);
        // What changes all the time is seen from its beginning to its end.
        let mut moments: Vec<_> = (0..90).map(|at| moment(at, 10)).collect();
        choose(&mut moments, MOST_MOMENTS);
        assert_eq!(moments.len(), MOST_MOMENTS);
        let gaps = moments.windows(2).map(|pair| pair[1].at - pair[0].at);
        assert!(gaps.max().unwrap() < Duration::from_secs(4), "{:?}", times(&moments));
    }

    #[test]
    fn a_film_has_every_picture_once() {
        let (sender, pictures) = sync_channel(20);
        for (at, shade) in [0, 0, 1, 1, 2].into_iter().enumerate() {
            let picture = RgbaImage::from_pixel(1280, 800, image::Rgba([shade, 0, 0, 255]));
            sender.send((Duration::from_millis(at as u64 * 100), picture)).unwrap();
        }
        drop(sender);
        let film = develop(&pictures, None).unwrap();
        assert_eq!((film.count, film.moments.len()), (3, 3));
        assert!(film.file.starts_with(b"GIF89a"));
        assert_eq!(film.moments[0].picture.dimensions(), (640, 400));
        assert_eq!(sheet(&film.moments).unwrap().dimensions(), (1304, 824));
        assert_eq!(sheet(&film.moments[..1]).unwrap().dimensions(), (640, 400));
        assert!(sheet(&[]).is_none());
    }
}
