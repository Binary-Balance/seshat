use super::*;

    #[test]
    fn unverified_browser_setups_are_flagged_not_rejected() {
        assert_eq!(browser_support(None), None);
        assert_eq!(browser_support(Some(&json!({"node":"24.21.0"}))), None);
        for (provider, name, headless, default_launch, supported) in [
            ("playwright", "chromium", true, true, true),
            ("playwright", "firefox", true, true, true),
            ("playwright", "webkit", true, true, false),
            ("webdriverio", "chromium", true, true, false),
            ("playwright", "chromium", false, true, false),
            ("playwright", "chromium", true, false, false),
        ] {
            let browser = json!({"provider":provider,"name":name,"version":null,
                "isolate":true,"headless":headless,"defaultLaunch":default_launch});
            let flagged = browser_support(Some(&json!({"browser":[browser.clone()]})));
            assert_eq!(flagged, Some((browser.clone(), supported)));
            // The report keeps the receipt's entry and adds the flag to it.
            let diagnostics = Diagnostics {
                runner_versions: vec![RunnerVersion {
                    setup: "web".into(),
                    runner: "vitest",
                    node: None,
                    node_declared: None,
                    packages: Vec::new(),
                    observer_inactive: None,
                    browser: flagged,
                }],
                configured_workers: 1,
                workers_used: None,
                runners: Vec::new(),
            };
            let mut expected = browser;
            expected["supported"] = json!(supported);
            assert_eq!(diagnostics.json()["runnerVersions"][0]["browser"], expected);
        }
    }

    #[test]
    fn timeout_diagnostics_retain_raw_and_counted_totals() {
        // The runner reported a test timeout; the job itself finished in time.
        let test_timeout = || vec![MutantSetup::example(TestState::TimedOut, false, true)];
        let job_timeout = vec![MutantSetup::example(TestState::TimedOut, true, false)];
        let outcomes = [
            MutantOutcome::example(0, Verdict::CountedTimeout, test_timeout()),
            MutantOutcome::example(1, Verdict::TimedOut, test_timeout()),
            MutantOutcome::example(2, Verdict::TimedOut, job_timeout),
            MutantOutcome::example(3, Verdict::ExecutionError, test_timeout()),
        ];
        let breakdown = UnresolvedBreakdown::of(&outcomes).json();
        assert_eq!(breakdown["timedOut"], 3);
        assert_eq!(breakdown["testTimedOut"], 2);
        assert_eq!(breakdown["countedTimeouts"], 1);
        assert_eq!(breakdown["executionError"], 1);
    }

    #[test]
    fn observer_diagnostics_use_each_setups_runner_receipt() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        let mut jest = captured.config.setups[0].clone();
        jest.name = "jest".into();
        jest.runner = Runner::Jest;
        let mut vitest = jest.clone();
        vitest.name = "vitest".into();
        vitest.runner = Runner::Vitest;
        captured.config.setups.extend([jest, vitest]);
        for (node, state, reason) in [
            (Some("24.20.0"), "active", None),
            (Some("24.21.0"), "active", None),
            (Some("24.22.0"), "active", None),
            (Some("24.22.2"), "active", None),
            (Some("24.20.1"), "active", None),
            (Some("24.99.99"), "active", None),
            (Some("24.19.99"), "inactive", Some("node-version")),
            (Some("25.0.0"), "inactive", Some("node-version")),
            (Some("024.21.0"), "inactive", Some("node-version")),
            (Some("24.21.0+build"), "inactive", Some("node-version")),
            (Some("24.21.0-rc.1"), "inactive", Some("node-version")),
            (None, "inactive", Some("node-version")),
        ] {
            let setups = [(); 3].map(|()| SetupCheck {
                baseline: Check::example(TestState::Passed, json!({"node":node})),
                ..SetupCheck::not_run("", false)
            });
            let diagnostics = captured.diagnostics(&setups, None).json();
            let versions = diagnostics["runnerVersions"].as_array().unwrap();
            assert_eq!(versions.len(), 3);
            assert_eq!(versions[0]["setup"], "unit");
            assert_eq!(versions[0]["runtime"]["node"], json!(node));
            assert_eq!(
                versions[0]["importFailureObserver"],
                json!({"state":state,"reason":reason})
            );
            for row in &versions[1..] {
                assert_eq!(
                    row["importFailureObserver"],
                    json!({"state":"inactive","reason":"runner"})
                );
            }
        }
        let diagnostics = captured
            .diagnostics(
                &[
                    SetupCheck {
                        coverage: Check::example(TestState::Passed, json!({"node":"24.21.0"})),
                        ..SetupCheck::not_run("", false)
                    },
                    SetupCheck::not_run("", false),
                    SetupCheck::not_run("", false),
                ],
                None,
            )
            .json();
        assert_eq!(
            diagnostics["runnerVersions"][0]["importFailureObserver"]["state"],
            "active"
        );
        let diagnostics = captured
            .diagnostics(&[(); 3].map(|()| SetupCheck::not_run("", false)), None)
            .json();
        assert_eq!(
            diagnostics["runnerVersions"][0]["importFailureObserver"],
            json!({"state":"inactive","reason":"node-version"})
        );
    }

    #[test]
    fn diagnostics_keep_ranges_unknown_and_incomplete_work_distinct() {
        assert_eq!(version_comparison(Some("29.7.0"), Some("29.7.0")), "match");
        assert_eq!(
            version_comparison(Some("29.8.0"), Some("29.7.0")),
            "mismatch"
        );
        assert_eq!(
            version_comparison(Some("29.8.0"), Some("^29.7.0")),
            "not-comparable"
        );
        assert_eq!(version_comparison(None, Some("29.7.0")), "unavailable");
        let report = json!({"jest":"29.7.0","expo":"57.0.5",
            "actual":{"jest":"30.5.1","jest-expo":"60.0.0"}});
        assert_eq!(
            actual_version(Some(&report), Runner::Jest, "jest"),
            Some("30.5.1")
        );
        assert_eq!(
            actual_version(Some(&report), Runner::Jest, "jest-expo"),
            Some("60.0.0")
        );
        assert_eq!(
            actual_version(Some(&json!({"jest":"29.7.0"})), Runner::Jest, "jest"),
            None
        );

        let mut setup = Setup {
            name: "unit".into(),
            runner: Runner::Jest,
            cwd: ".".into(),
            test: vec![
                "node".into(),
                "node_modules/jest/bin/jest.js".into(),
                "--runInBand".into(),
            ],
            typecheck: None,
            typecheck_mutants: false,
            coverage: CoverageCommand {
                command: vec!["node".into(), "coverage.mjs".into()],
                report: "coverage.json".into(),
            },
            timeout_ms: 1000,
            mutant_timeout_factor: 5.0,
            mutant_timeout_min_ms: 30_000,
        };
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).effective,
            Some(1)
        );
        setup.test.push("--maxWorkers=1".into());
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );
        setup.test.pop();
        assert_eq!(
            runner_concurrency(&setup, &setup.coverage.command, "coverage", None).state(),
            "unavailable"
        );
        setup.test = vec![
            "node".into(),
            "node_modules/jest/bin/jest.js".into(),
            "--maxWorkers=1".into(),
            "--maxWorkers=2".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );
        setup.test = vec!["npm".into(), "test".into()];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );
        setup.test = vec![
            "node".into(),
            "wrapper-jest.mjs".into(),
            "jest".into(),
            "--maxWorkers=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );

        setup.runner = Runner::Node;
        setup.test = vec![
            "node".into(),
            "--test".into(),
            "--test-concurrency=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).effective,
            Some(7)
        );
        setup.test = vec![
            "node".into(),
            "--test".into(),
            "--".into(),
            "--test-concurrency=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );
        setup.test = vec![
            "node".into(),
            "wrapper.mjs".into(),
            "--test".into(),
            "--test-concurrency=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );

        setup.runner = Runner::Jest;
        setup.test = vec![
            "node".into(),
            "node_modules/jest/bin/jest.js".into(),
            "--".into(),
            "--runInBand".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );
        setup.test = vec![
            "node".into(),
            "node_modules/jest/bin/jest.js".into(),
            "--".into(),
            "--maxWorkers=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );

        setup.runner = Runner::Vitest;
        setup.test = vec![
            "node".into(),
            "node_modules/vitest/vitest.mjs".into(),
            "run".into(),
            "--maxWorkers=7".into(),
            "--no-file-parallelism".into(),
        ];
        let resolved = json!({"maxWorkers":1});
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", Some(&resolved)).effective,
            Some(1)
        );
        setup.test = vec![
            "node".into(),
            "wrapper.mjs".into(),
            "vitest".into(),
            "--maxWorkers=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", Some(&resolved)).state(),
            "unavailable"
        );
        setup.test = vec![
            "node".into(),
            "node_modules/vitest/vitest.mjs".into(),
            "run".into(),
            "--".into(),
            "--maxWorkers=7".into(),
        ];
        assert_eq!(
            runner_concurrency(&setup, &setup.test, "test", None).state(),
            "unavailable"
        );

        let outcomes = [
            MutantOutcome::example(0, Verdict::Cancelled, Vec::new()).with_execution_ms(20.0),
            MutantOutcome::example(1, Verdict::NotRun, Vec::new()).with_execution_ms(5.0),
            MutantOutcome::example(2, Verdict::Killed, Vec::new()).with_execution_ms(10.0),
        ];
        let diagnostics = MutationDiagnostics::of(&outcomes, 4, 100.0).json();
        assert_eq!(diagnostics["unresolvedBreakdown"]["cancelled"], 1);
        assert_eq!(diagnostics["unresolvedBreakdown"]["notRun"], 1);
        assert_eq!(diagnostics["slowestExecutions"][0]["id"], 0);
        assert_eq!(diagnostics["throughput"]["completedMutantsPerSecond"], 30.0);
        assert_eq!(diagnostics["workerTimeMs"], 35.0);
    }
