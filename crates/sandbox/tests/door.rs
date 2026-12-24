//! Other programs of the person can reach the window through its door.

use std::io::{BufRead, BufReader, Read, Write};
use std::thread;
use std::time::Duration;

use hedgewren_sandbox::{Connection, Door, knock};

/// Answers every line with the same line, until the other side goes away.
fn echo(Connection { input, mut output }: Connection) {
    for line in BufReader::new(input).lines().map_while(Result::ok) {
        writeln!(output, "{line}").unwrap();
    }
}

#[test]
fn several_programs_can_talk_at_the_same_time() {
    let folder = tempfile::tempdir().unwrap();
    let mut door = Door::open(folder.path()).unwrap();
    let place = door.place().to_owned();
    thread::spawn(move || {
        while let Ok(connection) = door.accept() {
            thread::spawn(|| echo(connection));
        }
    });
    let programs = (0..5).map(|number| {
        let place = place.clone();
        thread::spawn(move || {
            let Connection { input, mut output } = knock(&place).unwrap();
            // Someone who waits for an answer must not keep the question from being sent.
            let long = "x".repeat(300_000);
            let sent = format!("{number}\n{long}\nlast\n");
            let expected = sent.clone();
            let reader = thread::spawn(move || {
                let mut received = vec![0; expected.len()];
                BufReader::new(input).read_exact(&mut received).unwrap();
                assert!(received == expected.as_bytes());
            });
            thread::sleep(Duration::from_millis(100));
            output.write_all(sent.as_bytes()).unwrap();
            reader.join().unwrap();
        })
    });
    programs.collect::<Vec<_>>().into_iter().for_each(|program| program.join().unwrap());
}

#[test]
fn each_side_notices_when_the_other_one_leaves() {
    let folder = tempfile::tempdir().unwrap();
    let mut door = Door::open(folder.path()).unwrap();
    let place = door.place().to_owned();
    let visitor = thread::spawn(move || {
        // This one is gone before anyone opens.
        drop(knock(&place).unwrap());
        let mut text = String::new();
        let Connection { mut input, output } = knock(&place).unwrap();
        input.read_to_string(&mut text).unwrap();
        drop((input, output));
        text
    });
    let mut last = door.accept().unwrap();
    if last.output.write_all(b"bye").is_err() || visitor_left(&mut last) {
        last = door.accept().unwrap();
        last.output.write_all(b"bye").unwrap();
    }
    drop(last);
    assert_eq!(visitor.join().unwrap(), "bye");
    let place = door.place().to_owned();
    drop(door);
    assert!(knock(&place).is_err());
}

/// Whether nothing comes from there any more. The one who stays says nothing, but waits.
fn visitor_left(connection: &mut Connection) -> bool {
    let input = std::mem::replace(&mut connection.input, Box::new(std::io::empty()));
    let reader = thread::spawn(move || BufReader::new(input).read(&mut [0]).is_ok());
    thread::sleep(Duration::from_millis(300));
    reader.is_finished()
}
