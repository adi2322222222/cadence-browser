# Cadence (working name)

A private, lightweight web browser for Windows, written in Rust on the [Servo](https://servo.org) engine.

> **Status: early experiment.** You can build it and look around the web with it. Pages run in a sandbox, but nobody outside this project has checked it, so don't use it for banking or important accounts.

## Goals

- **Safe:** run every website in its own locked-down process, and ship security fixes quickly.
- **Private:** block trackers, stop sites from sharing data about you, and collect nothing.
- **Fast:** load ordinary pages quickly by leaving out ads and trackers.

These are goals. The list below is what works today, and each line has a test.

## What works today

- Ads and trackers on [EasyList and EasyPrivacy](crates/blocker/lists/README.md) are blocked before they load, and the number next to the address counts them.
- Tracking codes such as `fbclid` and `utm_source` are cut out of the links you open.
- Every website opens over HTTPS. A site that can't do that doesn't open.
- An advertiser or widget that is part of several websites can't recognise you through cookies, stored data or cached files. Every website gets its own copy, and embedded ones get no cookies at all.
- A website whose certificate is wrong doesn't open, and there is no way around it.
- A file is saved only if you say so. Its name can't pretend to be a different kind of file, programs come with a warning, and Windows is told that the file is from the internet.
- Every website runs in its own process, and a widget inside it in another one. On Windows, each process is in a sandbox: [a test that plays a hacked page](crates/sandbox/tests/escape.rs) can't read or write files, use the network, start a program, reach the browser process, use the clipboard or draw on the screen.
- A page process gets only the cookies, stored data and pages of its own website. [A test with a hacked page next to a bank](crates/engine/tests/hacked_page.rs) checks that it can't read the bank's data, change the bank's title or address, draw over it, or read the clipboard.
- Scripts run without the JIT, the part of a JavaScript engine that attackers use most, and without WebAssembly. The lightning bolt next to the address turns both on for [one site that you trust](crates/engine/tests/fast_scripts.rs), and for no other site inside its pages.
- Websites don't learn the size of your screen or where your window is. The Strict setting also rounds the size of the page, and keeps the JIT off everywhere.
- Bookmarks and settings are kept in an encrypted file that only your Windows account can open. You can add a passphrase. If the file is damaged, Cadence says so and doesn't use it.
- Cookies, history and everything else a website stores are thrown away when you close the browser. If the browser is killed, the next start cleans up.
- The browser sends nothing by itself: no updates, no statistics, no suggestions while you type.

## What is missing

- Websites can still compare details such as your internet address, window size and fonts to guess that you are the same person.
- The sandbox has not been checked by outsiders. The browser process still draws pages and reads the fonts they bring along, so a mistake there could let a hacked page out. A hacked page can also swap a single picture or font in another tab.
- Choosing a file or a colour, sign-in pop-ups of websites, and screen reader support for page content.
- If a page process is killed, its page freezes until you reload it.

## What it won't do

It can't protect your bookmarks from a harmful program that you run on your own computer, because Windows opens the file for that program too.

It won't make you anonymous. If your safety depends on anonymity, use [Tor Browser](https://www.torproject.org).

## Plan

Read the [build plan](docs/PLAN.md) for the decisions, the phases, the test each phase must pass, and the first ten tasks. Phase 0 is done: these are [its results](docs/PHASE_0_RESULTS.md).

## Build it on Windows

1. Install the tools that [Servo lists for Windows](https://book.servo.org/building/windows.html): Visual Studio 2022 with the C++ tools and ATL, the Windows SDK, and LLVM. Install Rust with [rustup](https://rustup.rs). It picks the right version by itself.
2. Run this in PowerShell, in the folder of this project. The first build takes a while (about 20 minutes on GitHub's build server).

   ```powershell
   $env:AWS_LC_SYS_PREBUILT_NASM = "1"
   $env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
   cargo run --release -- https://www.rust-lang.org
   ```

To run the tests, use `cargo test --release --workspace`. The program in `target\release` needs `libEGL.dll` and `libGLESv2.dll` next to it if you move it. The [build server's steps](.github/workflows/ci.yml) show where they are.

## License

[MPL-2.0](LICENSE)
