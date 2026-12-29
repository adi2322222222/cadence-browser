//! The settings every Hedgewren engine starts with. Callers can't change them.

use servo::{Opts, Preferences};

pub(crate) fn options() -> Opts {
    Opts {
        // Each site runs in its own process. Without this, one hacked page could read
        // everything the browser knows.
        multiprocess: true,
        // A page that crashes must not take the whole browser with it.
        hard_fail: false,
        // Without a folder, Servo keeps cookies and most site data in memory. It writes the rest
        // to the temporary folder that `Engine::start` sets.
        config_dir: None,
        temporary_storage: true,
        ..Opts::default()
    }
}

pub(crate) fn preferences() -> Preferences {
    Preferences {
        // About half of the serious bugs in Firefox's JavaScript engine in 2026 involved the
        // JIT or WebAssembly. This switches both off, and the page process then forbids new
        // machine code altogether. The person can allow both for a site, and its process then
        // gets another value (`Engine::allow_fast_scripts`).
        js_disable_jit: true,

        // Websites hear the language of the computer, which says a lot about where someone is.
        intl_locale_override: if hedgewren_gate::is_hidden() { "en-US" } else { "" }.to_owned(),

        // Every address opens over HTTPS, apart from programs on this computer.
        network_enforce_tls_enabled: true,
        network_enforce_tls_localhost: false,
        // An empty path means that Servo keeps no copies of pages on disk.
        network_http_disk_cache: String::new(),
        network_local_directory_listing_enabled: false,

        // Every page that someone can go back to stays in memory, and each website needs a process
        // of its own. Servo keeps 20 of them in every tab. Pages from longer ago load again.
        session_history_max_length: 3,
        // How many files the browser keeps in memory, however big they are. Servo keeps 5,000.
        network_http_cache_size: 1000,

        // How much memory the scripts of a page may use before the page process tidies up, in percent
        // of what they needed the last time. Servo waits for up to 300, and a page that loads big
        // files then kept more than twice as much. With these, scripts were as fast as before.
        js_mem_gc_high_frequency_heap_growth_max: 150,
        js_mem_gc_high_frequency_heap_growth_min: 120,
        js_mem_gc_low_frequency_heap_growth: 120,

        // The "Copy" buttons of websites need this. `clipboard.rs` decides when a page may copy, and
        // no page reads what the person copied elsewhere.
        dom_async_clipboard_enabled: true,

        // Servo leaves these off, because they are new there. Without the first one, websites that
        // wait until something is on the screen stay empty. Without the second one, bold text looks
        // like any other where a font has its weights in one file. Without the third one, image
        // containers that size themselves with `aspect-ratio` collapse or overflow.
        dom_intersection_observer_enabled: true,
        layout_css_font_variations_enabled: true,
        layout_css_aspect_ratio_enabled: true,
        layout_css_columns_enabled: true,

        // Parts of a page that go by the size of the box around them, such as the pictures on
        // GitHub's front page. Servo knows the words, but its layout doesn't. Ours does (engine
        // patch 27).
        layout_css_container_queries_enabled: true,

        // Style sheets that scripts make, and the blurred bars at the top of many websites.
        dom_adoptedstylesheet_enabled: true,
        dom_web_animations_enabled: true,
        dom_fontface_enabled: true,
        // Menus and dialogs are placed with it (engine patch 33).
        dom_visual_viewport_enabled: true,
        layout_css_backdrop_filter_enabled: true,
        // Words on a coloured background that shows only through the letters (engine patch 33).
        layout_css_webkit_text_fill_color_enabled: true,

        // Keep post-load background timers responsive enough for SPAs (Servo's default is 1000 ms)
        // while stopped animations keep idle background tabs light on CPU.
        js_timers_minimum_duration: 100,
        // Scale layout parallelism with CPU cores instead of Servo's hardcoded 3 threads.
        layout_threads: std::thread::available_parallelism()
            .map_or(4, |count| count.get().clamp(3, 8)) as u64,

        // Each picture needs a number, and a page asks for so many of them at a time. Icons that find
        // one are drawn at once, so that they don't flicker when all of them change their colour.
        image_key_batch_size: 100,

        // Pages can't ask about devices or places. Most of these are off in Servo already. They are
        // listed so that an upgrade can't switch one on unnoticed.
        devtools_server_enabled: false,
        dom_bluetooth_enabled: false,
        dom_gamepad_enabled: false,
        dom_geolocation_enabled: false,
        dom_notification_enabled: false,
        dom_webrtc_enabled: false,
        dom_webxr_enabled: false,

        // Nothing keeps these separate for every website yet. `hedgewren-gate` doesn't let their
        // messages through either.
        dom_cookiestore_enabled: false,
        dom_indexeddb_enabled: false,
        dom_serviceworker_enabled: false,
        dom_storage_manager_api_enabled: false,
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
