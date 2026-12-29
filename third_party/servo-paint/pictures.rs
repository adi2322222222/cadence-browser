/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hedgewren patch 31: WebRender keeps the pixels of every picture for as long as its page is open.
//! Large pictures are kept here instead, where only the ones that were needed last stay. WebRender
//! asks for their pixels when it draws them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use hedgewren_gate::pictures::Pictures;
use paint_api::WebRenderExternalImageHandlers;
use servo_base::id::PipelineId;
use webrender_api::{
    ExternalImage, ExternalImageData, ExternalImageHandler, ExternalImageId, ExternalImageSource,
    ExternalImageType, IdNamespace, ImageData, ImageDescriptor, ImageFormat, ImageKey,
};
use webrender_api::units::TexelRect;

pub(crate) type SharedPictures = Rc<RefCell<Pictures<PipelineId>>>;

/// The names of all other external images are small numbers.
const OURS: u64 = 1 << 63;

pub(crate) fn name(ImageKey(IdNamespace(painter), number): ImageKey) -> u64 {
    OURS | u64::from(painter) << 32 | u64::from(number)
}

pub(crate) fn key(name: u64) -> ImageKey {
    ImageKey(IdNamespace(painter(name)), name as u32)
}

pub(crate) fn painter(name: u64) -> u32 {
    ((name & !OURS) >> 32) as u32
}

pub(crate) fn data(key: ImageKey) -> ImageData {
    ImageData::External(ExternalImageData {
        id: ExternalImageId(name(key)),
        channel_index: 0,
        image_type: ExternalImageType::Buffer,
        normalized_uvs: false,
    })
}

/// Returns the size of the picture if it is one that its page can send again. Such a page says how
/// long a row is, which it otherwise doesn't.
pub(crate) fn size(descriptor: &ImageDescriptor) -> Option<(usize, usize)> {
    let is_fitting = descriptor.offset == 0 &&
        descriptor.stride == Some(descriptor.size.width.checked_mul(4)?) &&
        matches!(descriptor.format, ImageFormat::BGRA8 | ImageFormat::RGBA8);
    is_fitting.then_some((
        descriptor.size.width.try_into().ok()?,
        descriptor.size.height.try_into().ok()?,
    ))
}

/// Gives WebRender the pixels of our pictures, and leaves all other external images to Servo.
pub(crate) struct Handler {
    pub(crate) pictures: SharedPictures,
    pub(crate) others: WebRenderExternalImageHandlers,
    /// What WebRender reads at the moment.
    pub(crate) read: Arc<Vec<u8>>,
}

impl ExternalImageHandler for Handler {
    fn lock(&mut self, id: ExternalImageId, channel: u8, is_composited: bool) -> ExternalImage<'_> {
        if id.0 & OURS == 0 {
            return self.others.lock(id, channel, is_composited);
        }
        let source = match self.pictures.borrow_mut().draw(id.0, Instant::now()) {
            Some(pixels) => {
                self.read = pixels;
                ExternalImageSource::RawData(&self.read)
            },
            None => ExternalImageSource::Invalid,
        };
        ExternalImage {
            uv: TexelRect::invalid(),
            source,
        }
    }

    fn unlock(&mut self, id: ExternalImageId, channel: u8) {
        if id.0 & OURS == 0 {
            return self.others.unlock(id, channel);
        }
        self.read = Arc::default();
    }
}
