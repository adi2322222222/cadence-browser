//! Clean pages: what an agent opens beside the tabs of the person. They are signed in nowhere and
//! know nothing about the person, because the engine keeps everything apart that websites store in
//! them. They are in no tab and in no history. The person sees them as small pictures on the card of
//! the agent and as rows in the sidebar, and can watch each of them in the window (`watch.rs`).

use std::cell::RefCell;
use std::num::NonZero;
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use hedgewren_agent::TabId;
use hedgewren_core::{Url, site};
use hedgewren_engine::{Control, Page, PageEvent, Purpose, leads_home};
use winit::dpi::PhysicalSize;

use crate::controls;
use crate::guest::{Guests, Held, Opening, Seat, is_same_page};
use crate::icon::Icon;
use crate::inks::{self, Colours};
use crate::tab::Tab;
use crate::tally::Tally;
use crate::watch::Watch;
use crate::window::{Browser, Shown};
use crate::{dots, look};

/// How many clean pages an agent can have at once, with those that its pages opened.
pub const MOST_PAGES: usize = 8;
/// How many more pages can be open that an agent only reads. They need about half as much memory as
/// the others, and more of them at once are slower.
const MOST_TO_READ: usize = 8;
/// How large a page is until the person looks at it. Then it gets the size of the window, and stays
/// like that, or it would change under the hands of the agent each time.
const SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 800);

/// How long a page goes on after the last thing that the agent did there.
const AWAKE: Duration = Duration::from_secs(30);
/// How long it stays open after that.
const KEPT: Duration = Duration::from_secs(10 * 60);

/// How many dots a small picture has. It has the same shape as the page.
pub const COLUMNS: usize = 48;
pub const ROWS: usize = 30;
/// How often it changes at most. Some pages move all the time.
const PRINT_TIME: Duration = Duration::from_millis(700);
/// How often a page is drawn at most that isn't in the window: while the agent does something there,
/// and otherwise. Nobody sees every picture, and the window of the person needs the time.
const PACE: [Duration; 2] = [Duration::from_millis(30), Duration::from_millis(250)];

/// The clean pages that are open, the oldest first.
#[derive(Default)]
pub struct Aside {
    places: Vec<Place>,
    /// The one that the window shows in place of the tab in front.
    pub watch: Option<Watch>,
}

/// A clean page as the person sees it.
pub struct CleanPage<'a> {
    pub id: TabId,
    pub tab: &'a Tab,
    pub print: &'a Print,
    /// Whether it was drawn already.
    pub has_picture: bool,
}

struct Place {
    tab: Tab,
    /// Whether the agent only reads this page. Then nobody draws it and nobody sees it.
    is_to_read: bool,
    is_awake: bool,
    /// Whether there is something new to draw. The page goes on only after that.
    has_news: bool,
    drawn: Instant,
    print: Print,
    /// Whether the page looks different than its small picture.
    is_outdated: bool,
    has_picture: bool,
}

impl Place {
    /// Whether the person can see this page, and it has this name.
    fn is(&self, id: TabId) -> bool {
        !self.is_to_read && self.tab.held_as() == Some(id)
    }

    /// When someone last used it: the agent, or the person.
    fn last_used(&self, by_agent: Instant) -> Instant {
        let person = self.tab.agent.as_ref().and_then(Held::used_by_person);
        person.map_or(by_agent, |person| person.max(by_agent))
    }

    fn in_sight(&self) -> Option<CleanPage<'_>> {
        let Self { tab, print, has_picture, .. } = self;
        let id = tab.held_as().filter(|_| !self.is_to_read)?;
        Some(CleanPage { id, tab, print, has_picture: *has_picture })
    }
}

/// A small picture of a page, printed in dots.
pub struct Print {
    /// How bright each dot is, row by row, from 0 to 1.
    dots: Vec<f32>,
    made: Instant,
    /// The website.
    pub name: String,
    pub is_at_work: bool,
    /// The picture on the graphics card, and the colours that it has.
    texture: RefCell<Option<(Colours, TextureHandle)>>,
}

impl Aside {
    /// What the agent and the window know about each page.
    pub fn pages(&self) -> impl Iterator<Item = &Held> {
        self.places.iter().filter_map(|place| place.tab.agent.as_ref())
    }

