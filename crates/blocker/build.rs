//! Packs the block lists that come with the browser, so that it starts faster.

use std::path::Path;
use std::{env, fs};

#[path = "src/css.rs"]
mod css;
#[path = "src/pack.rs"]
mod pack;

fn main() {
    let folder = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let folder = Path::new(&folder);
    println!("cargo::rerun-if-changed=src/css.rs");
    println!("cargo::rerun-if-changed=src/pack.rs");
    let read = |list: &str| {
        // This one only counts while it is fresh.
        if list == pack::PASSING {
            return Ok(String::new());
        }
        let path = format!("lists/{list}.txt");
        println!("cargo::rerun-if-changed={path}");
        fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))
    };
    // These lists are signed together with the browser.
    let packed = pack::pack(read, |_| true).expect("the block lists should be readable");
    for (shelf, rules) in &packed.shelves {
        fs::write(folder.join(format!("{shelf}.rules")), rules)
            .expect("the finished rules should be writable");
    }
    for (name, lines) in [
        ("hidden", &packed.hidden),
        ("strict-hidden", &packed.strict_hidden),
        ("powerful", &packed.powerful),
        ("ways", &packed.ways),
    ] {
        fs::write(folder.join(name), lines).expect("the finished lines should be writable");
    }
    // When these copies of the lists were made. Fresh ones have to be newer.
    println!("cargo::rerun-if-changed=lists/MADE");
    let made = fs::read_to_string("lists/MADE").expect("lists/MADE says when the lists were made");
    println!("cargo::rustc-env=HEDGEWREN_LISTS_MADE={}", made.trim());
}
