//! Rules that need neither the engine nor a window, so they build and test in seconds.

mod address;
mod edition;
mod files;
mod profile;
mod relay;
mod request;
mod route;
mod tabs;
mod tracking;

pub use address::{AddressError, Search, is_onion, parse_address, site};
pub use edition::{IS_DEV, NAME};
pub use files::{file_name, is_attachment, is_program, keep, keep_as};
pub use profile::TemporaryProfile;
pub use relay::RelayNews;
pub use request::{Dressing, Judge, Preset, Request, RequestKind, StandIn, Unwanted, Verdict};
pub use route::{Names, Proxy, ProxyKind, Resolver, Route, RouteError};
pub use tabs::Tabs;
pub use tracking::without_tracking_codes;
pub use url::{Position, Url};
