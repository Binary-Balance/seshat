use super::*;
use std::process::Command;

#[test]
fn detached_process_wait_is_read_only_bounded_and_validates_pids() {
    assert!(wait_for_detached_processes(&[]).is_ok());
    assert!(wait_for_detached_processes(&[0]).is_err());
    assert!(wait_for_detached_processes(&[u32::MAX]).is_err());
    let started = Instant::now();
    let error = wait_for_detached_processes(&[std::process::id()]).unwrap_err();
    assert!(error.contains("exit is unconfirmed"));
    assert!(started.elapsed() >= CLEANUP_TIMEOUT);
    assert!(started.elapsed() < CLEANUP_TIMEOUT + Duration::from_secs(5));
}

#[test]
fn kill_tree_settles_stop_error_without_retrying_group_signal() {
    let mut command = Command::new("sh");
    command.args(["-c", "exit 0"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    child.supervisor.test_fail_next_stop();
    let status = child.kill_tree().unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(child.supervisor.test_stop_attempts(), 1);
    child.force_cleanup().unwrap();
    assert_eq!(child.supervisor.test_stop_attempts(), 1);
}

#[test]
fn natural_exit_never_signals_a_released_process_group() {
    let mut command = Command::new("sh");
    command.args(["-c", "exit 7"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(7));
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    child.force_cleanup().unwrap();
    child.force_cleanup().unwrap();
    assert!(
        !child.supervisor.test_stop_after_reap(),
        "group signal attempted after the leader's PID was released"
    );
}

#[test]
fn stop_failure_can_retry_while_the_leader_is_retained() {
    let mut command = Command::new("sh");
    command.args(["-c", "exec sleep 60"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    child.supervisor.test_fail_next_stop();
    assert!(child.kill_tree().is_err());
    child.force_cleanup().unwrap();
    assert_eq!(child.supervisor.test_stop_attempts(), 2);
    assert!(!child.supervisor.test_stop_after_reap());
}

#[test]
fn failed_settlement_never_retries_signals_after_reaping() {
    use std::os::unix::process::CommandExt;
    // This member is our direct child, so its guard can safely kill/reap it even
    // if an assertion fails after the tested supervisor has released ownership.
    struct Member(Child);
    impl Drop for Member {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut command = Command::new("sh");
    command.args(["-c", "exec sleep 60"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    let mut member_command = Command::new("sh");
    member_command
        .args(["-c", "exec sleep 60"])
        .process_group(child.child.id().try_into().unwrap());
    let mut member = Member(member_command.spawn().unwrap());
    child.kill_leader().unwrap();
    child.supervisor.test_fail_next_stop();
    // The leader exits, but this live group member prevents read-only settlement.
    assert!(child.kill_tree().is_err());
    assert!(child.force_cleanup().is_err());
    assert!(child.force_cleanup().is_err());
    assert_eq!(child.supervisor.test_stop_attempts(), 1);
    assert!(!child.supervisor.test_stop_after_reap());
    assert!(member.0.try_wait().unwrap().is_none());
    member.0.kill().unwrap();
    member.0.wait().unwrap();
    child.force_cleanup().unwrap();
    assert_eq!(child.supervisor.test_stop_attempts(), 1);
    assert!(!child.supervisor.test_stop_after_reap());
}

#[test]
fn lost_child_ownership_prevents_cleanup_signals() {
    let mut command = Command::new("sh");
    command.args(["-c", "exit 0"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    // Simulate an unexpected reaper without needing PID churn or another process.
    let mut status = 0;
    // SAFETY: this child belongs to the test; consume its status outside Child.
    assert_eq!(
        unsafe { libc::waitpid(child.child.id() as i32, &mut status, 0) },
        child.child.id() as i32
    );
    assert_eq!(
        child.try_wait().unwrap_err().raw_os_error(),
        Some(libc::ECHILD)
    );
    assert!(child.force_cleanup().is_err());
    assert_eq!(child.supervisor.test_stop_attempts(), 0);
}

#[test]
fn dropping_managed_child_reaps_the_leader() {
    let pid = {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 60"]);
        let child = ManagedChild::spawn(&mut command).unwrap();
        child.child.id()
    };
    let mut status = 0;
    // ManagedChild::drop must wait for the leader after stopping its process group.
    // SAFETY: status is a valid out pointer and WNOHANG never blocks.
    let result = unsafe { libc::waitpid(pid as i32, &mut status, libc::WNOHANG) };
    assert_eq!(result, -1);
    assert_eq!(
        io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}
