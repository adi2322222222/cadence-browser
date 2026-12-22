//! Cadence patch 8: every page process speaks only for its own pages.
//!
//! Servo believes a page process when it says which page a message is about. A hacked page could
//! speak for the pages of another website that way, or change them. `cadence_gate` checks what
//! goes to the network and the storage; this checks what goes to the constellation.

use cadence_gate::{Gate, Load, Move};
use http::header::{
    AUTHORIZATION, CONTENT_ENCODING, CONTENT_LANGUAGE, CONTENT_LENGTH, CONTENT_LOCATION,
    CONTENT_TYPE,
};
use http::Method;
use net_traits::request::Referrer;
use script_traits::NewPipelineInfo;
use servo_url::MutableOrigin;

use super::*;

/// What reaches the constellation about pages.
pub(crate) enum FromPages {
    /// A page process says something.
    Order(ScriptEventLoopId, Gate, PageOrder),
    /// The network says that a page belongs to another website than its process.
    Move(Move),
}

pub(crate) type PageOrder = (WebViewId, PipelineId, ScriptToConstellationMessage);

impl<STF: ScriptThreadFactory, SWF: ServiceWorkerManagerFactory> Constellation<STF, SWF> {
    pub(super) fn handle_from_pages(&mut self, message: FromPages) {
        match message {
            FromPages::Order(event_loop, gate, mut order) => {
                if self.may_order(event_loop, &gate, &mut order) {
                    self.handle_request_from_script(order);
                } else if !matches!(order.2, ScriptToConstellationMessage::PipelineExited) {
                    // After a page moved, its old process still says that it is gone.
                    warn!("Refused what a page said: {:?}", order.2);
                }
            },
            FromPages::Move(to) => self.move_page(to),
        }
    }

    /// Whether the page process of `event_loop` may say this.
    ///
    /// Pages that don't exist any more belong to nobody. Messages about them do nothing.
    fn may_order(&self, event_loop: ScriptEventLoopId, gate: &Gate, order: &mut PageOrder) -> bool {
        use ScriptToConstellationMessage::*;

        let is_own = |id: &PipelineId| {
            self.pipelines
                .get(id)
                .is_none_or(|pipeline| pipeline.event_loop.id() == event_loop)
        };
        let is_in_own = |id: &BrowsingContextId| {
            self.browsing_contexts
                .get(id)
                .is_none_or(|frame| frame.parent_pipeline_id.as_ref().is_some_and(is_own))
        };
        let (tab, page, message) = order;
        // Servo asks these in the name of the page that the question is about. The answers only
        // tell how frames are nested and whose they are, which every page may know.
        if matches!(
            message,
            GetBrowsingContextInfo(..) |
                GetTopForBrowsingContext(..) |
                GetChildBrowsingContextCount(..) |
                GetChildBrowsingContextId(..) |
                GetDocumentOrigin(..) |
                GetDocumentOriginDetails(..) |
                IsCurrentlyFullyActive(..)
        ) {
            return true;
        }
        if !gate.has_tab(*tab) || !is_own(page) {
            return false;
        }

        match message {
            LoadUrl(load_data, ..) => {
                let origin_is_true = |origin: &ImmutableOrigin| gate.owns(origin);
                check_origin(load_data, origin_is_true);
                // The content of `about:srcdoc` runs in the process around the frame.
                let is_srcdoc = load_data.url.as_str() == "about:srcdoc";
                let frame = self.pipelines.get(page).map(|page| page.browsing_context_id);
                load_data.creator_pipeline_id.as_ref().is_none_or(is_own) &&
                    (!is_srcdoc || frame.as_ref().is_some_and(is_in_own))
            },
            ScriptLoadedURLInIFrame(load) => {
                check_origin(&mut load.load_data, |origin| {
                    gate.owns(origin) || gate.may_pass_on(origin)
                });
                is_own(&load.info.parent_pipeline_id) &&
                    is_in_own(&load.info.browsing_context_id) &&
                    load.info.webview_id == *tab &&
                    !self.pipelines.contains_key(&load.info.new_pipeline_id)
            },
            ScriptNewIFrame(load) => {
                is_own(&load.info.parent_pipeline_id) &&
                    load.info.webview_id == *tab &&
                    !self
                        .browsing_contexts
                        .contains_key(&load.info.browsing_context_id) &&
                    !self.pipelines.contains_key(&load.info.new_pipeline_id)
            },
            CreateAuxiliaryWebView(request) => {
                request.opener_webview_id == *tab && is_own(&request.opener_pipeline_id)
            },
            RemoveIFrame(frame, _) => is_in_own(frame),
            PostMessage {
                source,
                source_origin,
                ..
            } => is_own(source) && gate.owns(source_origin),
            // The address bar and other pages believe these addresses.
            SetFinalUrl(address) |
            NavigatedToFragment(address, _) |
            PushHistoryState(_, address) |
            ReplaceHistoryState(_, address) => gate.owns(&address.origin()),
            TraverseHistory(request) => request.webview_id == *tab,
            TitleChanged(page, _) | MediaSessionEvent(page, _) => is_own(page),
            // This would name the addresses in all tabs.
            ReportMemory(_) => false,
            _ => true,
        }
    }

