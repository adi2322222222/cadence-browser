//! What Hedgewren says about its programs has to be true.

use std::hint::black_box;
use std::process::id;
use std::time::{Duration, Instant};

use hedgewren_sandbox::usage;

const MEGABYTE: u64 = 1 << 20;

#[test]
fn memory_and_work_grow_with_use() {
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
fn nobody_runs_under_a_wrong_number() {
    assert_eq!(usage(u32::MAX - 3), None);
}
