// Bounded process jobs for captured projects and proof sessions. No shell interpretation.
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::fd::AsRawFd as PipeHandle;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as PipeHandle;
use std::{
    io::{self, Read},
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

/// How one job's process ended. `json` gives the fields the report shows.
pub(super) struct JobOutcome {
    /// False only when cancellation arrived before the process was started.
    started: bool,
    pub(super) exit: Option<i32>,
    error: Option<String>,
    pub(super) cleanup_error: Option<String>,
    pub(super) cancelled: bool,
    pub(super) timed_out: bool,
    pub(super) output_truncated: bool,
    pub(super) pipe_error: Option<String>,
    pub(super) ms: f64,
    /// A bounded prefix of both output streams. Passing jobs drop it.
    pub(super) diagnostic: Option<String>,
}

impl JobOutcome {
    fn not_started() -> Self {
        Self {
            started: false,
            exit: None,
            error: None,
            cleanup_error: None,
            cancelled: true,
            timed_out: false,
            output_truncated: false,
            pipe_error: None,
            ms: 0.0,
            diagnostic: None,
        }
    }

    /// The process was not cancelled, and no part of it can remain.
    pub(super) fn is_clean(&self) -> bool {
        !self.cancelled
            && self.error.is_none()
            && self.pipe_error.is_none()
            && self.cleanup_error.is_none()
    }

    pub(super) fn json(&self) -> Value {
        if !self.started {
            // Nothing ran, so only cancellation and a later cleanup failure are known.
            let mut value = json!({"cancelled":true,"exit":null,"ms":0});
            if let Some(error) = &self.cleanup_error {
                value["cleanupError"] = json!(error);
            }
            return value;
        }
        let mut value = json!({"exit":self.exit,"error":self.error,
            "cleanupError":self.cleanup_error,"cancelled":self.cancelled,
            "timedOut":self.timed_out,"outputTruncated":self.output_truncated,
            "pipeError":self.pipe_error,"ms":self.ms});
        if let Some(diagnostic) = &self.diagnostic {
            value["diagnostic"] = json!(diagnostic);
        }
        value
    }

    /// A process that exited 1, or reached its deadline.
    #[cfg(test)]
    pub(super) fn example(timed_out: bool) -> Self {
        Self {
            started: true,
            exit: (!timed_out).then_some(1),
            error: None,
            cleanup_error: None,
            cancelled: false,
            timed_out,
            output_truncated: false,
            pipe_error: None,
            ms: 1.0,
            diagnostic: None,
        }
    }

    /// Test evidence written in the report's shape: takes the job fields out
    /// of `details`, with absent ones meaning a clean exit.
    #[cfg(test)]
    pub(super) fn take_from(details: &mut Value) -> Self {
        let mut take = |key: &str| {
            details
                .as_object_mut()
                .and_then(|fields| fields.remove(key))
                .unwrap_or(Value::Null)
        };
        let text = |value: Value| value.as_str().map(str::to_owned);
        Self {
            started: true,
            exit: take("exit").as_i64().map(|code| code as i32),
            error: text(take("error")),
            cleanup_error: text(take("cleanupError")),
            cancelled: take("cancelled") == true,
            timed_out: take("timedOut") == true,
            output_truncated: take("outputTruncated") == true,
            pipe_error: text(take("pipeError")),
            ms: take("ms").as_f64().unwrap_or(0.0),
            diagnostic: text(take("diagnostic")),
        }
    }
}

const STREAM_LIMIT: usize = 2 * 1024 * 1024;
const DRAIN_TIMEOUT: Duration = Duration::from_millis(500);
const CANCELLATION_OBSERVATION_TIMEOUT: Duration = Duration::from_millis(100);

fn interruption_signal(status: &ExitStatus) -> Option<usize> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::STATUS_CONTROL_C_EXIT;
        (status.code() == Some(STATUS_CONTROL_C_EXIT)).then_some(2)
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .signal()
            .filter(|signal| matches!(*signal, libc::SIGINT | libc::SIGTERM | libc::SIGHUP))
            .map(|signal| signal as usize)
    }
}

