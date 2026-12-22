//! The settings every Cadence engine starts with. Callers can't change them.

use servo::{Opts, Preferences};

pub(crate) fn options() -> Opts {
    Opts {
        // Each site runs in its own process. Without this, one hacked page could read
        // everything the browser knows.
        multiprocess: true,
        // A page that crashes must not take the whole browser with it.
        hard_fail: false,
        // Without a folder, Servo keeps site data in memory or in a temporary folder that it
        // deletes when the browser closes.
        config_dir: None,
        temporary_storage: true,
        ..Opts::default()
    }
}

pub(crate) fn preferences() -> Preferences {
    Preferences {
        // About half of the serious bugs in Firefox's JavaScript engine in 2026 involved the
        // JIT or WebAssembly. This switches both off, and the page process then forbids new
        // machine code altogether.
        js_disable_jit: true,
        ..Preferences::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_run_in_their_own_processes_without_a_jit() {
        assert!(options().multiprocess);
        assert!(preferences().js_disable_jit);
    }
}
