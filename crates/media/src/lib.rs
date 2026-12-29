//! Plays videos and sound. Everything here runs in the process of the page, without files and without
//! network, because a broken file is what attackers like best.

mod buffer;
mod bytes;
mod clock;
mod feed;
#[cfg(test)]
mod films;
#[cfg(fuzzing)]
pub mod fuzz;
mod lent;
mod mp4;
mod mse;
mod names;
mod picture;
mod player;
mod resample;
#[cfg(test)]
mod shows;
mod slip;
mod sound;
mod store;
mod stretch;
mod track;
mod video;
mod webm;

pub use feed::{Unpacked, unpack_all};
pub use mse::{Buffer, Container, Refused, Source};
pub use names::{Answer, can_play, can_play_in_pieces};
pub use player::{Line, News, Player, Stage, THREAD};
pub use resample::{Frame, RATE, Resampler};
pub use slip::{Counts, Slip};
pub use store::{Network, Store};
pub use track::{
    Broken, Codec, Colour, Head, Kind, Matrix, Micros, Packet, SECOND, Track, seconds,
};
