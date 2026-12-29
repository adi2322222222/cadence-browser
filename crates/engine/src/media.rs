//! Plays videos and sound for Servo. All of this runs in the page process.
//!
//! `hedgewren-media` knows files and codecs, and `hedgewren-sound` the way to the loudspeakers. This joins
//! them with Servo, which loads the files and shows the pictures.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_media::{
    self as media, Answer, Frame, Kind, Micros, Network, News, RATE, Resampler, SECOND, Slip,
    Stage, Store, THREAD, seconds,
};
use hedgewren_sound::page::Line;
use log::warn;
use servo_base::generic_channel::{self, GenericCallback, GenericReceiver};
use servo_malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use servo_media::audio::block::Chunk;
use servo_media::audio::context::{AudioContext, AudioContextOptions};
use servo_media::audio::decoder::{
    AudioDecoder, AudioDecoderCallbacks, AudioDecoderError, AudioDecoderOptions,
};
use servo_media::audio::render_thread::{AudioRenderThreadMsg, SinkEosCallback};
use servo_media::audio::sink::{AudioSink, AudioSinkError};
use servo_media::audio::{AudioBackend, AudioStreamReader};
use servo_media::player::audio::AudioRenderer;
use servo_media::player::context::PlayerGLContext;
use servo_media::player::metadata::Metadata;
use servo_media::player::video::{Buffer, VideoFrame, VideoFrameData, VideoFrameRenderer};
use servo_media::player::{
    PlaybackState, Player, PlayerError, PlayerEvent, SeekLock, SeekLockMsg, StreamType,
};
use servo_media::streams::capture::MediaTrackConstraintSet;
use servo_media::streams::device_monitor::MediaDeviceMonitor;
use servo_media::streams::registry::MediaStreamId;
use servo_media::streams::{MediaOutput, MediaSocket, MediaStreamType};
use servo_media::webrtc::{WebRtcController, WebRtcSignaller};
use servo_media::{
    Backend, ClientContextId, MediaInstance, MediaInstanceError, ServoMedia, SupportsMediaType,
};
use servo_media_dummy::{DummyBackend, DummyPlayer};

/// How much sound of a website that makes its own waits for the loudspeakers. More makes games slow to
/// answer, and less makes it stutter.
const SOUND_AHEAD: u64 = 45 * RATE as u64 / 1000;
const TICK: Duration = Duration::from_millis(5);

