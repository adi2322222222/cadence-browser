//! Hedgewren patch 8: every page process speaks only for its own pages.
//!
//! Servo believes a page process when it says which page a message is about. A hacked page could
//! speak for the pages of another website that way, or change them. `hedgewren_gate` checks what
//! goes to the network and the storage; this checks what goes to the constellation, the window and the
//! painter.

use std::sync::{Mutex, PoisonError};

use hedgewren_gate::drawing::{Drawing, Drawings, Kind};
use hedgewren_gate::{Gate, Load, Move, Way, apart, clean_font};
use http::header::{
    AUTHORIZATION, CONTENT_ENCODING, CONTENT_LANGUAGE, CONTENT_LENGTH, CONTENT_LOCATION,
    CONTENT_TYPE,
};
use http::Method;
use embedder_traits::{EmbedderMsg, EventLoopWaker, ScriptToEmbedderChan};
use net_traits::request::Referrer;
use paint_api::{CrossProcessPaintApi, ImageUpdate};
use paint_api::display_list::PaintDisplayListInfo;
use script_traits::NewPipelineInfo;
use servo_base::generic_channel::GenericSharedMemory;
use servo_base::id::{BroadcastChannelRouterId, PainterId};
use servo_url::MutableOrigin;
use webrender_api::{FontInstanceKey, FontKey, IdNamespace, ImageKey};

use super::*;

/// What reaches the constellation about pages.
pub(crate) enum FromPages {
    /// A page process says something.
    Order(ScriptEventLoopId, Gate, PageOrder),
    /// The network says that a page belongs to another website than its process.
    Move(Move),
}

pub(crate) type PageOrder = (WebViewId, PipelineId, ScriptToConstellationMessage);

/// Whose message channels are whose. Servo counts their names up, so they are easy to guess.
#[derive(Default)]
pub(super) struct ChannelOwners {
    port_routers: HashMap<MessagePortRouterId, ScriptEventLoopId>,
    broadcast_routers: HashMap<BroadcastChannelRouterId, ScriptEventLoopId>,
    /// The processes that may use a port: the one that made it, and every one that got it in a
    /// message. One that gave a port away could have read along anyway, so it stays here.
    ports: HashMap<MessagePortId, HashSet<ScriptEventLoopId>>,
}

impl ChannelOwners {
    /// Whether this process may use the port. A port that nobody has does nothing.
    fn holds(&self, event_loop: ScriptEventLoopId, port: &MessagePortId) -> bool {
        let owners = self.ports.get(port);
        owners.is_none_or(|owners| owners.contains(&event_loop))
    }

    /// Whether this process may use all ports that it sends along.
    fn holds_all_in(&self, event_loop: ScriptEventLoopId, data: &StructuredSerializedData) -> bool {
        let mut ports = data.ports.iter().flat_map(|ports| ports.keys());
        ports.all(|port| self.holds(event_loop, port))
    }

    /// Notes that a process gets the ports in this message. If a port has messages waiting in it
    /// when a page sends it away, Servo keeps the ports in those to itself, and they are lost.
    pub(super) fn give(&mut self, data: &StructuredSerializedData, event_loop: ScriptEventLoopId) {
        for port in data.ports.iter().flat_map(|ports| ports.keys()) {
            if let Some(owners) = self.ports.get_mut(port) {
                owners.insert(event_loop);
            }
        }
    }

    /// Notes that the process behind this router gets the ports in these messages.
    pub(super) fn give_to_router<'a>(
        &mut self,
        messages: impl IntoIterator<Item = &'a PortMessageTask>,
        router: &MessagePortRouterId,
    ) {
        if let Some(event_loop) = self.port_routers.get(router).copied() {
            for message in messages {
                self.give(&message.data, event_loop);
            }
        }
    }
}

