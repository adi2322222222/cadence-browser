//! The loudspeakers of the computer.

#[cfg(windows)]
pub(crate) use windows::{Device, open};

#[cfg(not(windows))]
pub(crate) use nobody::{Device, open};

#[cfg(windows)]
mod windows {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{BufferSize, ErrorKind, OutputCallbackInfo, Stream, StreamConfig};
    use log::warn;

    use crate::mixer::Mixer;
    use crate::{MOST_AT_ONCE, RATE};

    pub(crate) struct Device {
        _stream: Stream,
        is_broken: Arc<AtomicBool>,
    }

    impl Device {
        pub(crate) fn is_broken(&self) -> bool {
            self.is_broken.load(Ordering::Relaxed)
        }
    }

    /// Opens the loudspeakers that the person chose in Windows. Windows itself turns our sound into
    /// what they need.
    pub(crate) fn open(mixer: &Arc<Mixer>) -> Option<Device> {
        let device = cpal::default_host().default_output_device()?;
        let config =
            StreamConfig { channels: 2, sample_rate: RATE, buffer_size: BufferSize::Default };
        let is_broken = Arc::new(AtomicBool::new(false));
        let mixer = mixer.clone();
        let mut frames = vec![[0.0; 2]; MOST_AT_ONCE];
        let fill = move |out: &mut [f32], info: &OutputCallbackInfo| {
            let time = info.timestamp();
            let delay = time.playback.checked_duration_since(time.callback).unwrap_or_default();
            // Usually this runs once.
            for out in out.chunks_mut(2 * MOST_AT_ONCE) {
                let frames = &mut frames[..out.len() / 2];
                mixer.fill(frames, delay);
                for (out, frame) in out.chunks_exact_mut(2).zip(frames) {
                    out.copy_from_slice(frame);
                }
            }
        };
        let broke = is_broken.clone();
        let on_error = move |error: cpal::Error| {
            // Too late once is no reason to start again.
            if !matches!(
                error.kind(),
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged
            ) {
                broke.store(true, Ordering::Relaxed);
            }
        };
        let stream = device.build_output_stream(config, fill, on_error, None);
        let stream = stream.and_then(|stream| stream.play().map(|()| stream));
        match stream {
            Ok(stream) => Some(Device { _stream: stream, is_broken }),
            Err(error) => {
                warn!("The loudspeakers don't open: {error}");
                None
            }
        }
    }
}

/// We only release Hedgewren for Windows. Elsewhere, sound takes its time, but nobody hears it.
#[cfg(not(windows))]
mod nobody {
    use std::sync::Arc;

    use crate::mixer::Mixer;

    pub(crate) struct Device;

    impl Device {
        #[expect(clippy::unused_self)]
        pub(crate) fn is_broken(&self) -> bool {
            false
        }
    }

    pub(crate) fn open(_: &Arc<Mixer>) -> Option<Device> {
        None
    }
}