/// Has to run before Servo starts, or it takes a player that plays nothing.
pub(crate) fn install() {
    ServoMedia::init_with_backend(|| Box::new(Films::default()));
    drop(ServoMedia::get());
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn next_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Servo's name for a page, in two numbers.
type Page = (u32, u32);

/// Servo keeps the two numbers to itself.
fn page(id: &ClientContextId) -> Page {
    let text = format!("{id:?}");
    let mut numbers =
        text.split(|letter: char| !letter.is_ascii_digit()).filter_map(|part| part.parse().ok());
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

/// Something that plays.
type Instance = Weak<Mutex<dyn MediaInstance>>;

/// Everything in a page that plays.
#[derive(Default)]
struct Films {
    instances: Mutex<HashMap<ClientContextId, Vec<Instance>>>,
}

impl Films {
    fn add(&self, id: &ClientContextId, instance: Instance) {
        let mut instances = lock(&self.instances);
        instances.retain(|_, all| {
            all.retain(|instance| instance.strong_count() > 0);
            !all.is_empty()
        });
        instances.entry(*id).or_default().push(instance);
    }

    fn each(
        &self,
        id: &ClientContextId,
        work: impl Fn(&dyn MediaInstance) -> Result<(), MediaInstanceError>,
    ) {
        let instances: Vec<_> = {
            let instances = lock(&self.instances);
            instances.get(id).into_iter().flatten().filter_map(Weak::upgrade).collect()
        };
        for instance in instances {
            // It fails only if the instance has just ended.
            let _ = work(&*lock(&instance));
        }
    }
}

impl Backend for Films {
    fn create_player(
        &self,
        id: &ClientContextId,
        stream_type: StreamType,
        events: GenericCallback<PlayerEvent>,
        pictures: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        sound: Option<Arc<Mutex<dyn AudioRenderer>>>,
        _: Box<dyn PlayerGLContext>,
    ) -> Arc<Mutex<dyn Player>> {
        if matches!(stream_type, StreamType::Stream) {
            // From a camera or from another computer. We have neither.
            return Arc::new(Mutex::new(DummyPlayer));
        }
        let slip = Slip::take();
        let store = slip.source.is_none().then(|| Loader::start(events.clone()));
        let is_playing = Arc::default();
        let page = page(id);
        let screen = Screen {
            events,
            pictures,
            sound,
            page,
            is_playing: Arc::clone(&is_playing),
            store: store.clone(),
        };
        let player = media::Player::new(Box::new(screen), store.clone(), slip);
        let film = Film { id: next_id(), player, store, is_playing, wishes: Mutex::default() };
        let film = Arc::new(Mutex::new(film));
        let instance: Weak<Mutex<Film>> = Arc::downgrade(&film);
        self.add(id, instance);
        film
    }

    fn create_audiostream(&self) -> MediaStreamId {
        DummyBackend.create_audiostream()
    }

    fn create_videostream(&self) -> MediaStreamId {
        DummyBackend.create_videostream()
    }

    fn create_stream_output(&self) -> Box<dyn MediaOutput> {
        DummyBackend.create_stream_output()
    }

    fn create_stream_and_socket(
        &self,
        kind: MediaStreamType,
    ) -> (Box<dyn MediaSocket>, MediaStreamId) {
        DummyBackend.create_stream_and_socket(kind)
    }

    fn create_audioinput_stream(&self, wanted: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_audioinput_stream(wanted)
    }

    fn create_videoinput_stream(&self, wanted: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_videoinput_stream(wanted)
    }

    fn create_audio_context(
        &self,
        id: &ClientContextId,
        options: AudioContextOptions,
    ) -> Result<Arc<Mutex<AudioContext>>, AudioSinkError> {
        // Nobody listens to what it says at its end, and then it doesn't wait.
        let nobody = Arc::new(Mutex::new(channel().0));
        let context = {
            // Servo doesn't tell the sound for which page it is.
            let mut making = lock(&MAKING);
            *making = page(id);
            *lock(&PAGE) = *making;
            AudioContext::new::<Self>(next_id(), id, nobody, options)?
        };
        let context = Arc::new(Mutex::new(context));
        let instance: Weak<Mutex<AudioContext>> = Arc::downgrade(&context);
        self.add(id, instance);
        Ok(context)
    }

    fn create_webrtc(&self, signaller: Box<dyn WebRtcSignaller>) -> WebRtcController {
        DummyBackend.create_webrtc(signaller)
    }

    fn can_play_type(&self, name: &str) -> SupportsMediaType {
        match media::can_play(name) {
            Answer::No => SupportsMediaType::No,
            Answer::Maybe => SupportsMediaType::Maybe,
            Answer::Probably => SupportsMediaType::Probably,
        }
    }

    fn mute(&self, id: &ClientContextId, mute: bool) {
        self.each(id, |instance| instance.mute(mute));
    }

    fn suspend(&self, id: &ClientContextId) {
        self.each(id, |instance| instance.suspend());
    }

    fn resume(&self, id: &ClientContextId) {
        self.each(id, |instance| instance.resume());
    }

    fn get_device_monitor(&self) -> Box<dyn MediaDeviceMonitor> {
        DummyBackend.get_device_monitor()
    }
}

// Loading.

/// Asks Servo for the bytes of a file.
struct Loader {
    events: GenericCallback<PlayerEvent>,
    /// What it loads. The store owns this, so it comes later.
    store: Arc<OnceLock<Weak<Store>>>,
}

impl Loader {
    fn start(events: GenericCallback<PlayerEvent>) -> Arc<Store> {
        let place = Arc::new(OnceLock::new());
        let store = Store::new(Box::new(Self { events, store: Arc::clone(&place) }));
        let _ = place.set(Arc::downgrade(&store));
        store
    }

    fn send(&self, event: PlayerEvent) {
        // It fails only if the page is gone.
        let _ = self.events.send(event);
    }
}

/// Lets a store hear when Servo has arrived at another place in the file.
fn wait_for_jump(store: Weak<Store>, at: u64, arrived: GenericReceiver<SeekLockMsg>) {
    let wait = move || {
        let (worked, answer) = match arrived.recv() {
            Ok((worked, answer)) => (worked, Some(answer)),
            Err(_) => (false, None),
        };
        if let Some(store) = store.upgrade() {
            store.jumped(at, worked);
        }
        if let Some(answer) = answer {
            let _ = answer.send(());
        }
    };
    if let Err(error) = thread::Builder::new().name(format!("{THREAD} jump")).spawn(wait) {
        warn!("A film can't jump, because no thread can start: {error}");
    }
}

impl Network for Loader {
    fn more(&self) {
        self.send(PlayerEvent::NeedData);
    }

    fn enough(&self) {
        self.send(PlayerEvent::EnoughData);
    }

    fn from(&self, at: u64) {
        let Some(store) = self.store.get() else { return };
        let Some((lock_channel, arrived)) = generic_channel::channel() else { return };
        wait_for_jump(store.clone(), at, arrived);
        self.send(PlayerEvent::SeekData(at, SeekLock { lock_channel }));
    }
}

// Showing.

/// A picture in the form that Servo takes.
struct Points(Arc<Vec<u8>>);

impl Buffer for Points {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Raw(self.0.clone()))
    }
}