impl<STF: ScriptThreadFactory, SWF: ServiceWorkerManagerFactory> Constellation<STF, SWF> {
    pub(super) fn handle_from_pages(&mut self, message: FromPages) {
        match message {
            // Hedgewren patch 33
            FromPages::Order(event_loop, _, (_, page, ScriptToConstellationMessage::PipelineExited))
                if self.has_moved_away(page, event_loop) => {},
            FromPages::Order(event_loop, gate, mut order) => {
                if self.may_order(event_loop, &gate, &mut order) &&
                    self.may_use_channels(event_loop, &mut order)
                {
                    self.handle_request_from_script(order);
                } else if let Some(question) = answer_nothing(order.2) {
                    // After a page moved, its old process still says that it is gone.
                    if !matches!(question, ScriptToConstellationMessage::PipelineExited) {
                        warn!("Refused what a page said: {question:?}");
                    }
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
        // Servo asks these in the name of the page that the question is about. Pages may know how
        // frames are nested and whose they are, but only in their own tab and in tabs that one
        // opened from the other. Hedgewren patch 24: and only if neither of the two minds.
        let is_near = |frame: &BrowsingContextId| {
            let frame = self.browsing_contexts.get(frame);
            frame.is_none_or(|frame| apart::is_near(gate, frame.pipeline_id))
        };
        match message {
            GetBrowsingContextInfo(id, _) |
            GetDocumentOrigin(id, _) |
            GetDocumentOriginDetails(id, _) |
            IsCurrentlyFullyActive(id, _) => return apart::is_near(gate, *id),
            GetTopForBrowsingContext(id, _) |
            GetChildBrowsingContextCount(id, _) |
            GetChildBrowsingContextId(id, ..) => return is_near(id),
            _ => {},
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
                check_origin(&mut request.load_data, |origin| gate.owns(origin));
                request.opener_webview_id == *tab && is_own(&request.opener_pipeline_id)
            },
            RemoveIFrame(frame, _) => is_in_own(frame),
            IFrameSizes(sizes) => sizes.iter().all(|size| is_in_own(&size.browsing_context_id)),
            PostMessage {
                target,
                source,
                source_origin,
                ..
            } => {
                // A page can reach only the pages that it has something to do with.
                is_own(source) && gate.owns(source_origin) && is_near(target)
            },
            // The address bar and other pages believe these addresses.
            SetFinalUrl(address) |
            NavigatedToFragment(address, _) |
            PushHistoryState(_, address) |
            ReplaceHistoryState(_, address) => gate.owns(&address.origin()),
            TraverseHistory(request) => request.webview_id == *tab,
            TitleChanged(page, _) | MediaSessionEvent(page, _) => is_own(page),
            FocusRemoteBrowsingContext(frame, _) => is_near(frame),
            // The keys that scroll a frame to its end go on to the page around it.
            ForwardKeyboardScroll(page, _) => {
                let page = self.pipelines.get(page);
                page.is_none_or(|page| page.webview_id == *tab)
            },
            // A process can only say of itself that it crashed.
            LogEntry(process, ..) => process.is_none_or(|process| process == event_loop),
            // Without a question, the answer would end the browser or be taken for another tab's.
            FinishJavaScriptEvaluation(id, _) => self.evaluations.get(id) == Some(page),
            // This would name the addresses in all tabs.
            ReportMemory(_) => false,
            // Service workers are off, and these would start a process for one or talk to it.
            ServiceWorkerAlgorithm(_) | ForwardDOMMessage(..) | ServiceWorkerStateUpdateDone(..) => {
                false
            },
            _ => true,
        }
    }

    /// Whether a page process may use the channels that it names. Another page, even one in the
    /// same tab, could otherwise listen in on them.
    fn may_use_channels(&mut self, event_loop: ScriptEventLoopId, order: &mut PageOrder) -> bool {
        use ScriptToConstellationMessage::*;

        let owners = &mut self.channel_owners;
        let holds = |port: &MessagePortId| owners.holds(event_loop, port);
        let is_own = |router: &MessagePortRouterId| {
            owners
                .port_routers
                .get(router)
                .is_none_or(|owner| *owner == event_loop)
        };
        // The two ends of a channel know each other.
        let other_end = |port: &MessagePortId| self.message_ports.get(port)?.entangled_with;
        match &mut order.2 {
            NewMessagePortRouter(router, _) => {
                *owners.port_routers.entry(*router).or_insert(event_loop) == event_loop
            },
            RemoveMessagePortRouter(router) => {
                let is_own = is_own(router);
                if is_own {
                    owners.port_routers.remove(router);
                    let known = &self.message_ports;
                    owners.ports.retain(|port, _| known.contains_key(port));
                }
                is_own
            },
            NewMessagePort(router, port) => {
                let is_allowed = is_own(router) && holds(port);
                if is_allowed {
                    owners.ports.entry(*port).or_default().insert(event_loop);
                }
                is_allowed
            },
            CompleteMessagePortTransfer(router, ports) => {
                // Servo asks for all ports at once, and some may have come from another page that
                // had no right to send them.
                ports.retain(holds);
                is_own(router)
            },
            MessagePortTransferResult(router, moved, failed) => {
                let mut messages = failed.values().flat_map(|port| &port.port_message_queue);
                router.as_ref().is_none_or(is_own) &&
                    moved.iter().all(holds) &&
                    failed.keys().all(holds) &&
                    messages.all(|message| owners.holds_all_in(event_loop, &message.data))
            },
            MessagePortShipped(port) => holds(port),
            RerouteMessagePort(port, message) => {
                (holds(port) || other_end(port).is_some_and(|other| holds(&other))) &&
                    owners.holds_all_in(event_loop, &message.data)
            },
            PostMessage { data, .. } => owners.holds_all_in(event_loop, data),
            EntanglePorts(port, other) => holds(port) && holds(other),
            DisentanglePorts(port, other) => {
                let is_allowed = holds(port) &&
                    other.is_none_or(|other| holds(&other) || other_end(&other) == Some(*port));
                if is_allowed {
                    owners.ports.remove(port);
                }
                is_allowed
            },
            NewBroadcastChannelRouter(router, ..) |
            RemoveBroadcastChannelRouter(router, _) |
            NewBroadcastChannelNameInRouter(router, ..) |
            RemoveBroadcastChannelNameInRouter(router, ..) |
            ScheduleBroadcast(router, _) => {
                let owner = owners.broadcast_routers.entry(*router);
                *owner.or_insert(event_loop) == event_loop
            },
            _ => true,
        }
    }

    /// Hedgewren patch 33: whether a process says that a page is gone because it moved to another
    /// process. The page can be back by now, and then this isn't about the one that is there.
    fn has_moved_away(&mut self, page: PipelineId, from: ScriptEventLoopId) -> bool {
        let place = self.moved.iter().position(|moved| *moved == (page, from));
        place.map(|place| self.moved.swap_remove(place)).is_some()
    }

    /// Goes on loading a page in a process of the website that it belongs to.
    ///
    /// The page keeps its name, so nothing changes for the page around it or for the tab.
    fn move_page(&mut self, to: Move) {
        // Hedgewren patch 33: another address came first, and this page is about to go.
        if self.closing.contains_key(&to.page) {
            return;
        }
        let Some(old) = self.pipelines.get(&to.page) else {
            return;
        };
        let Some((mut page, is_private)) = old.start.clone() else {
            return;
        };
        old.send_exit_message_to_script(DiscardBrowsingContext::No);
        let from = old.event_loop.id();
        self.pipelines.remove(&to.page);
        self.moved.push((to.page, from));
        if let Some(webview) = self.webviews.get(&page.webview_state.id) {
            page.webview_state = webview.state();
        }
        if to.is_here {
            // Hedgewren patch 24: the network has the answer.
            if to.way.is_without_form {
                forget_form(&mut page.load_data);
            }
            page.load_data.url = to.to;
        } else {
            follow(&mut page.load_data, &to);
        }
        // Hedgewren patch 24
        if to.is_apart {
            page.opener = None;
        }
        self.start_pipeline(page, is_private, to.way, to.is_apart);
    }

    /// What the page process of a new page may load.
    pub(super) fn load_of(&self, page: &NewPipelineInfo, way: Way) -> Load {
        Load {
            address: page.load_data.url.clone(),
            in_tab: page.parent_info.is_none(),
            asked_by_person: !matches!(page.load_data.load_origin, LoadOrigin::Script(_)),
            is_sandboxed: !page.load_data.creation_sandboxing_flag_set.is_empty(),
            way,
        }
    }
}

/// Gives a page process a connection to the window. It leads through a check.
pub(crate) fn connect_to_window(
    gate: Gate,
    window: Sender<EmbedderMsg>,
    waker: Box<dyn EventLoopWaker>,
) -> ScriptToEmbedderChan {
    let (sender, from_pages) = unbounded();
    let check = Box::new(WindowCheck {
        gate,
        from_pages,
        window,
        waker,
    });
    ScriptToEmbedderChan::new(sender, check)
}

/// Servo wakes the window after each message, and this looks at the message first.
#[derive(Clone)]
struct WindowCheck {
    gate: Gate,
    from_pages: Receiver<EmbedderMsg>,
    window: Sender<EmbedderMsg>,
    waker: Box<dyn EventLoopWaker>,
}

impl EventLoopWaker for WindowCheck {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        while let Ok(message) = self.from_pages.try_recv() {
            if may_tell(&self.gate, &message) {
                let _ = self.window.send(message);
            } else {
                warn!("Refused what a page told the window: {message:?}");
            }
        }
        self.waker.wake();
    }
}

/// Whether a page process may say this to the window: only about the tabs that it has pages in.
fn may_tell(gate: &Gate, message: &EmbedderMsg) -> bool {
    use EmbedderMsg::*;
    let tab = match message {
        // The window shows these as if they came from the website in the tab. So a page of another
        // one inside it may not say them. The standard forbids it to ask the person anything too:
        // https://html.spec.whatwg.org/multipage/#cannot-show-simple-dialogs
        ChangePageTitle(tab, _) |
        MoveTo(tab, _) |
        ResizeTo(tab, _) |
        ShowSimpleDialog(tab, _) |
        SetFavicon(tab, _) |
        NotifyLoadStatusChanged(tab, _) => return gate.has_tab(*tab) && gate.fills_tab(),
        Status(tab, _) |
        AllowProtocolHandlerRequest(tab, ..) |
        AllowUnload(tab, _) |
        ClearClipboard(tab) |
        GetClipboardText(tab, _) |
        SetClipboardText(tab, _) |
        SetCursor(tab, _) |
        GetWindowRect(tab, _) |
        GetScreenMetrics(tab, _) |
        NotifyFullscreenStateChanged(tab, _) |
        GetSelectedBluetoothDevice(tab, ..) |
        PromptPermission(tab, ..) |
        RequestPermission(tab, ..) |
        RequestGeolocationPosition(tab, ..) |
        InputEventsHandled(tab, _) |
        AccessibilityTreeUpdate(tab, ..) => Some(tab),
        #[cfg(feature = "gamepad")]
        PlayGamepadHapticEffect(tab, ..) | StopGamepadHapticEffect(tab, ..) => Some(tab),
        ShowNotification(tab, _) | ShowConsoleApiMessage(tab, ..) => tab.as_ref(),
        ShowEmbedderControl(id, ..) | HideEmbedderControl(id) => Some(&id.webview_id),
        StartGeolocationWatch(id, ..) | StopGeolocationWatch(id) => Some(&id.webview_id),
        // Pages don't say these.
        OnDevtoolsStarted(..) | RequestDevtoolsConnection(_) => return false,
    };
    tab.is_none_or(|tab| gate.has_tab(*tab))
}

/// The pictures and fonts that a page process gave to the painter and didn't take back.
///
/// Servo leaves it to the process to take them back. After a crash, nobody did, so they stayed for
/// as long as any tab was open.
///
/// The event loop and the connection to the painter share this, and it deletes everything once both
/// are gone. Then the painter knows that no page is left that could show something of it, and nothing
/// new can come. On Windows, a picture with a font that is gone would end the browser.
pub(crate) struct Belongings {
    painter: Mutex<PaintProxy>,
    drawings: Drawings,
}

impl Belongings {
    pub(crate) fn new(painter: PaintProxy) -> Self {
        Self {
            painter: Mutex::new(painter),
            drawings: Drawings::new(),
        }
    }

