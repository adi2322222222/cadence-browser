//! Keeps the tabs apart that don't want to know each other.
//!
//! A page can open another one in a new tab, and then both can reach each other: they can send
//! messages, count the frames of the other one and see when it closes. That is how a window for
//! signing in works. It also lets a harmful page open a bank and watch what happens there.
//!
//! A website can forbid that with `Cross-Origin-Opener-Policy`. Its page then goes on in a new
//! process, and to everyone who knew the tab it looks closed. The rules are those of the
//! [standard](https://html.spec.whatwg.org/multipage/browsers.html#cross-origin-opener-policies).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use http::HeaderMap;
use net_traits::response::Response;
use servo_base::id::{PipelineId, WebViewId};
use servo_url::{ImmutableOrigin, ServoUrl};

use crate::early::policies;
use crate::gate::Gate;

/// Servo doesn't tell the browser that a page opened a tab without wanting to know it. Our copy of its
/// scripts says so with this header of the empty page in the new tab. It never goes to a website.
pub const ALONE: &str = "hedgewren-alone";

/// The page before says in this header what name its tab or frame has. It never goes to a website.
pub const NAME: &str = "hedgewren-name";

static PAGES: LazyLock<Mutex<Pages>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Pages {
    places: HashMap<PipelineId, Place>,
    /// The pages that fill a tab, also those that someone can go back to.
    wholes: HashMap<PipelineId, Whole>,
}

/// Where a page is.
#[derive(Clone, Copy)]
struct Place {
    /// The page that fills the tab. That can be the page itself.
    whole: PipelineId,
    /// The number of the page process.
    process: u64,
}

struct Whole {
    tab: WebViewId,
    /// Pages with the same number can reach each other.
    circle: u64,
    /// What the page wants. Until it says so, this is what the one before it wanted.
    stand: Stand,
    start: Start,
    /// Whether an address on the way to this page wants to be apart from what was there before.
    is_leaving: bool,
    /// Whether the page must not stay in this process, because the one that opened it is there and
    /// must not know it.
    is_forced: bool,
}

/// How a page came into its tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    /// It is the empty page in a tab that another page opened.
    Empty,
    /// It takes the place of an empty one, so it is what the other page wanted to open.
    Opened,
    /// It takes the place of a page that someone has seen.
    Later,
}

/// What a page wants from the ones that know its tab.
#[derive(Clone, Debug)]
struct Stand {
    wish: Wish,
    origin: ImmutableOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    /// `unsafe-none`: everyone may know it.
    Everyone,
    /// `same-origin-allow-popups`: only pages of its own, and the ones that it opens.
    OwnAndOpened,
    /// `same-origin`: only pages of its own that want the same.
    Own,
    /// `same-origin` together with a rule for everything inside the page.
    OwnWithGuests,
    /// `noopener-allow-popups`: nobody who opened it.
    NoOpener,
}

/// Announces a page. `around` is the page around it, and `before` the page that the tab shows now. One
/// that goes on in another process is announced again.
pub fn begins(
    page: PipelineId,
    tab: WebViewId,
    around: Option<PipelineId>,
    before: Option<PipelineId>,
    gate: &Gate,
) {
    lock().begin(page, tab, around, before, gate.number);
}

/// Announces the empty page in a tab that a page opened, whose own origin is `origin`. `is_alone` is
/// whether the two don't want to know each other. Returns whether they may.
pub fn opens(
    page: PipelineId,
    tab: WebViewId,
    opener: PipelineId,
    origin: &ImmutableOrigin,
    is_alone: bool,
    gate: &Gate,
) -> bool {
    lock().open(page, tab, opener, origin, is_alone, gate.number)
}

/// Takes the name of the tab or frame out of what the page `from` loads into it. `is_known` is whether another page can
/// reach it. If nobody can, the name is only for pages of the same website, because it could tell the
/// next one something about the person.
pub fn take_name(
    headers: &mut HeaderMap,
    from: &ImmutableOrigin,
    to: &ServoUrl,
    is_known: bool,
) -> Option<String> {
    let name = headers.remove(NAME)?;
    let is_same = *from == to.origin();
    let name = str::from_utf8(name.as_bytes()).ok()?;
    (is_known || is_same).then(|| name.to_owned())
}

