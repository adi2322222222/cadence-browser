# Cadence (working name)

A private, lightweight web browser for Windows, written in Rust on the [Servo](https://servo.org) engine.

> **Status: early experiment.** You can build it and open a page, and that is all so far. Pages run in their own processes with a few Windows locks, but that is not a full sandbox, so don't use it for banking or important accounts.

## Goals

- **Safe:** run every website in its own locked-down process, and ship security fixes quickly.
- **Private:** block trackers, stop sites from sharing data about you, and collect nothing.
- **Fast:** load ordinary pages quickly by leaving out ads and trackers.

These are goals, not features that exist today. Each one will be claimed only once a test proves it.

## What it won't do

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