    /// Whether the page process may do this with a picture.
    fn may_change(&self, update: &ImageUpdate) -> bool {
        match update {
            ImageUpdate::AddImage(key, ..) => self.drawings.add(picture(*key)),
            ImageUpdate::DeleteImage(key) => self.drawings.remove(picture(*key)),
            ImageUpdate::UpdateImage(key, ..) | ImageUpdate::UpdateImageForAnimation(key, _) => {
                self.drawings.has(picture(*key))
            },
        }
    }

    /// Takes out of a message what the page process may not do with pictures and fonts. Returns
    /// whether the rest may go to the painter.
    fn check(&self, message: &mut PaintMessage) -> bool {
        match message {
            PaintMessage::UpdateImages(_, updates) => {
                updates.retain(|update| {
                    let is_allowed = self.may_change(update);
                    if !is_allowed {
                        warn!("Refused what a page wanted to do with a picture: {update:?}");
                    }
                    is_allowed
                });
                !updates.is_empty()
            },
            // Hedgewren patch 17: the browser cleans every font itself.
            PaintMessage::AddFont(_, key, data, index) => {
                let Some(clean) = clean_font(data) else {
                    warn!("Refused a font of a page");
                    return false;
                };
                *data = Arc::new(GenericSharedMemory::from_vec(clean));
                *index = 0;
                self.drawings.add(font(*key))
            },
            PaintMessage::AddFontInstance(_, key, of, size, ..) => {
                size.is_finite() &&
                    self.drawings.has(font(*of)) &&
                    self.drawings.add(font_size(*key))
            },
            PaintMessage::RemoveFonts(_, fonts, sizes) => {
                fonts.retain(|key| self.drawings.remove(font(*key)));
                sizes.retain(|key| self.drawings.remove(font_size(*key)));
                !(fonts.is_empty() && sizes.is_empty())
            },
            _ => true,
        }
    }
}

fn picture(ImageKey(IdNamespace(painter), number): ImageKey) -> Drawing {
    let kind = Kind::Picture;
    Drawing { kind, painter, number }
}

fn font(FontKey(IdNamespace(painter), number): FontKey) -> Drawing {
    let kind = Kind::Font;
    Drawing { kind, painter, number }
}

fn font_size(FontInstanceKey(IdNamespace(painter), number): FontInstanceKey) -> Drawing {
    let kind = Kind::FontSize;
    Drawing { kind, painter, number }
}

impl Drop for Belongings {
    fn drop(&mut self) {
        type Left = (Vec<ImageKey>, Vec<FontKey>, Vec<FontInstanceKey>);
        let mut painters: HashMap<PainterId, Left> = HashMap::new();
        for Drawing { kind, painter, number } in self.drawings.take() {
            let name = IdNamespace(painter);
            let picture = ImageKey(name, number);
            let (pictures, fonts, sizes) = painters.entry(picture.into()).or_default();
            match kind {
                Kind::Picture => pictures.push(picture),
                Kind::Font => fonts.push(FontKey(name, number)),
                Kind::FontSize => sizes.push(FontInstanceKey(name, number)),
            }
        }
        let to_painter = self
            .painter
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for (painter, (pictures, fonts, sizes)) in painters {
            let pictures = pictures.into_iter().map(ImageUpdate::DeleteImage);
            to_painter.send(PaintMessage::UpdateImages(painter, pictures.collect()));
            to_painter.send(PaintMessage::RemoveFonts(painter, fonts, sizes));
        }
    }
}

/// Gives a page process a connection to the painter. It leads through a check.
///
/// The check runs on the thread that delivers the messages of all pages. So a picture reaches the
/// painter before anything that the page tells the constellation afterwards, for example that it is
/// ready for a screenshot. But that thread must never wait for the painter, or the whole browser
/// would stand still.
pub(crate) fn connect_to_painter(
    gate: Gate,
    painter: PaintProxy,
    belongings: Arc<Belongings>,
) -> CrossProcessPaintApi {
    let (sender, infos) = crossbeam_channel::unbounded::<(GenericSender<_>, _)>();
    std::thread::Builder::new()
        .name("PictureInfo".into())
        .spawn(move || {
            for (to_painter, info) in infos {
                let _ = to_painter.send(info);
            }
        })
        .expect("Failed to start a thread");
    let check = GenericCallback::new(move |message| {
        let Ok(mut message) = message else {
            return warn!("A page sent the painter something unreadable");
        };
        if !belongings.check(&mut message) {
            return warn!("Refused what a page told the painter: {message:?}");
        }
        pass_on_drawing(&gate, &painter, message, |to_painter, info| {
            let _ = sender.send((to_painter, info));
        });
    });
    CrossProcessPaintApi::new(check.expect("Failed to create channel"))
}

/// Passes a message on to the painter if the page process may say it.
///
/// All tabs share one painter, so without this a page could draw over another one.
fn pass_on_drawing(
    gate: &Gate,
    painter: &PaintProxy,
    message: PaintMessage,
    send_later: impl FnOnce(GenericSender<PaintDisplayListInfo>, PaintDisplayListInfo),
) {
    let PaintMessage::SendDisplayList {
        webview_id,
        display_list_descriptor,
        display_list_info_receiver,
        display_list_data_receiver,
    } = message
    else {
        if may_draw(gate, &message) {
            painter.send(message);
        } else {
            warn!("Refused what a page told the painter: {message:?}");
        }
        return;
    };
    // The page that this is a picture of is named in the part that comes separately.
    let Ok(info) = display_list_info_receiver.recv() else { return };
    if !gate.has_tab(webview_id) || !gate.may_draw(info.pipeline_id.into()) {
        return warn!("Refused a picture of a page that runs in another process");
    }
    let Some((sender, display_list_info_receiver)) = servo_base::generic_channel::channel() else {
        return;
    };
    painter.send(PaintMessage::SendDisplayList {
        webview_id,
        display_list_descriptor,
        display_list_info_receiver,
        display_list_data_receiver,
    });
    // If this part is too big for a pipe, sending it takes until the painter reads it.
    send_later(sender, info);
}

/// Whether a page process may say this to the painter. Pictures are checked above.
fn may_draw(gate: &Gate, message: &PaintMessage) -> bool {
    use PaintMessage::*;
    let is_own = |tab: &WebViewId, page: PipelineId| gate.has_tab(*tab) && gate.may_draw(page);
    match message {
        SendInitialTransaction(tab, page) => is_own(tab, (*page).into()),
        ScrollNodeByDelta(tab, page, ..) => is_own(tab, (*page).into()),
        UpdateEpoch {
            webview_id,
            pipeline_id,
            ..
        } => is_own(webview_id, *pipeline_id),
        PipelineExited(tab, page, _) |
        GenerateImageKeysForPipeline(tab, page) |
        DelayNewFrameForCanvas(tab, page, ..) => is_own(tab, *page),
        ScrollViewportByDelta(tab, _) | GenerateImageKey(tab, _) | Viewport(tab, _) => {
            gate.has_tab(*tab)
        },
        // These name no page. `Belongings` has looked at the pictures and fonts.
        GenerateFrame(_) | UpdateImages(..) | AddFont(..) | AddFontInstance(..) |
        RemoveFonts(..) => true,
        // Only the browser itself says these, and pictures don't get here.
        SendDisplayList { .. } |
        ChangeRunningAnimationsState(..) |
        SetFrameTreeForWebView(..) |
        SetThrottled(..) |
        NewWebRenderFrameReady(..) |
        GenerateFontKeys(..) |
        AddSystemFont(..) |
        CollectMemoryReport(_) |
        ScreenshotReadinessReponse(..) => false,
    }
}

/// Hedgewren patch 24: answers a question of a page as if the one that it is about were gone. Without
/// an answer, the page process would end. Returns what isn't a question.
fn answer_nothing(message: ScriptToConstellationMessage) -> Option<ScriptToConstellationMessage> {
    use ScriptToConstellationMessage::*;
    // The page may be gone by now.
    match message {
        GetBrowsingContextInfo(_, reply) => drop(reply.send(None)),
        GetTopForBrowsingContext(_, reply) => drop(reply.send(None)),
        GetChildBrowsingContextCount(_, reply) => drop(reply.send(0)),
        GetChildBrowsingContextId(_, _, reply) => drop(reply.send(None)),
        IsCurrentlyFullyActive(_, reply) => drop(reply.send(false)),
        message => return Some(message),
    }
    None
}

/// Makes sure that a page can only say of itself that it asked for another one.
fn check_origin(load_data: &mut LoadData, is_true: impl Fn(&ImmutableOrigin) -> bool) {
    if !matches!(&load_data.load_origin, LoadOrigin::Script(origin) if is_true(origin.immutable()))
    {
        let nobody = MutableOrigin::new(ImmutableOrigin::new_opaque());
        load_data.load_origin = LoadOrigin::Script(nobody.snapshot());
    }
}

/// Takes out of a request what a form sent.
pub(super) fn forget_form(load_data: &mut LoadData) {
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

/// Changes a request the way that the network does when an address leads to another website. See
/// steps 12 and 13 of the [standard](https://fetch.spec.whatwg.org/#http-redirect-fetch).
fn follow(load_data: &mut LoadData, to: &Move) {
    if to.way.is_without_form {
        forget_form(load_data);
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
