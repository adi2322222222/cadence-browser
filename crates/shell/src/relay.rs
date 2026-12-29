//! The other end of the program in `relay/`, which connects a hidden window.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::{env, thread};

use hedgewren_core::RelayNews;

use crate::mode;

/// Tests can't use the network, so they name another program.
const TEST_RELAY: &str = "HEDGEWREN_TEST_RELAY";

/// The relay, as the browser sees it. It ends when this is dropped.
pub struct Relay {
    child: Child,
    news: Receiver<RelayNews>,
    password: String,
}

impl Relay {
    /// Starts the program, which keeps what it knows about the network in `folder`. `wake` runs on another thread whenever there is news.
    pub fn start(folder: &Path, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let secret: [u8; 32] = hedgewren_vault::random();
        let password: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut child = Command::new(program()?)
            .arg(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (sender, news) = channel();
        let (Some(output), Some(input)) = (child.stdout.take(), child.stdin.as_mut()) else {
            return Err(io::Error::other("the relay has no pipes"));
        };
        // The arguments of a program are no secret, but what goes through this pipe is.
        writeln!(input, "{password}")?;
        thread::Builder::new().name("relay".to_owned()).spawn(move || {
            let lines = BufReader::new(output).lines().map_while(Result::ok);
            let mut has_ended = false;
            for news in lines.filter_map(|line| RelayNews::read(&line)) {
                has_ended |= matches!(news, RelayNews::Ended { .. });
                let _ = sender.send(news);
                wake();
            }
            if !has_ended {
                // Arti ends the program if the network says that it is too old.
                let why = "The relay stopped. It may be too old for the network.".to_owned();
                let _ = sender.send(RelayNews::Ended { why });
                wake();
            }
        })?;
        Ok(Self { child, news, password })
    }

    /// What everyone has to know who wants to use its port.
    pub fn password(&self) -> &str {
        &self.password
    }

    /// The number that the system gave it.
    pub fn process(&self) -> u32 {
        self.child.id()
    }

    pub fn take_news(&self) -> impl Iterator<Item = RelayNews> {
        self.news.try_iter()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// It is next to this program.
fn program() -> io::Result<PathBuf> {
    if let Some(program) = env::var_os(TEST_RELAY).filter(|_| mode::is_test()) {
        return Ok(program.into());
    }
    Ok(env::current_exe()?.with_file_name(format!("hedgewren-relay{}", env::consts::EXE_SUFFIX)))
}
