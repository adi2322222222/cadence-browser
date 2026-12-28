//! The icon of the browser itself. `build.rs` puts it into the program, in all sizes.

use std::{fs, ptr};

use winit::dpi::PhysicalSize;
use winit::platform::windows::{IconExtWindows, WindowExtWindows};
use winit::window::{Icon, Window};

use crate::{mode, updates};

/// Is another one for every other picture.
const PICTURE: &str = env!("HEDGEWREN_ICON");

/// Gives Windows the icon in the sizes that it shows on this screen: 16 in the title bar, and 24 on
/// the taskbar. It would shrink any other one, which makes a small picture blurry.
pub fn show(window: &Window) {
    let icon = |size: f64| {
        let size = (size * window.scale_factor()).round() as u32;
        Icon::from_resource(1, Some(PhysicalSize::new(size, size))).ok()
    };
    window.set_window_icon(icon(16.0));
    window.set_taskbar_icon(icon(24.0));
}

/// Tells Windows once if this version has another icon. Windows keeps the icons of all programs, and
/// after an update it would go on showing the old one on the desktop.
#[expect(unsafe_code, reason = "Windows has no other way to tell it")]
pub fn tell() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    let known = mode::folder().join("icon");
    if !updates::is_installed() || fs::read_to_string(&known).is_ok_and(|text| text == PICTURE) {
        return;
    }
    // Telling it only about this program or its link changes nothing. This lets it look at all icons
    // again.
    // SAFETY: this message comes with nothing, so both addresses have to be null.
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, ptr::null(), ptr::null());
    }
    // Without the file, it only does this again at the next start.
    let _ = fs::write(known, PICTURE);
}
