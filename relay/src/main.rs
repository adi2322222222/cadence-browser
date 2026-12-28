//! The relay of a hidden window: `hedgewren-relay <folder>`.
//!
//! It carries every connection of that window through the Tor network, so that websites see the address
//! of a relay there instead of this computer's. It is a program of its own for three reasons. The library
//! ends the whole program if the network says that it is too old, which must not close a window. The
//! window never needs a way to the internet that goes around the network, so it can refuse all of them.
//! And 180 further packages stay out of the program that knows the pages and the passwords.
//!
//! The browser starts it, tells it a password, and hears on which port it listens. It ends as soon as
//! the browser does.

// Without this, Windows opens an empty console next to the browser.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod socks;
mod tor;

use std::io::{self, Read, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::{env, thread};

use hedgewren_core::RelayNews;
use tokio::net::TcpListener;
use tor::Tor;

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(folder), None) = (args.next().map(PathBuf::from), args.next()) else {
        eprintln!("hedgewren: the relay takes the folder for its files and nothing else");
        return ExitCode::FAILURE;
    };
    let mut password = String::new();
    // Byte by byte, so that nothing of what follows is lost.
    for byte in io::stdin().lock().bytes().map_while(Result::ok) {
        if byte == b'\n' {
            break;
        }
        password.push(byte.into());
    }
    if password.is_empty() {
        return ExitCode::FAILURE;
    }
    // Nothing else ever arrives. Once the pipe is gone, so is the browser.
    thread::spawn(|| {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(0);
    });

    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    let ended = match runtime {
        Ok(runtime) => runtime.block_on(carry(&folder, password)),
        Err(error) => Err(error.into()),
    };
    if let Err(error) = ended {
        tell(RelayNews::Ended { why: error.to_string() });
    }
    ExitCode::FAILURE
}

async fn carry(folder: &Path, password: String) -> Result<(), Box<dyn std::error::Error>> {
    // Another one may be there already.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    prepare(folder)?;
    let tor = Arc::new(Tor::new(folder)?);
    tor.join(tell).await;
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    tell(RelayNews::Open { port: door.local_addr()?.port() });
    socks::serve(door, password, tor).await;
    Ok(())
}

/// Only this person may look into the folder.
fn prepare(folder: &Path) -> io::Result<()> {
    let mut maker = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.recursive(true).create(folder)
}

fn tell(news: RelayNews) {
    let mut output = io::stdout().lock();
    let _ = writeln!(output, "{news}").and_then(|()| output.flush());
}