impl MallocSizeOf for Points {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        self.0.capacity()
    }
}

/// Where the pictures, the sound and the news of a player go.
struct Screen {
    events: GenericCallback<PlayerEvent>,
    pictures: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    sound: Option<Arc<Mutex<dyn AudioRenderer>>>,
    page: Page,
    store: Option<Arc<Store>>,
    is_playing: Arc<AtomicBool>,
}

fn duration(time: Micros) -> Duration {
    Duration::from_micros(time.max(0).unsigned_abs())
}

/// Whether it plays, as Servo wants to hear it.
fn state(is_playing: &AtomicBool) -> PlayerEvent {
    let is_playing = is_playing.load(Ordering::Relaxed);
    PlayerEvent::StateChanged(if is_playing {
        PlaybackState::Playing
    } else {
        PlaybackState::Paused
    })
}

impl Stage for Screen {
    fn show(&self, points: Vec<u8>, width: u32, height: u32) {
        let (Some(pictures), Ok(width), Ok(height)) =
            (&self.pictures, width.try_into(), height.try_into())
        else {
            return;
        };
        if let Some(frame) = VideoFrame::new(width, height, Arc::new(Points(Arc::new(points)))) {
            lock(pictures).render(frame);
            let _ = self.events.send(PlayerEvent::VideoFrameUpdated);
        }
    }

    fn tell(&self, news: News) {
        let event = match news {
            News::Head(head) => {
                let picture = head.first(Kind::Picture);
                let names = |kind| {
                    head.first(kind)
                        .map(|track| track.codec.name().to_owned())
                        .into_iter()
                        .collect()
                };
                let (width, height) =
                    picture.map_or((0, 0), |track| match track.quarter_turns % 2 {
                        0 => (track.width, track.height),
                        _ => (track.height, track.width),
                    });
                let is_seekable = self.store.as_ref().is_none_or(|store| store.is_seekable());
                PlayerEvent::MetadataUpdated(Metadata {
                    duration: head.length.map(duration),
                    width,
                    height,
                    format: String::new(),
                    is_seekable,
                    video_tracks: names(Kind::Picture),
                    audio_tracks: names(Kind::Sound),
                    is_live: head.length.is_none() && !is_seekable,
                    title: None,
                })
            }
            News::Length(length) => PlayerEvent::DurationChanged(length.map(duration)),
            News::At(at) => PlayerEvent::PositionChanged(seconds(at)),
            News::Jumped(to) => PlayerEvent::SeekDone(seconds(to)),
            News::Ready => state(&self.is_playing),
            News::Stalled => PlayerEvent::StateChanged(PlaybackState::Buffering),
            News::Ended => PlayerEvent::EndOfStream,
            News::Broken(why) => PlayerEvent::Error(why.to_string()),
        };
        // It fails only if the page is gone.
        let _ = self.events.send(event);
    }

    fn line(&self) -> Box<dyn media::Line> {
        match &self.sound {
            Some(sound) => {
                Box::new(ToWebsite { sound: sound.clone(), since: None, before: 0, sent: 0 })
            }
            None => Box::new(ToLoudspeakers(Line::new(self.page))),
        }
    }
}

struct ToLoudspeakers(Line);

