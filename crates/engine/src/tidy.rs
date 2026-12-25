//! Gives memory back to the system that closed tabs needed.
//!
//! Servo lets go of it by itself. But Direct3D deletes something only when it gets the next order,
//! and the system's memory manager keeps what is free for the next time. With nothing to draw and
//! nothing to load, that next time may never come.
#![expect(unsafe_code, reason = "none of these functions of the system has a safe interface")]

/// Gives back what this process has free. This takes a few milliseconds.
#[cfg(windows)]
pub fn tidy_heap() {
    use windows::Win32::System::Memory::{
        GetProcessHeap, HEAP_FLAGS, HeapCompact, HeapOptimizeResources, HeapSetInformation,
    };
    use windows::Win32::System::SystemServices::{
        HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
    };

    let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: `how` is what Windows wants to know for this order, and it reads it at once. The heap
    // of the process is there as long as the process is.
    unsafe {
        // Only Windows 8.1 and newer know this. Without it, the memory just stays.
        let _ = HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some((&raw const how).cast()),
            size_of_val(&how),
        );
        if let Ok(heap) = GetProcessHeap() {
            HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

/// Gives back what this process has free. This takes a few milliseconds.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn tidy_heap() {
    // SAFETY: this may be called at any time.
    unsafe { libc::malloc_trim(0) };
}

#[cfg(not(any(windows, all(target_os = "linux", target_env = "gnu"))))]
pub fn tidy_heap() {}

/// The way to the Direct3D device that ANGLE draws with.
#[cfg(windows)]
pub struct Direct3d {
    display: unsafe extern "system" fn() -> Handle,
    ask_display: Ask,
    ask_device: Ask,
}

#[cfg(windows)]
type Handle = *mut std::ffi::c_void;

#[cfg(windows)]
type Ask = unsafe extern "system" fn(Handle, i32, *mut isize) -> u32;

#[cfg(windows)]
impl Direct3d {
    /// `find` returns the address of a function of EGL. The window has to be current on this thread
    /// now and whenever something else is called here.
    pub fn new(find: impl Fn(&str) -> *const std::ffi::c_void) -> Option<Self> {
        use std::ffi::c_void;
        use std::mem::transmute;

        let find = |name| Some(find(name)).filter(|address| !address.is_null());
        // SAFETY: these are the types that the headers of EGL give for these names. All of them
        // are there for as long as the program runs, because surfman never unloads EGL.
        unsafe {
            Some(Self {
                display: transmute::<*const c_void, unsafe extern "system" fn() -> Handle>(find(
                    "eglGetCurrentDisplay",
                )?),
                ask_display: transmute::<*const c_void, Ask>(find("eglQueryDisplayAttribEXT")?),
                ask_device: transmute::<*const c_void, Ask>(find("eglQueryDeviceAttribEXT")?),
            })
        }
    }

    /// Lets Direct3D delete what nobody uses any more, and give back what it holds for later.
    pub fn tidy(&self) {
        use windows::Win32::Graphics::Direct3D11::ID3D11Device;
        use windows::Win32::Graphics::Dxgi::IDXGIDevice3;
        use windows::core::Interface;

        // The numbers are from the header of EGL, `eglext.h`.
        const DEVICE: i32 = 0x322C;
        const D3D11_DEVICE: i32 = 0x33A1;
        let (mut device, mut direct3d) = (0, 0);
        // SAFETY: the display is the one that is current, the device is its own, and there is room
        // for both answers. ANGLE keeps the Direct3D device for as long as the display is there, so
        // it can be borrowed here.
        unsafe {
            if (self.ask_display)((self.display)(), DEVICE, &mut device) == 0
                || (self.ask_device)(device as Handle, D3D11_DEVICE, &mut direct3d) == 0
            {
                return;
            }
            let direct3d = direct3d as Handle;
            let Some(direct3d) = ID3D11Device::from_raw_borrowed(&direct3d) else { return };
            if let Ok(context) = direct3d.GetImmediateContext() {
                context.Flush();
            }
            if let Ok(device) = direct3d.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }
}
