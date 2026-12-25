//! Finds out whether the window still has its last picture after it was shown, so that only the
//! changed part has to be drawn into it. And it shows only that part, where the system can.
//!
//! In general, nobody knows what is there after a picture was shown. ANGLE, which draws on Windows,
//! promises to keep it. Mesa, on Linux, says how old it is.
#![expect(unsafe_code, reason = "Servo and surfman don't hand on what EGL knows")]

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;

type Handle = *mut c_void;

// The numbers are from the headers of EGL, `egl.h` and `eglext.h`.
const EXTENSIONS: i32 = 0x3055;
const HEIGHT: i32 = 0x3056;
const WIDTH: i32 = 0x3057;
const DRAW: i32 = 0x3059;
const CORE_NATIVE_ENGINE: i32 = 0x305B;
const SWAP_BEHAVIOR: i32 = 0x3093;
const BUFFER_PRESERVED: i32 = 0x3094;
const BUFFER_AGE: i32 = 0x313D;

pub struct LastPicture {
    display: unsafe extern "system" fn() -> Handle,
    surface: unsafe extern "system" fn(i32) -> Handle,
    ask: unsafe extern "system" fn(Handle, Handle, i32, *mut i32) -> u32,
    /// Shows a part of the window, from its bottom left corner.
    show: Option<unsafe extern "system" fn(Handle, Handle, i32, i32, i32, i32) -> u32>,
    /// Lets EGL take in what the system did, such as another size.
    wait: unsafe extern "system" fn(i32) -> u32,
    knows_age: bool,
    /// How large the window was the last time.
    size: Cell<Option<[i32; 2]>>,
}

impl LastPicture {
    /// `find` returns the address of a function of EGL. The window has to be current on this thread
    /// now and whenever something else is called here.
    pub fn new(find: impl Fn(&str) -> *const c_void) -> Option<Self> {
        let find = |name| Some(find(name)).filter(|address| !address.is_null());
        // SAFETY: these are the types that the headers of EGL give for these names. All of them
        // are there for as long as the program runs, because surfman never unloads EGL.
        let (display, surface, ask, wait, text) = unsafe {
            (
                transmute::<*const c_void, unsafe extern "system" fn() -> Handle>(find(
                    "eglGetCurrentDisplay",
                )?),
                transmute::<*const c_void, unsafe extern "system" fn(i32) -> Handle>(find(
                    "eglGetCurrentSurface",
                )?),
                transmute::<
                    *const c_void,
                    unsafe extern "system" fn(Handle, Handle, i32, *mut i32) -> u32,
                >(find("eglQuerySurface")?),
                transmute::<*const c_void, unsafe extern "system" fn(i32) -> u32>(find(
                    "eglWaitNative",
                )?),
                transmute::<*const c_void, unsafe extern "system" fn(Handle, i32) -> *const c_char>(
                    find("eglQueryString")?,
                ),
            )
        };
        // SAFETY: EGL returns a text that ends with a zero and stays there, or nothing.
        let extensions = unsafe {
            let extensions = text(display(), EXTENSIONS);
            (!extensions.is_null()).then(|| CStr::from_ptr(extensions).to_string_lossy())?
        };
        let can = |name| extensions.split(' ').any(|extension| extension == name);
        let show = can("EGL_NV_post_sub_buffer").then(|| find("eglPostSubBufferNV")).flatten();
        // SAFETY: this is its type in the headers of EGL.
        let show = show.map(|address| unsafe {
            transmute::<
                *const c_void,
                unsafe extern "system" fn(Handle, Handle, i32, i32, i32, i32) -> u32,
            >(address)
        });
        let knows_age = can("EGL_EXT_buffer_age");
        Some(Self { display, surface, ask, show, wait, knows_age, size: Cell::default() })
    }

    /// Whether the last picture is still in the window that is drawn next, which has this size.
    pub fn is_there(&self, size: [i32; 2]) -> bool {
        let now = self.size();
        let before = self.size.replace(now);
        now == Some(size) && before == now && self.is_kept()
    }

    /// Gives the picture the size of the window. Otherwise, ANGLE does that only after it showed
    /// the next one, which would have the wrong size.
    pub fn follow(&self, size: [i32; 2]) {
        if self.size() != Some(size) {
            // SAFETY: the window is current.
            unsafe { (self.wait)(CORE_NATIVE_ENGINE) };
        }
    }

    fn is_kept(&self) -> bool {
        self.ask(SWAP_BEHAVIOR) == Some(BUFFER_PRESERVED)
            || self.knows_age && self.ask(BUFFER_AGE) == Some(1)
    }

    fn size(&self) -> Option<[i32; 2]> {
        Some([self.ask(WIDTH)?, self.ask(HEIGHT)?])
    }

    fn ask(&self, what: i32) -> Option<i32> {
        let mut answer = 0;
        // SAFETY: both belong to the window that is current, and there is room for the answer.
        let answered =
            unsafe { (self.ask)((self.display)(), (self.surface)(DRAW), what, &mut answer) };
        (answered != 0).then_some(answer)
    }

    /// Shows a part of the window: how far it is from the left and from the bottom, its width and
    /// its height. Returns false if the system can only show everything.
    pub fn show(&self, [left, bottom, width, height]: [i32; 4]) -> bool {
        // SAFETY: both belong to the window that is current.
        self.show.is_some_and(|show| unsafe {
            show((self.display)(), (self.surface)(DRAW), left, bottom, width, height) != 0
        })
    }
}
