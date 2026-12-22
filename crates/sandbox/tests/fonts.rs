//! Finds out which ways to fonts are open to a page process.
#![cfg(windows)]

use std::env;
use std::sync::Arc;

use cadence_sandbox::PageProcess;
use dwrote::{DWRITE_FONT_SIMULATIONS_NONE, FontCollection, FontDescriptor, FontFile};
use dwrote::{FontStretch, FontStyle, FontWeight};
use ipc_channel::ipc::{self, IpcOneShotServer, IpcSender};

type Work = (Vec<u8>, IpcSender<String>);

fn probe(bytes: Vec<u8>, say: &dyn Fn(String)) {
    say(format!(
        "arial.ttf in the container: {:?}",
        std::fs::read("C:\\Windows\\Fonts\\arial.ttf").map(|file| file.len())
    ));
    match FontFile::new_from_buffer(Arc::new(bytes)) {
        None => say("no font file from bytes".into()),
        Some(file) => match file.create_face(0, DWRITE_FONT_SIMULATIONS_NONE) {
            Ok(face) => say(format!(
                "face from bytes: {:?} ascent {}",
                face.glyph_indices(&[65]),
                face.metrics().metrics0().ascent
            )),
            Err(error) => say(format!("no face from bytes: {error:#x}")),
        },
    }
    let system = FontCollection::system();
    say(format!("families: {}", system.get_font_family_count()));
    for family in ["Arial", "Segoe UI", "Times New Roman"] {
        let descriptor = FontDescriptor {
            family_name: family.into(),
            weight: FontWeight::Regular,
            stretch: FontStretch::Normal,
            style: FontStyle::Normal,
        };
        match system.font_from_descriptor(&descriptor) {
            Ok(Some(font)) => {
                say(format!("{family}: found"));
                let face = font.create_font_face();
                let file = face.files().unwrap()[0].font_file_bytes().map(|bytes| bytes.len());
                say(format!("{family}: {:?} {file:?}", face.glyph_indices(&[65])));
            }
            Ok(None) => say(format!("{family}: not there")),
            Err(error) => say(format!("{family}: {error:#x}")),
        }
    }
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
