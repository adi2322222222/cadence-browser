use std::process::Command;

use hedgewren_sandbox::{MachineCode, PageProcess, enter_page_process};
use ipc_channel::ipc::IpcOneShotServer;

fn main() {
    if std::env::var("HEDGEWREN_DESK").is_ok() {
        enter_page_process(|| println!("closed"));
    }
    if let Ok(off) = std::env::var("TRY_OFF") {
        assert!(!unsafe { windows_sys::Win32::Graphics::Gdi::GetDC(std::ptr::null_mut()) }.is_null());
        let (_server, token) = IpcOneShotServer::<()>::new().unwrap();
        let ui = std::env::var("TRY_UI").unwrap_or_default();
        match PageProcess::start(&[&token], &token, MachineCode::OnlyFromFiles) {
            Ok(page) => println!("user32 off=[{off}] ui=[{ui}] code {:x?}", page.wait()),
            Err(error) => println!("user32 off=[{off}] ui=[{ui}] doesn't start: {error}"),
        }
        return;
    }
    for (how, off, ui) in [("api", "", "255"), ("nt", "", "255"), ("parent", "", "255"), ("nt", "+m28", "255"), ("parent", "lpac", "255"), ("nt", "lpac", "255")] {
        println!("--- {how}");
        let output = Command::new(std::env::current_exe().unwrap()).env("TRY_OFF", off).env("TRY_UI", ui).env("RUST_LOG", how).output().unwrap();
        print!("{}{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
    }
}