impl media::Line for ToLoudspeakers {
    fn write(&mut self, frames: &[Frame]) {
        self.0.write(frames);
    }

    fn play(&mut self, play: bool) {
        self.0.play(play);
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn heard(&mut self) -> u64 {
        self.0.heard()
    }
}

/// The way of the sound if a website wants to change it before people hear it.
struct ToWebsite {
    sound: Arc<Mutex<dyn AudioRenderer>>,
    since: Option<Instant>,
    before: u64,
    sent: u64,
}

impl media::Line for ToWebsite {
    fn write(&mut self, frames: &[Frame]) {
        self.sent += frames.len() as u64;
        let mut sound = lock(&self.sound);
        for side in 0..2 {
            let samples: Vec<f32> = frames.iter().map(|frame| frame[side]).collect();
            sound.render(Box::new(samples), 1 << side);
        }
    }

    fn play(&mut self, play: bool) {
        self.before = self.heard();
        self.since = play.then(Instant::now);
    }

    fn clear(&mut self) {
        (self.before, self.sent) = (0, 0);
        self.since = self.since.map(|_| Instant::now());
    }

    fn heard(&mut self) -> u64 {
        let gone = self.since.map_or(0.0, |since| since.elapsed().as_secs_f64() * f64::from(RATE));
        (self.before + gone as u64).min(self.sent)
    }
}

/// What a page wants from a player.
struct Wishes {
    volume: f64,
    is_muted: bool,
    speed: f64,
    has_sound: bool,
    is_playing: bool,
    /// Someone went to another page in this tab, and may come back.
    is_away: bool,
}

impl Default for Wishes {
    fn default() -> Self {
        Self {
            volume: 1.0,
            is_muted: false,
            speed: 1.0,
            has_sound: true,
            is_playing: false,
            is_away: false,
        }
    }
}

/// One `<video>` or `<audio>` in a page.
struct Film {
    id: usize,
    player: media::Player,
    /// `None` if a website puts the film together.
    store: Option<Arc<Store>>,
    is_playing: Arc<AtomicBool>,
    wishes: Mutex<Wishes>,
}

impl Film {
    fn wish(&self, change: impl FnOnce(&mut Wishes)) {
        let mut wishes = lock(&self.wishes);
        change(&mut wishes);
        let is_silent = wishes.is_muted || !wishes.has_sound;
        self.player.set_loudness(if is_silent { 0.0 } else { wishes.volume });
        self.player.set_speed(wishes.speed);
        let play = wishes.is_playing && !wishes.is_away;
        if play != self.is_playing.swap(play, Ordering::Relaxed) {
            self.player.play(play);
        }
    }
}

impl MallocSizeOf for Film {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        let parts = self.store.as_ref().map(|store| store.parts()).unwrap_or_default();
        parts.iter().map(|part| usize::try_from(part.end - part.start).unwrap_or(0)).sum()
    }
}

impl MediaInstance for Film {
    fn get_id(&self) -> usize {
        self.id
    }

    fn mute(&self, mute: bool) -> Result<(), MediaInstanceError> {
        self.wish(|wishes| wishes.is_muted = mute);
        Ok(())
    }

    fn suspend(&self) -> Result<(), MediaInstanceError> {
        self.wish(|wishes| wishes.is_away = true);
        Ok(())
    }

    fn resume(&self) -> Result<(), MediaInstanceError> {
        self.wish(|wishes| wishes.is_away = false);
        Ok(())
    }
}

fn ranges(times: Vec<Range<Micros>>) -> Vec<Range<f64>> {
    times.into_iter().map(|range| seconds(range.start)..seconds(range.end)).collect()
}

impl Player for Film {
    fn play(&self) -> Result<(), PlayerError> {
        self.wish(|wishes| wishes.is_playing = true);
        Ok(())
    }

    fn pause(&self) -> Result<(), PlayerError> {
        self.wish(|wishes| wishes.is_playing = false);
        Ok(())
    }

    fn paused(&self) -> bool {
        !lock(&self.wishes).is_playing
    }

    fn can_resume(&self) -> bool {
        true
    }

    fn stop(&self) -> Result<(), PlayerError> {
        self.player.close();
        Ok(())
    }

    fn seek(&self, time: f64) -> Result<(), PlayerError> {
        self.player.jump((time * SECOND as f64) as Micros);
        Ok(())
    }

