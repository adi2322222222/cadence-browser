# Changes we carry on top of Servo

Every entry has to be re-applied and re-tested on each Servo release, so this list stays short. The [build plan](PLAN.md) allows ten before version 1.0. Delete an entry as soon as Servo ships the same fix.

The numbers are the ones in the plan. Servo doesn't accept AI-written code, so never send any of these upstream.

## 1. SpiderMonkey 153.9

- **Where:** `third_party/mozjs`, switched on by `[patch.crates-io]` in `Cargo.toml`.
- **Why:** Servo 0.9.0 insists on `mozjs` 0.28.0, which contains SpiderMonkey 153.8. Mozilla's security update of 8 December is in 153.9.
- **What changed:** this is the published source of `mozjs` 0.29.1 with its version number set to 0.28.0. The benchmarks, examples and tests are left out.
- **Delete it when:** the Servo release we use requires `mozjs` 0.29.1 or newer.

### How to move to a newer engine

This is also the routine for an emergency security fix.

1. Find the newest `mozjs` on [crates.io](https://crates.io/crates/mozjs/versions) and the SpiderMonkey version it contains (its `mozjs_sys` dependency).
2. Download it: `curl -L https://static.crates.io/crates/mozjs/mozjs-VERSION.crate | tar xz`.
3. Replace `third_party/mozjs/src` with its `src` folder.
4. In `third_party/mozjs/Cargo.toml`, set `mozjs_sys` to the version from step 1. Copy any other dependency changes. Leave `version` as the one Servo requires.
5. Run `cargo update -p mozjs_sys`, then build and run the tests.

If Servo no longer compiles against the new source, the engine's interface changed. Keep the old `src` folder and change only the `mozjs_sys` version.

## 6. A crash and a freeze when closing

- **Where:** `third_party/ipc-channel`, switched on by `[patch.crates-io]` in `Cargo.toml`.
- **Why:** the browser and its page processes talk through `ipc-channel`. Version 0.23.2 has two faults:
  - On Windows it ends the whole program with an error if it closes while a message has arrived that nobody has read yet. Servo's own tests [run into this too](https://github.com/servo/servo/issues/37187).
  - A big message, such as a drawn page, goes through a pipe of its own. If the browser closes the tab before it reads the message, nobody closes that pipe. The page process then waits forever, and the browser waits forever for the page process. This happens on Linux too.
- **What changed:** three places in `src/platform`, marked "Cadence patch 6". For the crash, an `if` in `issue_async_cancel` for Windows. For the freeze on Windows, `BigDataSender`, which checks ten times a second whether the other side still listens and gives up if it doesn't. For the freeze on Linux, one line in `send` that closes the sender's own copy of the pipe's receiving end. The macOS part, benchmarks and tests are left out. Our own tests are in `crates/sandbox/tests/closing_channels.rs`.
- **Still to come:** on Windows, a pipe that is itself part of an unread message still stays open, so `cadence --check` can freeze after it has reported its results. Phase 4 replaces the way pipes are passed on, which also ends this.
- **Delete it when:** those tests pass on Windows with the published version and safe handle passing is no longer needed.
