//! What Hedgewren says about its programs has to be true.

use std::hint::black_box;
use std::process::id;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hedgewren_sandbox::{heap, usage};

/// Both tests use much memory and count it, so only one at a time does.
static ALONE: Mutex<()> = Mutex::new(());

const MEGABYTE: u64 = 1 << 20;

#[test]
fn memory_and_work_grow_with_use() {
    let _alone = ALONE.lock();
    let before = usage(id()).expect("this program runs");
    assert!(before.memory > 0);

    let mut much = vec![0_u8; 200 * MEGABYTE as usize];
    // The system hands out memory only once something is written there.
    much.iter_mut().step_by(1024).for_each(|byte| *byte = 1);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(600) {
        black_box(&much);
    }

    let after = usage(id()).expect("this program runs");
    let grown = after.memory.saturating_sub(before.memory) / MEGABYTE;
    assert!((190..260).contains(&grown), "it grew by {grown} MB instead of 200");
    let worked = after.work - before.work;
    assert!(worked > Duration::from_millis(200), "it worked for {worked:?}");
    drop(much);
    let end = usage(id()).expect("this program runs");
    assert!(end.memory + 150 * MEGABYTE < after.memory, "{end:?} after {after:?}");
}

#[test]
fn small_pieces_are_in_the_heap() {
    let _alone = ALONE.lock();
    let before = heap();
    let pieces: Vec<_> = (0..100_000).map(|number| vec![number as u8; 500]).collect();
    let after = heap();
    let grown = after.used.saturating_sub(before.used) / 1_000_000;
    assert!((45..100).contains(&grown), "it grew by {grown} MB instead of 50: {after:?}");
    drop(pieces);
    assert!(heap().used < after.used, "{:?} after {after:?}", heap());
}

#[test]
fn nobody_runs_under_a_wrong_number() {
    assert_eq!(usage(u32::MAX - 3), None);
}
