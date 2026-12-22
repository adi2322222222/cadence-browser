//! Cadence patch 6: what a hacked page can do to the browser with messages of its own making.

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
    thread::spawn(|| { thread::sleep(Duration::from_secs(20)); eprintln!("stuck"); std::process::exit(3) });
    let (mut set, sender, copy) = receiver_with_a_copy();
    eprintln!("1");
    let mut buffer = [0; 8];
    let mut theirs = OVERLAPPED::default();
    theirs.hEvent = unsafe { CreateEventA(None, true, false, None) }.unwrap();
    let result = unsafe { ReadFile(copy.as_raw(), Some(&mut buffer), None, Some(&mut theirs)) };
    assert_eq!(result.unwrap_err().code(), ERROR_IO_PENDING.to_hresult());
    eprintln!("2");
    unsafe { CancelIoEx(copy.as_raw(), Some(&theirs)) }.unwrap();
    eprintln!("3 {:x}", theirs.Internal);
    // The report about this read is already waiting when the set starts to look.
    let mut count = 0;
    let result = unsafe { GetOverlappedResult(copy.as_raw(), &theirs, &mut count, true) };
    eprintln!("4 {result:?}");

    let r = set.try_select_timeout(Duration::from_millis(100)).map(|r| r.len());
    eprintln!("5 {r:?}");
    send(&sender, b"first");
    eprintln!("6");
    assert_eq!(next(&mut set), b"first");
    eprintln!("7");
    send(&sender, b"second");
    assert_eq!(next(&mut set), b"second");
    eprintln!("8");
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
