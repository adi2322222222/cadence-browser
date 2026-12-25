//! The only part of Hedgewren that talks to Servo.
//!
//! The rest of the browser uses [`Engine`] and [`Page`], so a breaking Servo release
//! should only need changes here.

mod clipboard;
mod find;
mod helper;
mod icon;
mod keys;
mod last_picture;
mod pace;
mod page;
mod page_process;
mod reader;
mod requests;
mod settings;
mod surface;
pub mod trial;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

pub use clipboard::{CopiedPicture, copied_text};
pub use find::Found;
use hedgewren_core::Url;
pub use hedgewren_gate::{Download, Errand, Failure, Progress, SiteStore, gather, leads_home};
pub use icon::ICON_SIZE;
pub use page::{Control, ControlId, Page, PageEvent};
pub use page_process::{page_process_token, run_page_process};
pub use reader::{Later, NoAnswer, Picture, Reading, Reply};
pub use requests::Rules;
pub use servo::{
    ColorPicker, ContextMenu, ContextMenuAction, ContextMenuItem, EventLoopWaker, FilePicker,
    RgbColor, SelectElement, SelectElementOption, SelectElementOptionOrOptgroup, SimpleDialog,
};
use servo::{Servo, ServoBuilder, UserContentManager, WebViewBuilder};
pub use surface::{CopyPage, Surface, SurfaceError, WindowSurface};

/// The running web engine. There is one per browser.
pub struct Engine {
    servo: Servo,
    rules: Rules,
    /// What every page gets in addition to its own scripts.
    additions: Rc<UserContentManager>,
}

impl Engine {
    /// Starts Servo.
    ///
    /// `waker` has to make the event loop call [`Engine::work`] soon. Everything the engine
    /// writes to disk goes to `temporary_folder`, and `rules` decides about every request.
    pub fn start(waker: Box<dyn EventLoopWaker>, temporary_folder: &Path, rules: Rules) -> Self {
        let wake = waker.clone_box();
        hedgewren_gate::listen(temporary_folder, move || wake.wake());
        // This fails only if a provider is already set, and we never set another one.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        page_process::report_panics();
        page_process::set_temporary_folder(temporary_folder);
        let servo = ServoBuilder::default()
            .opts(settings::options())
            .preferences(settings::preferences())
            .event_loop_waker(waker)
            .build();
        servo.setup_logging();
        servo.set_delegate(Rc::new(requests::Workers(rules.clone())));
        let additions = helper::additions(&servo);
        Self { servo, rules, additions }
    }

    /// Handles everything Servo has queued up since the last call.
    pub fn work(&self) {
        self.servo.spin_event_loop();
    }

    /// Sets the sites whose scripts may use the JIT and WebAssembly. A page that is open keeps what
    /// it has until it loads again. Another site inside such a page never gets this.
    pub fn allow_fast_scripts<'a>(&self, sites: impl IntoIterator<Item = &'a str>) {
        hedgewren_gate::allow_fast_scripts(sites);
    }

    /// Sets where to keep the cookies and the stored data of websites. Without a place, they are gone
    /// once the browser closes. See [`gather`].
    pub fn keep_sites(&self, store: Option<Arc<dyn SiteStore>>) {
        hedgewren_gate::keep_sites(store);
    }

    /// Deletes the cookies, the stored data and the cached files of all websites. The [`SiteStore`]
    /// has to delete what it has by itself.
    pub fn forget_sites(&self) {
        hedgewren_gate::forget_sites();
        self.servo.network_manager().clear_cache();
    }

    /// Trial.
    pub fn try_report(&self, file: std::path::PathBuf) {
        let callback = servo_base::generic_channel::GenericCallback::new(move |result| {
            let Ok(result) = result else { return };
            let result: profile_traits::mem::MemoryReportResult = result;
            let _ = std::fs::write(&file, serde_json::to_string(&result).unwrap());
        });
        self.servo.create_memory_report(callback.unwrap());
    }

    /// Trial.
    pub fn try_clear_cache(&self) {
        self.servo.network_manager().clear_cache();
    }

    /// Opens `url` as a new page that draws on `surface`. It stays hidden until [`Page::show`].
    pub fn open(&self, url: Url, surface: &Surface, scale: f32) -> Page {
        let builder = WebViewBuilder::new(&self.servo, surface.0.clone())
            .user_content_manager(self.additions.clone())
            .url(url);
        Page::build(builder, surface, scale, self.rules.clone())
    }
}
