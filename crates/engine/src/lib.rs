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
mod media;
mod pace;
mod page;
mod page_process;
mod reader;
mod requests;
mod running;
mod script;
mod settings;
mod sleep;
mod surface;
mod tidy;

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

pub use clipboard::{CopiedPicture, copied_text};
pub use find::Found;
use hedgewren_core::{Route, Url};
pub use hedgewren_gate::{
    Contents, Download, Errand, Failure, File, FileAnswer, Log, PageFile, Parts, Progress, Purpose,
    Rules, Running, SiteName, SiteStore, Stay, ask_for_parts, forget_site, gather, leads_home,
    read_file, running,
};
use hedgewren_sound::mixer;
pub use icon::ICON_SIZE;
pub use page::{Control, ControlId, Page, PageEvent, Pulse};
pub use page_process::{page_process_token, run_page_process};
pub use reader::{Later, NoAnswer, Reading, Reply};
pub use running::OwnParts;
pub use script::{Console, Form, Line, Mistake, Outcome, Script, Start};
pub use servo::{
    ColorPicker, ContextMenu, ContextMenuAction, ContextMenuItem, EventLoopWaker, FilePicker,
    InputMethodControl, RgbColor, SelectElement, SelectElementOption,
    SelectElementOptionOrOptgroup, SimpleDialog, WebViewId as PageId,
};
use servo::{Servo, ServoBuilder, UserContentManager, WebViewBuilder};
pub use surface::{CopyPage, Surface, SurfaceError, WindowSurface};

/// The site of a page in a tab, by which the network keeps its files apart. Pages without an address
/// have none.
pub fn site_name(address: &Url) -> Option<SiteName> {
    hedgewren_gate::site_name(&address.clone().into())
}

/// From now on, this whole program is a hidden window: until [`Engine::use_route`] gets a proxy,
/// nothing reaches the internet, and every page hears the same language. Call this before
/// [`Engine::start`].
pub fn hide() {
    hedgewren_gate::use_route(&Route { is_hidden: true, ..Route::default() });
}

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
    /// writes to disk goes to `temporary_folder`, and `rules` decides about every request, on
    /// any thread.
    pub fn start(waker: Box<dyn EventLoopWaker>, temporary_folder: &Path, rules: Rules) -> Self {
        let wake = waker.clone_box();
        hedgewren_gate::listen(temporary_folder, rules.clone(), move || wake.wake());
        let wake = Mutex::new(waker.clone_box());
        mixer::on_change(move || wake.lock().unwrap_or_else(PoisonError::into_inner).wake());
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
        servo.set_delegate(Rc::new(requests::Closed(rules.clone())));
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

    /// Sets in which websites a check whether someone is a person may use WebAssembly: `usually` in
    /// all of them, `except` for some, or only in those with fast scripts. `more` are sites that count
    /// as checks, for tests. A page that is open keeps what it had until it loads again.
    pub fn allow_checks(&self, usually: bool, except: &[String], more: &[&str]) {
        hedgewren_gate::allow_checks(usually, except, more);
    }

    /// Sets the way that all new connections take to the internet.
    pub fn use_route(&self, route: &Route) {
        hedgewren_gate::use_route(route);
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

    /// Forgets the files that the network keeps for the next time, except those that came for a tab
    /// with one of these sites.
    pub fn forget_files_except(&self, sites: &HashSet<SiteName>) {
        hedgewren_gate::forget_files_except(sites);
    }

    /// Gives the big pictures back in which the engine collects parts of all pages, and makes new
    /// ones that fit. The page in front draws itself again. Afterwards, call
    /// [`WindowSurface::tidy_up`].
    pub fn renew_sheets(&self) {
        paint::renew_sheets();
        self.work();
    }

    /// Opens `url` as a new page that draws on `surface`. It stays hidden until [`Page::show`].
    pub fn open(&self, url: Url, surface: &Surface, scale: f32) -> Page {
        let builder = WebViewBuilder::new(&self.servo, surface.context.clone())
            .user_content_manager(self.additions.clone())
            .url(url);
        Page::build(builder, surface, scale, self.rules.clone())
    }

    /// The same for an agent. Nothing on the person's own computer and in their home network opens
    /// there, from the first request on.
    pub fn open_away_from_home(&self, url: Url, surface: &Surface, scale: f32) -> Page {
        page::away_from_home(|| self.open(url, surface, scale))
    }

    /// Opens `url` as a new clean page. It is signed in nowhere, and nothing that it stores gets to
    /// the pages from [`Engine::open`], or the other way round. All clean pages share what they
    /// store, and once the last one is closed, it is gone.
    ///
    /// A clean page opens nothing on the person's own computer and in their home network, unless
    /// `may_go_home`. If it is only there to [`Read`](Purpose::Read), it loads no pictures.
    pub fn open_clean(
        &self,
        url: Url,
        surface: &Surface,
        scale: f32,
        may_go_home: bool,
        purpose: Purpose,
    ) -> Page {
        page::clean(may_go_home, purpose, || self.open(url, surface, scale))
    }
}