    /// The pages that the person can see.
    pub fn in_sight(&self) -> Vec<CleanPage<'_>> {
        self.places.iter().filter_map(Place::in_sight).collect()
    }

    /// Whether this is a page that the person can see.
    pub fn shows(&self, id: TabId) -> bool {
        self.places.iter().any(|place| place.is(id))
    }

    pub fn is_at_work(&self, id: TabId) -> bool {
        self.places.iter().any(|place| place.is(id) && place.print.is_at_work)
    }

    /// The newest page in which the agent does something right now.
    pub fn at_work(&self) -> Option<TabId> {
        let is_at_work = |place: &&Place| !place.is_to_read && place.print.is_at_work;
        self.places.iter().rev().find(is_at_work)?.tab.held_as()
    }

    /// The page to watch first.
    pub fn busiest(&self) -> Option<TabId> {
        let newest = || self.places.iter().rev().find(|place| !place.is_to_read)?.tab.held_as();
        self.at_work().or_else(newest)
    }

    /// From now on, the window draws this page. So nothing is left to draw here.
    pub fn hand_over(&mut self, id: TabId) {
        for place in self.places.iter_mut().filter(|place| place.is(id)) {
            if std::mem::take(&mut place.has_news) {
                (place.has_picture, place.is_outdated) = (true, true);
            }
        }
    }

    /// The page begins again with nothing on its surface.
    fn forget_picture(&mut self, id: TabId) {
        for place in self.places.iter_mut().filter(|place| place.is(id)) {
            place.has_picture = false;
        }
    }

    /// The tab that the person watches.
    pub fn watched(&self) -> Option<&Tab> {
        let watch = self.watch.as_ref()?;
        self.places.iter().find(|place| place.is(watch.id)).map(|place| &place.tab)
    }

    pub fn watched_mut(&mut self) -> Option<&mut Tab> {
        let watch = self.watch.as_ref()?;
        self.places.iter_mut().find(|place| place.is(watch.id)).map(|place| &mut place.tab)
    }

    /// All pages, each with its name if the person can see it.
    pub fn tabs(&self) -> impl Iterator<Item = (&Tab, Option<TabId>)> {
        let name = |place: &Place| place.tab.held_as().filter(|_| !place.is_to_read);
        self.places.iter().map(move |place| (&place.tab, name(place)))
    }

    /// The addresses of all pages.
    pub fn addresses(&self) -> impl Iterator<Item = Url> {
        self.places.iter().filter_map(|place| place.tab.address())
    }

    /// How many there are, without those that the agent only reads.
    pub fn count(&self) -> usize {
        self.places.iter().filter(|place| !place.is_to_read).count()
    }

    pub fn has(&self, seat: Seat, id: TabId) -> bool {
        self.pages().any(|held| held.seat == seat && held.id == id)
    }

    pub fn get_mut(&mut self, seat: Seat, id: TabId) -> Option<&mut Tab> {
        let is_it = |tab: &&mut Tab| {
            tab.agent.as_ref().is_some_and(|held| held.seat == seat && held.id == id)
        };
        self.places.iter_mut().map(|place| &mut place.tab).find(is_it)
    }

    fn add(&mut self, tab: Tab, is_to_read: bool) {
        let now = Instant::now();
        let print = Print {
            dots: Vec::new(),
            made: now,
            name: String::new(),
            is_at_work: true,
            texture: RefCell::default(),
        };
        let is_outdated = false;
        self.places.push(Place {
            tab,
            is_to_read,
            is_awake: true,
            has_news: false,
            drawn: now,
            print,
            is_outdated,
            has_picture: false,
        });
    }

    /// Lets the pages go on that the agent uses, and the others rest. Returns when the next one has
    /// something to do.
    fn rouse(&mut self, guests: &mut Guests, now: Instant, is_visible: bool) -> Option<Instant> {
        let mut next = None;
        let watched = self.watch.as_ref().map(|watch| watch.id).filter(|_| is_visible);
        for place in &mut self.places {
            let Some(desk) = place.tab.agent.as_ref().and_then(|held| guests.desk(held.seat))
            else {
                continue;
            };
            // One page may have opened another, and the agent is only in one of them.
            place.print.is_at_work = desk.is_at_work && desk.tab == place.tab.held_as();
            let used = place.last_used(desk.used);
            let rests = used + AWAKE;
            let is_watched = watched.is_some_and(|id| place.is(id));
            let is_awake = desk.is_at_work || is_watched || now < rests;
            if std::mem::replace(&mut place.is_awake, is_awake) != is_awake
                && let Some(page) = &place.tab.page
            {
                if is_awake { page.show() } else { page.hide() }
            }
            let time = if now < rests { rests } else { used + KEPT };
            // One that is at work says so when it is done.
            next = next.into_iter().chain(Some(time).filter(|time| now < *time)).min();
        }
        next
    }

    /// Draws the pages that have something new. Returns when the next one is due.
    fn draw(&mut self, now: Instant) -> Option<Instant> {
        let mut next = None;
        let to_draw = |place: &&mut Place| place.has_news && place.is_awake && !place.is_to_read;
        for place in self.places.iter_mut().filter(to_draw) {
            let due = place.drawn + PACE[usize::from(!place.print.is_at_work)];
            if now < due {
                next = next.into_iter().chain([due]).min();
            } else if let Some(page) = &place.tab.page {
                page.paint();
                (place.has_news, place.drawn, place.is_outdated) = (false, now, true);
                place.has_picture = true;
            }
        }
        next
    }

    /// When a small picture has to be made again.
    fn next_print(&self) -> Option<Instant> {
        let outdated = self.places.iter().filter(|place| place.is_outdated);
        outdated.map(|place| place.print.made + PRINT_TIME).min()
    }
}

