//! Hedgewren patch 6: what a hacked page can do to the browser with messages of its own making.

use super::*;

/// A receiver in a set, its sender, and the copy that a hacked page kept.
fn receiver_with_a_copy() -> (OsIpcReceiverSet, OsIpcSender, WinHandle) {
    let (sender, receiver) = channel().unwrap();
    let copy = dup_handle(&receiver.reader.borrow().handle).unwrap();
    let mut set = OsIpcReceiverSet::new().unwrap();
    set.add(receiver).unwrap();
    (set, sender, copy)
}

fn send(sender: &OsIpcSender, data: &[u8]) {
    sender.send(data, vec![], vec![]).unwrap();
}

fn next(set: &mut OsIpcReceiverSet) -> Vec<u8> {
    set.select().unwrap().remove(0).unwrap().1.data
}

/// Before the fix, the report about the second read ended the first one, which Windows was still
/// going to write to.
#[test]
fn reads_of_others_are_not_taken_for_ours() {
    let (mut set, sender, copy) = receiver_with_a_copy();
    let mut buffer = [0; 8];
    let mut theirs = OVERLAPPED::default();
    theirs.hEvent = unsafe { CreateEventA(None, true, false, None) }.unwrap();
    let result = unsafe { ReadFile(copy.as_raw(), Some(&mut buffer), None, Some(&mut theirs)) };
    assert_eq!(result.unwrap_err().code(), ERROR_IO_PENDING.to_hresult());
    unsafe { CancelIoEx(copy.as_raw(), Some(&theirs)) }.unwrap();
    // The report about this read is already waiting when the set starts to look.
    let mut count = 0;
    let result = unsafe { GetOverlappedResult(copy.as_raw(), &theirs, &mut count, true) };
    assert!(result.is_err());

    assert!(matches!(
        set.try_select_timeout(Duration::from_millis(100)),
        Err(OsTrySelectError::Empty)
    ));
    send(&sender, b"first");
    assert_eq!(next(&mut set), b"first");
    send(&sender, b"second");
    assert_eq!(next(&mut set), b"second");
}

#[test]
fn shared_memory_is_as_long_as_it_says() {
    let memory = OsIpcSharedMemory::from_bytes(b"hello");
    let claim = |length| {
        let handle = dup_handle(&memory.handle).unwrap();
        OsIpcSharedMemory::from_handle(handle, length)
    };
    assert_eq!(&*claim(5).unwrap(), b"hello");
    // Windows gives out whole pages.
    assert!(claim(4096).is_ok());
    assert!(claim(4097).is_err());
    assert!(claim(usize::MAX).is_err());
}

/// Before the fix, each of these ended the thread that reads the messages of all page processes.
#[test]
fn a_broken_message_ends_only_its_own_pipe() {
    // A list that never ends, and tickets that nobody has.
    let tickets = |tickets: &[Ticket], big: Option<(Ticket, u64)>| {
        postcard::to_allocvec(&(tickets, Vec::<(Ticket, u64)>::new(), big)).unwrap()
    };
    for oob in [vec![0xff; 3], tickets(&[1], None), tickets(&[], Some((1, u64::MAX)))] {
        let mut set = OsIpcReceiverSet::new().unwrap();
        let (hacked, receiver) = channel().unwrap();
        let hacked_id = set.add(receiver).unwrap();
        let (honest, receiver) = channel().unwrap();
        set.add(receiver).unwrap();

        let mut message = 0u32.to_ne_bytes().to_vec();
        message.extend((oob.len() as u32).to_ne_bytes());
        message.extend(oob);
        write_all(&hacked.handle, &message, None).unwrap();
        let OsIpcSelectionResult::ChannelClosed(id) = set.select().unwrap().remove(0) else {
            panic!("the browser took it");
        };
        assert_eq!(id, hacked_id);

        send(&honest, b"still here");
        assert_eq!(next(&mut set), b"still here");
    }
}
