/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::process::Child;

use crossbeam_channel::{Receiver, Select};
use log::{debug, warn};
use servo_base::generic_channel::SendError;

pub enum Process {
    Unsandboxed(Child),
    Sandboxed(u32),
    /// Hedgewren patch 5
    #[cfg(target_os = "windows")]
    Contained(hedgewren_sandbox::PageProcess),
}

impl Process {
    fn pid(&self) -> u32 {
        match self {
            Self::Unsandboxed(child) => child.id(),
            Self::Sandboxed(pid) => *pid,
            #[cfg(target_os = "windows")]
            Self::Contained(process) => process.id(),
        }
    }

    fn wait(&mut self) {
        match self {
            Self::Unsandboxed(child) => {
                let _ = child.wait();
            },
            Self::Sandboxed(_pid) => {
                // TODO: use nix::waitpid() on supported platforms.
                warn!("wait() is not yet implemented for sandboxed processes.");
            },
            #[cfg(target_os = "windows")]
            Self::Contained(process) => {
                if let Err(error) = process.wait() {
                    warn!("Waiting for a page process failed: {error}");
                }
            },
        }
    }
}

type ProcessReceiver = Receiver<Result<(), SendError>>;

pub(crate) struct ProcessManager {
    processes: Vec<(Process, ProcessReceiver)>,
}

impl ProcessManager {
    pub fn new() -> Self {
        Self { processes: vec![] }
    }

    pub fn add(&mut self, receiver: ProcessReceiver, process: Process) {
        debug!("Adding process pid={}", process.pid());
        self.processes.push((process, receiver));
    }

    pub fn register<'a>(&'a self, select: &mut Select<'a>) {
        for (_, receiver) in &self.processes {
            select.recv(receiver);
        }
    }

    pub fn receiver_at(&self, index: usize) -> &ProcessReceiver {
        let (_, receiver) = &self.processes[index];
        receiver
    }

    #[servo_tracing::instrument(skip_all)]
    pub fn remove(&mut self, index: usize) {
        let (mut process, _) = self.processes.swap_remove(index);
        debug!("Removing process pid={}", process.pid());
        // Hedgewren patch 8: page processes don't know the memory profiler, so there is nothing to
        // take back.
        process.wait();
    }
}
