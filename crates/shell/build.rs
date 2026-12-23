//! Gives the Windows program its picture and its description.

fn main() {
    println!("cargo:rerun-if-changed=../../installer/cadence.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../installer/cadence.ico")
        .set("ProductName", "Cadence")
        .set("FileDescription", "Cadence")
        .compile()
        .expect("the Windows SDK has a resource compiler");
}
