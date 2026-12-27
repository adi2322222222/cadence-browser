//! Understands what AI agents ask of Hedgewren, and words the answers.
//!
//! Agents speak the [Model Context Protocol](https://modelcontextprotocol.io). This crate knows
//! the protocol, the list of tools and how a page looks as text. It knows nothing about the engine,
//! so it builds and tests in seconds.

mod protocol;
mod text;
mod tools;

pub use protocol::{Answer, Call, Incoming, answer, program, progress, read, token};
pub use text::{Outline, page_block};
pub use tools::{
    Action, Addresses, CollectRows, Count, Direction, Format, Kind, Move, Order, ReadPages,
    Reference, Scroll, Step, TabId, Tool, Which,
};
