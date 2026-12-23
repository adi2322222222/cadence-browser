//! Checks our fixes in `third_party/ipc-channel`, which the browser and its page processes use to
//! talk to each other.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use ipc_channel::ipc::{self, IpcReceiverSet, IpcSender};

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

/// Bigger than a pipe, so on Windows it goes through one of its own.
const BIG: usize = 5_000_000;

/// Sends a big message from another thread and reports when that is over.
fn send_big(sender: IpcSender<Vec<u8>>) -> mpsc::Receiver<bool> {
    let (over, is_over) = mpsc::channel();
    thread::spawn(move || over.send(sender.send(vec![7; BIG]).is_ok()));
    is_over
}

/// On Windows this used to wait forever. A page process that was sending its picture while its
/// tab closed never ended, and then the browser didn't either.
#[test]
fn sending_ends_when_nobody_reads_the_message() {
    for in_a_set in [false, true] {
        let (sender, receiver) = ipc::channel().unwrap();
        let mut set = IpcReceiverSet::new().unwrap();
        let is_over = send_big(sender);
        thread::sleep(Duration::from_millis(300));
        if in_a_set {
            set.add(receiver).unwrap();
        } else {
            drop(receiver);
        }
        drop(set);
        let arrived = is_over.recv_timeout(Duration::from_secs(10));
        assert_eq!(arrived, Ok(false), "in a set: {in_a_set}");
    }
}

#[test]
fn a_big_message_waits_for_a_slow_reader() {
    let (sender, receiver) = ipc::channel().unwrap();
    let is_over = send_big(sender);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(receiver.recv().unwrap(), vec![7; BIG]);
    assert_eq!(is_over.recv(), Ok(true));
}
