//! The Hedgewren browser program.
//!
//! `hedgewren [address]` opens a window, with the start page if there is no address.
//! `hedgewren --check <address>...` opens each address without a window and reports whether it
//! loaded, which is what the automatic tests use.
//! `hedgewren --hidden [address]` opens a window that connects through the Tor network.
//! `hedgewren --break-in-test` plays a hacked page and shows whether it gets out.
//! `hedgewren --agent` connects an AI program to the open window. See `docs/AGENTS.md`.
//! `hedgewren do read <address>` and others like it do one thing in the open window.
//! `hedgewren --disconnect` takes the browser out of all AI programs, before someone removes it.

// Without this, Windows opens an empty console next to the browser.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod agent;
mod agent_card;
mod agent_page;
mod aside;
mod birds;
mod break_in_page;
mod bridge;
mod canvas;
mod changes;
mod check;
mod chrome;
mod command;
mod companies;
mod connection;
mod controls;
mod customise;
mod dialogs;
mod dissolve;
mod dots;
mod downloads;
mod downloads_page;
mod errands;
mod familiar;
mod fresh;
mod guest;
mod hidden;
mod history;
mod history_page;
mod icon;
mod inks;
mod keeper;
mod left;
mod look;
mod memory;
mod mode;
mod motion;
mod news;
mod parts;
mod pointer;
mod programs;
mod recent;
mod relay;
mod remote;
mod remote_page;
mod rights;
mod rules;
mod scenery;
mod settings;
mod settings_search;
mod shield;
mod sidebar;
mod start;
mod suggest;
mod tab;
mod tally;
mod thornwall;
mod tidy;
mod updates;
mod window;

#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::process::ExitCode;

use hedgewren_core::{NAME, Preset, TemporaryProfile, Url, parse_address};

use crate::memory::Memory;

fn main() -> ExitCode {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| {
            if std::env::var_os(check::REPORT_PROCESSES).is_some() {
                eprintln!("page process {}", std::process::id());
            }
            hedgewren_engine::run_page_process(token);
        });
    }
    if let Some(token) = hedgewren_sandbox::hacked_page_token(std::env::args()) {
        hedgewren_sandbox::play_hacked_page(token);
    }
    if let Some(token) = hedgewren_frontdesk::token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_frontdesk::work(token));
    }
    hedgewren_sandbox::enter_browser();

    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("hedgewren: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if let Some((flag, others)) = args.split_first()
        && flag == "--agent"
    {
        if !others.is_empty() {
            return Err("--agent takes nothing else. What agents may do is in the settings.".into());
        }
        return Ok(bridge::run());
    }
    if args == ["--break-in-test"] {
        return Ok(break_in_page::run_in_terminal());
    }
    if let Some((word, others)) = args.split_first()
        && word == command::DO
    {
        return Ok(command::run(others));
    }
    if args == ["--disconnect"] {
        programs::disconnect_all();
        return Ok(ExitCode::SUCCESS);
    }
    // Everything the engine writes goes in here. It is deleted at the end of this function.
    let profile = TemporaryProfile::create(&std::env::temp_dir().join(NAME))?;
    match args.split_first() {
        Some((flag, addresses)) if flag == "--check" => {
            let (preset, addresses) = match addresses.split_first() {
                Some((flag, others)) if flag == "--strict" => (Preset::Strict, others),
                _ => (Preset::Standard, addresses),
            };
            check::run(&parse(addresses)?, preset, profile.folder())
        }
        Some((flag, others)) if flag == hidden::FLAG => {
            #[cfg(windows)]
            let _open = show_that_a_window_is_open();
            hidden::run(others, profile.folder())
        }
        address => {
            let memory = Memory::open();
            let search = memory.contents().search;
            let url = address.map(|(address, _)| parse_address(address, search)).transpose()?;
            #[cfg(windows)]
            let _open = show_that_a_window_is_open();
            window::run(url, memory, profile.folder())?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// The setup program can put a new version in place while an AI program runs `--agent`, but not while
/// a window is open. It finds out by opening this file for writing, which fails as long as this lives.
#[cfg(windows)]
fn show_that_a_window_is_open() -> std::io::Result<File> {
    const FILE_SHARE_READ: u32 = 1;
    let folder = dirs::data_local_dir().unwrap_or_default().join(NAME);
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("window");
    if !path.exists() {
        File::create(&path)?;
    }
    File::options().read(true).share_mode(FILE_SHARE_READ).open(path)
}

fn parse(addresses: &[String]) -> Result<Vec<Url>, Box<dyn std::error::Error>> {
    if addresses.is_empty() {
        return Err("--check needs at least one address".into());
    }
    let urls: Result<_, _> = addresses.iter().map(|address| Url::parse(address)).collect();
    Ok(urls?)
}
