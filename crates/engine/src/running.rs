//! What the browser and its pages use the computer for.

use hedgewren_gate::Running;
use servo::profile_traits::mem::MemoryReportResult;
use servo_base::generic_channel::GenericCallback;

use crate::{Engine, Page, PageId};

/// What the browser itself uses memory for, in bytes. What it doesn't know about is missing here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnParts {
    /// Pictures, letters and shapes of all pages, ready to be drawn.
    pub drawings: u64,
    /// Files of websites that the network keeps for the next time.
    pub files: u64,
    /// Cookies and what websites stored.
    pub stored: u64,
    /// The letters of this computer, and which websites are only there with encryption.
    pub lists: u64,
}

impl Engine {
    /// Asks the browser itself what it uses memory for. The answer comes on another thread, but only
    /// after the next [`Engine::work`].
    pub fn ask_for_own_parts(&self, answer: impl FnOnce(OwnParts) + Send + 'static) {
        let mut answer = Some(answer);
        let callback = GenericCallback::<MemoryReportResult>::new(move |result| {
            if let (Ok(result), Some(answer)) = (result, answer.take()) {
                answer(own_parts(&result));
            }
        });
        if let Ok(callback) = callback {
            self.servo.create_memory_report(callback);
        }
    }
}

impl Page {
    /// The name of the tab in the engine. It stays the same for as long as the tab is open.
    pub fn id(&self) -> PageId {
        self.view().id()
    }

    /// Whether pages of this tab run or ran in this process.
    pub fn runs_in(&self, process: &Running) -> bool {
        process.tabs.contains(&self.id())
    }
}

fn own_parts(result: &MemoryReportResult) -> OwnParts {
    let mut parts = OwnParts::default();
    // Page processes answer only to `ask_for_parts`.
    for report in result.results.iter().flat_map(|process| &process.reports) {
        let part = match report.path.first().map(String::as_str) {
            Some("webrender" | "paint") => &mut parts.drawings,
            Some("memory-cache") => &mut parts.files,
            Some("storage" | "cookie storage" | "auth cache") => &mut parts.stored,
            Some("system-fonts" | "hsts-list" | "hsts-preload-list" | "public-suffix-list") => {
                &mut parts.lists
            }
            // The others say how much the whole process takes.
            _ => continue,
        };
        *part = part.saturating_add(report.size as u64);
    }
    parts
}
