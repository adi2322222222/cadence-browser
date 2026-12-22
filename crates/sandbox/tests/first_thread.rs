//! The thread that starts a program has used win32k before the first line runs, because loading
//! `user32.dll` does. Tests run on another thread, so this one brings its own `main`.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::ptr::null_mut;

    use cadence_sandbox::{PageProcess, enter_page_process};
    use ipc_channel::ipc::IpcOneShotServer;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Graphics::Gdi::GetDC;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThreadId, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: null stands for the whole screen.
    let sees_the_screen = || unsafe { !GetDC(null_mut()).is_null() };
    if std::env::var("CADENCE_DESK").is_ok() {
        // SAFETY: a thread number that no thread has gives null. The handle is closed right away,
        // because the number stays in use as long as someone has one.
        let is_alive = |id| unsafe {
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id);
            !thread.is_null() && CloseHandle(thread) != 0
        };
        // SAFETY: this has no conditions.
        let first = unsafe { GetCurrentThreadId() };
        assert!(is_alive(first));
        enter_page_process(move || {
            assert!(!is_alive(first));
            assert!(!sees_the_screen());
            println!("the page process has no thread that can use win32k");
        });
    }
    assert!(sees_the_screen());
    let (_server, token) = IpcOneShotServer::<()>::new().unwrap();
    let page = PageProcess::start(&[&token], &token).unwrap();
    assert_eq!(page.wait().unwrap(), 0);
}