    fn seekable(&self) -> Vec<Range<f64>> {
        match self.player.length() {
            Some(length) if self.player.can_jump() => vec![0.0..seconds(length)],
            _ => ranges(self.player.buffered()),
        }
    }

    fn set_mute(&self, mute: bool) -> Result<(), PlayerError> {
        self.wish(|wishes| wishes.is_muted = mute);
        Ok(())
    }

    fn muted(&self) -> bool {
        lock(&self.wishes).is_muted
    }

    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        self.wish(|wishes| wishes.volume = volume);
        Ok(())
    }

    fn volume(&self) -> f64 {
        lock(&self.wishes).volume
    }

    fn set_input_size(&self, size: u64) -> Result<(), PlayerError> {
        if let Some(store) = &self.store {
            store.set_size(size);
        }
        Ok(())
    }

    fn set_seekable(&self, is_seekable: bool) -> Result<(), PlayerError> {
        if let Some(store) = &self.store {
            store.starts(is_seekable);
        }
        Ok(())
    }

    fn set_download_buffering_enabled(&self, _: bool) -> Result<(), PlayerError> {
        Ok(())
    }

    fn set_playback_rate(&self, speed: f64) -> Result<(), PlayerError> {
        self.wish(|wishes| wishes.speed = speed);
        Ok(())
    }

    fn playback_rate(&self) -> f64 {
        lock(&self.wishes).speed
    }

    fn push_data(&self, data: Vec<u8>) -> Result<(), PlayerError> {
        if let Some(store) = &self.store {
            store.put(&data);
        }
        Ok(())
    }

    fn end_of_stream(&self) -> Result<(), PlayerError> {
        if let Some(store) = &self.store {
            store.end();
        }
        Ok(())
    }

    fn buffered(&self) -> Vec<Range<f64>> {
        ranges(self.player.buffered())
    }

    fn set_stream(&self, _: &MediaStreamId, _: bool) -> Result<(), PlayerError> {
        Err(PlayerError::SetStreamFailed)
    }

    fn render_use_gl(&self) -> bool {
        false
    }

    fn set_audio_track(&self, _: i32, enabled: bool) -> Result<(), PlayerError> {
        // Servo hears of one track of each kind, because we play only one.
        self.wish(|wishes| wishes.has_sound = enabled);
        Ok(())
    }

    fn set_video_track(&self, _: i32, _: bool) -> Result<(), PlayerError> {
        Ok(())
    }
}

// Sound that websites make themselves.

/// Only one `AudioContext` starts at a time.
static MAKING: Mutex<Page> = Mutex::new((0, 0));
/// The page for which it starts.
static PAGE: Mutex<Page> = Mutex::new((0, 0));

impl AudioBackend for Films {
    type Sink = Sink;

    fn make_decoder() -> Box<dyn AudioDecoder> {
        Box::new(Decoder)
    }

    fn make_sink() -> Result<Sink, AudioSinkError> {
        Ok(Sink { page: *lock(&PAGE), inner: Arc::default() })
    }

    fn make_streamreader(
        id: MediaStreamId,
        rate: f32,
    ) -> Result<Box<dyn AudioStreamReader + Send>, AudioSinkError> {
        DummyBackend::make_streamreader(id, rate)
    }
}

struct Decoder;

impl AudioDecoder for Decoder {
    fn decode(
        &self,
        data: Vec<u8>,
        answer: AudioDecoderCallbacks,
        options: Option<AudioDecoderOptions>,
    ) {
        let rate = options.unwrap_or_default().sample_rate;
        // The same as with films: a broken file is no crash.
        let name = format!("{THREAD} decoder");
        let work = move || media::unpack_all(&data);
        let unpacked = thread::Builder::new().name(name).spawn(work).map(thread::JoinHandle::join);
        let Ok(Ok(Ok(unpacked))) = unpacked else {
            answer.error(AudioDecoderError::InvalidMediaFormat);
            return;
        };
        let frames = resample(unpacked.frames, RATE, rate as u32);
        let sides = if unpacked.is_mono { 1 } else { 2 };
        answer.ready(sides);
        for side in 0..sides {
            let samples: Vec<f32> = frames.iter().map(|frame| frame[side as usize]).collect();
            answer.progress(Box::new(samples), 1 << side);
        }
        answer.eos();
    }
}

