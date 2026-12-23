//! The Cadence browser program.
//!
//! `cadence [address]` opens a window. `cadence --check <address>...` opens each address
//! without a window and reports whether it loaded, which is what the automatic tests use.

mod check;
mod window;

use std::process::ExitCode;

use cadence_engine::Url;

const START_PAGE: &str = "https://servo.org/";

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
    if let Some((flag, addresses)) = args.split_first()
        && flag == "--check"
    {
        return check::run(&parse(addresses)?);
    }
    let address = args.first().map_or(START_PAGE, String::as_str);
    window::run(Url::parse(address)?)?;
    Ok(ExitCode::SUCCESS)
}

fn parse(addresses: &[String]) -> Result<Vec<Url>, Box<dyn std::error::Error>> {
    if addresses.is_empty() {
        return Err("--check needs at least one address".into());
    }
    let urls: Result<_, _> = addresses.iter().map(|address| Url::parse(address)).collect();
    Ok(urls?)
}