/// Announces that a page is gone.
pub fn ends(page: PipelineId) {
    lock().end(page);
}

/// Whether a process may know a page, because the page belongs to it, or to a tab that one of its own
/// pages can reach. A page that doesn't exist any more is nobody's secret.
pub fn is_near(gate: &Gate, page: PipelineId) -> bool {
    lock().is_near(gate.number, page)
}

/// Notes what an address on the way to a page wants, or the page itself. `is_sandboxed` is whether the
/// tab may do less than others. Returns whether the address may be there.
pub(crate) fn hears(page: PipelineId, response: &Response, is_sandboxed: bool) -> bool {
    if response.is_network_error() {
        return true;
    }
    let answer = response.actual_response();
    let Some(url) = answer.url() else { return true };
    let limits = policies(&answer.headers).get_sandboxing_flag_set_for_document();
    let has_origin = limits.is_none_or(|limits| {
        !limits.contains(SandboxingFlagSet::SANDBOXED_ORIGIN_BROWSING_CONTEXT_FLAG)
    });
    let wish = lock().hear(page, url, has_origin, &answer.headers);
    // Whoever limits a tab still has it in hand. That doesn't go together with being alone.
    !is_sandboxed || matches!(wish, None | Some(Wish::Everyone))
}

/// Whether a page has to go on in a new process, where nobody knows it. Ask this only once.
pub(crate) fn leaves(page: PipelineId) -> bool {
    lock().leave(page)
}

impl Pages {
    fn begin(
        &mut self,
        page: PipelineId,
        tab: WebViewId,
        around: Option<PipelineId>,
        before: Option<PipelineId>,
        process: u64,
    ) {
        if let Some(around) = around {
            let whole = self.places.get(&around).map_or(around, |place| place.whole);
            self.places.insert(page, Place { whole, process });
            return;
        }
        self.places.insert(page, Place { whole: page, process });
        if self.wholes.contains_key(&page) {
            return;
        }
        let whole = match before.and_then(|before| self.wholes.get(&before)) {
            Some(before) => {
                let is_first = before.start == Start::Empty;
                let start = if is_first { Start::Opened } else { Start::Later };
                let is_forced = is_first && before.is_forced;
                Whole {
                    tab,
                    stand: before.stand.clone(),
                    start,
                    is_leaving: is_forced,
                    is_forced,
                    ..*before
                }
            }
            None => Whole::alone(tab, Start::Later),
        };
        self.wholes.insert(page, whole);
    }

    fn open(
        &mut self,
        page: PipelineId,
        tab: WebViewId,
        opener: PipelineId,
        origin: &ImmutableOrigin,
        is_alone: bool,
        process: u64,
    ) -> bool {
        self.places.insert(page, Place { whole: page, process });
        let around = self.places.get(&opener).map_or(opener, |place| place.whole);
        let by = self.wholes.get(&around).filter(|by| {
            // If a page wants to know nobody, a frame of someone else in it can't make friends for it.
            let is_guest = around != opener && *origin != by.stand.origin;
            !is_alone && !(is_guest && matches!(by.stand.wish, Wish::Own | Wish::OwnWithGuests))
        });
        let may_know = by.is_some();
        let mut whole = Whole::alone(tab, Start::Empty);
        // Only the browser knows that the two are strangers. Their process doesn't.
        whole.is_forced = !may_know && !is_alone;
        if let Some(by) = by {
            whole.circle = by.circle;
            // What the page around a frame wants isn't the business of what the frame opens.
            if around == opener || *origin == by.stand.origin {
                whole.stand = by.stand.clone();
            }
        }
        self.wholes.insert(page, whole);
        may_know
    }

    fn end(&mut self, page: PipelineId) {
        self.places.remove(&page);
        self.wholes.remove(&page);
    }

