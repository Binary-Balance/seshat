use super::*;
use job::JobChanges;

/// A job's evidence, in the state `runner`'s receipt gives it.
fn classified(runner: &str, job: job::JobOutcome, receipt: Value) -> CommandEvidence {
    CommandEvidence::example(classify(runner, &job, &receipt), job, receipt)
}

#[test]
fn exit_code_is_not_a_verdict() {
    let receipt = json!({"complete":true,"passed":1,"failed":0,"errors":0});
    let failures: JobChanges = &[
        ("pipeError", |job| {
            job.pipe_error = Some("read failed".into())
        }),
        ("error", |job| job.error = Some("wait failed".into())),
        ("cleanupError", |job| {
            job.cleanup_error = Some("child may remain".into())
        }),
    ];
    for (field, failure) in failures {
        let mut job = job::JobOutcome::example(Some(0), false);
        failure(&mut job);
        assert_eq!(
            classify("node", &job, &receipt),
            TestState::ExecutionError,
            "{field}"
        );
        job.cancelled = true;
        assert_eq!(
            classify("node", &job, &receipt),
            TestState::Cancelled,
            "{field}"
        );
    }
    let mut cancelled = job::JobOutcome::example(Some(1), true);
    cancelled.cancelled = true;
    assert_eq!(
        classify("node", &cancelled, &Value::Null),
        TestState::Cancelled
    );
    assert_eq!(
        classify(
            "node",
            &job::JobOutcome::example(Some(1), false),
            &Value::Null
        ),
        TestState::ExecutionError
    );
    assert_eq!(
        classify(
            "node",
            &job::JobOutcome::example(Some(1), true),
            &Value::Null
        ),
        TestState::TimedOut
    );
    assert_eq!(
        classify(
            "node",
            &job::JobOutcome::example(Some(0), false),
            &json!({"complete":true,"passed":0,"failed":0,"errors":0})
        ),
        TestState::ExecutionError
    );
}

#[test]
fn truncated_output_does_not_change_receipt_verdicts() {
    for runner in ["node", "observed"] {
        for (exit, passed, failed, expected) in
            [(0, 1, 0, TestState::Passed), (1, 0, 1, TestState::Failed)]
        {
            let mut job = job::JobOutcome::example(Some(exit), false);
            job.output_truncated = true;
            let receipt = json!({"complete":true,"passed":passed,"failed":failed,"errors":0,
                "timeouts":0});
            let outcome = classified(runner, job, receipt);
            assert_eq!(outcome.state, expected);
            assert!(outcome.can_continue_mutation());
        }
    }
}

#[test]
fn only_cleaned_up_execution_errors_allow_more_mutants() {
    let job = || {
        let mut job = job::JobOutcome::example(Some(1), false);
        job.output_truncated = true;
        job
    };
    let receipt = json!({"complete":true,"passed":0,"failed":0,"errors":1,"timeouts":0});
    for report in [
        receipt.clone(),
        Value::Null,
        json!({"complete":false}),
        json!({"complete":true,"passed":"invalid","failed":0,"errors":0}),
    ] {
        let outcome = classified("observed", job(), report);
        assert_eq!(outcome.state, TestState::ExecutionError);
        assert!(outcome.can_continue_mutation(), "{:?}", outcome.receipt);
    }
    let failures: JobChanges = &[
        ("timedOut", |job| job.timed_out = true),
        ("cancelled", |job| job.cancelled = true),
        ("error", |job| job.error = Some("wait failed".into())),
        ("pipeError", |job| {
            job.pipe_error = Some("read failed".into())
        }),
        ("cleanupError", |job| {
            job.cleanup_error = Some("child or job artifacts may remain".into())
        }),
    ];
    for (field, failure) in failures {
        let mut job = job();
        failure(&mut job);
        let outcome = CommandEvidence::example(TestState::ExecutionError, job, receipt.clone());
        assert!(!outcome.can_continue_mutation(), "{field}");
    }
    let mut changed = CommandEvidence::example(TestState::ExecutionError, job(), receipt);
    changed.source_error = Some("captured source changed".into());
    assert!(!changed.can_continue_mutation(), "sourceError");
    assert!(!CommandEvidence::error("could not start job".into()).can_continue_mutation());
}