impl Browser {
    /// Opens an address in the clean page that the agent uses, or in a new one.
    pub fn open_aside(&mut self, seat: Seat, url: &Url, is_stuck: bool) -> Opening {
        let opens_home = self.guests.guest(seat.session).is_some_and(|guest| guest.opens_home);
        let Some(desk) = self.guests.desk(seat) else { return Opening::Failed };
        let id = desk.tab;
        // While the person looks at the pages of the agent, the next one probably comes to the window.
        let (size, scale) = if self.aside.watch.is_some() { self.room() } else { (SIZE, 1.0) };
        if let Some(tab) = id.and_then(|id| self.aside.get_mut(seat, id)) {
            // A message box would keep the page from leaving.
            tab.controls.clear();
            let stays = tab.address().is_some_and(|now| is_same_page(&now, url));
            tab.ask_for(url.clone());
            let is_new = is_stuck || tab.page.is_none();
            match tab.page.as_ref().filter(|_| !is_stuck) {
                Some(page) => page.load(url.clone()),
                None => {
                    tab.page = None;
                    let surface = self.surface.aside(size);
                    let use_it = Purpose::Use;
                    let page =
                        self.engine.open_clean(url.clone(), &surface, scale, opens_home, use_it);
                    page.show();
                    page.keep_logs(true);
                    tab.page = Some(page);
                }
            }
            if let Some(held) = &mut tab.agent {
                held.goes_on(!stays);
            }
            if let Some(id) = id.filter(|_| is_new) {
                self.aside.forget_picture(id);
                self.request_redraw();
            }
            return Opening::Done;
        }
        if self.aside.count() >= MOST_PAGES {
            return Opening::TooMany;
        }
        let surface = self.surface.aside(size);
        let page = self.engine.open_clean(url.clone(), &surface, scale, opens_home, Purpose::Use);
        page.show();
        let mut tab = Tab::with_page(page);
        tab.ask_for(url.clone());
        self.put_aside(seat, None, tab, "This is a clean page: nobody is signed in here.");
        Opening::Done
    }

    /// How many pages can be open at the same time that an agent only reads. The more clean pages it
    /// uses, the fewer that are.
    pub fn most_open_to_read(&self) -> usize {
        let processors = std::thread::available_parallelism().map_or(1, NonZero::get);
        let most = (processors * 2).min(MOST_TO_READ);
        most.saturating_sub(self.aside.count()).max(1)
    }

    /// Opens an address in a clean page that loads no pictures and that nobody sees.
    pub fn open_to_read(&mut self, seat: Seat, url: &Url) -> Opening {
        let opens_home = self.guests.guest(seat.session).is_some_and(|guest| guest.opens_home);
        let surface = self.surface.aside(SIZE);
        let page = self.engine.open_clean(url.clone(), &surface, 1.0, opens_home, Purpose::Read);
        page.show();
        let mut tab = Tab::with_page(page);
        tab.ask_for(url.clone());
        let mut held = Held::new(seat, None, &tab);
        held.goes_on(true);
        let id = held.id;
        tab.agent = Some(held);
        self.aside.add(tab, true);
        if let Some(desk) = self.guests.desk(seat) {
            desk.tab = Some(id);
        }
        Opening::Done
    }

