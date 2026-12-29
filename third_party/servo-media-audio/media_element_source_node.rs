/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use malloc_size_of_derive::MallocSizeOf;
use player::audio::AudioRenderer;

use crate::audio_node::{AudioNodeEngine, AudioNodeType, BlockInfo, ChannelInfo};
use crate::block::{Block, Chunk, FRAMES_PER_BLOCK};

#[derive(Debug, Clone, MallocSizeOf)]
pub enum MediaElementSourceNodeMessage {
    GetAudioRenderer(Sender<Arc<Mutex<dyn AudioRenderer>>>),
}

/// Hedgewren patch 37: how many samples of each channel may wait. It is more than a player sends in
/// advance, and they only become this many while the website lets the context rest.
const MOST_WAITING: usize = 48_000;

#[derive(AudioNodeCommon)]
pub(crate) struct MediaElementSourceNode {
    channel_info: ChannelInfo,
    renderer: Arc<Mutex<dyn AudioRenderer>>,
    /// Hedgewren patch 37: only what nobody has heard yet.
    buffers: Arc<Mutex<Vec<Vec<f32>>>>,
}

impl MediaElementSourceNode {
    pub fn new(channel_info: ChannelInfo) -> Self {
        let buffers = Arc::new(Mutex::new(Vec::new()));
        let renderer = Arc::new(Mutex::new(MediaElementSourceNodeRenderer::new(
            buffers.clone(),
        )));
        Self {
            channel_info,
            renderer,
            buffers,
        }
    }

    pub fn handle_message(&mut self, message: MediaElementSourceNodeMessage, _: f32) {
        match message {
            MediaElementSourceNodeMessage::GetAudioRenderer(sender) => {
                let _ = sender.send(self.renderer.clone());
            },
        }
    }
}

impl AudioNodeEngine for MediaElementSourceNode {
    fn node_type(&self) -> AudioNodeType {
        AudioNodeType::MediaElementSourceNode
    }

    fn process(&mut self, mut inputs: Chunk, _info: &BlockInfo) -> Chunk {
        debug_assert!(inputs.is_empty());

        let mut buffers = self.buffers.lock().unwrap();
        let chans = buffers.len() as u8;

        // Hedgewren patch 37: the player may be about to send the other channels.
        let len = buffers.iter().map(Vec::len).min().unwrap_or(0);
        if len == 0 {
            inputs.blocks.push(Default::default());
            return inputs;
        }

        let samples_to_copy = len.min(FRAMES_PER_BLOCK.0 as usize);
        let mut block = Block::default();
        block.repeat(chans);
        block.explicit_repeat();
        for chan in 0..chans {
            // Hedgewren patch 37: they were kept for as long as the page was open.
            let heard = buffers[chan as usize].drain(..samples_to_copy);
            let data = &mut block.data_chan_mut(chan)[..samples_to_copy];
            data.copy_from_slice(heard.as_slice());
        }
        inputs.blocks.push(block);

        inputs
    }

    fn input_count(&self) -> u32 {
        0
    }

    make_message_handler!(MediaElementSourceNode: handle_message);
}

#[derive(MallocSizeOf)]
struct MediaElementSourceNodeRenderer {
    #[conditional_malloc_size_of]
    buffers: Arc<Mutex<Vec<Vec<f32>>>>,
    channels: HashMap<u32, usize>,
}

impl MediaElementSourceNodeRenderer {
    pub fn new(buffers: Arc<Mutex<Vec<Vec<f32>>>>) -> Self {
        Self {
            buffers,
            channels: HashMap::new(),
        }
    }
}

impl AudioRenderer for MediaElementSourceNodeRenderer {
    fn render(&mut self, sample: Box<dyn AsRef<[f32]>>, channel_pos: u32) {
        let mut buffers = self.buffers.lock().unwrap();
        let channel = *self.channels.entry(channel_pos).or_insert_with(|| {
            buffers.push(Vec::new());
            buffers.len() - 1
        });
        // Hedgewren patch 37: only before the first channel, when all of them have the same length.
        let len = buffers[channel].len();
        if channel == 0 && len > MOST_WAITING {
            for buffer in buffers.iter_mut() {
                let unheard = buffer.len().min(len - MOST_WAITING / 2);
                buffer.drain(..unheard);
            }
        }
        buffers[channel].extend_from_slice((*sample).as_ref());
    }
}
