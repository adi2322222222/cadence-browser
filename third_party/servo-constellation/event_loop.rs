/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! This module contains the `EventLoop` type, which is the constellation's
//! view of a script thread. When an `EventLoop` is dropped, an `ExitScriptThread`
//! message is sent to the script thread, asking it to shut down.

use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use background_hang_monitor_api::{BackgroundHangMonitorControlMsg, HangAlert};
use crossbeam_channel::Sender;
#[cfg(feature = "multiprocess")]
use embedder_traits::resources::ResourceBytes;
use embedder_traits::user_contents::{
    UserContentManagerId, UserContents, UserScript, UserStyleSheet,
};
use layout_api::ScriptThreadFactory;
use log::error;
use media::WindowGLContext;
use paint_api::CrossProcessPaintApi;
use profile_traits::mem::ProfilerChan;
use script_traits::{InitialScriptState, ScriptThreadMessage};
use serde::{Deserialize, Serialize};
use servo_base::generic_channel::{GenericReceiver, GenericSender, SendError};
use servo_base::id::ScriptEventLoopId;
use servo_canvas::canvas_paint_thread::CanvasPaintThread;
use servo_canvas_traits::ConstellationCanvasMsg;
use servo_canvas_traits::canvas::CanvasMsg;
#[cfg(feature = "multiprocess")]
use servo_config::opts::{self, Opts};
#[cfg(feature = "multiprocess")]
use servo_config::prefs::{self, Preferences};
use servo_constellation_traits::ServiceWorkerManagerFactory;
use servo_url::ServoUrl;

use hedgewren_gate::{Dressing, Gate};

use crate::Constellation;
use crate::constellation::BrowsingContextGroup;
use crate::constellation::page_orders::{
    Belongings, FromPages, connect_to_painter, connect_to_window,
};

/// Hedgewren patch 12: how many of them a process keeps. Each takes about as much memory as a small
/// picture.
const DRESSINGS: usize = 8;

/// How to make a `canvas`, and how to draw on it.
type Canvas = (Sender<ConstellationCanvasMsg>, GenericSender<CanvasMsg>);

/// Hedgewren patch 8: a memory profiler that nobody hears. The real one tells whoever asks how much
/// every open page takes, together with its address. So page processes get one of their own, in their
/// gate, and the `canvas`es get this one.
fn deaf_profiler() -> ProfilerChan {
    let (sender, _) = servo_base::generic_channel::channel().expect("Memory profiler chan");
    ProfilerChan(sender)
}

/// <https://html.spec.whatwg.org/multipage/#event-loop>
pub struct EventLoop {
    script_chan: GenericSender<ScriptThreadMessage>,
    id: ScriptEventLoopId,
    /// When running in another process, this is an `IpcSender` to the BackgroundHangMonitor
    /// on the other side of the process boundary. When running in the same process, the
    /// BackgroundHangMonitor is shared among all [`EventLoop`]s so this will be `None`.
    background_hang_monitor_sender: Option<GenericSender<BackgroundHangMonitorControlMsg>>,
    /// Hedgewren patch 3: decides what these pages may ask the network and the storage for.
    gate: Gate,
    /// Hedgewren patch 8: what these pages gave to the painter goes only after the last of them.
    _belongings: Arc<Belongings>,
    /// Hedgewren patch 8: the connection of these pages to the painter, for their `canvas`es.
    painter: CrossProcessPaintApi,
    /// Hedgewren patch 8: draws the `canvas`es of these pages, once there is one.
    canvas: OnceCell<Canvas>,
    /// Hedgewren patch 24: the processes that these pages may have something to do with.
    group: Rc<RefCell<BrowsingContextGroup>>,
    /// Hedgewren patch 12: what its latest pages got from the browser, and under which name.
    dressings: RefCell<VecDeque<(Dressing, UserContentManagerId)>>,
    dont_send_or_sync: PhantomData<Rc<()>>,
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.send_message_to_background_hang_monitor(&BackgroundHangMonitorControlMsg::Exit);

        if let Err(error) = self.script_chan.send(ScriptThreadMessage::ExitScriptThread) {
            error!("Did not successfully request EventLoop exit: {error}");
        }
    }
}

