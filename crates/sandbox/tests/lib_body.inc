use cadence_sandbox::PageProcess;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if std::env::var("CADENCE_DESK").is_ok() {
        for name in arguments[1].split('+') {
            if name != "none" && unsafe { LoadLibraryW(wide(name).as_ptr()) }.is_null() {
                std::process::exit(1000 + std::io::Error::last_os_error().raw_os_error().unwrap());
            }
        }
        let code = match cadence_sandbox::enter_page_process() {
            Ok(()) => 0,
            Err(error) => error.raw_os_error().unwrap_or(999),
        };
        std::process::exit(code);
    }
    for name in ["none","user32","gdi32","shell32","ole32","oleaut32","combase","winmm","imm32","dwmapi","uxtheme",
        "comctl32","comdlg32","opengl32","d3d11","dxgi","d2d1","dwrite","dbghelp","psapi","propsys","shcore","setupapi",
        "version","winspool.drv","usp10","msctf","uiautomationcore","ws2_32","mswsock","iphlpapi","crypt32","secur32","ncrypt","bcrypt",
        "userenv","shlwapi","mincore","powrprof","mf","mfplat","avrt","dsound","hid","xinput1_4","rpcrt4","advapi32","normaliz","wtsapi32","netapi32","pdh","ntdll"] {
        let (server, token) = ipc_channel::ipc::IpcOneShotServer::<u32>::new().unwrap();
        let page = PageProcess::start(&[name, &token], &token).unwrap();
        println!("LIB {KIND} {name}: {}", page.wait().unwrap() as i32);
        drop(server);
    }
}
