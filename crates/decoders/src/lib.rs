//! The decoders for H.264 and AAC that come with Windows.
//!
//! Who gives a decoder for these two to others can need a licence for patents, and Microsoft has one for
//! its own. So we use those, although they are not written in Rust. They run in the locked process of the
//! page like all our other decoders, and get no more than the packed bytes.
//!
//! Some versions of Windows come without them, for example Windows N. So nothing here is linked to the
//! program, or it wouldn't start there. The libraries are opened when a page first asks for a film.
#![cfg(windows)]

mod aac;
mod h264;
mod machine;

pub use aac::{Aac, Block, has_aac};
pub use h264::{Frame, H264, has_h264};
pub use windows::core::Error;