fn cancelled_exit(status: &ExitStatus, cancellation_signal: &mut impl FnMut() -> usize) -> bool {
    let Some(signal) = interruption_signal(status) else {
        return false;
    };
    // Console handlers run independently in each process, so the child's status
    // can precede the host's flag. Never infer cancellation from an exit alone.
    let deadline = Instant::now() + CANCELLATION_OBSERVATION_TIMEOUT;
    loop {
        let observed = cancellation_signal();
        if observed != 0 {
            return observed == signal;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

// One reader owns each pipe. Polling keeps partial output available and lets us close
// our read handles even when a detached descendant retains a write handle.
struct Output<P> {
    pipe: Option<P>,
    bytes: Vec<u8>,
    truncated: bool,
    error: Option<String>,
}

impl<P: Read + PipeHandle> Output<P> {
    fn new(pipe: P) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let fd = pipe.as_raw_fd();
            // SAFETY: fd is the live, exclusively owned read end of this output pipe.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags == -1
                || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self {
            pipe: Some(pipe),
            bytes: Vec::new(),
            truncated: false,
            error: None,
        })
    }

    fn drain(&mut self) {
        let mut buffer = [0; 16384];
        // Busy writers must yield to deadline and cancellation checks between batches.
        for _ in 0..16 {
            let Some(pipe) = self.pipe.as_mut() else {
                break;
            };
            match read_available(pipe, &mut buffer) {
                Ok(0) => {
                    self.pipe = None;
                }
                Ok(count) => {
                    let retained = count.min(STREAM_LIMIT - self.bytes.len());
                    self.bytes.extend_from_slice(&buffer[..retained]);
                    self.truncated |= retained < count;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.error = Some(error.to_string());
                    self.pipe = None;
                }
            }
        }
    }

    fn finish(&mut self) {
        if self.pipe.take().is_some() {
            self.error = Some("output pipe did not close after stopping the process tree".into());
        }
    }
}

#[cfg(unix)]
fn read_available(pipe: &mut (impl Read + PipeHandle), buffer: &mut [u8]) -> io::Result<usize> {
    pipe.read(buffer)
}

#[cfg(windows)]
fn read_available(pipe: &mut (impl Read + PipeHandle), buffer: &mut [u8]) -> io::Result<usize> {
    use windows_sys::Win32::{Foundation::ERROR_BROKEN_PIPE, System::Pipes::PeekNamedPipe};
    let mut available = 0;
    // SAFETY: the handle is a live pipe read end, and available is writable. With
    // one reader, bytes observed here remain available for the following read.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        )
    } == 0
    {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
            Ok(0)
        } else {
            Err(error)
        };
    }
    if available == 0 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let count = buffer.len().min(available as usize);
    pipe.read(&mut buffer[..count])
}

pub(super) fn run(command: &mut Command, timeout: Duration) -> Result<JobOutcome, String> {
    run_with_stdout(command, timeout).map(|(result, _)| result)
}

pub(super) fn run_with_stdout(
    command: &mut Command,
    timeout: Duration,
) -> Result<(JobOutcome, Vec<u8>), String> {
    if super::cancellation_signal() != 0 {
        return Ok((JobOutcome::not_started(), Vec::new()));
    }
    // Standard test children can inherit the native launcher's temporary pipe writers.
    #[cfg(all(test, windows))]
    let spawn_lock = super::platform::test_spawn_lock().lock().unwrap();
    let start = Instant::now();
    let child =
        super::platform::ManagedChild::spawn(command).map_err(|e| format!("start command: {e}"))?;
    #[cfg(all(test, windows))]
    drop(spawn_lock);
    collect_output(child, start, timeout, super::cancellation_signal)
}

