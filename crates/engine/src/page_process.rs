//! The other half of the browser: a separate process that runs one site's pages.
//!
//! Servo starts it by running our own program again with `--content-process <token>`.

use std::panic::PanicHookInfo;
use std::path::Path;

use crate::media;

/// Returns the token if this program was started to run pages.
pub fn page_process_token(mut args: impl Iterator<Item = String>) -> Option<String> {
    args.find(|arg| arg == "--content-process")?;
    args.next()
}

/// Runs pages until the browser no longer needs this process.
pub fn run_page_process(token: String) {
    report_panics();
    // Servo writes files that a page unpacks from a form into the temporary folder and can leave
    // them there. A page process has no business on the disk, so give it a folder that can't exist.
    set_temporary_folder(Path::new("\0"));
    media::install();
    servo::run_content_process(token);
}

/// Sends everything that Servo stores in the temporary folder to `folder` instead.
pub(crate) fn set_temporary_folder(folder: &Path) {
    if let Err(current) = tempfile::env::override_temp_dir(folder) {
        // This would leave site data where nothing deletes it.
        assert!(current == folder, "the temporary folder is already {}", current.display());
    }
}

/// Servo learns that a page crashed by reading the log, so every panic has to be logged.
pub(crate) fn report_panics() {
    std::panic::set_hook(Box::new(|info: &PanicHookInfo| {
        let message = info.payload_as_str().unwrap_or("unknown error");
        eprintln!("crash: {message} ({})", location(info));
        // A broken film stops its player, but not the page.
        if std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with(hedgewren_media::THREAD))
        {
            return;
        }
        if !servo::should_panic_hook_suppress_termination() {
            log::error!("{message}");
        }
    }));
}

fn location(info: &PanicHookInfo) -> String {
    info.location().map_or_else(|| "unknown place".to_owned(), ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(args: &[&str]) -> Option<String> {
        page_process_token(args.iter().map(ToString::to_string))
    }

    #[test]
    fn finds_the_token_only_when_servo_passed_one() {
        assert_eq!(token(&["hedgewren", "--content-process", "abc"]), Some("abc".to_owned()));
        assert_eq!(token(&["hedgewren", "https://example.com"]), None);
        assert_eq!(token(&["hedgewren", "--content-process"]), None);
    }
}