    /// `has_origin` is whether the page belongs to its website. A page can say that it doesn't.
    fn hear(
        &mut self,
        page: PipelineId,
        url: &ServoUrl,
        has_origin: bool,
        headers: &HeaderMap,
    ) -> Option<Wish> {
        let whole = self.wholes.get_mut(&page)?;
        let origin = url.origin();
        let wish = if url.scheme() == "blob" {
            // A page made it, and it wants the same as that one.
            if whole.stand.origin == origin { whole.stand.wish } else { Wish::Everyone }
        } else if origin.is_potentially_trustworthy() {
            Wish::read(headers)
        } else {
            // On the way of an open connection, anyone could write a wish.
            Wish::Everyone
        };
        let origin = if has_origin { origin } else { ImmutableOrigin::new_opaque() };
        let stand = Stand { wish, origin };
        whole.is_leaving |= whole.stand.refuses(&stand, whole.start == Start::Opened);
        whole.stand = stand;
        Some(wish)
    }

    fn leave(&mut self, page: PipelineId) -> bool {
        let Some(whole) = self.wholes.get_mut(&page).filter(|whole| whole.is_leaving) else {
            return false;
        };
        whole.is_leaving = false;
        let is_forced = std::mem::take(&mut whole.is_forced);
        let tab = whole.tab;
        let circle = std::mem::replace(&mut whole.circle, new_circle());
        // Mostly there is nobody. Then the page can stay in its process.
        is_forced || self.wholes.values().any(|other| other.tab != tab && other.circle == circle)
    }

    fn is_near(&self, process: u64, page: PipelineId) -> bool {
        let circle = |place: &Place| self.wholes.get(&place.whole).map(|whole| whole.circle);
        let Some(place) = self.places.get(&page) else { return true };
        let Some(asked) = circle(place) else { return true };
        let mut own = self.places.values().filter(|place| place.process == process);
        place.process == process || own.any(|own| circle(own) == Some(asked))
    }
}

impl Whole {
    fn alone(tab: WebViewId, start: Start) -> Self {
        let stand = Stand { wish: Wish::Everyone, origin: ImmutableOrigin::new_opaque() };
        Self { tab, circle: new_circle(), stand, start, is_leaving: false, is_forced: false }
    }
}

impl Stand {
    /// Whether the page `next` must not know who knows this one, whose place it takes. `is_opened` is
    /// whether this is still what the page wanted that opened the tab.
    fn refuses(&self, next: &Self, is_opened: bool) -> bool {
        if is_opened {
            match (self.wish, next.wish) {
                (_, Wish::NoOpener) => return true,
                // This is what `allow-popups` allows.
                (Wish::OwnAndOpened | Wish::NoOpener, Wish::Everyone) => return false,
                _ => {}
            }
        }
        self.wish != next.wish || (self.wish != Wish::Everyone && self.origin != next.origin)
    }
}

impl Wish {
    fn read(headers: &HeaderMap) -> Self {
        match word(headers, "cross-origin-opener-policy") {
            Some("same-origin") => match word(headers, "cross-origin-embedder-policy") {
                Some("require-corp" | "credentialless") => Self::OwnWithGuests,
                _ => Self::Own,
            },
            Some("same-origin-allow-popups") => Self::OwnAndOpened,
            Some("noopener-allow-popups") => Self::NoOpener,
            _ => Self::Everyone,
        }
    }
}

/// The word that a header consists of, without what is added to it. Two of the same header say nothing,
/// and neither does one with a mistake.
fn word<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let value = all.next()?.to_str().ok()?.trim_matches([' ', '\t']);
    if all.next().is_some() {
        return None;
    }
    let (word, rest) = value.split_at(value.find(';').unwrap_or(value.len()));
    are_additions(rest).then_some(word)
}