fn collect_output(
    mut child: super::platform::ManagedChild,
    start: Instant,
    timeout: Duration,
    mut cancellation_signal: impl FnMut() -> usize,
) -> Result<(JobOutcome, Vec<u8>), String> {
    let mut stdout = Output::new(child.take_stdout().ok_or("child stdout was not piped")?)
        .map_err(|e| format!("prepare stdout pipe: {e}"))?;
    let mut stderr = Output::new(child.take_stderr().ok_or("child stderr was not piped")?)
        .map_err(|e| format!("prepare stderr pipe: {e}"))?;
    let mut timed_out = false;
    let mut cancelled = false;
    let mut termination_attempted = false;
    let status = loop {
        stdout.drain();
        stderr.drain();
        // Preserve completed results unless the native status confirms interruption
        // by the same signal handled by the host.
        match child.try_wait() {
            Ok(Some(status)) => {
                cancelled = cancelled_exit(&status, &mut cancellation_signal);
                break Ok(status);
            }
            Err(error) => break Err(error.to_string()),
            Ok(None) => {}
        }
        cancelled = cancellation_signal() != 0;
        if cancelled
            || start.elapsed() >= timeout
            || stdout.error.is_some()
            || stderr.error.is_some()
        {
            timed_out = !cancelled && start.elapsed() >= timeout;
            termination_attempted = true;
            break child.kill_tree();
        }
        thread::sleep(Duration::from_millis(2));
    };
    let cleanup = if termination_attempted && status.is_ok() {
        Ok(())
    } else {
        child.force_cleanup()
    };
    let drain_deadline = Instant::now() + DRAIN_TIMEOUT;
    loop {
        stdout.drain();
        stderr.drain();
        if stdout.pipe.is_none() && stderr.pipe.is_none() || Instant::now() >= drain_deadline {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    stdout.finish();
    stderr.finish();
    let errors: Vec<_> = [("stdout", &stdout.error), ("stderr", &stderr.error)]
        .into_iter()
        .filter_map(|(name, error)| error.as_ref().map(|error| format!("{name}: {error}")))
        .collect();
    let pipe_error = if errors.is_empty() {
        None
    } else {
        Some(errors.join("; "))
    };
    // Keep the report bounded while retaining a prefix from both streams.
    let diagnostic: String = String::from_utf8_lossy(&stdout.bytes)
        .chars()
        .take(1000)
        .chain(String::from_utf8_lossy(&stderr.bytes).chars().take(1000))
        .collect();
    Ok((
        JobOutcome {
            started: true,
            exit: status.as_ref().ok().and_then(|status| status.code()),
            error: status.err(),
            cleanup_error: cleanup.err(),
            cancelled,
            timed_out,
            output_truncated: stdout.truncated || stderr.truncated,
            pipe_error,
            ms: start.elapsed().as_secs_f64() * 1000.0,
            diagnostic: Some(diagnostic),
        },
        stdout.bytes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completed_job(script: &str, signal: impl FnMut() -> usize) -> Value {
        let mut command = Command::new("node");
        command.args(["-e", script]);
        #[cfg(windows)]
        let spawn_lock = super::super::platform::test_spawn_lock().lock().unwrap();
        let mut child = super::super::platform::ManagedChild::spawn(&mut command).unwrap();
        #[cfg(windows)]
        drop(spawn_lock);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "child did not exit"
            );
            thread::sleep(Duration::from_millis(2));
        }
        collect_output(child, start, Duration::from_secs(5), signal)
            .unwrap()
            .0
            .json()
    }

    #[test]
    fn outcomes_keep_the_report_shape() {
        let mut not_started = JobOutcome::not_started();
        assert!(!not_started.is_clean());
        assert_eq!(
            not_started.json(),
            json!({"cancelled":true,"exit":null,"ms":0})
        );
        assert_eq!(
            not_started.json().to_string(),
            r#"{"cancelled":true,"exit":null,"ms":0}"#
        );
        not_started.cleanup_error = Some("left behind".into());
        assert_eq!(not_started.json()["cleanupError"], "left behind");
        assert!(!not_started.is_clean());

        let mut ran = JobOutcome::take_from(&mut json!({"exit":1,"diagnostic":"output"}));
        assert!(ran.is_clean());
        assert_eq!(
            ran.json(),
            json!({"exit":1,"error":null,"cleanupError":null,"cancelled":false,"timedOut":false,
                "outputTruncated":false,"pipeError":null,"ms":0.0,"diagnostic":"output"})
        );
        // A passing job drops its diagnostic, and the field with it.
        ran.diagnostic = None;
        assert!(ran.json().get("diagnostic").is_none());
        for broken in [
            json!({"cancelled":true}),
            json!({"error":"wait failed"}),
            json!({"pipeError":"read failed"}),
            json!({"cleanupError":"child may remain"}),
        ] {
            assert!(
                !JobOutcome::take_from(&mut broken.clone()).is_clean(),
                "{broken}"
            );
        }
    }

    fn interrupt_script() -> &'static str {
        #[cfg(windows)]
        {
            "process.exit(0xC000013A | 0)"
        }
        #[cfg(unix)]
        {
            "process.kill(process.pid, 'SIGINT')"
        }
    }

    #[test]
    fn interrupted_exit_before_host_cancellation_is_cancelled() {
        // The real child has exited before the job loop can see the host's handler.
        let mut observations = 0;
        let result = completed_job(interrupt_script(), || {
            observations += 1;
            if observations < 3 { 0 } else { 2 }
        });
        assert_eq!(result["cancelled"], true, "{result}");
        assert_eq!(
            super::super::classify_json("node", &result),
            crate::assessment::TestState::Cancelled
        );
        assert!(result["error"].is_null(), "{result}");
        assert!(result["cleanupError"].is_null(), "{result}");
    }

    #[test]
    fn completed_jobs_keep_their_verdicts_after_host_cancellation() {
        for (exit, passed, failed, expected) in [
            (0, 1, 0, crate::assessment::TestState::Passed),
            (1, 0, 1, crate::assessment::TestState::Failed),
        ] {
            let mut result = completed_job(&format!("process.exit({exit})"), || 2);
            assert_eq!(result["cancelled"], false, "{result}");
            result["report"] = json!({"complete":true,"passed":passed,"failed":failed,"errors":0});
            assert_eq!(super::super::classify_json("node", &result), expected);
        }
        let result = completed_job("process.exit(2)", || 2);
        assert_eq!(result["cancelled"], false, "{result}");
        assert_eq!(
            super::super::classify_json("node", &result),
            crate::assessment::TestState::ExecutionError
        );
    }

    #[test]
    fn interrupted_exit_without_host_cancellation_stays_an_error() {
        let result = completed_job(interrupt_script(), || 0);
        assert_eq!(result["cancelled"], false, "{result}");
        assert_eq!(
            super::super::classify_json("node", &result),
            crate::assessment::TestState::ExecutionError
        );
    }

    #[test]
    fn unrelated_failures_after_host_cancellation_stay_errors() {
        for script in [
            "process.exit(130)",
            "process.exit(143)",
            #[cfg(windows)]
            "process.exit(0xC0000005 | 0)",
            #[cfg(unix)]
            "process.kill(process.pid, 'SIGKILL')",
        ] {
            let result = completed_job(script, || 2);
            assert_eq!(result["cancelled"], false, "{result}");
            assert_eq!(
                super::super::classify_json("node", &result),
                crate::assessment::TestState::ExecutionError
            );
        }
        #[cfg(unix)]
        {
            let result = completed_job(interrupt_script(), || libc::SIGTERM as usize);
            assert_eq!(result["cancelled"], false, "{result}");
        }
    }

    #[test]
    fn held_open_pipe_retains_partial_output() {
        use std::io::Write;
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(b"diagnostic before exit").unwrap();
        let mut output = Output::new(reader).unwrap();
        output.drain();
        assert_eq!(output.bytes, b"diagnostic before exit");
        assert!(output.pipe.is_some());
        output.finish();
        assert!(output.pipe.is_none());
        assert!(output.error.as_deref().unwrap().contains("did not close"));
        // Closing the reader leaves no blocked thread or live process to reclaim.
        drop(writer);
        assert_eq!(output.bytes, b"diagnostic before exit");
    }

    #[cfg(unix)]
    #[test]
    fn parallel_jobs_do_not_retain_another_jobs_output() {
        for _ in 0..16 {
            let start = std::sync::Barrier::new(2);
            thread::scope(|scope| {
                let completed = thread::Builder::new()
                    .name("pipe-owner".into())
                    .spawn_scoped(scope, || {
                        let mut command = Command::new("sh");
                        command.args(["-c", "exit 1"]);
                        start.wait();
                        run(&mut command, Duration::from_secs(5)).unwrap().json()
                    })
                    .unwrap();
                start.wait();
                let mut command = Command::new("sh");
                command.args(["-c", "sleep 30"]);
                let mut peer = super::super::platform::ManagedChild::spawn(&mut command).unwrap();
                let mut result = completed.join().unwrap();
                let peer_running = peer.try_wait().unwrap().is_none();
                peer.kill_tree().unwrap();
                assert!(peer_running, "the parallel job must still own its pipes");
                assert!(result["pipeError"].is_null(), "{result}");
                result["report"] = json!({"complete":true,"passed":0,"failed":1,"errors":0});
                assert_eq!(
                    super::super::classify_json("node", &result),
                    crate::assessment::TestState::Failed,
                    "{result}"
                );
            });
        }
    }

    #[test]
    fn retained_output_stays_bounded_while_draining_to_eof() {
        use std::io::Write;
        for size in [STREAM_LIMIT, STREAM_LIMIT + 1] {
            let (reader, mut writer) = std::io::pipe().unwrap();
            let writing = thread::spawn(move || writer.write_all(&vec![b'x'; size]).unwrap());
            let mut output = Output::new(reader).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while output.pipe.is_some() {
                output.drain();
                assert!(Instant::now() < deadline, "output did not drain to EOF");
                thread::sleep(Duration::from_millis(2));
            }
            writing.join().unwrap();
            assert_eq!(output.bytes.len(), STREAM_LIMIT);
            assert_eq!(output.truncated, size > STREAM_LIMIT);
            assert!(output.error.is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn exited_child_group_is_reaped_before_cleanup_retry() {
        let mut command = Command::new("sh");
        command.args(["-c", "exit 0"]);
        let mut child = super::super::platform::ManagedChild::spawn(&mut command).unwrap();
        thread::sleep(Duration::from_millis(100));
        let status = child.kill_tree().unwrap();
        assert_eq!(status.code(), Some(0));
    }

    #[test]
    fn output_and_deadline_are_bounded_without_redundant_cleanup() {
        // Repeat deadline cleanup with busy pipes to catch redundant post-status signals.
        for _ in 0..8 {
            let mut command = Command::new("node");
            command.args(["-e", "const fs=require('fs'),chunk=Buffer.alloc(16384,120);while(true){fs.writeSync(1,chunk);fs.writeSync(2,chunk);}"]);
            let result = run(&mut command, Duration::from_millis(500))
                .unwrap()
                .json();
            assert_eq!(result["timedOut"], true);
            // Startup can consume the deadline; finite jobs below prove truncation.
            assert!(result["cleanupError"].is_null(), "{result}");
            assert!(result["pipeError"].is_null(), "{result}");
            assert!(result["ms"].as_f64().unwrap() < 5000.0);
            assert!(result["diagnostic"].as_str().unwrap().chars().count() <= 2000);
        }
        for stream in ["stdout", "stderr"] {
            let mut command = Command::new("node");
            command.args([
                "-e",
                &format!("process.{stream}.write('x'.repeat(5*1024*1024))"),
            ]);
            let result = run(&mut command, Duration::from_secs(5)).unwrap().json();
            assert_eq!(result["exit"], 0, "{result}");
            assert_eq!(result["timedOut"], false);
            assert_eq!(result["outputTruncated"], true);
            assert!(result["cleanupError"].is_null());
            assert!(result["pipeError"].is_null());
            assert_eq!(result["diagnostic"].as_str().unwrap(), "x".repeat(1000));
        }
    }
}
