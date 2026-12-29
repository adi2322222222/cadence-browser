# Broken input, millions of times

Each program here takes some bytes, gives them to code that reads what strangers send, and checks what comes out. A machine ([cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)) runs it thousands of times in a second, and changes the bytes so that they reach parts of the code that no input reached before.

| Program | What it sends | What must hold |
|---|---|---|
| `network` | what a hacked page process asks the network for | It gets only what its own website may have ([`fuzz.rs`](../crates/gate/src/fuzz.rs)) |
| `storage` | what a hacked page process asks the storage for | the same |
| `font` | a font from a website | What comes out is a good font |
| `film` | a video or a sound from a website | Reading it ends, and gives no more than was in it |
| `pieces` | the same, but handed over in pieces and at a place that the website chooses | the same |
| `decoder` | the same as `film`, and unpacks it | It ends and doesn't fill the memory. A decoder may stop in the middle, because the player catches that |
| `certificate` | the certificate of a website | It counts only with real receipts of public logs |
| `names` | an answer about a name | It ends, and reads nothing beyond the answer |
| `page` | a page that the browser reads without the engine | Links lead only to websites |
| `filter_rule` | a block list whose owner turned bad | It can only hide and block |
| `visitor` | what a stranger sends to the front desk of remote agents | A way in goes only to a program that we know, and the browser gets single lines ([`lib.rs`](../crates/frontdesk/src/lib.rs)) |
| `address` | something typed into the search bar | It never opens a file or a script |
| `file_name` | names for a download | It is one plain name without tricks |

All of them also fail if the program stops, if a number gets too big, or if one input takes very long.

## How to run it

It works on Linux and needs a nightly Rust with its source, only for these programs:

```sh
rustup toolchain install nightly-2026-12-15 --component rust-src
cargo install --locked cargo-fuzz@0.13.2
fuzz/run.sh            # each one for a minute
fuzz/run.sh network 3600
```

`fuzz/start` has the inputs that they begin with. `network` and `storage` make theirs from Servo's own messages. What they find on the way goes to `fuzz/corpus`, so the next run goes on from there. If one fails, cargo-fuzz writes the input to `fuzz/artifacts` and says how to run it again. Fix the code, and add a usual test with a readable version of that input.
