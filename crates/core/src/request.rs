use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use url::Url;

/// Something a page wants to fetch.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub url: Url,
    /// The page in the tab, which is not always the one that asked: it may be a frame inside it.
    /// Background workers belong to no page.
    pub page: Option<Url>,
    pub kind: RequestKind,
    /// An HTTP method such as `GET`.
    pub method: String,
    /// Whether the person asked for this page, and not another page.
    pub asked_by_person: bool,
}

/// What a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// The page itself, in the whole tab.
    Page,
    Frame,
    Script,
    Style,
    Image,
    Font,
    Media,
    Object,
    /// Data that a script asked for.
    Data,
    Other,
}

/// How much the browser blocks. There are only two, because every other switch would make people
/// easier to tell apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Standard,
    /// Blocks also what is only in the way, such as social buttons and cookie banners, and tells
    /// websites less. Pages load faster, but more of them need the shield turned off.
    Strict,
}

/// Why something is unwanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unwanted {
    Ad,
    /// Follows people from one website to another.
    Tracker,
    /// A picture, a frame or a part of the website itself that is there to report about people.
    Content,
    /// Tells a social network who reads this page.
    Social,
    /// Makes money with the processor of the reader.
    Miner,
    /// Recognises a computer by what is special about it.
    Fingerprinter,
    /// A website that is known to do harm.
    Harmful,
    /// Something in the way, such as a cookie banner.
    Nuisance,
    /// Something on this computer or in this home, which is no business of a website.
    AtHome,
    /// A new website, after an agent ran a script in the page. The script could take along what the
    /// page shows.
    Escape,
}

impl Unwanted {
    pub const ALL: [Self; 10] = [
        Self::Ad,
        Self::Tracker,
        Self::Content,
        Self::Social,
        Self::Miner,
        Self::Fingerprinter,
        Self::Harmful,
        Self::Nuisance,
        Self::AtHome,
        Self::Escape,
    ];
}

/// Takes the place of something that a page can't do without. It does nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StandIn {
    /// A media type such as `text/javascript`.
    pub media: &'static str,
    pub body: &'static [u8],
}

impl fmt::Debug for StandIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StandIn({}, {} bytes)", self.media, self.body.len())
    }
}

/// What to do with a request.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Block(Unwanted, Option<StandIn>),
    /// Open this address in the tab instead.
    OpenInstead(Url),
}

/// What a page gets from the browser before its own parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dressing {
    /// A style sheet that hides things.
    pub style: Arc<str>,
    /// Runs before the scripts of the page.
    pub script: Arc<str>,
}

/// The browser's own rules. They run for every request and every page, on any thread, so they have
/// to be quick.
pub trait Judge: Send + Sync {
    /// Only a page can open another address instead.
    fn judge(&self, request: &Request) -> Verdict;

    /// What the page at `address` gets, which may be a frame. `tab` is the page in the tab.
    fn dress(&self, _address: &Url, _tab: Option<&Url>) -> Dressing {
        Dressing::default()
    }

    /// What the page or frame that this request is for may not do, in the words of a Content Security
    /// Policy. The website's own policy still counts.
    fn policy(&self, _request: &Request) -> Option<String> {
        None
    }

    /// Whether a website doesn't hear which other website someone comes from. Which page of it they
    /// come from, it never hears.
    fn hides_referrer(&self) -> bool {
        false
    }
}

impl<F: Fn(&Request) -> Verdict + Send + Sync> Judge for F {
    fn judge(&self, request: &Request) -> Verdict {
        self(request)
    }
}
