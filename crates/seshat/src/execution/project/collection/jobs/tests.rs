use super::*;

    #[test]
    fn inferred_any_keeps_setup_counts_nested_owners_and_unknowns_separate() {
        let source =
            "// 🎸\nconst top = value; function outer() { value; function inner() { value; } }";
        let analysis = Analysis::inspect("source.ts", source).unwrap();
        let mut measured = coverage::attribute(&analysis, "source.ts", source, std::iter::empty());
        let locations: Vec<_> = source
            .match_indices("value")
            .map(|(start, value)| json!({"start":start,"end":start + value.len()}))
            .collect();
        let setups = ["one", "two", "unknown", "excluded", "invalid"]
            .map(|name| SetupCheck::not_run(name, false));
        let findings = vec![
            json!([{"path":"source.ts","state":"known","locations":locations}]),
            json!([{"path":"source.ts","state":"known","locations":[]}]),
            Value::Null,
            json!([{"path":"source.ts","state":"not-in-program","locations":null}]),
            json!([{"path":"source.ts","state":"known","locations":[{"start":4,"end":5}]}]),
        ];
        attribute_inferred_any(
            &analysis,
            source,
            "source.ts",
            &setups,
            &findings,
            &mut measured,
        );
        for findings in measured
            .functions
            .iter()
            .map(|function| &function.inferred_any)
            .chain(std::iter::once(&measured.type_safety.inferred_any))
        {
            let findings: Vec<_> = findings.iter().flatten().map(InferredAny::json).collect();
            assert_eq!(findings[0]["count"], 1);
            assert_eq!(findings[0]["locations"].as_array().unwrap().len(), 1);
            assert_eq!(findings[1]["count"], 0);
            assert_eq!(findings[2]["state"], "unknown");
            assert_eq!(findings[2]["count"], Value::Null);
            assert_eq!(findings[3]["state"], "not-in-program");
            assert_eq!(findings[4]["state"], "unknown");
            assert_eq!(findings[4]["locations"], Value::Null);
        }
    }

    #[test]
    fn compiler_strictness_recognition_is_explicit_and_failures_are_bounded() {
        for (command, recognized) in [
            (
                vec!["node", "node_modules/typescript/bin/tsc", "-p", "."],
                true,
            ),
            (
                vec!["node.exe", "../node_modules/typescript/lib/tsc.js"],
                true,
            ),
            (vec!["tsc", "-p", "."], false),
            (vec!["npm", "run", "typecheck"], false),
            (
                vec![
                    "node",
                    "--require",
                    "hook.cjs",
                    "node_modules/typescript/bin/tsc",
                ],
                false,
            ),
            (vec!["node", "typecheck.cjs"], false),
        ] {
            let command: Vec<_> = command.into_iter().map(str::to_owned).collect();
            assert_eq!(direct_typescript(&command).is_some(), recognized);
        }
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let setup = &mut captured.config.setups[0];
        setup.typecheck = Some(vec![
            "node".into(),
            "node_modules/typescript/bin/tsc".into(),
        ]);
        let CompilerFindings {
            finding: missing,
            attempted,
            lifecycle_error,
        } = captured.compiler_strictness(&captured.config.setups[0], &evidence.0, 0);
        let missing = missing.strictness;
        assert_eq!(lifecycle_error, None);
        assert!(attempted);
        assert_eq!(missing.state, FindingState::Unknown);
        assert_eq!(missing.options, None);
        assert!(missing.error.unwrap().contains("ENOENT"));
        assert_eq!(missing.job.unwrap().exit, Some(0));

        captured.config.setups[0].typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        let CompilerFindings {
            finding: wrapper,
            attempted,
            lifecycle_error,
        } = captured.compiler_strictness(&captured.config.setups[0], &evidence.0, 0);
        assert_eq!(lifecycle_error, None);
        assert!(!attempted);
        assert_eq!(wrapper.strictness.state, FindingState::Unknown);
        assert!(wrapper.strictness.job.is_none());

        let compiler = captured.directory.0.join("node_modules/typescript");
        fs::create_dir_all(compiler.join("bin")).unwrap();
        fs::create_dir_all(compiler.join("lib")).unwrap();
        fs::write(compiler.join("bin/tsc"), "").unwrap();
        fs::write(compiler.join("package.json"), r#"{"name":"typescript"}"#).unwrap();
        fs::write(compiler.join("lib/typescript.js"), "while (true) {}").unwrap();
        captured.config.setups[0].typecheck = Some(vec![
            "node".into(),
            "node_modules/typescript/bin/tsc".into(),
        ]);
        captured.config.setups[0].timeout_ms = 30;
        let CompilerFindings {
            finding: timeout,
            attempted,
            lifecycle_error,
        } = captured.compiler_strictness(&captured.config.setups[0], &evidence.0, 0);
        assert_eq!(lifecycle_error, None);
        assert!(attempted);
        assert_eq!(timeout.strictness.state, FindingState::Unknown);
        assert!(timeout.strictness.job.unwrap().timed_out);
        assert!(!evidence.0.join("strictness-0.json").exists());
        assert!(!evidence.0.join("strictness-0-context.json").exists());
        drop(evidence);
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn reporter_arguments_expand_without_changing_the_program() {
        let fixture = super::super::tests::Fixture::new();
        let captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let args = vec![
            "node".into(),
            "-e".into(),
            r#"
            const fs = require('fs');
            if (!fs.existsSync(new URL(process.argv[1])) ||
                !fs.existsSync(process.argv[2].slice('--env='.length))) process.exit(1);
        "#
            .into(),
            "{seshatReporter}".into(),
            "--env={seshatEnvironment}".into(),
        ];
        let result = captured
            .run_job(
                &captured.config.setups[0],
                &args,
                &evidence.0,
                "argument-expansion",
                JobKind::Typecheck,
            )
            .unwrap();
        assert_eq!(result.state, TestState::Passed, "{}", result.details);
        drop(evidence);
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn helper_receipts_keep_their_report_shape_or_are_rejected() {
        let receipt = json!({"state":"known","compilerVersion":"6.0.3",
            "config":"tsconfig.json","configSource":"project",
            "options":{"strict":true,"noCheck":false,"exactOptionalPropertyTypes":null},
            "disabled":[],"unsupported":["future"],"enabledBypassOptions":["skipLibCheck"],
            "error":null,"typecheck":"passed",
            "inferredAny":{"state":"known","sources":[{"path":"a.ts","state":"known",
                "locations":[]}],"error":null,"ms":12}});
        let findings = HelperFindings::from_receipt(receipt.clone()).unwrap();
        assert!(findings.typechecked);
        assert_eq!(findings.sources, receipt["inferredAny"]["sources"]);
        let mut strictness = receipt.clone();
        for key in ["typecheck", "inferredAny"] {
            strictness.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(findings.strictness.json(), strictness);
        // An integer time stays an integer.
        assert_eq!(
            findings.inferred_any.json().to_string(),
            r#"{"error":null,"ms":12,"state":"known"}"#
        );
        let without_summary = |summary: Value| {
            let mut changed = receipt.clone();
            changed["inferredAny"] = summary;
            let findings = HelperFindings::from_receipt(changed).unwrap();
            assert_eq!(findings.inferred_any.state, FindingState::Unknown);
            assert_eq!(findings.sources, Value::Null);
        };
        without_summary(json!([1]));
        without_summary(json!({"state":"unknown","sources":[],"error":"failed","ms":1}));
        for (pointer, value) in [
            ("/state", json!("partial")),
            ("/unsupported", Value::Null),
            ("/extra", json!(1)),
            ("/inferredAny/state", json!(5)),
            ("/inferredAny/extra", json!(1)),
        ] {
            let mut invalid = receipt.clone();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            invalid.pointer_mut(parent).unwrap()[key] = value;
            let error = HelperFindings::from_receipt(invalid).err().unwrap();
            assert!(
                error.starts_with("invalid compiler strictness receipt"),
                "{pointer}"
            );
        }
    }

    #[test]
    fn jobs_use_fresh_temporary_directories_and_remove_them() {
        let fixture = super::super::tests::Fixture::new();
        let captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let record = fixture._directory.0.join("temporary-path");
        let stopped = AtomicBool::new(false);
        let mut previous = None;
        for (id, kind, hang) in [
            ("typecheck", JobKind::Typecheck, false),
            ("test", JobKind::Test, false),
            ("coverage", JobKind::Coverage(Path::new("unused")), false),
            (
                "mutant",
                JobKind::Mutant(Duration::from_secs(2), &stopped),
                true,
            ),
        ] {
            let args = vec!["node".into(), "-e".into(), r#"
                const fs = require('fs'), os = require('os'), path = require('path');
                const tmp = os.tmpdir();
                fs.writeFileSync(process.argv[1], tmp);
                if (![process.env.TMPDIR, process.env.TEMP, process.env.TMP].every(p => p === tmp)) throw Error('temp variables differ');
                if (path.dirname(tmp) !== process.cwd()) throw Error('temp directory outside copy');
                fs.writeFileSync(path.join(tmp, 'leftover'), 'job artifact');
                fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                    executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node,
                    complete:true, passed:1, failed:0, errors:0}));
                if (process.argv[2] === 'hang') setInterval(() => {}, 1000);
            "#.into(), record.to_string_lossy().into_owned(), if hang { "hang" } else { "exit" }.into()];
            let result = captured
                .run_job(&captured.config.setups[0], &args, &evidence.0, id, kind)
                .unwrap();
            assert_eq!(
                result.state,
                if hang {
                    TestState::TimedOut
                } else {
                    TestState::Passed
                },
                "{}",
                result.details
            );
            let temporary = PathBuf::from(fs::read_to_string(&record).unwrap());
            let root = PathBuf::from(module_path(&captured.directory.0).unwrap());
            assert_eq!(temporary.parent(), Some(root.as_path()));
            assert_ne!(previous.as_ref(), Some(&temporary));
            assert!(!temporary.exists());
            previous = Some(temporary);
        }
        evidence.close().unwrap();
        drop(captured);
        fixture.assert_clean();
    }

    // The deadline outranks an error from the same job, with a valid receipt too.
    #[test]
    #[cfg(unix)]
    fn a_job_past_its_deadline_is_timed_out_despite_a_pipe_error() {
        let fixture = super::super::tests::Fixture::new();
        let captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let stopped = AtomicBool::new(false);
        // A detached descendant keeps the output pipe open after the job's
        // process group is stopped, and exits by itself soon after.
        let args = vec![
            "node".into(),
            "-e".into(),
            r#"
            require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node,
                complete:true, passed:1, failed:0, errors:0}));
            require('child_process').spawn(process.execPath, ['-e', 'setTimeout(() => {}, 6000)'],
                {detached:true, stdio:'inherit'});
            setInterval(() => {}, 1000);
        "#
            .into(),
        ];
        let result = captured
            .run_job(
                &captured.config.setups[0],
                &args,
                &evidence.0,
                "deadline",
                JobKind::Mutant(Duration::from_secs(3), &stopped),
            )
            .unwrap();
        let job = result.job.as_ref().unwrap();
        assert!(job.timed_out, "{}", job.json());
        assert!(job.pipe_error.is_some(), "{}", job.json());
        assert!(result.report().is_some(), "{}", result.details);
        assert_eq!(result.state, TestState::TimedOut);
        assert!(!result.can_continue_mutation());
        evidence.close().unwrap();
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    #[cfg(unix)]
    fn detached_browser_shutdown_finishes_before_removing_temporary_files() {
        let fixture = super::super::tests::Fixture::new();
        let captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let record = fixture._directory.0.join("temporary-path");
        let args = vec!["node".into(), "-e".into(), r#"
            const fs = require('fs'), path = require('path'), tmp = require('os').tmpdir();
            fs.writeFileSync(process.argv[1], tmp);
            const child = require('child_process').spawn(process.execPath, ['-e', `
                setTimeout(() => {
                    const fs = require('fs');
                    fs.mkdirSync(process.env.TMPDIR, {recursive:true});
                    fs.writeFileSync(require('path').join(process.env.TMPDIR, 'shutdown'), 'late write');
                }, 1000);
            `], {detached:true, stdio:'ignore'});
            fs.writeFileSync(process.env.SESHAT_RECEIPT + '.browser-processes', JSON.stringify([child.pid]));
            setInterval(() => {}, 1000);
        "#.into(), record.to_string_lossy().into_owned()];
        let stopped = AtomicBool::new(false);
        let result = captured
            .run_job(
                &captured.config.setups[0],
                &args,
                &evidence.0,
                "late-writer",
                JobKind::Mutant(Duration::from_millis(500), &stopped),
            )
            .unwrap();
        assert_eq!(result.state, TestState::TimedOut, "{}", result.details);
        assert!(!result.cleanup_failed(), "{}", result.details);
        // The writer must have had time to run even with the exit-wait removed.
        thread::sleep(Duration::from_millis(1500));
        assert!(!Path::new(&fs::read_to_string(record).unwrap()).exists());
        assert!(
            !evidence
                .0
                .join("late-writer.json.browser-processes")
                .exists()
        );
        evidence.close().unwrap();
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn temporary_cleanup_errors_prevent_counting_deadlines() {
        let fixture = super::super::tests::Fixture::new();
        let captured = fixture.capture().unwrap();
        let evidence = captured.prepare_evidence().unwrap();
        let args = vec![
            "node".into(),
            "-e".into(),
            r#"
            const fs = require('fs'), tmp = require('os').tmpdir();
            fs.rmSync(tmp, {recursive:true});
            fs.writeFileSync(tmp, 'directory replaced by a file');
            setInterval(() => {}, 1000);
        "#
            .into(),
        ];
        let stopped = AtomicBool::new(false);
        let result = captured
            .run_job(
                &captured.config.setups[0],
                &args,
                &evidence.0,
                "cleanup-failure",
                JobKind::Mutant(Duration::from_secs(2), &stopped),
            )
            .unwrap();
        assert_eq!(result.state, TestState::TimedOut);
        let cleanup_error = result.job.as_ref().unwrap().cleanup_error.as_deref();
        assert!(cleanup_error.unwrap().contains("cleanup"));
        assert!(!result.can_continue_mutation());
        assert_eq!(result.assessment_state(true, true), TestState::TimedOut);
        evidence.close().unwrap();
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn completed_jobs_release_artifacts_and_workers_follow_the_plan() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        captured.config.workers = usize::MAX;
        captured.config.setups[0].typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        captured.config.setups[0].test = vec!["node".into(), "-e".into(), r#"
            const fs = require('fs'), path = require('path');
            const receipt = process.env.SESHAT_RECEIPT;
            const names = fs.readdirSync(path.dirname(receipt));
            if (names.filter(n => n.startsWith('node-load-')).length !== 2 || names.some(n => n.includes('.json.load-') || n.includes('.json.events-'))) throw Error('old job artifacts retained');
            fs.writeFileSync(receipt + '.load-1.json', '{}');
            fs.writeFileSync(receipt + '.events-fixture', '{}');
            fs.writeFileSync(receipt, JSON.stringify({version:1, executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node, complete:true, passed:1, failed:0, errors:0}));
        "#.into()];
        let evidence = captured.prepare_evidence().unwrap();
        for id in ["first", "second"] {
            let result = captured
                .run_job(
                    &captured.config.setups[0],
                    &captured.config.setups[0].test,
                    &evidence.0,
                    id,
                    JobKind::Test,
                )
                .unwrap();
            assert_eq!(result.state, TestState::Passed, "{}", result.details);
            assert_eq!(result.report().unwrap()["executionId"], id);
            assert_eq!(fs::read_dir(&evidence.0).unwrap().count(), 13);
        }
        evidence.close().unwrap();
        let config = captured.config.clone();
        let report = captured.assess(AssessmentMode::Mutate, false).unwrap();
        assert_eq!(report["complete"], true, "{report}");
        assert_eq!(report["mutation"]["planned"], 2);
        assert_eq!(report["mutation"]["workersUsed"], 2);
        assert_eq!(report["mutation"]["completed"], 2);
        fixture.assert_clean();

        // A generated invalid link fails worker preparation without disk exhaustion.
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        captured.config = config;
        create_link("missing", captured.directory.0.join("generated-link")).unwrap();
        let report = captured.assess(AssessmentMode::Mutate, false).unwrap();
        assert_eq!(report["complete"], false);
        assert_eq!(report["mutation"]["planned"], 2);
        assert_eq!(report["mutation"]["workersUsed"], 0);
        assert_eq!(report["mutation"]["notRun"], 2);
        assert!(report["mutation"]["score"].is_null());
        assert!(
            report["mutation"]["error"]
                .as_str()
                .unwrap()
                .contains("resolve link")
        );
        fixture.assert_clean();
    }