impl EventLoop {
    pub(crate) fn spawn<STF: ScriptThreadFactory, SWF: ServiceWorkerManagerFactory>(
        constellation: &mut Constellation<STF, SWF>,
        is_private: bool,
        gate: Gate,
        group: Rc<RefCell<BrowsingContextGroup>>,
    ) -> Result<Rc<Self>, SendError> {
        let (script_chan, script_port) =
            servo_base::generic_channel::channel().expect("Pipeline script chan");

        let embedder_chan = constellation.embedder_proxy.sender.clone();
        let eventloop_waker = constellation.embedder_proxy.event_loop_waker.clone();
        // Hedgewren patch 8
        let script_to_embedder_sender =
            connect_to_window(gate.clone(), embedder_chan, eventloop_waker);

        let resource_threads = if is_private {
            constellation.private_resource_threads.clone()
        } else {
            constellation.public_resource_threads.clone()
        };
        let storage_threads = if is_private {
            constellation.private_storage_threads.clone()
        } else {
            constellation.public_storage_threads.clone()
        };
        let event_loop_id = ScriptEventLoopId::new();
        // Hedgewren patches 3 and 8
        let (script_to_constellation_sender, orders) =
            servo_base::generic_channel::channel().expect("Constellation chan");
        let sender = constellation.script_sender.clone();
        let sender_gate = gate.clone();
        // Hedgewren patch 34: `sound` too
        let (resource_threads, storage_threads, memory_profiler_sender, sound) =
            gate.connect(resource_threads, storage_threads, orders, move |order| {
                let order = FromPages::Order(event_loop_id, sender_gate.clone(), order);
                let _ = sender.send(order);
            });

        // Hedgewren patch 8
        let belongings = Arc::new(Belongings::new(constellation.paint_proxy.clone()));
        let painter = connect_to_painter(
            gate.clone(),
            constellation.paint_proxy.clone(),
            belongings.clone(),
        );

        let initial_script_state = InitialScriptState {
            id: event_loop_id,
            script_to_constellation_sender,
            script_to_embedder_sender,
            namespace_request_sender: constellation.namespace_ipc_sender.clone(),
            #[cfg(feature = "devtools")]
            devtools_server_sender: constellation.script_to_devtools_callback(),
            #[cfg(feature = "bluetooth")]
            bluetooth_sender: constellation.bluetooth_ipc_sender.clone(),
            system_font_service: constellation.system_font_service.to_sender(),
            resource_threads,
            storage_threads,
            time_profiler_sender: constellation.time_profiler_chan.clone(),
            // Hedgewren patch 8
            memory_profiler_sender,
            constellation_to_script_sender: script_chan,
            constellation_to_script_receiver: script_port,
            pipeline_namespace_id: constellation.next_pipeline_namespace_id(),
            // Hedgewren patch 8
            cross_process_paint_api: painter,
            #[cfg(feature = "webgl")]
            webgl_chan: constellation
                .webgl_threads
                .as_ref()
                .map(|threads| threads.pipeline()),
            webxr_registry: constellation.webxr_registry.clone(),
            player_context: WindowGLContext::get(),
            privileged_urls: constellation.privileged_urls.clone(),
            user_contents_for_manager_id: constellation.user_contents_for_manager_id.clone(),
            online: constellation.online(),
        };

        #[cfg(feature = "multiprocess")]
        let event_loop = if opts::get().multiprocess {
            Self::spawn_in_process(constellation, initial_script_state, gate, belongings, group, sound)?
        } else {
            Self::spawn_in_thread(constellation, initial_script_state, gate, belongings, group, sound)
        };
        #[cfg(not(feature = "multiprocess"))]
        let event_loop =
            Self::spawn_in_thread(constellation, initial_script_state, gate, belongings, group, sound);

        let event_loop = Rc::new(event_loop);
        constellation.add_event_loop(&event_loop);
        Ok(event_loop)
    }

