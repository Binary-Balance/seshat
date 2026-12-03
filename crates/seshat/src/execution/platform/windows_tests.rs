use super::windows::{
    TestFailure, test_inject_failure, test_spawn_lock, test_take_extra_thread,
    test_take_spawn_wait_handle,
};
use super::*;
use std::{
    fs,
    io::Read,
    os::windows::io::AsRawHandle,
    path::PathBuf,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FALSE, WAIT_OBJECT_0},
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};

fn temporary_directory(label: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("seshat-{label}-{}-{stamp}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

fn wait_for_pid(path: &PathBuf) -> u32 {
    for _ in 0..500 {
        if let Ok(value) = fs::read_to_string(path)
            && let Ok(pid) = value.trim().parse()
        {
            return pid;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("child did not publish its descendant PID");
}

fn exited(pid: u32) -> bool {
    // SAFETY: SYNCHRONIZE is sufficient for waiting and the PID came from the child.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, FALSE, pid) };
    if process.is_null() {
        return true;
    }
    // SAFETY: process is a live handle returned by OpenProcess.
    let result = unsafe { WaitForSingleObject(process, 3_000) };
    // SAFETY: process is closed exactly once after the wait.
    unsafe { CloseHandle(process) };
    result == WAIT_OBJECT_0
}

#[test]
fn job_contains_immediate_descendant_and_closes_pipes() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("tree path 🎸");
    let pid_file = directory.join("descendant.pid");
    let sentinel = directory.join("sentinel.txt");
    fs::write(&sentinel, "survive\n").unwrap();
    let script = r#"
const fs = require('node:fs');
const {spawn} = require('node:child_process');
const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {stdio: 'inherit', windowsHide: true});
fs.writeFileSync(process.env.SESHAT_DESCENDANT_PID, String(child.pid));
setInterval(() => {}, 1000);
"#;
    let mut command = Command::new("node.exe");
    command
        .args(["-e", script])
        .env("SESHAT_DESCENDANT_PID", &pid_file)
        .current_dir(&directory);
    let mut sentinel_process = {
        let mut command = Command::new("node.exe");
        command.args(["-e", "setInterval(() => {}, 1000)"]);
        ManagedChild::spawn(&mut command).unwrap()
    };
    let descendant = {
        let mut child = ManagedChild::spawn(&mut command).unwrap();
        let pid = wait_for_pid(&pid_file);
        assert!(sentinel.try_exists().unwrap());
        let stdout = child.take_stdout().unwrap();
        let stderr = child.take_stderr().unwrap();
        child.stop_tree().unwrap();
        child.wait().unwrap();
        let mut stdout = stdout;
        let mut stderr = stderr;
        let mut output = Vec::new();
        let mut errors = Vec::new();
        stdout.read_to_end(&mut output).unwrap();
        stderr.read_to_end(&mut errors).unwrap();
        pid
    };
    assert!(exited(descendant));
    assert!(sentinel_process.try_wait().unwrap().is_none());
    sentinel_process.stop_tree().unwrap();
    sentinel_process.wait().unwrap();
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "survive\n");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn leader_exit_still_allows_job_cleanup() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("leader-exit");
    let pid_file = directory.join("descendant.pid");
    let script = r#"
const fs = require('node:fs');
const {spawn} = require('node:child_process');
const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {stdio: 'inherit', windowsHide: true});
fs.writeFileSync(process.env.SESHAT_DESCENDANT_PID, String(child.pid));
process.exit(0);
"#;
    let mut command = Command::new("node.exe");
    command
        .args(["-e", script])
        .env("SESHAT_DESCENDANT_PID", &pid_file)
        .current_dir(&directory);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    let descendant = wait_for_pid(&pid_file);
    let mut leader_exited = false;
    for _ in 0..500 {
        if child.try_wait().unwrap().is_some() {
            leader_exited = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(leader_exited);
    let mut stdout = child.take_stdout().unwrap();
    let mut stderr = child.take_stderr().unwrap();
    child.stop_tree().unwrap();
    child.wait().unwrap();
    assert!(exited(descendant));
    let mut output = Vec::new();
    let mut errors = Vec::new();
    stdout.read_to_end(&mut output).unwrap();
    stderr.read_to_end(&mut errors).unwrap();
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn command_arguments_environment_and_stdio_are_preserved() {
    let _lock = test_spawn_lock().lock().unwrap();
    let mut command = Command::new("node.exe");
    command
            .args([
                "-e",
                "process.stdout.write(process.env.SESHAT_ARG + ':' + process.argv[1]); process.stderr.write('stderr 🎸')",
            ])
            .arg("space 🎸.txt")
            .env("SESHAT_ARG", "value 🎸")
;
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    let mut stdout = child.take_stdout().unwrap();
    let mut stderr = child.take_stderr().unwrap();
    let mut bytes = Vec::new();
    let mut errors = Vec::new();
    child.wait().unwrap();
    stdout.read_to_end(&mut bytes).unwrap();
    stderr.read_to_end(&mut errors).unwrap();
    child.stop_tree().unwrap();
    assert_eq!(String::from_utf8(bytes).unwrap(), "value 🎸:space 🎸.txt");
    assert_eq!(String::from_utf8(errors).unwrap(), "stderr 🎸");
}

fn captured(command: &mut Command) -> (ExitStatus, Vec<u8>, Vec<u8>) {
    let mut child = ManagedChild::spawn(command).unwrap();
    let status = child.wait().unwrap();
    child.stop_tree().unwrap();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    child
        .take_stdout()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    child
        .take_stderr()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    (status, stdout, stderr)
}

fn assert_matches_std(command: &mut Command) {
    let expected = command.output().unwrap();
    let (status, stdout, stderr) = captured(command);
    assert_eq!(status, expected.status);
    assert_eq!(stdout, expected.stdout);
    assert_eq!(stderr, expected.stderr);
}

#[test]
fn native_launch_preserves_arguments_environment_cwd_and_stdio() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("launch space 🎸");
    let script = r#"
const fs = require('node:fs');
const inherited = Object.entries(process.env).find(([key]) => key.toUpperCase() === 'SYSTEMROOT');
process.stdout.write(JSON.stringify({args: process.argv.slice(1), cwd: process.cwd(), inherited,
  value: process.env.SESHAT_CASE, removed: process.env.COMSPEC ?? null, stdin: fs.readFileSync(0, 'utf8')}));
process.stderr.write('stderr 🎸');
process.exit(259);
"#;
    let arguments = [
        "",
        "space tab\t🎸",
        "embedded\"quote",
        "slashes\\\"quote",
        "ends in \\",
        "plain\\",
    ];
    let mut command = Command::new("node");
    command
        .args(["-e", script])
        .args(arguments)
        .current_dir(&directory)
        .env("SESHAT_CASE", "first")
        .env("seshat_case", "last 🎸")
        .env_remove("cOmSpEc");
    assert_matches_std(&mut command);
    let (status, stdout, stderr) = captured(&mut command);
    assert_eq!(
        status.code(),
        Some(259),
        "exit 259 must not be mistaken for STILL_ACTIVE"
    );
    let output: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(output["args"], serde_json::json!(arguments));
    assert_eq!(output["value"], "last 🎸");
    assert_eq!(output["removed"], serde_json::Value::Null);
    assert_eq!(output["stdin"], "");
    assert!(output["inherited"].is_array());
    assert_eq!(stderr, "stderr 🎸".as_bytes());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn native_launch_preserves_executable_lookup_and_batch_arguments() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("lookup space 🎸");
    let node = Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    assert!(node.status.success());
    let node = PathBuf::from(String::from_utf8(node.stdout).unwrap().trim());
    let copy = directory.join("node.exe");
    fs::copy(&node, &copy).unwrap();
    for program in [
        std::ffi::OsString::from("node"),
        copy.as_os_str().to_owned(),
        copy.with_extension("").into_os_string(),
    ] {
        let mut command = Command::new(program);
        command
            .args(["-p", "process.execPath"])
            .env("pAtH", &directory);
        assert_matches_std(&mut command);
        let (_, stdout, _) = captured(&mut command);
        assert_eq!(
            PathBuf::from(String::from_utf8(stdout).unwrap().trim()),
            copy
        );
    }
    let script = directory.join("argv.cjs");
    fs::write(
        &script,
        "process.stdout.write(JSON.stringify(process.argv.slice(2)))",
    )
    .unwrap();
    for extension in ["cmd", "bat"] {
        let batch = directory.join(format!("runner.{extension}"));
        fs::write(&batch, "@\"%~dp0node.exe\" \"%~dp0argv.cjs\" %*\r\n").unwrap();
        for (program, require_success) in [
            (batch.clone(), true),
            (PathBuf::from(format!("{}.", batch.display())), false),
        ] {
            let mut command = Command::new(&program);
            command.args([
                "",
                "space 🎸",
                "%PATH%",
                "!PATH!",
                "a&b",
                "a|b",
                "a^b",
                "trailing\\",
            ]);
            assert_matches_std(&mut command);
            // A trailing dot must retain std's interpretation, including rejection.
            // Only an ordinary batch filename has an unconditional success contract.
            if require_success {
                let (status, stdout, stderr) = captured(&mut command);
                assert!(
                    status.success(),
                    "{program:?}: {status}; stdout: {}; stderr: {}",
                    String::from_utf8_lossy(&stdout),
                    String::from_utf8_lossy(&stderr)
                );
            }
        }
        for argument in ["line\nfeed", "carriage\rreturn"] {
            let mut command = Command::new(&batch);
            command.arg(argument);
            assert!(command.output().is_err());
            assert!(ManagedChild::spawn(&mut command).is_err());
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn native_launch_rejects_nuls_before_process_creation() {
    let _lock = test_spawn_lock().lock().unwrap();
    let mut commands = [
        Command::new("node\0.exe"),
        Command::new("node"),
        Command::new("node"),
        Command::new("node"),
    ];
    commands[1].arg("bad\0argument");
    commands[2].env("SESHAT_VALUE", "bad\0value");
    commands[3].current_dir("bad\0directory");
    for command in &mut commands {
        assert!(command.output().is_err());
        assert!(ManagedChild::spawn(command).is_err());
    }
}

#[test]
fn invalid_executable_does_not_leave_a_suspended_process() {
    let _lock = test_spawn_lock().lock().unwrap();
    let mut command = Command::new("seshat-command-that-does-not-exist.exe");
    assert!(ManagedChild::spawn(&mut command).is_err());
}

fn assert_last_spawn_exited() {
    // The test hook retains this handle before injected cleanup closes the Child-owned handle.
    let process = test_take_spawn_wait_handle();
    // SAFETY: process remains a live handle for the wait, including on assertion failure.
    assert_eq!(
        unsafe { WaitForSingleObject(process.as_raw_handle(), 3_000) },
        WAIT_OBJECT_0
    );
}

#[test]
fn extra_suspended_thread_does_not_prevent_owned_child_execution() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("extra-suspended-thread");
    let marker = directory.join("project-ran.txt");
    for _ in 0..4 {
        test_inject_failure(TestFailure::ExtraThread);
        let mut command = Command::new("node.exe");
        command
            .args([
                "-e",
                "require('node:fs').writeFileSync(process.env.SESHAT_PROJECT_MARKER, 'ran')",
            ])
            .env("SESHAT_PROJECT_MARKER", &marker);
        let mut child = ManagedChild::spawn(&mut command).unwrap();
        assert!(child.wait().unwrap().success());
        child.stop_tree().unwrap();
        // A signaled process handle proves that all its threads have terminated.
        assert_last_spawn_exited();
        let extra_thread = test_take_extra_thread();
        // SAFETY: the injected thread handle is retained until after this wait.
        assert_eq!(
            unsafe { WaitForSingleObject(extra_thread.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        assert_eq!(fs::read_to_string(&marker).unwrap(), "ran");
        fs::remove_file(&marker).unwrap();
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn injected_spawn_failures_reap_children_before_and_after_assignment() {
    let _lock = test_spawn_lock().lock().unwrap();
    for (failure, message) in [
        (TestFailure::PrimaryThread, "primary-thread acquisition"),
        (TestFailure::Assignment, "assign child"),
        (TestFailure::PostAssignment, "post-assignment"),
    ] {
        test_inject_failure(failure);
        let mut command = Command::new("node.exe");
        command.args(["-e", "setInterval(() => {}, 1000)"]);
        let error = match ManagedChild::spawn(&mut command) {
            Ok(_) => panic!("injected spawn failure was ignored"),
            Err(error) => error,
        };
        assert!(error.contains(message), "{error}");
        assert_last_spawn_exited();
    }
}

#[test]
fn repeated_immediate_spawns_are_cleaned() {
    let _lock = test_spawn_lock().lock().unwrap();
    let directory = temporary_directory("repeated-spawn");
    for attempt in 0..4 {
        let pid_file = directory.join(format!("descendant-{attempt}.pid"));
        let script = r#"
const fs = require('node:fs');
const {spawn} = require('node:child_process');
const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], {stdio: 'inherit', windowsHide: true});
fs.writeFileSync(process.env.SESHAT_DESCENDANT_PID, String(child.pid));
setInterval(() => {}, 1000);
"#;
        let mut command = Command::new("node.exe");
        command
            .args(["-e", script])
            .env("SESHAT_DESCENDANT_PID", &pid_file)
            .current_dir(&directory);
        let mut child = ManagedChild::spawn(&mut command).unwrap();
        let descendant = wait_for_pid(&pid_file);
        child.stop_tree().unwrap();
        child.wait().unwrap();
        assert!(exited(descendant));
    }
    fs::remove_dir_all(directory).unwrap();
}