/// Whether a text is a list like `; name; other=value`. See the
/// [standard](https://www.rfc-editor.org/rfc/rfc9651#name-parsing-parameters).
fn are_additions(mut text: &str) -> bool {
    while !text.is_empty() {
        let Some(rest) = text.strip_prefix(';').and_then(after_name) else { return false };
        text = rest;
        if let Some(value) = rest.strip_prefix('=') {
            let Some(rest) = after_value(value) else { return false };
            text = rest;
        }
    }
    true
}

fn after_name(text: &str) -> Option<&str> {
    let text = text.trim_start_matches(' ');
    let is_small = |letter: char| letter.is_ascii_lowercase() || letter == '*';
    let goes_on = |letter: char| is_small(letter) || matches!(letter, '0'..='9' | '_' | '-' | '.');
    text.starts_with(is_small).then(|| text.trim_start_matches(goes_on))
}

fn after_value(text: &str) -> Option<&str> {
    let Some(text) = text.strip_prefix('"') else {
        let rest = text.trim_start_matches(|letter: char| {
            letter.is_ascii_graphic() && !matches!(letter, ';' | '"' | ',')
        });
        return (rest.len() < text.len()).then_some(rest);
    };
    let mut letters = text.chars();
    loop {
        match letters.next()? {
            '"' => return Some(letters.as_str()),
            '\\' => drop(letters.next().filter(|next| matches!(next, '"' | '\\'))?),
            _ => {}
        }
    }
}