    fn spawn_in_thread<STF: ScriptThreadFactory, SWF: ServiceWorkerManagerFactory>(
        constellation: &mut Constellation<STF, SWF>,
        initial_script_state: InitialScriptState,
        gate: Gate,
        belongings: Arc<Belongings>,
        group: Rc<RefCell<BrowsingContextGroup>>,
        sound: hedgewren_sound::Connection,
    ) -> Self {
        // Hedgewren patch 34
        hedgewren_sound::page::install(sound);
        let script_chan = initial_script_state.constellation_to_script_sender.clone();
        let id = initial_script_state.id;
        let painter = initial_script_state.cross_process_paint_api.clone();
        let background_hang_monitor_register = constellation
            .background_monitor_register
            .clone()
            .expect("Couldn't start content, no background monitor has been initiated");
        let join_handle = STF::create(
            initial_script_state,
            constellation.layout_factory.clone(),
            constellation.image_cache_factory.clone(),
            background_hang_monitor_register,
        );
        constellation.add_event_loop_join_handle(join_handle);

        Self {
            script_chan,
            id,
            background_hang_monitor_sender: None,
            gate,
            group,
            _belongings: belongings,
            painter,
            canvas: OnceCell::new(),
            dressings: RefCell::default(),
            dont_send_or_sync: PhantomData,
        }
    }

    #[cfg(feature = "multiprocess")]
    fn spawn_in_process<STF: ScriptThreadFactory, SWF: ServiceWorkerManagerFactory>(
        constellation: &mut Constellation<STF, SWF>,
        initial_script_state: InitialScriptState,
        gate: Gate,
        belongings: Arc<Belongings>,
        group: Rc<RefCell<BrowsingContextGroup>>,
        sound: hedgewren_sound::Connection,
    ) -> Result<Self, SendError> {
        let script_chan = initial_script_state.constellation_to_script_sender.clone();
        let id = initial_script_state.id;
        let painter = initial_script_state.cross_process_paint_api.clone();

        let (background_hand_monitor_sender, backgrond_hand_monitor_receiver) =
            servo_base::generic_channel::channel().expect("Sampler chan");
        let (lifeline_sender, lifeline_receiver) =
            servo_base::generic_channel::channel().expect("Failed to create lifeline channel");

        // Hedgewren patch 16
        let (stop, stop_receiver) = servo_base::generic_channel::channel().expect("Stop chan");
        gate.use_stop(stop);

        let process = crate::sandboxing::spawn_multiprocess(
            crate::UnprivilegedContent::ScriptEventLoop(NewScriptEventLoopProcessInfo {
                initial_script_state,
                constellation_to_bhm_receiver: backgrond_hand_monitor_receiver,
                bhm_to_constellation_sender: constellation.background_hang_monitor_sender.clone(),
                lifeline_sender,
                stop: Mutex::new(Some(stop_receiver)),
                // Hedgewren patch 34
                sound: Mutex::new(Some(sound)),
                opts: (*opts::get()).clone(),
                // Hedgewren patch 9
                prefs: Box::new(Preferences {
                    js_disable_jit: !gate.has_web_assembly(),
                    js_baseline_interpreter_enabled: gate.has_fast_scripts(),
                    js_baseline_jit_enabled: gate.has_fast_scripts(),
                    js_ion_enabled: gate.has_fast_scripts(),
                    js_native_regex_enabled: gate.has_fast_scripts(),
                    js_asmjs_enabled: gate.has_fast_scripts(),
                    ..prefs::get().clone()
                }),
                broken_image_icon_data: constellation.broken_image_icon_data.clone(),
            }),
        )?;
        // Hedgewren patch 8
        gate.note_process(process.pid());

        let crossbeam_receiver = lifeline_receiver.route_preserving_errors();
        constellation
            .process_manager
            .add(crossbeam_receiver, process, Some(id));

        Ok(Self {
            script_chan,
            id,
            background_hang_monitor_sender: Some(background_hand_monitor_sender),
            gate,
            group,
            _belongings: belongings,
            painter,
            canvas: OnceCell::new(),
            dressings: RefCell::default(),
            dont_send_or_sync: PhantomData,
        })
    }

    pub(crate) fn id(&self) -> ScriptEventLoopId {
        self.id
    }

    /// Hedgewren patch 3
    pub(crate) fn gate(&self) -> &Gate {
        &self.gate
    }

    /// Hedgewren patch 24
    pub(crate) fn group(&self) -> Rc<RefCell<BrowsingContextGroup>> {
        self.group.clone()
    }

