//! Rules that need neither the engine nor a window, so they build and test in seconds.

mod address;
mod files;
mod profile;
mod request;
mod tabs;
mod tracking;

pub use address::{AddressError, Search, parse_address, site};
pub use files::{file_name, is_attachment, is_program, keep};
pub use profile::TemporaryProfile;
pub use request::{Request, RequestKind, Verdict};
pub use tabs::Tabs;
pub use tracking::without_tracking_codes;
pub use url::{Position, Url};
