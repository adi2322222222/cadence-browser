//! The Cadence browser program.
//!
//! `cadence [address]` opens a window, with the start page if there is no address.
//! `cadence --check <address>...` opens each address without a window and reports whether it
//! loaded, which is what the automatic tests use.

// Without this, Windows opens an empty console next to the browser.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod check;
mod chrome;
mod controls;
mod downloads;
mod look;
mod memory;
mod rules;
mod start;
mod tab;
mod window;

use std::process::ExitCode;

use cadence_core::{TemporaryProfile, Url, parse_address};

use crate::memory::Memory;

fn main() -> ExitCode {
    if let Some(token) = cadence_engine::page_process_token(std::env::args()) {
        lock_down();
        cadence_engine::run_page_process(token);
        return ExitCode::SUCCESS;
    }

    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("cadence: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Gives up as many rights as possible before this process sees any page content.
fn lock_down() {
    for lock in cadence_sandbox::lock_down_page_process() {
        if let Err(error) = lock.result {
            eprintln!(
                "cadence: page process {}: {} failed: {error}",
                std::process::id(),
                lock.name
            );
        }
    }
    if std::env::var_os(check::REPORT_PROCESSES).is_some() {
        eprintln!("page process {}", std::process::id());
    }
}

fn run(args: Vec<String>) -> Result<ExitCode, Box<dyn std::error::Error>> {
    // Everything the engine writes goes in here. It is deleted at the end of this function.
    let profile = TemporaryProfile::create(&std::env::temp_dir().join("Cadence"))?;
    match args.split_first() {
        Some((flag, addresses)) if flag == "--check" => {
            check::run(&parse(addresses)?, profile.folder())
        }
        address => {
            let memory = Memory::open();
            let search = memory.contents().search;
            let url = address.map(|(address, _)| parse_address(address, search)).transpose()?;
            window::run(url, memory, profile.folder())?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn parse(addresses: &[String]) -> Result<Vec<Url>, Box<dyn std::error::Error>> {
    if addresses.is_empty() {
        return Err("--check needs at least one address".into());
    }
    let urls: Result<_, _> = addresses.iter().map(|address| Url::parse(address)).collect();
    Ok(urls?)
}
