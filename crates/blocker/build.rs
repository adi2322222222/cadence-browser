//! Turns the block lists into the form the blocker loads, so that the browser starts faster.

use std::path::Path;
use std::{env, fs};

use adblock::lists::{FilterSet, ParseOptions, RuleTypes};

fn main() {
    let mut rules = FilterSet::new(false);
    for list in ["lists/easylist.txt", "lists/easyprivacy.txt"] {
        println!("cargo::rerun-if-changed={list}");
        let text = fs::read_to_string(list).expect("the block list should be readable");
        // The other rules hide leftover boxes on a page. Hedgewren doesn't do that yet.
        let options = ParseOptions { rule_types: RuleTypes::NetworkOnly, ..Default::default() };
        rules.add_filter_list(text, options);
    }
    let folder = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let engine = adblock::Engine::new_with_filter_set(rules);
    fs::write(Path::new(&folder).join("rules.dat"), engine.serialize())
        .expect("the finished rules should be writable");
}
