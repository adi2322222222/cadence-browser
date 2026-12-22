//! Checks our fix in `third_party/ipc-channel`, which the browser and its page processes use to
//! talk to each other.

use ipc_channel::ipc::{self, IpcReceiverSet};

/// On Windows this used to end the whole browser with an error whenever it closed at a moment
/// when a message had arrived that nobody had read yet.
#[test]
fn a_set_of_receivers_can_close_while_a_message_waits() {
    for _ in 0..200 {
        let mut set = IpcReceiverSet::new().unwrap();
        let mut senders = Vec::new();
        for _ in 0..4 {
            let (sender, receiver) = ipc::channel::<u32>().unwrap();
            set.add(receiver).unwrap();
            senders.push(sender);
        }
        senders[0].send(7).unwrap();
        drop(set);
    }
}
