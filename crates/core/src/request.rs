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

/// What to do with a request.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Block,
    /// Open this address in the tab instead.
    OpenInstead(Url),
}
