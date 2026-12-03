// Unix supervision: each job leads a private process group that cleanup signals as a whole.
pub(super) use std::process::{Child, ChildStderr, ChildStdout};

use super::*;
use std::{
    os::unix::process::CommandExt,
    thread,
    time::{Duration, Instant},
};

// macOS can report EPERM while an exited group is being reaped. Keep the
// read-only settlement bounded and preserve EPERM if the group remains.
const GROUP_SETTLEMENT_TIMEOUT: Duration = Duration::from_millis(100);
const GROUP_SETTLEMENT_POLL: Duration = Duration::from_millis(2);
static SPAWN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) struct Supervisor {
    pid: u32,
    stopped: bool,
    released: bool,
    #[cfg(test)]
    fail_next_stop: bool,
    #[cfg(test)]
    stop_attempts: usize,
    #[cfg(test)]
    stop_after_reap: bool,
}

impl Supervisor {
    fn new(pid: u32) -> Self {
        Self {
            pid,
            stopped: false,
            released: false,
            #[cfg(test)]
            fail_next_stop: false,
            #[cfg(test)]
            stop_attempts: 0,
            #[cfg(test)]
            stop_after_reap: false,
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        if self.stopped {
            return Ok(());
        }
        if self.released {
            return Err("cannot signal process group after releasing its leader".into());
        }
        #[cfg(test)]
        {
            self.stop_attempts += 1;
            // SAFETY: observe this child into writable storage without consuming its status.
            let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.pid,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            self.stop_after_reap |=
                result == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD);
            if self.fail_next_stop {
                self.fail_next_stop = false;
                return Err(
                    "stop owned process group: Operation not permitted (os error 1)".into(),
                );
            }
        }
        let pid = i32::try_from(self.pid)
            .ok()
            .filter(|pid| *pid > 1)
            .ok_or("invalid owned process group")?;
        // SAFETY: process_group(0) gives the child a private group whose ID is its PID.
        if unsafe { libc::kill(-pid, libc::SIGKILL) } != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(format!("stop owned process group: {error}"));
            }
        }
        self.stopped = true;
        Ok(())
    }

    fn leader_exited(&mut self) -> io::Result<bool> {
        loop {
            let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
            // SAFETY: info is writable and initialized for WNOHANG's no-status case.
            // WNOWAIT retains the child, preventing PID reuse until group cleanup.
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.pid as libc::id_t,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result == 0 {
                // SAFETY: waitid succeeded; zero initialization covers no available status.
                return Ok(unsafe { info.assume_init().si_pid() } != 0);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ECHILD) {
                // Ownership is lost if another reaper or SIGCHLD disposition consumed it.
                self.released = true;
            }
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    // Return natural exits only after group cleanup, before std::process reaps the PID.
    pub(super) fn try_wait(&mut self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        if !self.stopped && !self.released {
            if !self.leader_exited()? {
                return Ok(None);
            }
            if let Err(error) = self.stop() {
                return self
                    .settle_after_stop_error(
                        child,
                        error,
                        Instant::now() + GROUP_SETTLEMENT_TIMEOUT,
                    )
                    .map(Some)
                    .map_err(io::Error::other);
            }
        }
        child.try_wait()
    }

    pub(super) fn wait(&mut self, child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
        let result = wait_until(child, deadline);
        // A successful reap or ECHILD releases ownership. A timeout does not:
        // retain the leader so fallback cleanup can still signal the owned group.
        if result.is_ok()
            || result
                .as_ref()
                .is_err_and(|error| error.raw_os_error() == Some(libc::ECHILD))
        {
            self.released = true;
        }
        result
    }

    pub(super) fn kill_leader(&mut self, child: &mut Child) -> io::Result<()> {
        if self.released {
            return Err(io::Error::other(
                "cannot signal child after releasing its ownership",
            ));
        }
        child.kill()
    }

    fn settle_after_stop_error(
        &mut self,
        child: &mut Child,
        stop_error: String,
        cleanup_deadline: Instant,
    ) -> Result<ExitStatus, String> {
        let deadline = cleanup_deadline.min(Instant::now() + GROUP_SETTLEMENT_TIMEOUT);
        // A prior settlement may have reaped the leader. Child caches that status;
        // only the read-only group check remains, with signals still disabled.
        while !self.released
            && !self
                .leader_exited()
                .map_err(|e| format!("{stop_error}; observe leader: {e}"))?
        {
            if Instant::now() >= deadline {
                return Err(stop_error);
            }
            thread::sleep(GROUP_SETTLEMENT_POLL);
        }
        let status = self
            .wait(child, deadline)
            .map_err(|e| format!("{stop_error}; reap leader: {e}"))?;
        loop {
            if owned_group_is_gone(self.pid) {
                self.stopped = true;
                return Ok(status);
            }
            if Instant::now() >= deadline {
                return Err(stop_error);
            }
            thread::sleep(GROUP_SETTLEMENT_POLL);
        }
    }

    #[cfg(test)]
    pub(super) fn test_fail_next_stop(&mut self) {
        self.fail_next_stop = true;
    }

    #[cfg(test)]
    pub(super) fn test_stop_after_reap(&self) -> bool {
        self.stop_after_reap
    }

    #[cfg(test)]
    pub(super) fn test_stop_attempts(&self) -> usize {
        self.stop_attempts
    }
}

fn owned_group_is_gone(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    if pid <= 1 {
        return false;
    }
    // SAFETY: signal zero only probes the dedicated process group's existence.
    if unsafe { libc::kill(-pid, 0) } == 0 {
        return false;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn ignored(signal: i32) -> bool {
    // SAFETY: an all-zero sigaction is a valid value for the query to overwrite.
    let mut current: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: a null new action only reads the current disposition into `current`.
    let queried = unsafe { libc::sigaction(signal, std::ptr::null(), &mut current) };
    queried == 0 && current.sa_sigaction == libc::SIG_IGN
}

pub(in crate::execution) fn install_cancellation(flag: Arc<AtomicUsize>) -> Result<(), String> {
    // SIGHUP: a closed terminal reaches Seshat but not its jobs' own process groups.
    for signal in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        // Under nohup the hangup stays ignored, as the caller asked.
        if signal == signal_hook::consts::SIGHUP && ignored(signal) {
            continue;
        }
        signal_hook::flag::register_usize(signal, flag.clone(), signal as usize)
            .map_err(|e| format!("install cancellation handler: {e}"))?;
    }
    Ok(())
}

pub(super) fn spawn(command: &mut Command) -> Result<(Child, Supervisor), String> {
    // macOS sets close-on-exec after creating pipes; serialize launches to prevent inheritance.
    let _launch = SPAWN_LOCK
        .lock()
        .map_err(|_| "process launch lock poisoned")?;
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.process_group(0);
    let child = command.spawn().map_err(|e| format!("spawn: {e}"))?;
    let supervisor = Supervisor::new(child.id());
    Ok((child, supervisor))
}

pub(super) fn stop(supervisor: &mut Supervisor, _deadline: Instant) -> Result<(), String> {
    supervisor.stop()
}

pub(super) fn settle(
    supervisor: &mut Supervisor,
    child: &mut Child,
    stop_error: String,
    deadline: Instant,
) -> Result<ExitStatus, String> {
    supervisor.settle_after_stop_error(child, stop_error, deadline)
}

// A failed group stop during kill_tree settles the same way as during cleanup.
pub(super) fn recover_kill(
    supervisor: &mut Supervisor,
    child: &mut Child,
    stop_error: String,
    deadline: Instant,
) -> Result<ExitStatus, String> {
    settle(supervisor, child, stop_error, deadline)
}

pub(in crate::execution) fn wait_for_detached_processes(pids: &[u32]) -> Result<(), String> {
    let deadline = Instant::now() + CLEANUP_TIMEOUT;
    for &pid in pids {
        let pid = i32::try_from(pid)
            .ok()
            .filter(|pid| *pid > 0)
            .ok_or("invalid detached process PID")?;
        loop {
            // Probe only: a reused PID can delay cleanup, but must never receive a signal.
            // SAFETY: signal 0 checks that the PID exists and delivers nothing.
            if unsafe { libc::kill(pid, 0) } == -1 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    break;
                }
                return Err(format!("check detached process {pid}: {error}"));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "detached process {pid} exit is unconfirmed after cleanup deadline"
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}
