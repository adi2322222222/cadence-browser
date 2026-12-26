//! Understands what AI agents ask of Hedgewren, and words the answers.
//!
//! Agents speak the [Model Context Protocol](https://modelcontextprotocol.io). This crate knows
//! the protocol, the list of tools and how a page looks as text. It knows nothing about the engine,
//! so it builds and tests in seconds.

mod protocol;
mod text;
mod tools;

pub use protocol::{Answer, Call, Incoming, Picture, answer, program, progress, read, token};
pub use text::{Outline, page_block, visible};
pub use tools::{
    Action, Addresses, Click, Code, CollectRows, Count, Direction, Extent, Format, Kind, MOST_FILM,
    Move, Order, PageLog, Part, ReadPages, RecordPage, Reference, RunScript, Scroll, Step, Steps,
    TabId, TakeScreenshot, Tool, Which,
};
