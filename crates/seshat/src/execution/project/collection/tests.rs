use super::*;

    // A stand-in TypeScript package whose `lib/typescript.js` runs inside the
    // compiler findings helper and writes `receipt` in its place.
    fn stub_typescript(project: &Path, receipt: &str) -> Vec<String> {
        stub_typescript_script(
            project,
            &format!("require('fs').writeFileSync(process.argv[3], {receipt:?}); process.exit(0);"),
        )
    }

    // As above, with `script` as the whole stand-in module.
    fn stub_typescript_script(project: &Path, script: &str) -> Vec<String> {
        let compiler = project.join("node_modules/typescript");
        fs::create_dir_all(compiler.join("bin")).unwrap();
        fs::create_dir_all(compiler.join("lib")).unwrap();
        fs::write(compiler.join("bin/tsc"), "").unwrap();
        fs::write(compiler.join("package.json"), r#"{"name":"typescript"}"#).unwrap();
        fs::write(compiler.join("lib/typescript.js"), script).unwrap();
        vec!["node".into(), "node_modules/typescript/bin/tsc".into()]
    }

    #[test]
    fn a_helper_that_cannot_be_cleaned_up_stops_every_later_job() {
        // Its receipt path is a directory, which cannot be removed as a file.
        let unremovable = (
            "require('fs').mkdirSync(process.argv[3]); process.exit(0);",
            "cleanupError",
        );
        // A detached descendant keeps the helper's output pipe open after it
        // exits. Windows stops it with the helper's Job, so the pipe closes.
        let held_pipe: &[(&str, &str)] = if cfg!(unix) {
            &[(
                "require('child_process').spawn(process.execPath, ['-e', 'setTimeout(() => {}, 4000)'], {detached:true, stdio:'inherit'}); require('fs').writeFileSync(process.argv[3], '{}'); process.exit(0);",
                "pipeError",
            )]
        } else {
            &[]
        };
        let faults = [unremovable].into_iter().chain(held_pipe.iter().copied());
        for ((script, recorded), mode) in faults.zip([AssessmentMode::Check, AssessmentMode::Crap])
        {
            let fixture = super::super::tests::Fixture::new();
            let typecheck = stub_typescript_script(&fixture.project, script);
            let mut captured = fixture.capture().unwrap();
            captured.config.setups[0].typecheck = Some(typecheck);
            let mut second = captured.config.setups[0].clone();
            second.name = "second".into();
            second.coverage.report = "second-coverage.json".into();
            captured.config.setups.push(second);
            let result = captured.assess(mode, false).unwrap();
            assert_eq!(result["complete"], false, "{result}");
            if mode == AssessmentMode::Check {
                // No mutant ran and no score is reported.
                assert_eq!(result["mutation"]["jobsAttempted"], 0, "{result}");
                assert!(result["mutation"]["score"].is_null(), "{result}");
            }
            // Only the first setup's helper ran.
            assert_eq!(result["jobsAttempted"], 1, "{result}");
            let [first, second] = [&result["setups"][0], &result["setups"][1]];
            let finding = &first["compilerStrictness"];
            assert_eq!(finding["state"], "unknown", "{result}");
            assert!(
                finding["error"]
                    .as_str()
                    .unwrap()
                    .starts_with("compiler findings helper cleanup failed"),
                "{result}"
            );
            assert_eq!(finding["job"]["exit"], 0, "{result}");
            assert!(finding["job"][recorded].is_string(), "{result}");
            assert_eq!(
                second["compilerStrictness"]["error"],
                "not run: an earlier compiler findings helper could not be cleaned up"
            );
            for setup in [first, second] {
                for phase in ["typecheck", "baseline", "coverage"] {
                    assert_eq!(setup[phase]["state"], "not-run", "{phase}: {result}");
                }
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn an_ordinary_helper_failure_keeps_its_job_and_blocks_nothing() {
        for (script, error, timeout_ms) in [
            (
                "while (true) {}",
                "compiler strictness helper did not complete successfully",
                500,
            ),
            // A changed source is caught again by the next job's own check.
            (
                "require('fs').writeFileSync('src/calc.ts', 'changed'); require('fs').writeFileSync(process.argv[3], '{}'); process.exit(0);",
                "captured source changed during execution",
                30_000,
            ),
        ] {
            let fixture = super::super::tests::Fixture::new();
            let typecheck = stub_typescript_script(&fixture.project, script);
            let mut captured = fixture.capture().unwrap();
            captured.config.setups[0].typecheck = Some(typecheck);
            captured.config.setups[0].timeout_ms = timeout_ms;
            let result = captured.assess(AssessmentMode::Crap, false).unwrap();
            let setup = &result["setups"][0];
            let finding = &setup["compilerStrictness"];
            assert_eq!(finding["state"], "unknown", "{result}");
            assert!(finding["job"].is_object(), "{result}");
            assert!(
                finding["error"].as_str().unwrap().starts_with(error),
                "{result}"
            );
            // The next job was still started.
            assert_ne!(setup["typecheck"]["state"], "not-run", "{result}");
            fixture.assert_clean();
        }
    }

    #[test]
    fn malformed_browser_and_helper_receipts_stay_unknown() {
        assert_eq!(browser_support(Some(&json!({"browser":[1]}))), None);
        for (receipt, error) in [
            ("[1]", "compiler strictness receipt is not an object"),
            (
                r#"{"state":"known","compilerVersion":"6.0.3","config":null,"configSource":null,
                    "options":null,"disabled":[],"unsupported":[],"enabledBypassOptions":[],
                    "error":null,"inferredAny":[1]}"#,
                "",
            ),
        ] {
            let fixture = super::super::tests::Fixture::new();
            let typecheck = stub_typescript(&fixture.project, receipt);
            let mut captured = fixture.capture().unwrap();
            captured.config.setups[0].typecheck = Some(typecheck);
            let result = captured.assess(AssessmentMode::Crap, false).unwrap();
            let setup = &result["setups"][0];
            assert_eq!(setup["inferredAny"]["state"], "unknown", "{result}");
            if error.is_empty() {
                // Only the summary is dropped; the strictness settings are kept.
                assert_eq!(setup["compilerStrictness"]["state"], "known", "{result}");
            } else {
                assert_eq!(setup["compilerStrictness"]["state"], "unknown");
                assert_eq!(setup["compilerStrictness"]["error"], error);
                // A rejected receipt still keeps the job that wrote it.
                assert_eq!(setup["compilerStrictness"]["job"]["exit"], 0);
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn invalid_declarations_stop_assessment_before_mutation() {
        let fixture = super::super::tests::Fixture::new();
        fs::write(
            fixture.project.join("src/calc.ts"),
            "export const below = (value: number) => value /* seshat-equivalent < -> >: r */ < 3;\n",
        )
        .unwrap();
        // A direct compiler command would start the compiler findings helper.
        let typecheck = stub_typescript(&fixture.project, "{}");
        let mut captured = fixture.capture().unwrap();
        captured.config.setups[0].typecheck = Some(typecheck);
        let result = captured.assess(AssessmentMode::Mutate, false).unwrap();
        let source = result["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["path"] == "src/calc.ts")
            .unwrap();
        assert!(
            source["error"]
                .as_str()
                .unwrap()
                .starts_with("seshat-equivalent at byte 46: no eligible"),
            "{result}"
        );
        assert_eq!(result["complete"], false);
        assert_eq!(result["setups"][0]["baseline"]["state"], "not-run");
        assert_eq!(result["mutation"]["jobsAttempted"], 0);
        // An input error starts no job at all.
        assert_eq!(result["jobsAttempted"], 0, "{result}");
        assert_eq!(
            result["setups"][0]["compilerStrictness"]["error"],
            "not run: a source has an input error"
        );
        fixture.assert_clean();
    }

    #[test]
    fn declared_equivalents_follow_verdicts_in_both_strategies() {
        for switching in [false, true] {
            for (behaviour, verdict, status) in [
                ("pass", "equivalent", "equivalent"),
                ("fail", "killed", "stale"),
                ("runner-error", "execution-error", "unresolved"),
                ("hang", "timed-out", "unresolved"),
            ] {
                let fixture = super::super::tests::Fixture::new();
                let source = "export const below = (value: number) => value /* seshat-equivalent < -> <=: never 3 */ < 3;\n";
                fs::write(fixture.project.join("src/calc.ts"), source).unwrap();
                let mut captured = fixture.capture().unwrap();
                captured
                    .sources
                    .retain(|(path, _)| path == Path::new("src/calc.ts"));
                captured.config.count_timeouts_as_killed = true;
                let setup = &mut captured.config.setups[0];
                setup.mutant_timeout_min_ms = 3000;
                setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
                // Mutant 0 is the declared `<` -> `<=`; mutant 1 is always killed.
                setup.test = vec![
                    "node".into(),
                    "-e".into(),
                    format!(
                        r#"
                    const fs = require('fs'), id = process.env.SESHAT_EXECUTION_ID;
                    const report = {{version:1, executionId:id, node:process.versions.node,
                        complete:true, passed:1, failed:0, errors:0}};
                    let failed = id.includes('-mutant-1-');
                    if (id.includes('-mutant-0-')) {{
                        if ('{behaviour}' === 'hang') while (true) {{}}
                        if ('{behaviour}' === 'runner-error') report.errors = 1;
                        failed = '{behaviour}' !== 'pass';
                    }}
                    if (failed) {{ report.passed = 0; report.failed = 1; process.exitCode = 1; }}
                    fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify(report));
                "#
                    ),
                ];
                let result = captured
                    .assess_with_strategy(AssessmentMode::Mutate, false, switching)
                    .map(Assessment::json)
                    .unwrap();
                let context = format!("{switching} {behaviour}: {result}");
                let mutation = &result["mutation"];
                let outcome = &mutation["outcomes"][0];
                let start = source.find("/*").unwrap();
                let end = source.find("*/").unwrap() + 2;
                assert_eq!(outcome["verdict"], verdict, "{context}");
                assert_eq!(
                    outcome["equivalence"],
                    json!({"start":start,"end":end,"reason":"never 3","status":status})
                );
                assert!(mutation["outcomes"][1]["equivalence"].is_null());
                assert_eq!(mutation["outcomes"][1]["verdict"], "killed");
                assert_eq!(
                    result["sources"][0]["result"]["equivalentDeclarations"],
                    json!([{"start":start,"end":end,"offset":source.find("< 3").unwrap(),
                        "original":"<","replacement":"<=","reason":"never 3","localId":0,
                        "status":status}])
                );
                let equivalent = usize::from(verdict == "equivalent");
                let counted = usize::from(behaviour == "hang");
                assert_eq!(mutation["equivalent"], equivalent);
                assert_eq!(mutation["perOperator"][0]["equivalent"], equivalent);
                assert_eq!(
                    mutation["staleDeclarations"],
                    usize::from(status == "stale")
                );
                assert_eq!(mutation["survived"], 0);
                assert_eq!(mutation["killed"], 1 + usize::from(verdict == "killed"));
                assert_eq!(mutation["countedTimeouts"], counted);
                assert_eq!(outcome["countedAsKilled"], counted == 1);
                let resolved = behaviour != "runner-error";
                assert_eq!(mutation["complete"], resolved, "{context}");
                assert_eq!(mutation["unresolved"], usize::from(!resolved));
                assert_eq!(
                    mutation["score"],
                    if resolved { json!(100.0) } else { Value::Null }
                );
                fixture.assert_clean();
            }
        }
    }

    #[test]
    fn typechecked_mutants_resolve_as_compile_errors_outside_the_score() {
        for checked in [false, true] {
            let fixture = super::super::tests::Fixture::new();
            fs::write(
                fixture.project.join("src/calc.ts"),
                "export const below = (value: number) => value < 3;\n",
            )
            .unwrap();
            let mut captured = fixture.capture().unwrap();
            captured
                .sources
                .retain(|(path, _)| path == Path::new("src/calc.ts"));
            // A second worker must typecheck its own unchanged copy first.
            captured.config.workers = 2;
            let setup = &mut captured.config.setups[0];
            setup.typecheck_mutants = checked;
            // With this factor a worker typecheck would lift the limit above
            // the floor; the test baselines alone leave it there.
            setup.mutant_timeout_factor = 20.0;
            setup.mutant_timeout_min_ms = 3000;
            // Rejects the `>=` mutant, as tsc rejects a type-invalid one. The
            // wait makes each typecheck slower than the tests.
            setup.typecheck = Some(vec![
                "node".into(),
                "-e".into(),
                "Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300); process.exitCode = require('fs').readFileSync('src/calc.ts', 'utf8').includes('>=') ? 2 : 0".into(),
            ]);
            // Mutant 0 (`<=`) survives; mutant 1 (`>=`) fails its tests.
            setup.test = vec![
                "node".into(),
                "-e".into(),
                r#"
                    const fs = require('fs'), id = process.env.SESHAT_EXECUTION_ID;
                    const failed = id.includes('-mutant-1-');
                    fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                        executionId:id, node:process.versions.node, complete:true,
                        passed:failed ? 0 : 1, failed:failed ? 1 : 0, errors:0}));
                    if (failed) process.exitCode = 1;
                "#
                .into(),
            ];
            let mut switched = fixture.capture().unwrap();
            switched.config.setups = captured.config.setups.clone();
            let error = switched
                .assess_with_strategy(AssessmentMode::Mutate, false, true)
                .map(Assessment::json);
            assert_eq!(error.is_err(), checked, "{error:?}");
            let result = captured
                .assess_with_strategy(AssessmentMode::Mutate, false, false)
                .map(Assessment::json)
                .unwrap();
            let mutation = &result["mutation"];
            let [survivor, rejected] = [&mutation["outcomes"][0], &mutation["outcomes"][1]];
            assert_eq!(survivor["verdict"], "survived", "{result}");
            assert_eq!(
                survivor["setups"][0]["jobsAttempted"],
                1 + usize::from(checked)
            );
            assert_eq!(
                survivor["setups"][0]["typecheck"]["state"],
                if checked {
                    json!("passed")
                } else {
                    Value::Null
                }
            );
            if checked {
                assert_eq!(rejected["verdict"], "compile-error");
                assert_eq!(rejected["setups"][0]["state"], "compile-error");
                assert_eq!(rejected["setups"][0]["jobsAttempted"], 1);
                assert_eq!(rejected["setups"][0]["typecheck"]["exit"], 2);
            } else {
                assert_eq!(rejected["verdict"], "killed");
            }
            let phases: Vec<_> = mutation["workerBaselines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (row["phase"].clone(), row["state"].clone()))
                .collect();
            let mut expected = vec![(Value::Null, json!("passed"))];
            if checked {
                expected.insert(0, (json!("typecheck"), json!("passed")));
            }
            assert_eq!(phases, expected);
            // A worker's typecheck is not a baseline and must not set the limit.
            let slowest = mutation["workerBaselines"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["phase"].is_null())
                .chain([&result["setups"][0]["baseline"]])
                .map(|row| row["ms"].as_f64().unwrap())
                .fold(0.0, f64::max);
            assert_eq!(
                result["setups"][0]["mutantTimeoutMs"],
                ((slowest * 20.0).ceil() as u64).max(3000),
                "{result}"
            );
            assert_eq!(mutation["compileErrors"], usize::from(checked));
            assert_eq!(
                mutation["perOperator"][0]["compileErrors"],
                usize::from(checked)
            );
            assert_eq!(mutation["killed"], usize::from(!checked));
            assert_eq!(mutation["complete"], true);
            assert_eq!(mutation["unresolved"], 0);
            assert_eq!(mutation["score"], if checked { 0.0 } else { 50.0 });
            // Extreme bodies are not typechecked, so pseudo-testing is unchanged.
            for row in result["pseudoTesting"]["outcomes"].as_array().unwrap() {
                assert!(row["setups"][0]["typecheck"].is_null(), "{row}");
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn failed_mutant_typechecks_stay_unresolved() {
        let fixture = super::super::tests::Fixture::new();
        fs::write(
            fixture.project.join("src/calc.ts"),
            "export const below = (value: number) => value < 3;\n",
        )
        .unwrap();
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        let setup = &mut captured.config.setups[0];
        setup.typecheck_mutants = true;
        // A non-zero exit after changing the source is not the mutant's rejection.
        setup.typecheck = Some(vec![
            "node".into(),
            "-e".into(),
            "const fs = require('fs'); if (fs.readFileSync('src/calc.ts', 'utf8').includes('>=')) { fs.writeFileSync('src/calc.ts', ''); process.exitCode = 2; }".into(),
        ]);
        setup.test = vec![
            "node".into(),
            "-e".into(),
            r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node,
                complete:true, passed:1, failed:0, errors:0}));"#
                .into(),
        ];
        let result = captured
            .assess_with_strategy(AssessmentMode::Mutate, false, false)
            .map(Assessment::json)
            .unwrap();
        let rejected = &result["mutation"]["outcomes"][1];
        assert_eq!(rejected["verdict"], "execution-error", "{result}");
        assert!(!rejected["setups"][0]["typecheck"]["sourceError"].is_null());
        assert_eq!(result["mutation"]["compileErrors"], 0);
        assert_eq!(result["mutation"]["complete"], false);
        fixture.assert_clean();
    }

    #[test]
    fn requested_workers_remain_distinct_when_assessment_aborts() {
        for mode in [AssessmentMode::Mutate, AssessmentMode::Crap] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            captured.config.workers = 4;
            captured.config.setups[0].typecheck =
                Some(vec!["node".into(), "-e".into(), "process.exit(1)".into()]);
            let result = captured.assess(mode, false).unwrap();
            assert_eq!(result["complete"], false);
            let concurrency = &result["diagnostics"]["concurrency"]["seshat"];
            assert_eq!(concurrency["configuredWorkers"], 4);
            if mode == AssessmentMode::Mutate {
                assert_eq!(concurrency["state"], "known");
                assert_eq!(concurrency["effectiveWorkers"], 0);
                assert_eq!(result["mutation"]["jobsAttempted"], 0);
            } else {
                assert_eq!(concurrency["state"], "not-requested");
                assert!(concurrency["effectiveWorkers"].is_null());
            }
            assert!(result["setups"][0]["mutantTimeoutMs"].is_null(), "{result}");
            fixture.assert_clean();
        }
    }

    #[test]
    fn attribution_failure_allows_mutations_but_original_job_failures_stop_them() {
        for failure in ["attribution", "typecheck", "baseline", "coverage"] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            let setup = &mut captured.config.setups[0];
            setup.typecheck = Some(vec![
                "node".into(),
                "-e".into(),
                if failure == "typecheck" {
                    "process.exit(1)"
                } else {
                    ""
                }
                .into(),
            ]);
            setup.test = vec![
                "node".into(),
                "-e".into(),
                format!(
                    r#"
                import('./src/calc.ts').then(({{below}}) => {{
                    const passed = below(0) && {baseline_passes};
                    require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({{
                        version:1, executionId:process.env.SESHAT_EXECUTION_ID,
                        node:process.versions.node, complete:true,
                        passed:passed ? 1 : 0, failed:passed ? 0 : 1, errors:0
                    }}));
                    process.exitCode = passed ? 0 : 1;
                }});
            "#,
                    baseline_passes = failure != "baseline"
                ),
            ];
            setup.coverage.command = vec![
                "node".into(),
                "-e".into(),
                format!(
                    r#"
                const fs = require('fs'), path = require('path');
                const report = {{}};
                for (const file of ['src/calc.ts','src/nested/render.tsx','packages/rules/index.ts']) {{
                    const source = fs.readFileSync(file, 'utf8'), name = path.resolve(file);
                    const start = source.indexOf('=>') + 3, end = source.indexOf(';', start);
                    const loc = {{start:{{line:1,column:start}},end:{{line:1,column:end}}}};
                    report[name] = {{path:name, statementMap:{{0:loc}}, s:{{0:1}}, branchMap:{{}}, b:{{}}}};
                    if (file === 'src/calc.ts') {{
                        report[name].branchMap = {{0:{{type:'unknown',loc,locations:[loc]}}}};
                        report[name].b = {{0:[1]}};
                    }}
                }}
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync('coverage/coverage-final.json', {coverage});
                fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({{
                    version:1, executionId:process.env.SESHAT_EXECUTION_ID,
                    node:process.versions.node, complete:true, passed:1, failed:0, errors:0
                }}));
            "#,
                    coverage = if failure == "coverage" {
                        "'invalid JSON'"
                    } else {
                        "JSON.stringify(report)"
                    }
                ),
            ];
            let result = captured.assess(AssessmentMode::Check, false).unwrap();
            assert_eq!(result["complete"], false, "{failure}: {result}");
            if failure == "attribution" {
                assert_eq!(
                    result["sources"][1]["result"]["functions"][0]["coverage"],
                    1.0
                );
                assert_eq!(result["mutation"]["complete"], true, "{result}");
                assert_eq!(result["mutation"]["jobsAttempted"], 2);
                assert_eq!(result["mutation"]["killed"], 1);
                assert_eq!(result["mutation"]["survived"], 1);
                assert_eq!(result["mutation"]["score"], 50.0);
            } else {
                assert_eq!(
                    result["mutation"]["jobsAttempted"], 0,
                    "{failure}: {result}"
                );
                assert_eq!(
                    result["mutation"]["outcomes"][0]["setups"][0]["state"],
                    "not-run"
                );
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn unresolved_jobs_allow_later_setups_and_mutants() {
        for (switching, workers) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
            for fault in ["missing", "invalid", "replayed", "runner-error", "deadline"] {
                let fixture = super::super::tests::Fixture::new();
                let mut captured = fixture.capture().unwrap();
                captured
                    .sources
                    .retain(|(path, _)| path == Path::new("src/calc.ts"));
                captured.config.workers = workers;
                // The opt-in changes none of these: timeoutMs cuts the deadline short.
                let opted_in = workers == 2;
                captured.config.count_timeouts_as_killed = opted_in;
                let mut first = captured.config.setups[0].clone();
                if fault == "deadline" {
                    first.timeout_ms = 3000;
                }
                first.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
                let receipt = r#"
                    const fs = require('fs'), path = process.env.SESHAT_RECEIPT;
                    const id = process.env.SESHAT_EXECUTION_ID;
                    const mutant = id.includes('-mutant-0-');
                    const report = {version:1, executionId:id, node:process.versions.node,
                        complete:true, passed:1, failed:0, errors:0};
                "#;
                first.test = vec![
                    "node".into(),
                    "-e".into(),
                    format!(
                        r#"{receipt}
                    if (mutant) {{
                        if ('{fault}' === 'missing') process.exit(1);
                        if ('{fault}' === 'deadline') {{ while (true) {{}} }}
                        if ('{fault}' === 'invalid') {{ fs.writeFileSync(path, '{{'); process.exit(1); }}
                        if ('{fault}' === 'replayed') report.executionId = 'old-execution';
                        if ('{fault}' === 'runner-error') report.errors = 1;
                    }}
                    fs.writeFileSync(path, JSON.stringify(report));
                    process.exitCode = mutant ? 1 : 0;
                    "#
                    ),
                ];
                let mut second = first.clone();
                second.name = "second".into();
                second.coverage.report = "second-coverage.json".into();
                second.test = vec![
                    "node".into(),
                    "-e".into(),
                    format!(
                        r#"{receipt}
                    if (mutant) {{ report.passed = 0; report.failed = 1; }}
                    fs.writeFileSync(path, JSON.stringify(report));
                    process.exitCode = mutant ? 1 : 0;
                    "#
                    ),
                ];
                captured.config.setups = vec![first, second];
                let result = captured
                    .assess_with_strategy(AssessmentMode::Mutate, false, switching)
                    .map(Assessment::json)
                    .unwrap();
                let mutation = &result["mutation"];
                assert_eq!(mutation["planned"], 2);
                assert_eq!(mutation["completed"], 2, "{fault}: {result}");
                assert_eq!(mutation["notRun"], 0);
                assert_eq!(mutation["jobsAttempted"], 4);
                let unresolved = if fault == "deadline" {
                    "timed-out"
                } else {
                    "execution-error"
                };
                assert_eq!(mutation["outcomes"][0]["verdict"], unresolved);
                assert_eq!(mutation["outcomes"][0]["countedAsKilled"], false);
                assert_eq!(mutation["outcomes"][0]["setups"][0]["state"], unresolved);
                assert_eq!(mutation["outcomes"][0]["setups"][1]["state"], "failed");
                assert_eq!(mutation["outcomes"][1]["verdict"], "survived");
                assert_eq!(
                    mutation["diagnostics"]["unresolvedBreakdown"][if fault == "deadline" {
                        "timedOut"
                    } else {
                        "executionError"
                    }],
                    1
                );
                assert_eq!(mutation["complete"], false);
                assert!(mutation["score"].is_null());
                assert_eq!(result["complete"], false);
                // A lower timeoutMs caps the default 30000 ms floor.
                let limit = if fault == "deadline" { 3000 } else { 30_000 };
                for setup in result["setups"].as_array().unwrap() {
                    assert_eq!(setup["mutantTimeoutMs"], limit);
                }
                let explained = opted_in && fault == "deadline";
                assert_eq!(
                    result["setups"][0]["uncappedMutantTimeoutMs"],
                    if explained {
                        json!(30_000)
                    } else {
                        Value::Null
                    }
                );
                assert!(result["setups"][1]["uncappedMutantTimeoutMs"].is_null());
                fixture.assert_clean();
            }
        }
    }

    #[test]
    fn counted_deadlines_need_a_clean_stop_and_every_setup_resolved() {
        for (other, cleanup_fails, tie, verdict, counted) in [
            ("passed", false, false, "timed-out", true),
            // As with the defaults, the floor sets a limit equal to timeoutMs.
            ("passed", false, true, "timed-out", true),
            ("execution-error", false, false, "execution-error", false),
            ("passed", true, false, "timed-out", false),
        ] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            captured
                .sources
                .retain(|(path, _)| path == Path::new("src/calc.ts"));
            captured.config.count_timeouts_as_killed = true;
            let mut first = captured.config.setups[0].clone();
            if tie {
                first.timeout_ms = 3000;
                first.mutant_timeout_min_ms = 3000;
                first.mutant_timeout_factor = 0.001;
            } else {
                first.mutant_timeout_min_ms = 3000;
            }
            first.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            let receipt = r#"
                const fs = require('fs'), path = process.env.SESHAT_RECEIPT;
                const id = process.env.SESHAT_EXECUTION_ID, mutant = id.includes('-mutant-0-');
                const report = {version:1, executionId:id, node:process.versions.node,
                    complete:true, passed:1, failed:0, errors:0};
            "#;
            let write = "fs.writeFileSync(path, JSON.stringify(report));";
            // The hanging setup runs last, so its failed cleanup leaves no setup unrun.
            let mut hanging = first.clone();
            hanging.name = "hanging".into();
            hanging.coverage.report = "second-coverage.json".into();
            hanging.test = vec![
                "node".into(),
                "-e".into(),
                format!(
                    "{receipt} if (mutant) {{ if ({cleanup_fails}) fs.mkdirSync(path + '.events-failure'); while (true) {{}} }} {write}"
                ),
            ];
            first.test = vec![
                "node".into(),
                "-e".into(),
                format!(
                    "{receipt} if (mutant && '{other}' === 'execution-error') {{ report.errors = 1; process.exitCode = 1; }} {write}"
                ),
            ];
            captured.config.setups = vec![first, hanging];
            let result = captured.assess(AssessmentMode::Mutate, false).unwrap();
            let mutation = &result["mutation"];
            let outcome = &mutation["outcomes"][0];
            assert_eq!(outcome["verdict"], verdict, "{result}");
            assert_eq!(outcome["countedAsKilled"], counted);
            assert_eq!(outcome["setups"][0]["state"], other);
            assert_eq!(outcome["setups"][1]["timedOut"], true);
            assert_eq!(
                outcome["setups"][1]["cleanupError"].is_string(),
                cleanup_fails
            );
            assert_eq!(mutation["countedTimeouts"], usize::from(counted));
            assert_eq!(mutation["complete"], counted);
            if tie {
                assert_eq!(result["setups"][1]["mutantTimeoutMs"], 3000);
            }
            for setup in result["setups"].as_array().unwrap() {
                assert!(setup["uncappedMutantTimeoutMs"].is_null(), "{result}");
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn browser_jobs_that_never_connect_run_again_and_never_count() {
        // Each job's first attempt leaves the reporter's waiting file: a baseline
        // then fails fast and a mutant hangs to its deadline. The retry connects,
        // or for mutants it may not. A capped run sets timeoutMs below the
        // mutant limit, where a deadline that could count would get a hint.
        for (connects, capped, verdict) in [
            (true, false, "killed"),
            (false, false, "timed-out"),
            (false, true, "timed-out"),
        ] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            captured
                .sources
                .retain(|(path, _)| path == Path::new("src/calc.ts"));
            captured.config.count_timeouts_as_killed = true;
            let setup = &mut captured.config.setups[0];
            setup.mutant_timeout_min_ms = 3000;
            if capped {
                setup.timeout_ms = 2000;
            }
            setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            setup.test = vec![
                "node".into(),
                "-e".into(),
                format!(
                    r#"
                const fs = require('fs'), path = process.env.SESHAT_RECEIPT;
                const id = process.env.SESHAT_EXECUTION_ID, mutant = id.includes('-mutant-');
                if (fs.readdirSync(require('path').dirname(path)).some(n => n.endsWith('.browser-waiting')))
                    throw Error('waiting file retained');
                if (!id.endsWith('-retry') || (mutant && !{connects})) {{
                    fs.writeFileSync(path + '.browser-waiting', '');
                    while (mutant) {{}}
                    process.exit(1);
                }}
                fs.writeFileSync(path, JSON.stringify({{version:1, executionId:id, node:process.versions.node,
                    complete:true, passed:mutant ? 0 : 1, failed:mutant ? 1 : 0, errors:0}}));
                process.exitCode = mutant ? 1 : 0;
            "#
                ),
            ];
            let result = captured.assess(AssessmentMode::Mutate, false).unwrap();
            let baseline = &result["setups"][0]["baseline"];
            assert_eq!(baseline["state"], "passed", "{result}");
            assert_eq!(baseline["browserRetry"]["browserConnected"], false);
            assert_eq!(baseline["browserRetry"]["state"], "execution-error");
            let mutation = &result["mutation"];
            assert_eq!(mutation["planned"], 2);
            for outcome in mutation["outcomes"].as_array().unwrap() {
                let job = &outcome["setups"][0];
                assert_eq!(outcome["verdict"], verdict, "{result}");
                assert_eq!(outcome["countedAsKilled"], false);
                assert_eq!(job["jobsAttempted"], 2);
                assert_eq!(job["browserRetry"]["browserConnected"], false);
                assert_eq!(job["browserRetry"]["timedOut"], true);
                assert_eq!(job["browserConnected"].is_null(), connects);
            }
            assert_eq!(mutation["jobsAttempted"], 4);
            assert_eq!(mutation["countedTimeouts"], 0);
            assert_eq!(mutation["complete"], connects);
            // The limit hint is only for deadlines that could count.
            assert!(result["setups"][0]["uncappedMutantTimeoutMs"].is_null());
            fixture.assert_clean();
        }
    }

    #[test]
    fn hanging_mutants_stop_at_the_limit_from_the_slowest_baseline() {
        // The floor, the original baseline and a slowed worker baseline each
        // set the limit in turn. The worker's wait must outlast the original's
        // cold start, which took 1136 ms on a busy Intel macOS runner, so the
        // low factor keeps this test short. Only the last run opts in, so its
        // clean deadlines count.
        for (workers, floor, counted) in [(1, 1000, false), (1, 1, false), (2, 1, true)] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            captured
                .sources
                .retain(|(path, _)| path == Path::new("src/calc.ts"));
            captured.config.workers = workers;
            captured.config.count_timeouts_as_killed = counted;
            let setup = &mut captured.config.setups[0];
            setup.timeout_ms = 60_000;
            setup.mutant_timeout_factor = 1.5;
            setup.mutant_timeout_min_ms = floor;
            setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            setup.test = vec![
                "node".into(),
                "-e".into(),
                r#"
                const id = process.env.SESHAT_EXECUTION_ID;
                if (/-(extreme|mutant)-\d+-\d+$/.test(id)) while (true) {}
                if (id.includes('-worker-')) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 3000);
                require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                    executionId:id, node:process.versions.node, complete:true,
                    passed:1, failed:0, errors:0}));
                "#
                .into(),
            ];
            let result = captured.assess(AssessmentMode::Mutate, false).unwrap();
            let original = result["setups"][0]["baseline"]["ms"].as_f64().unwrap();
            let baselines = result["mutation"]["workerBaselines"].as_array().unwrap();
            assert_eq!(baselines.len(), workers - 1, "{result}");
            let slowest = baselines
                .iter()
                .map(|baseline| baseline["ms"].as_f64().unwrap())
                .fold(original, f64::max);
            let limit = result["setups"][0]["mutantTimeoutMs"].as_u64().unwrap();
            assert_eq!(limit, ((slowest * 1.5).ceil() as u64).max(floor));
            if workers == 2 {
                assert!(slowest > original, "{result}");
            }
            assert_eq!(result["complete"], counted, "{result}");
            assert_eq!(
                result["mutation"]["score"].as_f64(),
                counted.then_some(100.0)
            );
            assert!(result["setups"][0]["uncappedMutantTimeoutMs"].is_null());
            for outcome in result["pseudoTesting"]["outcomes"].as_array().unwrap() {
                assert_eq!(
                    outcome["pseudoTested"],
                    if counted { json!(false) } else { Value::Null }
                );
            }
            for phase in ["pseudoTesting", "mutation"] {
                let outcomes = result[phase]["outcomes"].as_array().unwrap();
                assert!(!outcomes.is_empty(), "{phase}: {result}");
                let expected = if counted { outcomes.len() } else { 0 };
                assert_eq!(
                    result[phase]["countedTimeouts"], expected,
                    "{phase}: {result}"
                );
                for outcome in outcomes {
                    assert_eq!(outcome["verdict"], "timed-out");
                    assert_eq!(outcome["countedAsKilled"], counted);
                    let job = &outcome["setups"][0];
                    assert_eq!(job["timedOut"], true, "{phase}: {result}");
                    let ms = job["ms"].as_f64().unwrap();
                    assert!(
                        ms >= limit as f64 && ms < 30_000.0,
                        "{ms} ms, limit {limit}"
                    );
                }
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn unconfirmed_selection_retries_stop_at_the_mutant_limit() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        let root = captured.directory.0.clone();
        fs::write(root.join("a.test.ts"), "").unwrap();
        fs::create_dir(root.join("node_modules/vitest")).unwrap();
        // A selected run reports an extra test, so Seshat retries with the
        // full command, and that retry hangs.
        fs::write(
            root.join("node_modules/vitest/vitest.mjs"),
            r#"
            import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
            import {dirname, resolve} from 'node:path';
            const id = process.env.SESHAT_EXECUTION_ID, coverage = process.env.SESHAT_COVERAGE_REPORT;
            if (id.endsWith('-full')) while (true) {}
            const file = resolve('a.test.ts'), source = resolve('src/calc.ts');
            const tests = [{file, id:'a'}];
            if (process.argv.some(arg => arg.endsWith('a.test.ts'))) tests.push({file, id:'b'});
            if (coverage) {
                const text = readFileSync(source, 'utf8');
                const start = text.indexOf('=>') + 3, end = text.indexOf(';', start);
                mkdirSync(dirname(coverage), {recursive:true});
                writeFileSync(coverage, JSON.stringify({[source]:{path:source, branchMap:{}, b:{},
                    statementMap:{0:{start:{line:1,column:start},end:{line:1,column:end}}}, s:{0:1}}}));
            }
            writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1, executionId:id,
                runner:'vitest', vitest:'5.0.0', actual:{vitest:'5.0.0'}, node:process.versions.node,
                complete:true, passed:tests.length, failed:0, errors:0, timeouts:0, testFiles:[file], tests,
                fileCoverage:{version:1, complete:true,
                    files:[{file, sources:[{path:source, static:false, hit:true}]}]}}));
            "#,
        )
        .unwrap();
        let setup = &mut captured.config.setups[0];
        setup.runner = Runner::Vitest;
        setup.timeout_ms = 20_000;
        setup.mutant_timeout_factor = 1.0;
        setup.mutant_timeout_min_ms = 3000;
        setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        setup.test = vec![
            "node".into(),
            "node_modules/vitest/vitest.mjs".into(),
            "run".into(),
        ];
        setup.coverage.command = [setup.test.clone(), vec!["--coverage".into()]].concat();
        let result = captured.assess(AssessmentMode::Mutate, false).unwrap();
        let limit = result["setups"][0]["mutantTimeoutMs"].as_u64().unwrap();
        for phase in ["pseudoTesting", "mutation"] {
            let outcomes = result[phase]["outcomes"].as_array().unwrap();
            assert!(!outcomes.is_empty(), "{phase}: {result}");
            for outcome in outcomes {
                let job = &outcome["setups"][0];
                assert_eq!(
                    job["selection"]["reason"], "selection-not-confirmed",
                    "{result}"
                );
                assert_eq!(job["jobsAttempted"], 2, "{phase}: {result}");
                assert_eq!(job["selection"]["requestedFiles"], json!(["a.test.ts"]));
                let selected = &job["selection"]["selectedAttempt"];
                assert_eq!(selected["state"], "passed");
                assert_eq!(selected["report"]["passed"], 2);
                assert_eq!(selected["report"]["tests"].as_array().unwrap().len(), 2);
                assert_eq!(selected["timedOut"], false);
                assert_eq!(job["timedOut"], true, "{phase}: {result}");
                let ms = job["ms"].as_f64().unwrap();
                assert!(
                    ms >= limit as f64 && ms < 10_000.0,
                    "{ms} ms, limit {limit}"
                );
            }
        }
        fixture.assert_clean();
    }

    #[test]
    fn cleanup_failure_stops_pending_setups_and_prepared_baselines() {
        // The original worker baseline runs before the extreme phase; the
        // prepared one runs on the same copy before the operator phase.
        for (switching, fault, deadline) in [
            (false, "-mutant-", false),
            (true, "-mutant-", false),
            (false, "-worker-1-baseline-", false),
            (true, "-worker-1-prepared-baseline-", false),
            (false, "-mutant-", true),
            (true, "-mutant-", true),
        ] {
            let worker_baseline = fault != "-mutant-";
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            captured.config.workers = if worker_baseline { 2 } else { 1 };
            let mut first = captured.config.setups[0].clone();
            if deadline {
                first.timeout_ms = 3000;
            }
            first.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            let receipt = r#"
                const fs = require('fs'), path = process.env.SESHAT_RECEIPT;
                const id = process.env.SESHAT_EXECUTION_ID;
                fs.writeFileSync(path, JSON.stringify({version:1, executionId:id,
                    node:process.versions.node, complete:true, passed:1, failed:0, errors:0}));
            "#;
            let mut second = first.clone();
            second.name = "second".into();
            second.coverage.report = "second-coverage.json".into();
            second.test = vec!["node".into(), "-e".into(), receipt.into()];
            first.test = vec![
                "node".into(),
                "-e".into(),
                format!(
                    "{receipt} if (id.includes({fault:?})) {{ fs.mkdirSync(path + '.events-failure'); if ({deadline}) setInterval(() => {{}}, 1000); }}"
                ),
            ];
            captured.config.setups = vec![first, second];
            let result = captured
                .assess_with_strategy(AssessmentMode::Mutate, false, switching)
                .map(Assessment::json)
                .unwrap();
            assert_eq!(result["complete"], false, "{result}");
            let mutation = &result["mutation"];
            assert!(mutation["score"].is_null());
            assert_eq!(
                mutation["outcomes"].as_array().unwrap().len() as u64,
                mutation["planned"].as_u64().unwrap()
            );
            if worker_baseline {
                // A prepared failure follows both setups' passing original baselines.
                let failed = if switching { 2 } else { 0 };
                assert_eq!(
                    mutation["workerBaselineJobs"],
                    failed + 1,
                    "{fault}: {result}"
                );
                assert_eq!(mutation["preparedBaselineJobs"].as_u64().unwrap_or(0), 0);
                assert_eq!(mutation["jobsAttempted"], 0);
                assert!(mutation["workerBaselines"][failed]["cleanupError"].is_string());
                assert_eq!(mutation["outcomes"][0]["verdict"], "not-run");
            } else {
                assert_eq!(
                    mutation["jobsAttempted"], 1,
                    "switching={switching}, deadline={deadline}: {result}"
                );
                assert!(mutation["outcomes"][0]["setups"][0]["cleanupError"].is_string());
                assert_eq!(mutation["outcomes"][0]["setups"][1]["state"], "not-run");
                assert_eq!(mutation["outcomes"][1]["verdict"], "not-run");
            }
            fixture.assert_clean();
        }
    }

    #[test]
    fn extreme_and_operator_phases_share_one_worker_baseline() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured.config.workers = 2;
        captured.config.setups[0].typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        captured.config.setups[0].test = vec![
            "node".into(),
            "-e".into(),
            r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1, executionId:process.env.SESHAT_EXECUTION_ID,
                node:process.versions.node, complete:true, passed:1, failed:0, errors:0}));"#
                .into(),
        ];
        let report = captured.assess(AssessmentMode::Mutate, false).unwrap();
        for phase in ["pseudoTesting", "mutation"] {
            assert_eq!(report[phase]["workersUsed"], 2, "{phase}: {report}");
            assert_eq!(report[phase]["completed"], report[phase]["planned"]);
        }
        assert_eq!(report["pseudoTesting"]["workerBaselineJobs"], 0);
        assert_eq!(report["mutation"]["workerBaselineJobs"], 1);
        assert_eq!(report["mutation"]["workerBaselines"][0]["state"], "passed");
        fixture.assert_clean();
    }

    #[test]
    fn cleanup_failure_withholds_scores() {
        let mut assessment = Assessment::example(AssessmentMode::Check, Vec::new(), Vec::new())
            .with_phases(
                PseudoTestingReport::example(MutationReport::example(Vec::new(), true, None)),
                MutationReport::example(Vec::new(), true, Some(100.0)),
            );
        assessment.cleanup_failed("cleanup scratch: busy".into());
        let result = assessment.json();
        assert_eq!(result["complete"], false);
        assert_eq!(result["cleanupError"], "cleanup scratch: busy");
        assert_eq!(result["mutation"]["complete"], false);
        assert!(result["mutation"]["score"].is_null());
        assert_eq!(result["pseudoTesting"]["complete"], false);
    }

    #[test]
    fn setup_and_worker_rows_keep_their_report_shape() {
        let mut setup = SetupCheck::not_run("unit", true);
        setup.typecheck = Check::Reused;
        assert_eq!(
            setup.json(),
            json!({"name":"unit","compilerStrictness":null,"inferredAny":null,
                "typecheck":{"state":"passed","reusedFrom":"compilerStrictness"},
                "baseline":{"state":"not-run"},"coverage":{"state":"not-run"},
                "selection":{"state":"not-run"},
                "timings":{"compilerStrictnessMs":null,"typecheckMs":null,
                    "baselineMs":null,"coverageMs":null},
                "mutantTimeoutMs":null,"uncappedMutantTimeoutMs":null})
        );
        for (phase, label) in [
            (WorkerPhase::Baseline, None),
            (WorkerPhase::Typecheck, Some("typecheck")),
            (WorkerPhase::PreparedBaseline, Some("prepared-baseline")),
        ] {
            let row = WorkerCheck {
                setup: "unit".into(),
                worker: Some(1),
                phase,
                evidence: CommandEvidence::error("failed".into()),
            }
            .json();
            let mut expected =
                json!({"name":"unit","worker":1,"state":"execution-error","error":"failed"});
            if let Some(label) = label {
                expected["phase"] = json!(label);
            }
            assert_eq!(row, expected);
        }
    }