    /// Keeps a page that an agent goes on with.
    fn put_aside(&mut self, seat: Seat, opener: Option<TabId>, mut tab: Tab, note: &str) {
        let mut held = Held::new(seat, opener, &tab);
        held.goes_on(true);
        held.note(note);
        let id = held.id;
        tab.agent = Some(held);
        self.aside.add(tab, false);
        if let Some(desk) = self.guests.desk(seat)
            // An agent that does nothing at the moment goes on where it was.
            && (opener.is_none() || desk.is_at_work && desk.tab == opener)
        {
            desk.tab = Some(id);
        }
        self.request_redraw();
        // Whoever watches the page sees what comes out of it, unless they open a link behind it.
        if let Some(watch) = self.aside.watch
            && opener == Some(watch.id)
            && !(self.opens_behind() && self.is_persons_turn())
        {
            self.show_clean_page(id, watch.follows);
        }
    }

    /// Whether the person was the last one to use the page that they watch.
    fn is_persons_turn(&self) -> bool {
        let held = self.aside.watched().and_then(|tab| tab.agent.as_ref());
        held.is_some_and(Held::is_persons_turn)
    }

    /// Decides whether clean pages of this computer and the home network open. One that is there
    /// already closes if not.
    pub fn close_home_aside(&mut self, closes: bool) {
        let mut home = Vec::new();
        for Place { tab, .. } in &self.aside.places {
            if closes && tab.address().is_some_and(|address| leads_home(&address)) {
                home.extend(tab.held_as());
            } else if let Some(page) = &tab.page {
                page.close_home(closes);
            }
        }
        if !home.is_empty() {
            self.close_aside(|held| home.contains(&held.id));
        }
    }

    pub fn close_aside(&mut self, closes: impl Fn(&Held) -> bool) {
        let before = self.aside.places.len();
        let is_lost = self.aside.watched().and_then(|tab| tab.agent.as_ref()).is_some_and(&closes);
        if is_lost {
            // The window needs its picture for the last time.
            self.turn_page();
        }
        // Their pictures are in the memory of the graphics card.
        self.surface.activate();
        self.aside.places.retain(|place| !place.tab.agent.as_ref().is_some_and(&closes));
        if self.aside.places.len() < before {
            self.tidy.page_ended(Instant::now());
            self.note_sites();
            self.request_redraw();
        }
        if is_lost {
            self.lose_watched();
        }
    }