#[test]
fn only_cleaned_up_job_deadlines_continue_or_count() {
    let job = || {
        let mut job = job::JobOutcome::example(None, true);
        job.output_truncated = true;
        job
    };
    let outcome = classified("observed", job(), Value::Null);
    assert_eq!(outcome.state, TestState::TimedOut);
    assert!(outcome.can_continue_mutation());
    assert_eq!(
        outcome.assessment_state(true, true),
        TestState::CountedTimeout
    );
    assert_eq!(outcome.assessment_state(true, false), TestState::TimedOut);
    assert_eq!(outcome.assessment_state(false, true), TestState::TimedOut);
    assert_ne!(outcome.into_json()["testTimedOut"], true);
    let failures: JobChanges = &[
        ("cancelled", |job| job.cancelled = true),
        ("error", |job| job.error = Some("termination failed".into())),
        ("pipeError", |job| {
            job.pipe_error = Some("read failed".into())
        }),
        ("cleanupError", |job| {
            job.cleanup_error = Some("child or job artifacts may remain".into())
        }),
    ];
    let mut changed: Vec<_> = failures
        .iter()
        .map(|(field, failure)| {
            let mut job = job();
            failure(&mut job);
            (*field, classified("observed", job, Value::Null))
        })
        .collect();
    let mut source_changed = classified("observed", job(), Value::Null);
    source_changed.source_error = Some("captured source changed".into());
    changed.push(("sourceError", source_changed));
    for (field, outcome) in changed {
        assert!(!outcome.can_continue_mutation(), "{field}");
        assert_ne!(
            outcome.assessment_state(true, true),
            TestState::CountedTimeout,
            "{field}"
        );
    }
}

#[test]
fn only_bounded_runner_timeouts_allow_more_mutants() {
    let receipt = json!({"complete":true,"passed":0,"failed":1,"errors":0,"timeouts":1});
    let job = || job::JobOutcome::example(Some(1), false);
    let outcome = classified("observed", job(), receipt.clone());
    assert!(outcome.can_continue_mutation());
    assert_eq!(outcome.assessment_state(false, true), TestState::TimedOut);
    assert_eq!(
        outcome.assessment_state(true, true),
        TestState::CountedTimeout
    );
    // The timeoutMs cap only matters for job deadlines.
    assert_eq!(
        outcome.assessment_state(true, false),
        TestState::CountedTimeout
    );
    assert_eq!(outcome.into_json()["testTimedOut"], true);
    // A receipt that is no longer a bounded timeout never counts as a kill.
    // While it still reports a timeout it also stops later mutants; an
    // invalid one is an execution error from a job that was cleaned up.
    for (field, value, expected) in [
        ("errors", json!(1), TestState::TimedOut),
        ("passed", Value::Null, TestState::ExecutionError),
        ("failed", Value::Null, TestState::ExecutionError),
        ("complete", json!(false), TestState::ExecutionError),
        ("timeouts", Value::Null, TestState::ExecutionError),
    ] {
        let mut changed = receipt.clone();
        changed[field] = value;
        let outcome = classified("observed", job(), changed);
        assert_eq!(outcome.state, expected, "{field}");
        assert_eq!(
            outcome.can_continue_mutation(),
            expected == TestState::ExecutionError,
            "{field}"
        );
        assert_ne!(
            outcome.assessment_state(true, true),
            TestState::CountedTimeout,
            "{field}"
        );
    }
    // A job that also hit its own deadline is a job deadline, which
    // `only_cleaned_up_job_deadlines_continue_or_count` covers.
    let failures: JobChanges = &[
        ("exit", |job| job.exit = Some(0)),
        ("exit", |job| job.exit = Some(2)),
        ("cancelled", |job| job.cancelled = true),
        ("pipeError", |job| {
            job.pipe_error = Some("read failed".into())
        }),
        ("error", |job| job.error = Some("wait failed".into())),
        ("cleanupError", |job| {
            job.cleanup_error = Some("job artifacts could not be removed".into())
        }),
    ];
    for (field, failure) in failures {
        let mut job = job();
        failure(&mut job);
        let outcome = classified("observed", job, receipt.clone());
        assert!(!outcome.can_continue_mutation(), "{field}");
        assert_ne!(
            outcome.assessment_state(true, true),
            TestState::CountedTimeout,
            "{field}"
        );
    }
}

#[test]
fn observed_failures_require_complete_hook_evidence() {
    let receipt = json!({"complete":true,"passed":0,"failed":1,"errors":0,"timeouts":0});
    let job = job::JobOutcome::example(Some(1), false);
    assert_eq!(classify("observed", &job, &receipt), TestState::Failed);
    for (field, value, expected) in [
        ("errors", json!(1), TestState::ExecutionError),
        ("complete", json!(false), TestState::ExecutionError),
        ("timeouts", json!(1), TestState::TimedOut),
        ("timeouts", Value::Null, TestState::ExecutionError),
    ] {
        let mut changed = receipt.clone();
        changed[field] = value;
        assert_eq!(classify("observed", &job, &changed), expected);
    }
}

