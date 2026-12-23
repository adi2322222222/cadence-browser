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
    let all = "m8,m12,m16,m20,m24,m32,m36,m44,m48,m52,m56,m60";
    let mut tries: Vec<(String, &str)> = ["", "job", "child", "container,lpac", "lpac", "mitigations", "+m28", all]
        .into_iter().chain(all.split(',')).map(|off| (off.to_owned(), "255")).collect();
    tries.push(("job,child,container,lpac,mitigations".into(), "255"));
    tries.push(("job,child,mitigations".into(), "255"));
    tries.push(("job,child,container,lpac".into(), "255"));
    tries.push(("".into(), "0"));
    for (off, ui) in tries {
        let output = Command::new(std::env::current_exe().unwrap()).env("TRY_OFF", off).env("TRY_UI", ui).output().unwrap();
        print!("{}{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
    }
}
