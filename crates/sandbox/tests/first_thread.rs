//! The thread that starts a program has used win32k before the first line runs, because loading
//! `user32.dll` does. Tests run on another thread, so this one brings its own `main`.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::ptr::null_mut;

    use hedgewren_sandbox::{MachineCode, PageProcess, enter_page_process};
    use ipc_channel::ipc::IpcOneShotServer;
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::Graphics::Gdi::GetDC;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThreadId, OpenThread, THREAD_SYNCHRONIZE, WaitForSingleObject,
    };

    // SAFETY: null stands for the whole screen.
    let sees_the_screen = || unsafe { !GetDC(null_mut()).is_null() };
    if std::env::var("HEDGEWREN_DESK").is_ok() {
        // SAFETY: a thread number that no thread has gives null, which can't be waited for.
        let is_running = |id| unsafe {
            WaitForSingleObject(OpenThread(THREAD_SYNCHRONIZE, 0, id), 0) == WAIT_TIMEOUT
        };
        // SAFETY: this has no conditions.
        let first = unsafe { GetCurrentThreadId() };
        assert!(is_running(first));
        enter_page_process(move || {
            assert!(!is_running(first));
            assert!(!sees_the_screen());
            println!("the page process has no thread that can use win32k");
        });
    }
    assert!(sees_the_screen());
    let (_server, token) = IpcOneShotServer::<()>::new().unwrap();
    let page = PageProcess::start(&[&token], &token, MachineCode::OnlyFromFiles).unwrap();
    assert_eq!(page.wait().unwrap(), 0);
}