fn new_circle() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn lock() -> MutexGuard<'static, Pages> {
    PAGES.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use http::HeaderValue;
    use servo_base::id::PainterId;

    use super::*;
    use crate::test_requests::{allow_names, url};

    const BANK: &str = "https://bank.example/";
    const SHOP: &str = "https://shop.example/";
    const LOGIN: &str = "https://login.shop.example/";

    const OWN: &str = "same-origin";
    const WITH_POPUPS: &str = "same-origin-allow-popups";
    const NO_OPENER: &str = "noopener-allow-popups";
    const NOTHING: &str = "unsafe-none";

    /// A name goes along inside a website, and to another one only if a page can reach the window by it.
    #[test]
    fn names_go_along_where_nobody_learns_from_them() {
        let from = url(SHOP).origin();
        let named = |name: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(NAME, HeaderValue::from_bytes(name.as_bytes()).unwrap());
            headers
        };
        for (to, is_known, wanted) in [
            (SHOP, false, Some("Läden")),
            (BANK, false, None),
            (LOGIN, false, None),
            (LOGIN, true, Some("Läden")),
        ] {
            let mut headers = named("Läden");
            let name = take_name(&mut headers, &from, &url(to), is_known);
            assert_eq!(name.as_deref(), wanted, "{to}");
            assert!(headers.is_empty(), "no website may see it");
        }
        assert_eq!(take_name(&mut HeaderMap::new(), &from, &url(SHOP), true), None);
    }

    struct World(Pages);

    impl World {
        fn new() -> Self {
            allow_names();
            Self(Pages::default())
        }

        /// Opens a page in a tab whose latest page is `before`, and lets it answer. Returns whether it
        /// has to go on in another process.
        fn visit(
            &mut self,
            tab: WebViewId,
            before: Option<PipelineId>,
            (address, wish): (&str, &str),
            process: u64,
        ) -> (PipelineId, bool) {
            let page = PipelineId::new();
            self.0.begin(page, tab, None, before, process);
            self.hear(page, address, wish);
            (page, self.0.leave(page))
        }

        fn hear(&mut self, page: PipelineId, address: &str, wish: &str) {
            let mut headers = HeaderMap::new();
            headers.insert("cross-origin-opener-policy", HeaderValue::from_str(wish).unwrap());
            self.0.hear(page, &url(address), true, &headers);
        }

        /// Opens a tab from a page, and then a website in it.
        fn open(
            &mut self,
            opener: PipelineId,
            origin: &str,
            page: (&str, &str),
            process: u64,
        ) -> (PipelineId, bool) {
            let (tab, start) = (tab(), PipelineId::new());
            self.0.open(start, tab, opener, &url(origin).origin(), false, 1);
            self.visit(tab, Some(start), page, process)
        }
    }

    fn tab() -> WebViewId {
        WebViewId::new(PainterId::next())
    }

    #[test]
    fn a_window_and_who_opened_it_know_each_other() {
        let mut world = World::new();
        let (shop, leaves) = world.visit(tab(), None, (SHOP, NOTHING), 1);
        assert!(!leaves);
        let (login, leaves) = world.open(shop, SHOP, (LOGIN, NOTHING), 2);
        assert!(!leaves);
        assert!(world.0.is_near(1, login) && world.0.is_near(2, shop));
        // A frame knows whom the page around it knows.
        let frame = PipelineId::new();
        world.0.begin(frame, tab(), Some(shop), None, 3);
        assert!(world.0.is_near(3, login) && world.0.is_near(2, frame));
        // Everyone else doesn't.
        let (other, _) = world.visit(tab(), None, (SHOP, NOTHING), 4);
        assert!(
            !world.0.is_near(1, other) && !world.0.is_near(4, shop) && !world.0.is_near(4, frame)
        );
        assert!(!world.0.is_near(5, shop));
        world.0.end(other);
        assert!(world.0.is_near(1, other));
    }

    #[test]
    fn a_bank_isnt_known_to_who_opened_it() {
        for wish in [OWN, WITH_POPUPS, NO_OPENER, "same-origin; report-to=\"us\"", " same-origin"] {
            let mut world = World::new();
            let (shop, _) = world.visit(tab(), None, (SHOP, NOTHING), 1);
            let (bank, leaves) = world.open(shop, SHOP, (BANK, wish), 2);
            assert!(leaves, "{wish}");
            assert!(!world.0.is_near(1, bank) && !world.0.is_near(2, shop), "{wish}");
            // It goes on in another process, and what it says there again changes nothing.
            world.0.begin(bank, tab(), None, None, 3);
            world.hear(bank, BANK, wish);
            assert!(!world.0.leave(bank), "{wish}");
        }
    }

    #[test]
    fn a_page_can_open_windows_and_still_be_alone() {
        for (wish, page, stays) in [
            // Only this wish is about the ones that it opens itself.
            (WITH_POPUPS, (LOGIN, NOTHING), true),
            (WITH_POPUPS, (LOGIN, WITH_POPUPS), false),
            (NO_OPENER, (LOGIN, NOTHING), true),
            (OWN, (LOGIN, NOTHING), false),
            // The same page in another window.
            (OWN, (SHOP, OWN), true),
            (OWN, (SHOP, WITH_POPUPS), false),
            (NO_OPENER, (SHOP, NO_OPENER), false),
        ] {
            let mut world = World::new();
            let (shop, _) = world.visit(tab(), None, (SHOP, wish), 1);
            let (opened, leaves) = world.open(shop, SHOP, page, 2);
            assert_eq!(leaves, !stays, "{wish}, {page:?}");
            assert_eq!(world.0.is_near(1, opened), stays, "{wish}, {page:?}");
        }
    }

    #[test]
    fn nobody_follows_a_page_that_wants_to_be_alone() {
        // The window with the bank goes on to another website.
        for (wish, next, leaves) in [
            (OWN, (SHOP, NOTHING), true),
            (WITH_POPUPS, (SHOP, NOTHING), true),
            (NO_OPENER, (SHOP, NOTHING), true),
            (NO_OPENER, (BANK, NO_OPENER), false),
            (OWN, (BANK, OWN), false),
            (NOTHING, (SHOP, NOTHING), false),
        ] {
            let mut world = World::new();
            let window = tab();
            let (bank, _) = world.visit(window, None, (BANK, wish), 1);
            let (friend, _) = world.open(bank, BANK, (BANK, wish), 1);
            world.0.wholes.get_mut(&friend).unwrap().circle = world.0.wholes[&bank].circle;
            let (_, has_left) = world.visit(window, Some(bank), next, 2);
            assert_eq!(has_left, leaves, "{wish}, {next:?}");
        }
    }

    #[test]
    fn an_address_on_the_way_counts() {
        let mut world = World::new();
        let (shop, _) = world.visit(tab(), None, (SHOP, NOTHING), 1);
        let (window, start, page) = (tab(), PipelineId::new(), PipelineId::new());
        world.0.open(start, window, shop, &url(SHOP).origin(), false, 1);
        world.0.begin(page, window, None, Some(start), 2);
        world.hear(page, BANK, OWN);
        world.hear(page, LOGIN, NOTHING);
        assert!(world.0.leave(page));
        assert!(!world.0.is_near(1, page));
        // Not what someone wrote on the way of an open connection.
        let (_, leaves) = world.open(shop, SHOP, ("http://bank.example/", OWN), 2);
        assert!(!leaves);
    }

    #[test]
    fn a_guest_makes_no_friends_for_the_page_around_it() {
        for (wish, may_know) in [(NOTHING, true), (WITH_POPUPS, true), (OWN, false)] {
            let mut world = World::new();
            let (bank, _) = world.visit(tab(), None, (BANK, wish), 1);
            let (frame, start) = (PipelineId::new(), PipelineId::new());
            world.0.begin(frame, tab(), Some(bank), None, 2);
            assert_eq!(world.0.open(start, tab(), frame, &url(SHOP).origin(), false, 2), may_know);
            assert_eq!(world.0.is_near(1, start), may_know, "{wish}");
            // The frame's process has to go on without what it opened.
            let window = world.0.wholes[&start].tab;
            let (_, leaves) = world.visit(window, Some(start), (SHOP, NOTHING), 2);
            assert_eq!(leaves, !may_know, "{wish}");
        }
        // Who opens a window and doesn't want to know it gets that.
        let mut world = World::new();
        let (shop, _) = world.visit(tab(), None, (SHOP, NOTHING), 1);
        let (window, start) = (tab(), PipelineId::new());
        assert!(!world.0.open(start, window, shop, &url(SHOP).origin(), true, 1));
        let (page, leaves) = world.visit(window, Some(start), (LOGIN, NOTHING), 2);
        world.0.end(start);
        assert!(!leaves && !world.0.is_near(1, page) && !world.0.is_near(2, shop));
    }

    #[test]
    fn a_wish_that_makes_no_sense_is_none() {
        for wish in [
            "",
            "same origin",
            "same-origin, same-origin",
            "Same-Origin",
            "\"same-origin\"",
            "same-origin;",
            "same-origin ;a=b",
            "same-origin;\ta=b",
            "same-origin; a=b;",
            "same-origin; a=",
            "same-origin; a=\"b",
            "same-origin; a=\"b\\c\"",
            "same-origin; A",
        ] {
            let headers = [("cross-origin-opener-policy", wish)];
            let headers =
                headers.map(|(name, wish)| (name.parse().unwrap(), wish.parse().unwrap()));
            assert_eq!(Wish::read(&HeaderMap::from_iter(headers)), Wish::Everyone, "{wish}");
        }
        for wish in
            ["same-origin; a", "same-origin;a=?1;  *b=\"; \\\" c\"", "\tsame-origin; a=:Yg==: "]
        {
            let headers = HeaderMap::from_iter([(
                "cross-origin-opener-policy".parse().unwrap(),
                wish.parse().unwrap(),
            )]);
            assert_eq!(Wish::read(&headers), Wish::Own, "{wish}");
        }
        let mut twice = HeaderMap::new();
        twice.append("cross-origin-opener-policy", HeaderValue::from_static(OWN));
        assert_eq!(Wish::read(&twice), Wish::Own);
        twice.insert("cross-origin-embedder-policy", HeaderValue::from_static("require-corp"));
        assert_eq!(Wish::read(&twice), Wish::OwnWithGuests);
        twice.append("cross-origin-opener-policy", HeaderValue::from_static(OWN));
        assert_eq!(Wish::read(&twice), Wish::Everyone);
    }
}
