// Windows supervision: each job runs in a Job Object that cleanup terminates as a whole.
pub(super) use super::windows_spawn::Child;
pub(super) use std::fs::File as ChildStdout;
pub(super) use std::fs::File as ChildStderr;

use super::*;
#[cfg(test)]
use std::{
    cell::RefCell,
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::Mutex,
};
use std::{
    ffi::c_void,
    mem::size_of,
    os::windows::io::AsRawHandle,
    ptr::null_mut,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
#[cfg(test)]
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
#[cfg(test)]
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FALSE, HANDLE, TRUE},
    System::{
        Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{ResumeThread, TerminateProcess},
    },
};

static CONSOLE_FLAG: OnceLock<Arc<AtomicUsize>> = OnceLock::new();
static CONSOLE_INSTALL: OnceLock<Result<(), String>> = OnceLock::new();

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TestFailure {
    PrimaryThread,
    ExtraThread,
    Assignment,
    PostAssignment,
}

#[cfg(test)]
#[derive(Default)]
struct TestSpawnState {
    failure: Option<TestFailure>,
    wait_handle: Option<OwnedHandle>,
    extra_thread: Option<OwnedHandle>,
}

#[cfg(test)]
thread_local! {
    static TEST_SPAWN_STATE: RefCell<TestSpawnState> = RefCell::new(TestSpawnState::default());
}

#[cfg(test)]
static TEST_SPAWN_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[cfg(test)]
fn test_record_spawn(pid: u32) -> Result<(), String> {
    TEST_SPAWN_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.failure.is_some() {
            // SAFETY: the guard still owns this PID. Retain a separate wait handle
            // so tests can verify cleanup after the Child-owned handle is closed.
            let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, FALSE, pid) };
            if handle.is_null() {
                return Err(format!(
                    "retain test child handle: {}",
                    io::Error::last_os_error()
                ));
            }
            // SAFETY: OpenProcess transferred this handle; TLS also closes it on panic.
            state.wait_handle = Some(unsafe { OwnedHandle::from_raw_handle(handle) });
        }
        Ok(())
    })
}

#[cfg(test)]
fn test_take_failure(failure: TestFailure) -> bool {
    TEST_SPAWN_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.failure == Some(failure) {
            state.failure = None;
            true
        } else {
            false
        }
    })
}

#[cfg(test)]
pub(super) fn test_inject_failure(failure: TestFailure) {
    TEST_SPAWN_STATE.with(|state| state.borrow_mut().failure = Some(failure));
}

#[cfg(test)]
pub(super) fn test_take_spawn_wait_handle() -> OwnedHandle {
    TEST_SPAWN_STATE.with(|state| state.borrow_mut().wait_handle.take().unwrap())
}

#[cfg(test)]
pub(super) fn test_take_extra_thread() -> OwnedHandle {
    TEST_SPAWN_STATE.with(|state| state.borrow_mut().extra_thread.take().unwrap())
}

#[cfg(test)]
pub(in crate::execution) fn test_spawn_lock() -> &'static Mutex<()> {
    TEST_SPAWN_LOCK.get_or_init(|| Mutex::new(()))
}

unsafe extern "system" fn console_handler(control: u32) -> i32 {
    if matches!(control, CTRL_C_EVENT | CTRL_BREAK_EVENT)
        && let Some(flag) = CONSOLE_FLAG.get()
    {
        flag.store(2, std::sync::atomic::Ordering::Relaxed);
        return TRUE;
    }
    FALSE
}

pub(in crate::execution) fn install_cancellation(flag: Arc<AtomicUsize>) -> Result<(), String> {
    CONSOLE_INSTALL
        .get_or_init(|| {
            if CONSOLE_FLAG.set(flag).is_err() {
                return Err(
                    "Windows console cancellation handler already has a different flag".into(),
                );
            }
            // SAFETY: console_handler is a static function pointer and the flag is process-owned.
            if unsafe { SetConsoleCtrlHandler(Some(console_handler), TRUE) } == FALSE {
                return Err(format!(
                    "install Windows console cancellation handler: {}",
                    io::Error::last_os_error()
                ));
            }
            Ok(())
        })
        .clone()
}

