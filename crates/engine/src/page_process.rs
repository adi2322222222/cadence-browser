//! The other half of the browser: a separate process that runs one site's pages.
//!
//! Servo starts it by running our own program again with `--content-process <token>`.

use std::panic::PanicHookInfo;

/// Returns the token if this program was started to run pages.
pub fn page_process_token(mut args: impl Iterator<Item = String>) -> Option<String> {
    args.find(|arg| arg == "--content-process")?;
    args.next()
}

/// Runs pages until the browser no longer needs this process.
pub fn run_page_process(token: String) {
    report_panics();
    servo::run_content_process(token);
}

/// Servo learns that a page crashed by reading the log, so every panic has to be logged.
pub(crate) fn report_panics() {
    std::panic::set_hook(Box::new(|info: &PanicHookInfo| {
        let message = info.payload_as_str().unwrap_or("unknown error");
        eprintln!("crash: {message} ({})", location(info));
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
        assert_eq!(token(&["cadence", "--content-process", "abc"]), Some("abc".to_owned()));
        assert_eq!(token(&["cadence", "https://example.com"]), None);
        assert_eq!(token(&["cadence", "--content-process"]), None);
    }
}
