use super::*;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

#[test]
fn job_stop_preserves_termination_and_query_errors() {
    for (queries, termination, expected) in [
        (vec![Err(6)], None, vec!["query Windows job", "os error 6"]),
        (
            vec![Ok(1), Ok(1)],
            Some(5),
            vec!["terminate Windows job", "os error 5"],
        ),
        (
            vec![Ok(1), Err(6)],
            Some(5),
            vec![
                "terminate Windows job",
                "os error 5",
                "query Windows job",
                "os error 6",
            ],
        ),
        (vec![Ok(1), Ok(0)], Some(5), vec![]),
    ] {
        TEST_JOB_QUERIES.with(|state| *state.borrow_mut() = queries.into());
        TEST_JOB_TERMINATION.with(|state| *state.borrow_mut() = termination);
        let job = Job::create().unwrap();
        let result = job.stop(Instant::now() + CLEANUP_TIMEOUT);
        if expected.is_empty() {
            assert!(result.is_ok(), "{result:?}");
        } else {
            let error = result.unwrap_err();
            for text in expected {
                assert!(error.contains(text), "{error}");
            }
        }
    }
}

#[test]
fn job_exit_wait_obeys_the_existing_deadline() {
    TEST_JOB_QUERIES.with(|state| *state.borrow_mut() = vec![Ok(1); 10].into());
    let job = Job::create().unwrap();
    let error = job.wait_empty(Instant::now()).unwrap_err();
    assert!(error.contains("processes may remain"), "{error}");
    TEST_JOB_QUERIES.with(|state| state.borrow_mut().clear());
}

#[test]
fn console_control_event_sets_cancellation_flag() {
    let flag = Arc::new(AtomicUsize::new(0));
    let _ = CONSOLE_FLAG.set(flag.clone());
    // SAFETY: this invokes the same process-owned handler registered with Windows.
    assert_eq!(unsafe { console_handler(CTRL_C_EVENT) }, TRUE);
    assert_eq!(flag.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[test]
fn pre_resume_failure_terminates_suspended_child() {
    let _lock = test_spawn_lock().lock().unwrap();
    let mut command = Command::new("node.exe");
    command.args(["-e", "setInterval(() => {}, 1000)"]);
    let job = Job::create().unwrap();
    let (child, _thread) = windows_spawn::spawn_suspended(&command).unwrap();
    let pid = child.id();
    let guard = SpawnGuard {
        child: Some(child),
        job: Some(job),
        assigned: false,
        cleanup_deadline: None,
    };
    // SAFETY: the handle is opened only to retain a waitable reference while the guard
    // closes the Child-owned process handle during fail-closed cleanup.
    let wait_handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, FALSE, pid) };
    assert!(!wait_handle.is_null());
    // SAFETY: OpenProcess transferred this handle; close it even if an assertion fails.
    let wait_handle = unsafe { OwnedHandle::from_raw_handle(wait_handle) };
    assert_eq!(
        guard.fail("forced pre-resume failure".into()),
        "forced pre-resume failure"
    );
    // SAFETY: wait_handle is a live process handle with synchronize access.
    assert_eq!(
        unsafe { WaitForSingleObject(wait_handle.as_raw_handle(), 3_000) },
        WAIT_OBJECT_0
    );
}
