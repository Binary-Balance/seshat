use super::*;

#[test]
fn reap_deadline_preserves_uncertainty_and_is_not_restarted() {
    #[cfg(windows)]
    let _lock = test_spawn_lock().lock().unwrap();
    let mut command = Command::new("node");
    command.args(["-e", "setInterval(()=>{},1000)"]);
    let mut child = ManagedChild::spawn(&mut command).unwrap();
    let deadline = Instant::now() + Duration::from_millis(20);
    child.cleanup_deadline = Some(deadline);
    let error = child.wait().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.to_string().contains("processes may remain"));
    assert!(child.child.try_wait().unwrap().is_none());
    let start = Instant::now();
    assert_eq!(child.wait().unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_millis(100));
    assert_eq!(child.cleanup_deadline, Some(deadline));
    // Release the real owned fixture even though its deliberately short budget expired.
    child.stop_tree().ok();
    child.child.kill().ok();
    wait_until(&mut child.child, Instant::now() + CLEANUP_TIMEOUT).unwrap();
    child.force_cleanup().unwrap();
    let start = Instant::now();
    drop(child);
    assert!(start.elapsed() < Duration::from_millis(100));
}
