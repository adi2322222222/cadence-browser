/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::process::Child;

use crossbeam_channel::{Receiver, Select};
use log::{debug, warn};
use servo_base::generic_channel::SendError;
use servo_base::id::ScriptEventLoopId;

pub enum Process {
    Unsandboxed(Child),
    Sandboxed(u32),
    /// Hedgewren patch 5
    #[cfg(target_os = "windows")]
    Contained(hedgewren_sandbox::PageProcess),
}

impl Process {
    /// Hedgewren patch 8: public, so that the gate can hear it.
    pub(crate) fn pid(&self) -> u32 {
        match self {
            Self::Unsandboxed(child) => child.id(),
            Self::Sandboxed(pid) => *pid,
            #[cfg(target_os = "windows")]
            Self::Contained(process) => process.id(),
        }
    }

    /// Hedgewren patch 5: ends it without asking. Returns whether that is possible.
    fn end(&mut self) -> bool {
        let result = match self {
            Self::Unsandboxed(child) => child.kill(),
            Self::Sandboxed(_) => return false,
            #[cfg(target_os = "windows")]
            Self::Contained(process) => process.end(),
        };
        if let Err(error) = &result {
            warn!("Ending a page process failed: {error}");
        }
        result.is_ok()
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
    /// Hedgewren patch 5: with the pages that run there, if there are some.
    processes: Vec<(Process, ProcessReceiver, Option<ScriptEventLoopId>)>,
}

impl ProcessManager {
    pub fn new() -> Self {
        Self { processes: vec![] }
    }

    pub fn add(
        &mut self,
        receiver: ProcessReceiver,
        process: Process,
        event_loop: Option<ScriptEventLoopId>,
    ) {
        debug!("Adding process pid={}", process.pid());
        self.processes.push((process, receiver, event_loop));
    }

    /// Hedgewren patch 5: ends the process of these pages without asking. It goes away like one that
    /// ended by itself. Returns whether that is possible.
    pub fn end(&mut self, event_loop: ScriptEventLoopId) -> bool {
        let mut processes = self.processes.iter_mut();
        processes
            .find(|(.., other)| *other == Some(event_loop))
            .is_some_and(|(process, ..)| process.end())
    }

    pub fn register<'a>(&'a self, select: &mut Select<'a>) {
        for (_, receiver, _) in &self.processes {
            select.recv(receiver);
        }
    }

    pub fn receiver_at(&self, index: usize) -> &ProcessReceiver {
        let (_, receiver, _) = &self.processes[index];
        receiver
    }

    #[servo_tracing::instrument(skip_all)]
    pub fn remove(&mut self, index: usize) {
        let (mut process, ..) = self.processes.swap_remove(index);
        debug!("Removing process pid={}", process.pid());
        // Hedgewren patch 8: page processes only know the memory profiler in their gate, which ends with
        // them, so there is nothing to take back.
        // Hedgewren patch 5: its pages are gone, but a shared worker of them keeps it alive. All pages
        // of all tabs wait here, so nobody may take their time.
        process.end();
        process.wait();
    }
}