fn resample(frames: Vec<Frame>, from: u32, to: u32) -> Vec<Frame> {
    if from == to {
        return frames;
    }
    let mut out = Vec::new();
    let mut resampler = Resampler::between(from, to);
    resampler.push(&frames, &mut out);
    out
}

/// The way of the sound of one `AudioContext` to the loudspeakers.
struct Sink {
    page: Page,
    inner: Arc<Mutex<SinkInner>>,
}

#[derive(Default)]
struct SinkInner {
    line: Option<Line>,
    resampler: Option<Resampler>,
    /// Less than a message, because Servo hands over only 128 frames at a time.
    waiting: Vec<Frame>,
    sent: u64,
    is_playing: bool,
    servo: Option<Sender<AudioRenderThreadMsg>>,
    is_ticking: bool,
}

impl SinkInner {
    fn is_full(&mut self) -> bool {
        let heard = self.line.as_mut().map_or(0, Line::heard);
        self.sent.saturating_sub(heard) >= SOUND_AHEAD
    }
}

/// Wakes Servo up whenever the loudspeakers need more.
fn tick(inner: &Weak<Mutex<SinkInner>>) {
    while let Some(inner) = inner.upgrade() {
        let mut inner = lock(&inner);
        if !inner.is_playing {
            inner.is_ticking = false;
            return;
        }
        if !inner.is_full()
            && inner
                .servo
                .as_ref()
                .is_none_or(|servo| servo.send(AudioRenderThreadMsg::SinkNeedData).is_err())
        {
            return;
        }
        drop(inner);
        thread::sleep(TICK);
    }
}

impl AudioSink for Sink {
    fn init(&self, rate: f32, servo: Sender<AudioRenderThreadMsg>) -> Result<(), AudioSinkError> {
        let mut inner = lock(&self.inner);
        inner.line = Some(Line::new(self.page));
        inner.resampler = (rate as u32 != RATE).then(|| Resampler::new(rate as u32));
        inner.servo = Some(servo);
        Ok(())
    }

    fn init_stream(&self, _: u8, _: f32, _: Box<dyn MediaSocket>) -> Result<(), AudioSinkError> {
        // It goes to other computers, and that doesn't exist yet.
        Ok(())
    }

    fn play(&self) -> Result<(), AudioSinkError> {
        let mut inner = lock(&self.inner);
        inner.is_playing = true;
        if let Some(line) = &mut inner.line {
            line.play(true);
        }
        if inner.servo.is_some() && !inner.is_ticking {
            let weak = Arc::downgrade(&self.inner);
            let thread =
                thread::Builder::new().name(format!("{THREAD} tick")).spawn(move || tick(&weak));
            inner.is_ticking = thread.map_err(|_| AudioSinkError::StateChangeFailed).is_ok();
        }
        Ok(())
    }

    fn stop(&self) -> Result<(), AudioSinkError> {
        let mut inner = lock(&self.inner);
        inner.is_playing = false;
        if let Some(line) = &mut inner.line {
            line.play(false);
        }
        Ok(())
    }

    fn has_enough_data(&self) -> bool {
        lock(&self.inner).is_full()
    }

    fn push_data(&self, mut chunk: Chunk) -> Result<(), AudioSinkError> {
        let mut inner = lock(&self.inner);
        let inner = &mut *inner;
        let Some(block) = chunk.blocks.first_mut() else { return Ok(()) };
        block.explicit_silence();
        let sides = block.chan_count();
        let (left, right) = (block.data_chan(0), block.data_chan(if sides > 1 { 1 } else { 0 }));
        let frames: Vec<Frame> =
            left.iter().zip(right).map(|(left, right)| [*left, *right]).collect();
        match &mut inner.resampler {
            Some(resampler) => resampler.push(&frames, &mut inner.waiting),
            None => inner.waiting.extend(frames),
        }
        if inner.waiting.len() >= 256
            && let Some(line) = &mut inner.line
        {
            line.write(&inner.waiting);
            inner.sent += inner.waiting.len() as u64;
            inner.waiting.clear();
        }
        Ok(())
    }

    fn set_eos_callback(&self, _: SinkEosCallback) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_for_which_page_it_plays() {
        assert_eq!(page(&ClientContextId::build(7, 123)), (7, 123));
    }
}