#[cfg(test)]
thread_local! {
    static TEST_JOB_QUERIES: RefCell<std::collections::VecDeque<Result<u32, i32>>> = const { RefCell::new(std::collections::VecDeque::new()) };
    static TEST_JOB_TERMINATION: RefCell<Option<i32>> = const { RefCell::new(None) };
}

struct Job(HANDLE);

impl Job {
    fn create() -> Result<Self, String> {
        // SAFETY: null attributes and name request an unnamed private job.
        let handle = unsafe { CreateJobObjectW(null_mut(), std::ptr::null()) };
        if handle.is_null() {
            return Err(format!(
                "create Windows job: {}",
                io::Error::last_os_error()
            ));
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: limits is a valid structure for the selected information class.
        let set = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == FALSE {
            let error = io::Error::last_os_error();
            // SAFETY: handle was returned by CreateJobObjectW and is not shared.
            unsafe { CloseHandle(handle) };
            return Err(format!("configure Windows job: {error}"));
        }
        Ok(Self(handle))
    }

    fn active_processes(&self) -> Result<u32, String> {
        #[cfg(test)]
        if let Some(result) = TEST_JOB_QUERIES.with(|queries| queries.borrow_mut().pop_front()) {
            // Deliberately overwrite last-error even on successful queries.
            // SAFETY: SetLastError only writes this thread's last-error value.
            unsafe { windows_sys::Win32::Foundation::SetLastError(6) };
            return result.map_err(|code| {
                format!(
                    "query Windows job process count: {}",
                    io::Error::from_raw_os_error(code)
                )
            });
        }
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let mut returned = 0;
        // SAFETY: accounting points to writable storage of the documented size and the job
        // handle is owned by this value with query access.
        if unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                &mut returned,
            )
        } == FALSE
        {
            return Err(format!(
                "query Windows job process count: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(accounting.ActiveProcesses)
    }

    fn wait_empty(&self, deadline: Instant) -> Result<(), String> {
        loop {
            if self.active_processes()? == 0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("cleanup deadline expired; Windows job exit is unconfirmed and processes may remain".into());
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn terminate(&self) -> io::Result<()> {
        #[cfg(test)]
        if let Some(code) = TEST_JOB_TERMINATION.with(|failure| failure.borrow_mut().take()) {
            return Err(io::Error::from_raw_os_error(code));
        }
        // SAFETY: self.0 is a live, owned job handle.
        if unsafe { TerminateJobObject(self.0, 1) } == FALSE {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn stop(&self, deadline: Instant) -> Result<(), String> {
        if self.active_processes()? == 0 {
            return Ok(());
        }
        if let Err(termination) = self.terminate() {
            return match self.active_processes() {
                Ok(0) => Ok(()),
                Ok(_) => Err(format!("terminate Windows job: {termination}")),
                Err(query) => Err(format!("terminate Windows job: {termination}; {query}")),
            };
        }
        self.wait_empty(deadline)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE is the crash/unwind fallback for an attached child tree.
        // SAFETY: self.0 is owned by this value and is closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

pub(super) struct Supervisor {
    job: Job,
    stopped: bool,
}

impl Supervisor {
    fn stop(&mut self, deadline: Instant) -> Result<(), String> {
        if self.stopped {
            return Ok(());
        }
        self.job.stop(deadline)?;
        self.stopped = true;
        Ok(())
    }

    pub(super) fn try_wait(&mut self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        child.try_wait()
    }

    pub(super) fn wait(&mut self, child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
        wait_until(child, deadline)
    }

    pub(super) fn kill_leader(&mut self, child: &mut Child) -> io::Result<()> {
        child.kill()
    }
}

struct SpawnGuard {
    child: Option<Child>,
    job: Option<Job>,
    assigned: bool,
    cleanup_deadline: Option<Instant>,
}

impl SpawnGuard {
    fn cleanup(&mut self) -> Result<(), String> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        let deadline = *self
            .cleanup_deadline
            .get_or_insert_with(|| Instant::now() + CLEANUP_TIMEOUT);
        let stop = if self.assigned {
            match self.job.as_ref() {
                Some(job) => match job.stop(deadline) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        // Keep the leader cleanup attempt even if accounting failed. The job
                        // handle remains owned until its drop fallback closes the tree.
                        // SAFETY: child, taken from the guard above, owns this live handle.
                        let fallback =
                            unsafe { TerminateProcess(child.as_raw_handle() as HANDLE, 1) };
                        if fallback == FALSE {
                            Err(format!(
                                "{error}; terminate leader fallback: {}",
                                io::Error::last_os_error()
                            ))
                        } else {
                            Err(error)
                        }
                    }
                },
                None => Err("assigned child has no Windows job".into()),
            }
        } else {
            // The process is still suspended and outside the job at this point.
            // SAFETY: std::process::Child owns a process handle with terminate access.
            if unsafe { TerminateProcess(child.as_raw_handle() as HANDLE, 1) } == FALSE {
                let error = io::Error::last_os_error();
                match child.kill() {
                    Ok(()) => Err(format!("terminate suspended child: {error}")),
                    Err(fallback) => Err(format!(
                        "terminate suspended child: {error}; fallback: {fallback}"
                    )),
                }
            } else {
                Ok(())
            }
        };
        let wait = wait_until(&mut child, deadline)
            .map(|_| ())
            .map_err(|e| format!("reap suspended child: {e}"));
        match wait {
            Ok(()) => stop,
            Err(wait) => {
                let error = match stop {
                    Ok(()) => wait,
                    Err(stop) => format!("{stop}; {wait}"),
                };
                self.child = Some(child);
                Err(error)
            }
        }
    }

    fn fail(mut self, error: String) -> String {
        match self.cleanup() {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; cleanup failed: {cleanup}"),
        }
    }
}

impl Drop for SpawnGuard {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            let _ = writeln!(io::stderr().lock(), "spawn cleanup failed: {error}");
        }
    }
}

pub(super) fn spawn(command: &mut Command) -> Result<(Child, Supervisor), String> {
    let job = Job::create()?;
    let (child, thread) = match windows_spawn::spawn_suspended(command) {
        Ok(child) => child,
        Err(error) => return Err(format!("spawn: {error}")),
    };
    let mut guard = SpawnGuard {
        child: Some(child),
        job: Some(job),
        assigned: false,
        cleanup_deadline: None,
    };
    #[cfg(test)]
    if let Err(error) = test_record_spawn(guard.child.as_ref().unwrap().id()) {
        return Err(guard.fail(error));
    }
    #[cfg(test)]
    if test_take_failure(TestFailure::PrimaryThread) {
        return Err(guard.fail("injected primary-thread acquisition failure".into()));
    }
    #[cfg(test)]
    if test_take_failure(TestFailure::ExtraThread) {
        use windows_sys::Win32::System::Threading::{CREATE_SUSPENDED, CreateRemoteThread};

        // Reproduce an extra thread without running injected or project code. Windows
        // defers validation of the start address until execution; this thread has no
        // entry point and must remain suspended until process cleanup terminates it.
        // SAFETY: the guard owns this child, and CREATE_SUSPENDED prevents execution.
        let extra_thread = unsafe {
            CreateRemoteThread(
                guard.child.as_ref().unwrap().as_raw_handle() as HANDLE,
                std::ptr::null(),
                0,
                None,
                std::ptr::null(),
                CREATE_SUSPENDED,
                null_mut(),
            )
        };
        if extra_thread.is_null() {
            return Err(guard.fail(format!(
                "create extra suspended child thread: {}",
                io::Error::last_os_error()
            )));
        }
        // SAFETY: CreateRemoteThread returned an owned handle. Keep it for the test
        // to verify termination; OwnedHandle also closes it if an assertion panics.
        let extra_thread = unsafe { OwnedHandle::from_raw_handle(extra_thread) };
        TEST_SPAWN_STATE.with(|state| state.borrow_mut().extra_thread = Some(extra_thread));
    }
    #[cfg(test)]
    let injected_assignment_failure = test_take_failure(TestFailure::Assignment);
    #[cfg(not(test))]
    let injected_assignment_failure = false;
    let assign = if injected_assignment_failure {
        FALSE
    } else {
        // SAFETY: both handles are owned by the spawn guard and the process remains suspended.
        unsafe {
            AssignProcessToJobObject(
                guard.job.as_ref().unwrap().0,
                guard.child.as_ref().unwrap().as_raw_handle() as HANDLE,
            )
        }
    };
    if assign == FALSE {
        let error = io::Error::last_os_error();
        return Err(guard.fail(format!("assign child to Windows job: {error}")));
    }
    guard.assigned = true;
    #[cfg(test)]
    if test_take_failure(TestFailure::PostAssignment) {
        return Err(guard.fail("injected post-assignment failure".into()));
    }
    #[cfg(test)]
    if TEST_SPAWN_STATE.with(|state| state.borrow().extra_thread.is_some()) {
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        let marker = command
            .get_envs()
            .find_map(|(key, value)| (key == "SESHAT_PROJECT_MARKER").then_some(value))
            .flatten()
            .unwrap();
        assert!(
            !std::path::Path::new(marker).try_exists().unwrap(),
            "project ran before primary resume"
        );
        let mut assigned = FALSE;
        // SAFETY: the guard owns both handles and assigned is writable.
        assert_ne!(
            unsafe {
                IsProcessInJob(
                    guard.child.as_ref().unwrap().as_raw_handle(),
                    guard.job.as_ref().unwrap().0,
                    &mut assigned,
                )
            },
            FALSE
        );
        assert_eq!(
            assigned, TRUE,
            "primary resume must follow assignment to this job"
        );
    }
    // SAFETY: thread has THREAD_SUSPEND_RESUME and remains suspended until this call.
    let previous = unsafe { ResumeThread(thread.as_raw_handle()) };
    let resume_error = io::Error::last_os_error();
    drop(thread);
    if previous != 1 {
        return Err(guard.fail(if previous == u32::MAX {
            format!("resume suspended child: {resume_error}")
        } else {
            format!("resume suspended child returned unexpected count {previous}")
        }));
    }
    let child = guard.child.take().unwrap();
    let supervisor = Supervisor {
        job: guard.job.take().unwrap(),
        stopped: false,
    };
    Ok((child, supervisor))
}

pub(super) fn stop(supervisor: &mut Supervisor, deadline: Instant) -> Result<(), String> {
    supervisor.stop(deadline)
}

// Cleanup keeps the stop error: the job holds the tree, so there is nothing to settle.
pub(super) fn settle(
    _supervisor: &mut Supervisor,
    _child: &mut Child,
    stop_error: String,
    _deadline: Instant,
) -> Result<ExitStatus, String> {
    Err(stop_error)
}

// kill_tree retries the job stop once the leader has exited.
pub(super) fn recover_kill(
    supervisor: &mut Supervisor,
    child: &mut Child,
    stop_error: String,
    deadline: Instant,
) -> Result<ExitStatus, String> {
    match child
        .try_wait()
        .map_err(|e| format!("{stop_error}; observe leader: {e}"))?
    {
        Some(status) => {
            stop(supervisor, deadline)
                .map_err(|retry| format!("{stop_error}; retry cleanup: {retry}"))?;
            Ok(status)
        }
        None => Err(stop_error),
    }
}

// Nothing to wait for: stopping the job already waited until every process in it exited.
pub(in crate::execution) fn wait_for_detached_processes(_pids: &[u32]) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests;
