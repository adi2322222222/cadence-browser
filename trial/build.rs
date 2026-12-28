fn main() {
    println!("cargo:rerun-if-env-changed=TRIAL_ICON");
    winresource::WindowsResource::new().set_icon(&std::env::var("TRIAL_ICON").unwrap()).compile().unwrap();
}
