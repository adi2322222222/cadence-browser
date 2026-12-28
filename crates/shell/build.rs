//! Gives the Windows program its picture and its description.

fn main() {
    println!("cargo:rerun-if-changed=../../installer/hedgewren.ico");
    println!("cargo:rerun-if-changed=../../installer/hedgewren-dev.ico");
    println!("cargo:rerun-if-env-changed=HEDGEWREN_DEV");
    #[cfg(windows)]
    let (name, icon) = match std::env::var_os("HEDGEWREN_DEV") {
        Some(_) => ("Hedgewren Dev", "../../installer/hedgewren-dev.ico"),
        None => ("Hedgewren", "../../installer/hedgewren.ico"),
    };
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon(icon)
        .set("ProductName", name)
        .set("FileDescription", name)
        .compile()
        .expect("the Windows SDK has a resource compiler");
}
