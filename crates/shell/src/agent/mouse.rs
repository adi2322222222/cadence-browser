//! Clicks and drags for agents.

use std::thread;
use std::time::Instant;

use hedgewren_agent::{Action, Click, Reference};
use hedgewren_engine::Page;

use super::{ANSWERING, DOUBT, Done, Session, TICK, refusal};

type Point = (f32, f32);

/// How many times the mouse moves on its way. Some pages count the moves or their length before they
/// take it for a drag.
const MOVES: u8 = 8;

impl Session {
    pub(super) fn click(&mut self, wanted: Click) -> Done<()> {
        let Click { reference, x, y, action, to, to_x, to_y } = wanted;
        if action == Action::Drag {
            let from = Target::read(reference, x, y).ok_or("Give either ref, or both x and y.")?;
            let to = Target::read(to, to_x, to_y);
            let to = to.ok_or("Say where to drag it, with either to, or both to_x and to_y.")?;
            let (from, to) = self.find_both(from, to)?;
            return self.drag(from, to);
        }
        if to.is_some() || to_x.is_some() || to_y.is_some() {
            return Err("to, to_x and to_y are only for the action drag.".into());
        }
        let target = Target::read(reference, x, y).ok_or("Give either ref, or both x and y.")?;
        let place = self.find(target, true)?;
        self.point(place)?;
        match action {
            Action::Hover | Action::Drag => Ok(()),
            Action::Click => self.hands(Some(place), move |page| page.click(place, 1)),
            Action::DoubleClick => self.hands(Some(place), move |page| page.click(place, 2)),
            Action::RightClick => self.hands(Some(place), move |page| page.right_click(place)),
        }
    }

    /// Moves the pointer there and gives the page a moment, because menus can open under it.
    fn point(&mut self, place: Point) -> Done<()> {
        self.hands(Some(place), move |page| page.pointer_moved(place))?;
        self.rest_until_done(Instant::now() + TICK * 4)?;
        self.go_on().map(drop)
    }

    /// Where something is in the window. If it isn't in sight, the page may have to scroll.
    fn find(&mut self, target: Target, scrolls: bool) -> Done<Point> {
        match target {
            Target::Element(reference) => self.locate(reference, scrolls),
            Target::Place(x, y) => self.place_in_picture(x, y),
        }
    }

    /// The same for two things at once.
    fn find_both(&mut self, from: Target, to: Target) -> Done<(Point, Point)> {
        let start = self.find(from, true)?;
        if let Ok(end) = self.find(to, false) {
            return Ok((start, end));
        }
        // Then maybe the other way round.
        let end = self.find(to, true)?;
        let start = self.find(from, false).map_err(|_| {
            "The two are too far apart to be in sight at the same time, so nothing was dragged."
        })?;
        Ok((start, end))
    }

    /// Holds the mouse button at one place and lets it go at another.
    fn drag(&mut self, from: Point, to: Point) -> Done<()> {
        self.point(from)?;
        self.hands(Some(from), move |page| page.hold(from, true))?;
        let result = self.carry(from, to);
        // Whatever happened, the button must not stay down.
        let end = self.page(move |page| {
            page.pointer_moved(to);
            page.hold(to, false);
        });
        result.and(end)
    }

    fn carry(&mut self, from: Point, to: Point) -> Done<()> {
        self.rest_until_done(Instant::now() + TICK * 4)?;
        let later = self.hands(Some(from), move |page| page.pick_up(from))?;
        if self.wait_for(&later, ANSWERING)?.what == "ok" {
            // Some pages get ready for it only after a moment.
            self.rest_until(Instant::now() + TICK * 4)?;
            let later = self.hands(Some(to), move |page| page.drop_there(to))?;
            return self.wait_for(&later, ANSWERING).map(drop);
        }
        for step in 1..=MOVES {
            let part = f32::from(step) / f32::from(MOVES);
            let between = |from: f32, to: f32| from + (to - from) * part;
            let place = (between(from.0, to.0), between(from.1, to.1));
            self.hands(Some(place), move |page| page.pointer_moved(place))?;
            self.rest_until_done(Instant::now() + TICK * 4)?;
            thread::sleep(TICK);
        }
        Ok(())
    }

    /// Finds out where an element is. If it isn't in sight and `scrolls`, it scrolls there first.
    fn locate(&mut self, Reference(number): Reference, scrolls: bool) -> Done<Point> {
        let later = self.page(move |page| page.locate(number, scrolls))?;
        let mut reply = self.wait_for(&later, ANSWERING)?;
        if reply.text == "scrolled" {
            // A click goes to what is drawn there. And the page may move while it is drawn.
            let now = Instant::now();
            while !self.go_on()?.drew_after(now) && now.elapsed() < DOUBT / 2 {}
            self.go_on()?;
            let later = self.page(move |page| page.locate(number, false))?;
            reply = self.wait_for(&later, ANSWERING)?;
        }
        match (reply.what.as_str(), &reply.numbers[..]) {
            ("ok", [x, y]) => Ok((*x as f32, *y as f32)),
            (what, _) => Err(refusal(number, what, &reply.text).into()),
        }
    }

    /// Where something in the last screenshot is in the window.
    fn place_in_picture(&mut self, x: f32, y: f32) -> Done<Point> {
        let Some(((width, height), scale, size)) = self.known().picture else {
            return Err(
                "x and y need a screenshot of the visible part of the page. Take one first, \
                        or give a ref."
                    .into(),
            );
        };
        if !(0.0..width as f32).contains(&x) || !(0.0..height as f32).contains(&y) {
            return Err(format!(
                "The screenshot has {width} by {height} pixels, so this is outside."
            )
            .into());
        }
        if self.page(Page::size)? != size {
            return Err(
                "The page has another size since that screenshot, because the person looks at \
                        it. Take a new one."
                    .into(),
            );
        }
        Ok((x * scale, y * scale))
    }
}

/// Something in a page that an agent means.
#[derive(Clone, Copy)]
enum Target {
    Element(Reference),
    /// A place in the last screenshot.
    Place(f32, f32),
}

impl Target {
    fn read(reference: Option<Reference>, x: Option<f32>, y: Option<f32>) -> Option<Self> {
        match (reference, x, y) {
            (Some(reference), None, None) => Some(Self::Element(reference)),
            (None, Some(x), Some(y)) => Some(Self::Place(x, y)),
            _ => None,
        }
    }
}