    /// Goes on loading a page in a process of the website that it belongs to.
    ///
    /// The page keeps its name, so nothing changes for the page around it or for the tab.
    fn move_page(&mut self, to: Move) {
        let Some(old) = self.pipelines.get(&to.page) else {
            return;
        };
        let Some((mut page, is_private)) = old.start.clone() else {
            return;
        };
        old.send_exit_message_to_script(DiscardBrowsingContext::No);
        self.pipelines.remove(&to.page);
        if let Some(webview) = self.webviews.get(&page.webview_state.id) {
            page.webview_state = webview.state();
        }
        follow(&mut page.load_data, &to);
        self.start_pipeline(page, is_private, to.redirects);
    }

    /// What the page process of a new page may load.
    pub(super) fn load_of(&self, page: &NewPipelineInfo, redirects: u32) -> Load {
        Load {
            address: page.load_data.url.clone(),
            in_tab: page.parent_info.is_none(),
            asked_by_person: !matches!(page.load_data.load_origin, LoadOrigin::Script(_)),
            redirects,
        }
    }
}

/// Makes sure that a page can only say of itself that it asked for another one.
fn check_origin(load_data: &mut LoadData, is_true: impl Fn(&ImmutableOrigin) -> bool) {
    if !matches!(&load_data.load_origin, LoadOrigin::Script(origin) if is_true(origin.immutable()))
    {
        let nobody = MutableOrigin::new(ImmutableOrigin::new_opaque());
        load_data.load_origin = LoadOrigin::Script(nobody.snapshot());
    }
}

/// Changes a request the way that the network does when an address leads to another website. See
/// steps 12 and 13 of the [standard](https://fetch.spec.whatwg.org/#http-redirect-fetch).
fn follow(load_data: &mut LoadData, to: &Move) {
    let becomes_get = match to.status.as_u16() {
        301 | 302 => load_data.method == Method::POST,
        303 => load_data.method != Method::GET && load_data.method != Method::HEAD,
        _ => false,
    };
    if becomes_get {
        load_data.method = Method::GET;
        load_data.data = None;
        for name in [
            CONTENT_ENCODING,
            CONTENT_LANGUAGE,
            CONTENT_LENGTH,
            CONTENT_LOCATION,
            CONTENT_TYPE,
        ] {
            load_data.headers.remove(name);
        }
    }
    load_data.headers.remove(AUTHORIZATION);
    load_data.url = to.to.clone();
    load_data.referrer = to
        .referrer
        .clone()
        .map_or(Referrer::NoReferrer, Referrer::ReferrerUrl);
    load_data.referrer_policy = to.referrer_policy;
    // The website that led here chose the address. If the person asked, that still counts.
    if matches!(load_data.load_origin, LoadOrigin::Script(_)) {
        let origin = MutableOrigin::new(to.from.origin());
        load_data.load_origin = LoadOrigin::Script(origin.snapshot());
    }
}