    /// Takes in what happened in the clean pages.
    pub fn take_aside_events(&mut self) {
        let mut opened = Vec::new();
        let mut closed = Vec::new();
        let mut redraw = false;
        let mut has_new_address = false;
        let mut has_new_title = false;
        let mut visited = Vec::new();
        let mut has_new_picture = false;
        let mut cursor_changed = false;
        let mut has_left = false;
        let mut shown = Vec::new();
        let watched = self.aside.watch.map(|watch| watch.id);
        for Place { tab, has_news, print, is_to_read, is_outdated, has_picture, .. } in
            &mut self.aside.places
        {
            let is_watched = watched.is_some() && tab.held_as() == watched;
            let events = tab.page.as_ref().map(Page::take_events).unwrap_or_default();
            for event in events {
                let Some(held) = &mut tab.agent else { continue };
                held.take_in(&event);
                // A menu is for the one who opened it.
                let is_persons = is_watched && (!print.is_at_work || held.is_persons_turn());
                match event {
                    // The window draws it right away, like every page in front.
                    PageEvent::NewFrame if is_watched && self.is_visible => {
                        redraw |= !std::mem::replace(has_picture, true);
                        *is_outdated = true;
                        has_new_picture = true;
                    }
                    PageEvent::NewFrame => *has_news = true,
                    PageEvent::Changed => {
                        tab.page_changed();
                        has_new_title |= !*is_to_read;
                        // It also says where the link under the pointer leads.
                        redraw |= is_watched;
                    }
                    PageEvent::CursorChanged => cursor_changed |= is_watched,
                    PageEvent::Loaded => tab.arrived(),
                    // Pages of agents never sleep.
                    PageEvent::FellAsleep => {}
                    PageEvent::Leaving(address) => {
                        let session = held.seat.session;
                        tab.leave(&address);
                        has_left |= is_watched;
                        visited.push((session, address));
                    }
                    PageEvent::Failed { address, why } => tab.failed(address, why),
                    PageEvent::File { download, in_tab } => {
                        // If the person didn't ask for the file, it is deleted right here.
                        if is_watched && held.is_persons_turn() {
                            tab.offer(download);
                            redraw = true;
                        }
                        if in_tab {
                            tab.stay();
                        }
                    }
                    PageEvent::Requested { url, blocked, is_page } => {
                        // An agent asked for this page. It says nothing about the person's own ones.
                        tab.add_request(url, blocked, is_page, &mut Tally::default());
                    }
                    PageEvent::Crashed(reason) => {
                        eprintln!("hedgewren: a clean page crashed: {reason}");
                        tab.crashed = true;
                        redraw |= !*is_to_read;
                        tab.controls.clear();
                        self.tidy.page_ended(Instant::now());
                    }
                    // Nobody clicked there.
                    PageEvent::Opened(_) if *is_to_read => {}
                    PageEvent::Opened(page) => opened.push((held.seat, held.id, page)),
                    PageEvent::Closed => closed.push((held.seat, held.id, held.opener)),
                    // Without anyone to answer, a message box closes.
                    PageEvent::Control(_) if *is_to_read => {}
                    PageEvent::Control(Control::InputMethod(field)) => {
                        if is_watched {
                            shown.push(Shown::Field(field));
                        }
                    }
                    PageEvent::Control(Control::FilePicker(wanted)) if is_persons => {
                        shown.push(Shown::Picker(wanted, tab.address()));
                    }
                    PageEvent::Control(control) => {
                        let is_message = matches!(control, Control::SimpleDialog(_));
                        if is_message || is_persons && controls::is_supported(&control) {
                            tab.controls.push(control);
                            redraw |= is_watched;
                        } else if !is_persons {
                            held.declines(&control);
                        }
                    }
                    PageEvent::ControlGone(id) => {
                        tab.controls.retain(|control| control.id() != id);
                        redraw |= is_watched;
                        shown.push(Shown::Gone(id));
                    }
                    PageEvent::FullScreen(is_full) if is_persons => {
                        shown.push(Shown::Full(is_full, tab.address()));
                    }
                    PageEvent::FullScreen(_) => {
                        if let Some(page) = &tab.page {
                            page.leave_full_screen();
                        }
                    }
                    PageEvent::Icon { icon, .. } => {
                        // Only the row in the sidebar has it, and nobody saves it.
                        tab.icon = icon.and_then(Icon::new);
                        redraw |= !*is_to_read;
                    }
                }
            }
            let address = tab.address();
            let name = address.as_ref().and_then(site).unwrap_or("A new page");
            if print.name != name {
                name.clone_into(&mut print.name);
                (redraw, has_new_address) = (redraw || !*is_to_read, true);
            }
        }
        if has_new_address {
            self.note_sites();
        }
        for (session, address) in visited {
            self.agent_visits(session, &address);
        }
        for shown in shown {
            self.take_in(shown);
        }
        if has_left {
            self.leaves_page();
        }
        if cursor_changed {
            self.update_cursor();
        }
        if has_new_picture {
            self.show_picture();
        }
        for (seat, from, page) in opened {
            if self.aside.count() >= MOST_PAGES {
                if watched == Some(from) {
                    self.tell(
                        "The agent has eight pages, and there can't be more. Close one first.",
                    );
                }
                if let Some(held) =
                    self.aside.get_mut(seat, from).and_then(|tab| tab.agent.as_mut())
                {
                    held.note("The page wanted to open one more page. Close some first.");
                }
                continue;
            }
            page.show();
            let note = format!("This is a new page. {from} is still open.");
            self.put_aside(seat, Some(from), Tab::with_page(page), &note);
        }
        for (seat, id, opener) in closed {
            let opener = opener.filter(|opener| self.aside.has(seat, *opener));
            if let Some(desk) = self.guests.desk(seat)
                && desk.tab == Some(id)
            {
                desk.tab = opener;
            }
            if let Some(held) =
                opener.and_then(|opener| self.aside.get_mut(seat, opener)?.agent.as_mut())
            {
                held.note(format!("{id} closed itself. It came from this page."));
            }
            self.close_aside(|held| held.seat == seat && held.id == id);
        }
        if redraw {
            self.request_redraw();
        } else if has_new_title {
            self.redraw_soon();
        }
    }

