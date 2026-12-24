//! Tabs that aren't there any more: someone closed them, or they were open the last time.

use hedgewren_core::Url;
use serde::{Deserialize, Serialize};

use crate::icon::Icon;
use crate::tab::Tab;

/// How many closed tabs someone can bring back.
pub const MOST_CLOSED: usize = 25;
/// How many tabs come back at the next start.
pub const MOST_KEPT: usize = 300;

/// Everything that it takes to open the tab again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftTab {
    pub address: Url,
    pub title: String,
    pub icon: Option<Icon>,
    /// The number of its space.
    pub space: u32,
    /// The bookmark that it belongs to.
    pub opened_by: Option<Url>,
    /// Whether it was in front.
    pub is_front: bool,
}

impl LeftTab {
    /// Returns nothing for a tab without a page on the web, which would be empty the next time.
    pub fn new(tab: &Tab, space: u32, is_front: bool) -> Option<Self> {
        let mut address = tab.address().filter(|url| matches!(url.scheme(), "http" | "https"))?;
        // An address can have a password in it.
        address.set_password(None).ok()?;
        let icon = tab.icon().cloned();
        let opened_by = tab.opened_by.clone();
        Some(Self { address, title: tab.label(), icon, space, opened_by, is_front })
    }
}

/// Reads what [`write`] returned. Anything else is from another version.
pub fn read(bytes: &[u8]) -> Vec<LeftTab> {
    serde_json::from_slice(bytes).unwrap_or_default()
}

pub fn write(tabs: &[LeftTab]) -> Vec<u8> {
    serde_json::to_vec(tabs).expect("titles, addresses, icons and numbers are text")
}
