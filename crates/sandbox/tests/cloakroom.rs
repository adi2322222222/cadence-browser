//! Checks how channels reach a page process that can't open the browser process. The code is in
//! `third_party/ipc-channel/src/platform/windows/cloakroom.rs`.
#![cfg(windows)]

use std::env;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle};
use std::time::{Duration, Instant};

use hedgewren_sandbox::{MachineCode, PageProcess, enter_page_process};
use ipc_channel::ipc::{self, IpcOneShotServer, IpcReceiver, IpcSender, IpcSharedMemory};
use serde::{Deserialize, Serialize};

/// Bigger than a pipe, so it goes through one of its own.
const BIG: usize = 3_000_000;

#[derive(Serialize, Deserialize)]
struct Hello {
    to_page: IpcSender<Order>,
    from_page: IpcReceiver<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
enum Order {
    /// Send a big message here.
    SendBig(IpcSender<Vec<u8>>),
    /// Read this, and send how many bytes it has and their sum.
    Read(IpcReceiver<IpcSharedMemory>, IpcSender<(usize, u64)>),
    /// Ends without reading what follows.
    End,
}

/// Starts this test program again to play the page process, with only the named test.
fn start(test: &str, token: &str) -> PageProcess {
    PageProcess::start(&["--exact", test, "--nocapture", token], token, MachineCode::OnlyFromFiles)
        .unwrap()
}

/// The token, if this is the page process. It is the last argument.
fn token() -> Option<String> {
    env::var("HEDGEWREN_DESK").ok()?;
    env::args().next_back()
}

fn play_page(token: String) {
    let bootstrap = IpcSender::<Hello>::connect(token).unwrap();
    let (to_page, orders) = ipc::channel().unwrap();
    let (answers, from_page) = ipc::channel().unwrap();
    bootstrap.send(Hello { to_page, from_page }).unwrap();
    answers.send(b"ready".to_vec()).unwrap();
    loop {
        match orders.recv().unwrap() {
            Order::SendBig(sender) => sender.send(vec![5; BIG]).unwrap(),
            Order::Read(receiver, answer) => {
                let memory = receiver.recv().unwrap();
                let sum = memory.iter().map(|byte| u64::from(*byte)).sum();
                answer.send((memory.len(), sum)).unwrap();
            }
            Order::End => return,
        }
    }
}

#[test]
fn channels_reach_a_page_process_and_come_back() {
    if let Some(token) = token() {
        enter_page_process(|| play_page(token));
    }

    let (server, token) = IpcOneShotServer::<Hello>::new().unwrap();
    let page = start("channels_reach_a_page_process_and_come_back", &token);
    let (_, hello) = server.accept().unwrap();
    assert_eq!(hello.from_page.recv().unwrap(), b"ready");

    let (sender, receiver) = ipc::channel().unwrap();
    hello.to_page.send(Order::SendBig(sender)).unwrap();
    assert_eq!(receiver.recv().unwrap(), vec![5; BIG]);

    // The memory is already in the pipe when the pipe goes to the page.
    let (sender, receiver) = ipc::channel().unwrap();
    sender.send(IpcSharedMemory::from_bytes(&[3; 1000])).unwrap();
    let (answer, answers) = ipc::channel().unwrap();
    hello.to_page.send(Order::Read(receiver, answer)).unwrap();
    assert_eq!(answers.recv().unwrap(), (1000, 3000));

    // Whoever waits for an answer hears that the page is gone, even if the page never read the
    // question.
    let (sender, receiver) = ipc::channel::<Vec<u8>>().unwrap();
    hello.to_page.send(Order::End).unwrap();
    let _ = hello.to_page.send(Order::SendBig(sender));
    assert!(
        receiver
            .try_recv_timeout(Duration::from_secs(20))
            .is_err_and(|error| { matches!(error, ipc_channel::TryRecvError::IpcError(_)) })
    );
    assert_eq!(page.wait().unwrap(), 0);
}

#[test]
fn the_browser_hears_when_a_page_process_ends_at_once() {
    if token().is_some() {
        return;
    }
    let (server, token) = IpcOneShotServer::<Hello>::new().unwrap();
    let page = start("the_browser_hears_when_a_page_process_ends_at_once", &token);
    assert!(server.accept().is_err());
    page.wait().unwrap();
}

/// Asks the desk directly, like a hacked page would.
fn ask(desk: &mut File, kind: u8, count: u32, numbers: &[u8]) -> Option<Vec<u8>> {
    desk.write_all(&[&[kind][..], &count.to_le_bytes(), numbers].concat()).ok()?;
    let mut agreed = [0];
    desk.read_exact(&mut agreed).ok()?;
    let mut answer = vec![0; if agreed == [1] { count as usize * 16 } else { 0 }];
    desk.read_exact(&mut answer).ok()?;
    Some(answer)
}

#[test]
fn a_hostile_page_gets_nothing_from_the_desk() {
    if token().is_some() {
        let desk: usize = env::var("HEDGEWREN_DESK").unwrap().parse().unwrap();
        // SAFETY: the browser made this handle for us alone.
        let mut desk = unsafe { File::from_raw_handle(desk as _) };
        let pipe = (desk.as_raw_handle() as u64).to_le_bytes();
        // Numbers that stand for the process or thread that uses them, with all their disguises.
        for special in [-1_i64, -2, -3, -4, -5, -6, 0xffff_ffff, 0xffff_fffc, 0, 3, 1 << 40] {
            let numbers = [pipe, special.to_le_bytes()].concat();
            assert_eq!(ask(&mut desk, 0, 1, &numbers), Some(vec![]), "handle {special}");
        }
        assert_eq!(ask(&mut desk, 1, 1, &[7; 16]), Some(vec![]), "a made-up ticket");
        // It can't fill the cloakroom either.
        let mut has_left = 0;
        let refused = (0..100).any(|_| {
            let handles = (0..1000)
                .flat_map(|_| (desk.try_clone().unwrap().into_raw_handle() as u64).to_le_bytes());
            let numbers: Vec<u8> = pipe.into_iter().chain(handles).collect();
            let tickets = ask(&mut desk, 0, 1000, &numbers).unwrap();
            has_left += tickets.len() / 16;
            tickets.is_empty()
        });
        assert!(refused && has_left >= 10_000, "{has_left}");
        // An impossible question closes the desk.
        assert_eq!(ask(&mut desk, 1, u32::MAX, &[]), None);
        return;
    }
    let (_server, token) = IpcOneShotServer::<Hello>::new().unwrap();
    let page = start("a_hostile_page_gets_nothing_from_the_desk", &token);
    assert_eq!(page.wait().unwrap(), 0);
}

/// In the browser nobody waits forever for an answer to a question that nobody can read.
#[test]
fn handles_in_an_unread_message_are_closed() {
    let (sender, receiver) = ipc::channel::<IpcSender<u8>>().unwrap();
    let (answer, answers) = ipc::channel().unwrap();
    sender.send(answer).unwrap();
    drop(receiver);
    let start = Instant::now();
    assert!(answers.recv().is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
}