#[test]
fn jest_hook_kills_require_all_errors_to_be_attributed() {
    let receipt = json!({"runner":"jest","complete":true,"passed":2,"failed":1,"errors":2,
        "testHookErrors":2,"timeouts":0});
    let job = || job::JobOutcome::example(Some(1), false);
    let outcome = classified("observed", job(), receipt.clone());
    assert_eq!(outcome.state, TestState::Failed);
    assert!(outcome.can_continue_mutation());
    for (field, value) in [
        ("runner", json!("vitest")),
        ("runner", Value::Null),
        ("complete", json!(false)),
        ("passed", json!(-1)),
        ("passed", Value::Null),
        ("failed", json!(0)),
        ("failed", json!(1.5)),
        ("errors", json!(3)),
        ("errors", Value::Null),
        ("testHookErrors", Value::Null),
        ("testHookErrors", json!(true)),
        ("testHookErrors", json!("2")),
        ("testHookErrors", json!(-1)),
        ("testHookErrors", json!(1.5)),
        ("testHookErrors", json!(1)),
        ("testHookErrors", json!(3)),
        ("timeouts", Value::Null),
    ] {
        let mut changed = receipt.clone();
        changed[field] = value;
        let outcome = classified("observed", job(), changed);
        assert_eq!(outcome.state, TestState::ExecutionError, "{field}");
        // The job itself was cleaned up, so later mutants still run.
        assert!(outcome.can_continue_mutation(), "{field}");
    }
    let failures: JobChanges = &[
        ("exit", |job| job.exit = None),
        ("exit", |job| job.exit = Some(0)),
        ("exit", |job| job.exit = Some(2)),
        ("pipeError", |job| {
            job.pipe_error = Some("read failed".into())
        }),
        ("error", |job| job.error = Some("wait failed".into())),
        ("cleanupError", |job| {
            job.cleanup_error = Some("child may remain".into())
        }),
    ];
    for (field, failure) in failures {
        let mut job = job();
        failure(&mut job);
        assert_eq!(
            classify("observed", &job, &receipt),
            TestState::ExecutionError,
            "{field}"
        );
    }
    let mut missing = receipt.clone();
    missing.as_object_mut().unwrap().remove("testHookErrors");
    assert_eq!(
        classify("observed", &job(), &missing),
        TestState::ExecutionError
    );
    assert_eq!(
        classify("node", &job(), &receipt),
        TestState::ExecutionError
    );
    let mut timeout = receipt;
    timeout["timeouts"] = json!(1);
    let outcome = classified("observed", job(), timeout);
    assert_eq!(outcome.state, TestState::TimedOut);
    assert!(!outcome.can_continue_mutation());
}

#[test]
fn module_file_urls_encode_paths_and_are_absolute() {
    let target = std::env::temp_dir()
        .join("input path 🎸")
        .join("node#reporter.mjs");
    let url = module_file_url(&target).unwrap();
    assert!(url.starts_with("file://"));
    assert!(url.contains("input%20path%20%F0%9F%8E%B8"));
    assert!(url.contains("node%23reporter.mjs"));
    assert_eq!(module_path(&target).unwrap(), target.to_str().unwrap());
}

#[test]
fn proof_clock_before_epoch_is_a_controlled_error() {
    assert_eq!(epoch_nanos(UNIX_EPOCH).unwrap(), 0);
    assert!(
        epoch_nanos(UNIX_EPOCH - Duration::from_secs(1))
            .unwrap_err()
            .contains("clock")
    );
}

#[test]
fn a_job_outcome_forces_its_state_in_one_order() {
    for (cancelled, timed_out, cleanup, expected) in [
        (true, true, Some("unconfirmed"), Some(TestState::Cancelled)),
        (false, true, Some("unconfirmed"), Some(TestState::TimedOut)),
        (
            false,
            false,
            Some("unconfirmed"),
            Some(TestState::ExecutionError),
        ),
        (false, false, None, None),
    ] {
        let mut job = job::JobOutcome::example(None, timed_out);
        job.cancelled = cancelled;
        job.cleanup_error = cleanup.map(str::to_owned);
        assert_eq!(job_failure(&job), expected);
    }
}
