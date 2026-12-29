/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Tells a page beforehand how well a film would play. Hedgewren patch 36.

use dom_struct::dom_struct;
use hedgewren_media as media;
use js::context::JSContext;
use js::realm::CurrentRealm;
use script_bindings::reflector::{Reflector, reflect_dom_object};

use crate::dom::bindings::codegen::Bindings::MediaCapabilitiesBinding::{
    AudioConfiguration, MediaCapabilitiesDecodingInfo, MediaCapabilitiesInfo,
    MediaCapabilitiesMethods, MediaConfiguration, MediaDecodingConfiguration, MediaDecodingType,
    MediaEncodingConfiguration, TransferFunction, VideoConfiguration,
};
use crate::dom::bindings::error::Error;
use crate::dom::bindings::root::DomRoot;
use crate::dom::globalscope::GlobalScope;
use crate::dom::promise::{Promise, RootedPromise};

/// The processor unpacks films, so this is what most computers still manage: 1920x1088, 60 times a second.
const SMOOTH: f64 = 1920.0 * 1088.0 * 60.0;
/// What hardly uses the battery: 1280x720, 30 times a second.
const EASY: f64 = 1280.0 * 720.0 * 30.0;

#[dom_struct]
pub(crate) struct MediaCapabilities {
    reflector_: Reflector,
}

impl MediaCapabilities {
    pub(crate) fn new(cx: &mut JSContext, global: &GlobalScope) -> DomRoot<MediaCapabilities> {
        let capabilities = MediaCapabilities {
            reflector_: Reflector::new(),
        };
        reflect_dom_object(cx, Box::new(capabilities), global)
    }
}

/// <https://w3c.github.io/media-capabilities/#valid-mediaconfiguration>
fn check(configuration: &MediaConfiguration) -> Result<(), Error> {
    let wrong = |what: &std::ffi::CStr| Err(Error::Type(what.to_owned()));
    if configuration.audio.is_none() && configuration.video.is_none() {
        return wrong(c"It needs a video or an audio");
    }
    let is_of = |name: &str, kind: &str| {
        let name = name.trim_start().to_ascii_lowercase();
        name.starts_with(kind) || name.starts_with("application/")
    };
    if let Some(ref video) = configuration.video {
        if !is_of(&video.contentType.str(), "video/") {
            return wrong(c"The contentType of the video isn't one of a video");
        }
        if *video.framerate <= 0.0 {
            return wrong(c"The framerate has to be more than 0");
        }
    }
    if let Some(ref audio) = configuration.audio &&
        !is_of(&audio.contentType.str(), "audio/")
    {
        return wrong(c"The contentType of the audio isn't one of a sound");
    }
    Ok(())
}

fn can_play(kind: MediaDecodingType, name: &str) -> bool {
    match kind {
        MediaDecodingType::File => media::can_play(name) == media::Answer::Probably,
        MediaDecodingType::Media_source => {
            media::can_play(name) == media::Answer::Probably &&
                media::can_play_in_pieces(name).is_some()
        },
        MediaDecodingType::Webrtc => false,
    }
}

fn can_play_video(kind: MediaDecodingType, video: &VideoConfiguration) -> bool {
    // Films with more brightness than a screen usually has would look grey.
    let is_plain = video.hdrMetadataType.is_none() &&
        !matches!(
            video.transferFunction,
            Some(TransferFunction::Pq | TransferFunction::Hlg)
        );
    is_plain && can_play(kind, &video.contentType.str())
}

fn can_play_audio(kind: MediaDecodingType, audio: &AudioConfiguration) -> bool {
    audio.spatialRendering != Some(true) && can_play(kind, &audio.contentType.str())
}

impl MediaCapabilitiesMethods<crate::DomTypeHolder> for MediaCapabilities {
    /// <https://w3c.github.io/media-capabilities/#dom-mediacapabilities-decodinginfo>
    fn DecodingInfo(
        &self,
        cx: &mut CurrentRealm,
        configuration: &MediaDecodingConfiguration,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(cx);
        if let Err(error) = check(&configuration.parent) {
            promise.reject_error(cx, error);
            return promise;
        }

        let video = configuration.parent.video.as_ref();
        let audio = configuration.parent.audio.as_ref();
        let supported = configuration.keySystemConfiguration.is_none() &&
            video.is_none_or(|video| can_play_video(configuration.type_, video)) &&
            audio.is_none_or(|audio| can_play_audio(configuration.type_, audio));
        let work = video.map_or(0.0, |video| {
            f64::from(video.width) * f64::from(video.height) * *video.framerate
        });

        let info = MediaCapabilitiesDecodingInfo {
            parent: MediaCapabilitiesInfo {
                supported,
                smooth: supported && work <= SMOOTH,
                powerEfficient: supported && work <= EASY,
            },
            keySystemAccess: Default::default(),
        };
        promise.resolve_native(cx, &info);
        promise
    }

    /// <https://w3c.github.io/media-capabilities/#dom-mediacapabilities-encodinginfo>
    fn EncodingInfo(
        &self,
        cx: &mut CurrentRealm,
        configuration: &MediaEncodingConfiguration,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(cx);
        match check(&configuration.parent) {
            Err(error) => promise.reject_error(cx, error),
            // Hedgewren doesn't record anything.
            Ok(()) => promise.resolve_native(
                cx,
                &MediaCapabilitiesInfo {
                    supported: false,
                    smooth: false,
                    powerEfficient: false,
                },
            ),
        }
        promise
    }
}
