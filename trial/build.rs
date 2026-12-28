use std::hash::{DefaultHasher, Hash, Hasher};
fn main() {
    println!("cargo:rerun-if-env-changed=TRIAL_ICON");
    let icon = std::env::var("TRIAL_ICON").unwrap();
    let mut number = DefaultHasher::new();
    std::fs::read(&icon).unwrap().hash(&mut number);
    println!("cargo:rustc-env=HEDGEWREN_ICON={:x}", number.finish());
    winresource::WindowsResource::new().set_icon(&icon).compile().unwrap();
}
