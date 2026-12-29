//! Both decoders have to work in the locked process of a page, without files, windows or the registry.
#![cfg(windows)]

use std::env;
use std::time::{Duration, Instant};

use hedgewren_decoders::{Aac, H264, has_aac, has_h264};
use hedgewren_sandbox::{MachineCode, PageProcess};
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};

const FILM: &[u8] = include_bytes!("files/film.h264");
const SOUND: &[u8] = include_bytes!("../../media/tests/files/sound.aac");

/// The packets of the film. A part of the kind 9 stands in front of each picture.
fn pictures() -> Vec<&'static [u8]> {
    let mark = |at: &usize| FILM[*at..].starts_with(&[0, 0, 0, 1, 9]);
    let mut starts: Vec<usize> = (0..FILM.len()).filter(mark).collect();
    starts.push(FILM.len());
    starts.windows(2).map(|two| &FILM[two[0]..two[1]]).collect()
}

/// How many pictures and how many samples come out, how long it took, and what is wrong.
fn unpack_both() -> (usize, usize, Duration, String) {
    let start = Instant::now();
    let mut said = format!("{} {} after {:?}", has_h264(), has_aac(), start.elapsed());
    let mut frames = Vec::new();
    match H264::new() {
        Ok(mut decoder) => {
            for (index, packet) in pictures().into_iter().enumerate() {
                match decoder.unpack(packet, index as i64 * 400_000) {
                    Ok(new) => {
                        let times: Vec<i64> = new.iter().map(|frame| frame.at / 400_000).collect();
                        if index < 12 {
                            said += &format!("\n picture {index} gives {times:?}");
                        }
                        frames.extend(new);
                    }
                    Err(error) => said += &format!("\n picture {index}: {error}"),
                }
            }
            match decoder.finish() {
                Ok(new) => {
                    said += &format!("\n {} more at the end", new.len());
                    frames.extend(new);
                }
                Err(error) => said += &format!("\n the end: {error}"),
            }
        }
        Err(error) => said += &format!("\n no H.264: {error}"),
    }
    said += &format!("\n pictures after {:?}", start.elapsed());
    frames.retain(|frame| (frame.width, frame.height) == (160, 120));
    let mut samples = 0;
    match Aac::new(&[0x12, 0x10]) {
        Ok(mut decoder) => {
            let (mut rest, mut index) = (SOUND, 0);
            while let [0xff, _, _, a, b, c, ..] = *rest {
                let size = usize::from(a & 3) << 11 | usize::from(b) << 3 | usize::from(c >> 5);
                let (packet, next) = rest.split_at(size);
                match decoder.unpack(&packet[7..], index * 232_200) {
                    Ok(blocks) => {
                        for block in blocks {
                            if index < 4 {
                                let (count, times) = (block.samples.len(), block.at);
                                said += &format!("\n sound {index}: {count} at {times}");
                                said += &format!(" {} {}", block.channels, block.rate);
                            }
                            samples += block.samples.len() / block.channels;
                        }
                    }
                    Err(error) => said += &format!("\n sound {index}: {error}"),
                }
                (rest, index) = (next, index + 1);
            }
        }
        Err(error) => said += &format!("\n no AAC: {error}"),
    }
    said += &format!("\n sound after {:?}", start.elapsed());
    (frames.len(), samples, start.elapsed(), said)
}

fn check((frames, samples, time, said): (usize, usize, Duration, String), place: &str) {
    println!("{place}: {frames} pictures, {samples} samples, {said}");
    assert_eq!(frames, pictures().len());
    assert!((130_000..=136_000).contains(&samples));
    // It takes 0.05 seconds. In a page that doesn't know the switches of Windows it took 11.
    assert!(time < Duration::from_secs(3), "{time:?}");
}

#[test]
fn unpacks_in_the_open() {
    check(unpack_both(), "in the open");
}

#[test]
fn unpacks_in_a_locked_page() {
    if env::var("HEDGEWREN_DESK").is_ok() {
        hedgewren_sandbox::enter_page_process(|| {
            let report = IpcSender::connect(env::args().next_back().unwrap()).unwrap();
            report.send(unpack_both()).unwrap();
        });
    }
    for code in [MachineCode::OnlyFromFiles, MachineCode::New] {
        let (server, token) = IpcOneShotServer::<(usize, usize, Duration, String)>::new().unwrap();
        let test = "unpacks_in_a_locked_page";
        let page =
            PageProcess::start(&["--exact", test, "--nocapture", &token], &token, code).unwrap();
        let (_, found) = server.accept().unwrap();
        println!("the page ends with {}", page.wait().unwrap());
        check(found, &format!("{code:?}"));
    }
}
