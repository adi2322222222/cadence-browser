//! Gives the Windows program its picture and its description.

use std::hash::{DefaultHasher, Hash, Hasher};

fn main() {
    println!("cargo:rerun-if-changed=../../installer/hedgewren.ico");
    println!("cargo:rerun-if-changed=../../installer/hedgewren-dev.ico");
    println!("cargo:rerun-if-env-changed=HEDGEWREN_DEV");
    #[cfg_attr(not(windows), expect(unused_variables))]
    let (name, icon) = match std::env::var_os("HEDGEWREN_DEV") {
        Some(_) => ("Hedgewren Dev", "../../installer/hedgewren-dev.ico"),
        None => ("Hedgewren", "../../installer/hedgewren.ico"),
    };
    // With this, `app_icon.rs` notices that the picture is another one than before.
    let mut number = DefaultHasher::new();
    std::fs::read(icon).expect("the icon is in the repository").hash(&mut number);
    println!("cargo:rustc-env=HEDGEWREN_ICON={:x}", number.finish());
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon(icon)
        .set("ProductName", name)
        .set("FileDescription", name)
        .compile()
        .expect("the Windows SDK has a resource compiler");
}
