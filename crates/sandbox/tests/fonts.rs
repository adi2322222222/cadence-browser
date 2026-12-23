//! A page process can't ask Windows for a font by name, but it can open the font files.
//! Engine patch 7 depends on both.
#![cfg(windows)]

use std::env;
use std::time::Instant;

use dwrote::{DWRITE_FONT_SIMULATIONS_NONE, FontCollection, FontFile};
use hedgewren_sandbox::{MachineCode, PageProcess};
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};

const FONTS: [&str; 4] = ["arial.ttf", "bahnschrift.ttf", "cambria.ttc", "segoeui.ttf"];

/// Opens a font and describes the letter A in it.
fn look_at(name: &str) -> Option<String> {
    let start = Instant::now();
    let file = FontFile::new_from_path(format!("C:\\Windows\\Fonts\\{name}"))?;
    let opened = start.elapsed();
    let face = file.create_face(0, DWRITE_FONT_SIMULATIONS_NONE).ok()?;
    let created = start.elapsed();
    let ascent = face.metrics().metrics0().ascent;
    let measured = start.elapsed();
    let glyphs = face.glyph_indices(&[65]).ok()?;
    let mapped = start.elapsed();
    let width = face.design_glyph_metrics(&glyphs, false).ok()?.first()?.advanceWidth;
    let weighed = start.elapsed();
    let table = face.font_table(u32::from_le_bytes(*b"glyf")).ok()??.len();
    println!(
        "{name}: open {opened:?} face {created:?} metrics {measured:?} letter {mapped:?} \
         width {weighed:?} table {:?}",
        start.elapsed()
    );
    Some(format!("{name} {ascent} {glyphs:?} {width} {table}"))
}

fn look_at_all() -> Vec<Option<String>> {
    FONTS.into_iter().map(look_at).collect()
}

#[test]
fn a_page_process_can_use_font_files() {
    if env::var("HEDGEWREN_DESK").is_ok() {
        hedgewren_sandbox::enter_page_process(|| {
            let report = IpcSender::connect(env::args().next_back().unwrap()).unwrap();
            let families = FontCollection::system().get_font_family_count();
            report.send((families, look_at_all())).unwrap();
        });
    }
    let (server, token) = IpcOneShotServer::<(u32, Vec<Option<String>>)>::new().unwrap();
    let test = "a_page_process_can_use_font_files";
    let page = PageProcess::start(
        &["--exact", test, "--nocapture", &token],
        &token,
        MachineCode::OnlyFromFiles,
    )
    .unwrap();
    let (_, (families, fonts)) = server.accept().unwrap();
    assert_eq!(page.wait().unwrap(), 0);
    // If this fails, Windows has changed and patch 7 may not be needed any more.
    assert_eq!(families, 0);
    assert!(fonts.iter().all(Option::is_some));
    assert_eq!(fonts, look_at_all());
}
