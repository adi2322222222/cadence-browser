//! Gives the Windows program its picture and its description.

fn main() {
    println!("cargo:rerun-if-changed=../../installer/hedgewren.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../installer/hedgewren.ico")
        .set("ProductName", "Hedgewren")
        .set("FileDescription", "Hedgewren")
        .compile()
        .expect("the Windows SDK has a resource compiler");
}
