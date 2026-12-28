//! What the browser and the process of the front desk tell each other.

use ipc_channel::ipc::{IpcReceiver, IpcSender};
use serde::{Deserialize, Serialize};

use crate::keys::Paired;

/// The number of a program that is paired. No other has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Program(pub u64);

/// The number of a connection from the internet.
pub type Visitor = u64;

/// The first thing that the process sends.
#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub to_desk: IpcSender<ToDesk>,
    pub from_desk: IpcReceiver<FromDesk>,
}

/// From the browser.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToDesk {
    /// The first message: the host of its address, and who is paired.
    Start { host: String, paired: Vec<Paired> },
    /// Someone connects.
    Comes(Visitor),
    /// They sent this. The process asks for more once it has read that.
    Bytes(Visitor, Vec<u8>),
    /// They are gone.
    Left(Visitor),
    /// The window shows this code, or none any more.
    Invite(Option<String>),
    /// The person said yes or no.
    Decided(bool),
    /// The person removes a program.
    Remove(Program),
    /// An answer of the browser to a program.
    Line(Program, String),
}

/// From the process. Whoever broke into it can send anything here, so the browser doesn't rely on it.
#[derive(Debug, Serialize, Deserialize)]
pub enum FromDesk {
    /// The process can take the next bytes of this connection.
    More(Visitor),
    Bytes(Visitor, Vec<u8>),
    /// Hang up, once they have everything.
    Close(Visitor),
    /// Someone typed the right code for this program. The person has to say yes.
    Asks(String),
    /// Whoever that was is gone.
    AsksNoMore,
    /// Too many wrong codes. The one in the window is worth nothing now.
    CodeIsOver,
    /// The programs that are paired now.
    Paired(Vec<Paired>),
    /// A program wants this from the browser. It is one line of the Model Context Protocol.
    Line(Program, String),
}
