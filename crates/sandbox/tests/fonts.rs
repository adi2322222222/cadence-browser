//! Finds out which ways to fonts are open to a page process.
#![cfg(windows)]

use std::env;
use std::sync::Arc;

use cadence_sandbox::PageProcess;
use dwrote::{
    DWRITE_FONT_AXIS_VALUE, DWRITE_FONT_SIMULATIONS_BOLD, DWRITE_FONT_SIMULATIONS_NONE, FontFile,
};
use ipc_channel::ipc::{self, IpcOneShotServer, IpcSender};

type Work = (Vec<u8>, IpcSender<String>);

fn probe(bytes: Vec<u8>, say: &dyn Fn(String)) {
    let measure = |name: &str, file: &dyn Fn() -> Option<FontFile>| {
        let start = std::time::Instant::now();
        for turn in 0..200 {
            let Some(file) = file() else { return say(format!("{name}: no file")) };
            let face = match file.create_face(0, DWRITE_FONT_SIMULATIONS_NONE) {
                Ok(face) => face,
                Err(error) => return say(format!("{name}: no face {error:#x}")),
            };
            drop(file);
            let glyphs = face.glyph_indices(&[65]);
            if turn == 0 || turn == 199 {
                say(format!("{name}: {glyphs:?} after {:?}", start.elapsed()));
            }
            if turn == 199 {
                let bold = face.create_font_face_with_simulations(DWRITE_FONT_SIMULATIONS_BOLD);
                say(format!("{name}: bold {:?}", bold.glyph_indices(&[65])));
                let varied = face.create_font_face_with_variations(
                    DWRITE_FONT_SIMULATIONS_NONE,
                    &[DWRITE_FONT_AXIS_VALUE {
                        axisTag: u32::from_le_bytes(*b"wght"),
                        value: 700.,
                    }],
                );
                say(format!(
                    "{name}: varied {:?}",
                    varied.map(|face| face.variations().map(|all| all.len()))
                ));
            }
        }
    };
    for name in ["arial.ttf", "bahnschrift.ttf", "cambria.ttc", "segoeui.ttf"] {
        let path = format!("C:\\Windows\\Fonts\\{name}");
        measure(&format!("{name} by path"), &|| FontFile::new_from_path(&path));
        measure(&format!("{name} read"), &|| {
            FontFile::new_from_buffer(Arc::new(std::fs::read(&path).ok()?))
        });
    }
    let bytes = Arc::new(bytes);
    measure("bytes", &|| FontFile::new_from_buffer(bytes.clone()));
}

#[test]
fn fonts_reach_the_container() {
    if env::var("CADENCE_DESK").is_ok() {
        cadence_sandbox::enter_page_process().unwrap();
        let (sender, receiver) = ipc::channel::<Work>().unwrap();
        let token = env::args().next_back().unwrap();
        IpcSender::connect(token).unwrap().send(sender).unwrap();
        let (bytes, report) = receiver.recv().unwrap();
        return probe(bytes, &|line| report.send(line).unwrap());
    }
    let bytes = std::fs::read("C:\\Windows\\Fonts\\arial.ttf").unwrap();
    probe(bytes.clone(), &|line| println!("outside: {line}"));
    let (server, token) = IpcOneShotServer::<IpcSender<Work>>::new().unwrap();
    let test = "fonts_reach_the_container";
    let page = PageProcess::start(&["--exact", test, "--nocapture", &token], &token).unwrap();
    let (_, to_page) = server.accept().unwrap();
    let (report, lines) = ipc::channel().unwrap();
    to_page.send((bytes, report)).unwrap();
    while let Ok(line) = lines.recv() {
        println!("inside: {line}");
    }
    println!("the page process ended with {:#x}", page.wait().unwrap());
}