    /// Hedgewren patch 8: every page process has a thread of its own for its `canvas`es. In Servo,
    /// all share one, which tells them apart by a number that is easy to guess. So a hacked page
    /// could read, change and delete those of other websites. The thread ends with the process.
    pub(crate) fn canvas(&self) -> &Canvas {
        self.canvas
            .get_or_init(|| CanvasPaintThread::start(self.painter.clone(), deaf_profiler()))
    }

    /// Hedgewren patch 12: gives this to the next page, in addition to `base`. Returns the name that
    /// the page has to ask for. Pages of one website mostly get the same, so it goes there only once.
    pub(crate) fn dress(&self, dressing: Dressing, base: UserContents) -> UserContentManagerId {
        let mut dressings = self.dressings.borrow_mut();
        if let Some((_, name)) = dressings.iter().find(|(other, _)| *other == dressing) {
            return *name;
        }
        let mut contents = base;
        if !dressing.style.is_empty() {
            let address = ServoUrl::parse("about:hedgewren").expect("a valid address");
            contents.stylesheets.push(UserStyleSheet::new(
                dressing.style.to_string(),
                address.into_url(),
            ));
        }
        if !dressing.script.is_empty() {
            contents.scripts.push(UserScript::new(dressing.script.to_string(), None));
        }
        let name = UserContentManagerId::next();
        // If the process is gone, starting the page there fails too.
        let _ = self.send(ScriptThreadMessage::SetUserContents(name, contents));
        dressings.push_back((dressing, name));
        if dressings.len() > DRESSINGS
            && let Some((_, oldest)) = dressings.pop_front()
        {
            let _ = self.send(ScriptThreadMessage::DestroyUserContentManager(oldest));
        }
        name
    }

    /// Send a message to the event loop.
    pub fn send(&self, msg: ScriptThreadMessage) -> Result<(), SendError> {
        self.script_chan.send(msg)
    }

    /// If this is [`EventLoop`] is in another process, send a message to its `BackgroundHangMonitor`,
    /// otherwise do nothing.
    pub(crate) fn send_message_to_background_hang_monitor(
        &self,
        message: &BackgroundHangMonitorControlMsg,
    ) {
        if let Some(background_hang_monitor_sender) = &self.background_hang_monitor_sender &&
            let Err(error) = background_hang_monitor_sender.send(message.clone())
        {
            error!("Could not send message ({message:?}) to BHM: {error}");
        }
    }
}

/// All of the information necessary to create a new script [`EventLoop`] in a new process.
#[derive(Deserialize, Serialize)]
#[cfg(feature = "multiprocess")]
pub struct NewScriptEventLoopProcessInfo {
    pub initial_script_state: InitialScriptState,
    pub constellation_to_bhm_receiver: GenericReceiver<BackgroundHangMonitorControlMsg>,
    pub bhm_to_constellation_sender: GenericSender<HangAlert>,
    pub lifeline_sender: GenericSender<()>,
    /// Hedgewren patch 16: tells the process to end the script that is running.
    pub stop: Mutex<Option<GenericReceiver<()>>>,
    /// Hedgewren patch 34: the way of its sound to the loudspeakers.
    pub sound: Mutex<Option<hedgewren_sound::Connection>>,
    pub opts: Opts,
    pub prefs: Box<Preferences>,
    /// The broken image icon data that is used to create an image to show in place of broken images.
    pub broken_image_icon_data: ResourceBytes,
}

impl NewScriptEventLoopProcessInfo {
    /// Hedgewren patch 34
    pub(crate) fn connect_sound(&self) {
        let sound = self.sound.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sound) = sound {
            hedgewren_sound::page::install(sound);
        }
    }

    /// Hedgewren patch 16: ends the script that is running whenever the browser says so. The thread of
    /// the pages is busy with it then, so another one listens. It does that only once.
    pub(crate) fn listen_for_stop(&self) {
        let stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(stop) = stop else {
            return;
        };
        let listen = move || {
            while stop.recv().is_ok() {
                mozjs::rust::stop_script();
            }
        };
        thread::Builder::new()
            .name("Stop".into())
            .spawn(listen)
            .expect("can start a thread");
    }
}