    /// Lets clean pages rest and closes them if the agent doesn't use them any more, and prints the
    /// small pictures. Returns when there is more to do.
    pub fn look_after_aside(&mut self) -> Option<Instant> {
        if self.aside.places.is_empty() {
            return None;
        }
        let now = Instant::now();
        let guests = &mut self.guests;
        let mut old = Vec::new();
        for place in &self.aside.places {
            let Some(held) = &place.tab.agent else { continue };
            let desk = guests.desk(held.seat);
            if desk.is_none_or(|desk| !desk.is_at_work && now >= place.last_used(desk.used) + KEPT)
            {
                old.push(held.id);
            }
        }
        if !old.is_empty() {
            self.close_aside(|held| old.contains(&held.id));
        }
        let rouse = self.aside.rouse(&mut self.guests, now, self.is_visible);
        let follow = self.follow_agent(now);
        let next = rouse.into_iter().chain(self.aside.draw(now)).chain(follow).min();
        // The card isn't there while someone watches a page.
        if !self.is_visible || self.guests.shown().is_none() || self.aside.watch.is_some() {
            return next;
        }
        let mut is_new = false;
        for Place { tab, print, is_outdated, .. } in &mut self.aside.places {
            // The first picture shows as soon as there is one.
            let is_due = print.dots.is_empty() || now >= print.made + PRINT_TIME;
            if !*is_outdated || !is_due {
                continue;
            }
            *is_outdated = false;
            print.made = now;
            let page = tab.page.as_ref();
            if let Some(dots) = page.and_then(|page| page.brightness(COLUMNS, ROWS))
                && print.dots != dots
            {
                print.dots = dots;
                print.texture.take();
                is_new = true;
            }
        }
        if is_new {
            self.request_redraw();
        }
        next.into_iter().chain(self.aside.next_print()).min()
    }
}

impl Print {
    /// The picture in the inks of the window, with one pixel for each dot.
    pub fn texture(&self, ctx: &Context) -> TextureId {
        let colours = look::colours();
        let mut texture = self.texture.borrow_mut();
        let (_, texture) = match texture.take() {
            Some(known) if known.0 == colours => texture.insert(known),
            _ => {
                let image = ColorImage::new([COLUMNS, ROWS], print(&self.dots, colours));
                let options = TextureOptions::NEAREST;
                texture.insert((colours, ctx.load_texture("print", image, options)))
            }
        };
        texture.id()
    }
}

/// Prints a page in the four inks between paper and ink. What differs from the ground of the page
/// gets stronger, or its text would be lost.
fn print(dots: &[f32], colours: Colours) -> Vec<Color32> {
    let mut inks = [colours.ink, colours.faded, colours.picked, colours.paper];
    inks.sort_by(|one, other| inks::light(*one).total_cmp(&inks::light(*other)));
    if dots.is_empty() {
        return vec![colours.paper; COLUMNS * ROWS];
    }
    let ground = most_common(dots);
    let steps = (inks.len() - 1) as f32;
    let ink = |(index, light): (usize, &f32)| {
        let light = (light + 1.5 * (light - ground)).clamp(0.0, 1.0) * steps;
        let turns = light.fract() > dots::threshold(index % COLUMNS, index / COLUMNS);
        inks[(light as usize + usize::from(turns)).min(inks.len() - 1)]
    };
    dots.iter().enumerate().map(ink).collect()
}

/// The brightness that most of the dots have, more or less.
fn most_common(dots: &[f32]) -> f32 {
    const STEPS: f32 = 20.0;
    let mut counts = [0; STEPS as usize + 1];
    for light in dots {
        counts[(light.clamp(0.0, 1.0) * STEPS).round() as usize] += 1;
    }
    let most = counts.iter().enumerate().max_by_key(|(_, count)| **count);
    most.map_or(0.0, |(step, _)| step as f32 / STEPS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inks::Inks;

    #[test]
    fn a_page_shows_in_the_inks_of_the_window_by_day_and_by_night() {
        // White with one block of text, as most pages are.
        let dots: Vec<f32> =
            (0..COLUMNS * ROWS).map(|dot| if dot / COLUMNS == 4 { 0.8 } else { 1.0 }).collect();
        for is_night in [false, true] {
            let colours = Inks::default().colours(is_night);
            let print = print(&dots, colours);
            let brightest = [colours.paper, colours.ink]
                .into_iter()
                .max_by(|one, other| inks::light(*one).total_cmp(&inks::light(*other)));
            assert_eq!(Some(print[0]), brightest);
            let text = &print[4 * COLUMNS..5 * COLUMNS];
            assert!(text.iter().any(|dot| Some(*dot) != brightest), "the text is lost");
            assert!(print[5 * COLUMNS..].iter().all(|dot| Some(*dot) == brightest));
        }
    }
}
