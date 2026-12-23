//! There are two builds. Hedgewren is for everyone. Hedgewren Dev has the newest work, for trying it
//! out. Both can be installed on the same computer, so each has its own data, updates and icon.

/// Whether this is Hedgewren Dev. `HEDGEWREN_DEV` is set while that is built.
pub const IS_DEV: bool = option_env!("HEDGEWREN_DEV").is_some();
/// The name that people see, and the name of the folder with the data. `installer/hedgewren.iss`
/// and `crates/shell/build.rs` have the same two names.
pub const NAME: &str = if IS_DEV { "Hedgewren Dev" } else { "Hedgewren" };
