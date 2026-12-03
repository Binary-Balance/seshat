// Process supervision. ManagedChild is the only type other modules use; each
// platform module supplies the same Supervisor methods and free functions.
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_spawn;

#[cfg(unix)]
use unix as native;
#[cfg(windows)]
use windows as native;

use native::{Child, ChildStderr, ChildStdout};
pub(super) use native::{install_cancellation, wait_for_detached_processes};
#[cfg(all(test, windows))]
pub(super) use windows::test_spawn_lock;

use std::{
    io::{self, Write},
    process::{Command, ExitStatus},
    sync::{Arc, atomic::AtomicUsize},
    thread,
    time::{Duration, Instant},
};

// Cleanup retries, fallback reaping and Drop share this budget.
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct ManagedChild {
    supervisor: native::Supervisor,
    child: Child,
    cleanup_deadline: Option<Instant>,
}

impl ManagedChild {
    // Runner launches always capture both outputs and receive EOF on stdin.
    // Only ordinary arguments, cwd and inherited environment edits are inputs.
    pub(super) fn spawn(command: &mut Command) -> Result<Self, String> {
        let (child, supervisor) = native::spawn(command)?;
        Ok(Self {
            supervisor,
            child,
            cleanup_deadline: None,
        })
    }

    pub(super) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub(super) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    pub(super) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.supervisor.try_wait(&mut self.child)
    }

    fn cleanup_deadline(&mut self) -> Instant {
        *self
            .cleanup_deadline
            .get_or_insert_with(|| Instant::now() + CLEANUP_TIMEOUT)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        let deadline = self.cleanup_deadline();
        self.supervisor.wait(&mut self.child, deadline)
    }

    fn kill_leader(&mut self) -> io::Result<()> {
        self.supervisor.kill_leader(&mut self.child)
    }

    fn stop_tree(&mut self) -> Result<(), String> {
        let deadline = self.cleanup_deadline();
        native::stop(&mut self.supervisor, deadline)
    }

    fn stop_tree_with_settlement(&mut self) -> Result<(), String> {
        match self.stop_tree() {
            Ok(()) => Ok(()),
            Err(error) => {
                let deadline = self.cleanup_deadline();
                native::settle(&mut self.supervisor, &mut self.child, error, deadline).map(|_| ())
            }
        }
    }

    pub(super) fn kill_tree(&mut self) -> Result<ExitStatus, String> {
        match self.stop_tree() {
            Ok(()) => self.wait().map_err(|e| e.to_string()),
            Err(error) => {
                let deadline = self.cleanup_deadline();
                native::recover_kill(&mut self.supervisor, &mut self.child, error, deadline)
            }
        }
    }

    pub(super) fn force_cleanup(&mut self) -> Result<(), String> {
        let mut errors = Vec::new();
        if let Err(error) = self.stop_tree_with_settlement() {
            errors.push(format!("stop tree: {error}"));
            if let Err(error) = self.kill_leader() {
                errors.push(format!("terminate leader fallback: {error}"));
            }
        }
        if let Err(error) = self.wait().map(|_| ()).map_err(|e| e.to_string()) {
            errors.push(format!("reap leader: {error}"));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if let Err(error) = self.force_cleanup() {
            let _ = writeln!(io::stderr().lock(), "managed child cleanup failed: {error}");
        }
    }
}

fn wait_until(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "cleanup deadline expired; child exit is unconfirmed and processes may remain",
            ));
        }
        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod cleanup_tests;
#[cfg(all(test, unix))]
mod unix_tests;
#[cfg(all(test, windows))]
mod windows_tests;
