use super::*;

#[test]
fn runner_commands_are_recognised_by_one_rule() {
    for (program, name) in [
        ("node", "node"),
        ("Node.EXE", "node"),
        ("/usr/bin/nodejs", "nodejs"),
        ("C:/tools/jest.exe", "jest"),
        ("vitest.exe.exe", "vitest.exe"),
    ] {
        assert_eq!(program_name(program).as_deref(), Some(name), "{program}");
    }
    let start = |runner: Runner, command: &[&str]| {
        let args: Vec<String> = command.iter().map(|arg| arg.to_string()).collect();
        runner.arguments_start(&args)
    };
    for (runner, command, expected) in [
        (Runner::Node, &["node", "--test", "a.test.js"][..], Some(2)),
        (Runner::Node, &["NODE.exe", "--test"], Some(2)),
        (Runner::Node, &["node", "a.test.js"], None),
        (Runner::Jest, &["jest", "--ci"], Some(1)),
        (Runner::Jest, &["Jest.EXE"], Some(1)),
        (
            Runner::Jest,
            &["node", "node_modules/jest/bin/jest.js"],
            Some(2),
        ),
        (Runner::Jest, &["nodejs", "jest/bin/jest.js"], Some(2)),
        (Runner::Jest, &["node", "bin/jest.js"], None),
        (
            Runner::Jest,
            &["node", "node_modules/other/bin/jest.js"],
            None,
        ),
        (Runner::Jest, &["npx", "jest"], None),
        (Runner::Vitest, &["vitest", "run"], Some(1)),
        (
            Runner::Vitest,
            &["node", "node_modules/vitest/vitest.mjs", "run"],
            Some(2),
        ),
        (
            Runner::Vitest,
            &["Node.exe", "node_modules/vitest/vitest.js"],
            Some(2),
        ),
        (
            Runner::Vitest,
            &["node", "node_modules/other/vitest.mjs"],
            None,
        ),
        (Runner::Vitest, &["jest"], None),
    ] {
        assert_eq!(start(runner, command), expected, "{command:?}");
    }
}

#[test]
fn concurrent_capture_directories_have_distinct_paths() {
    let parent = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
    let barrier = std::sync::Barrier::new(8);
    let directories: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    (0..16)
                        .map(|_| OwnedDirectory::create(&parent.0).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect()
    });
    let paths: BTreeSet<_> = directories.iter().map(|directory| &directory.0).collect();
    assert_eq!(paths.len(), 128);
    drop(directories);
    assert_eq!(fs::read_dir(&parent.0).unwrap().count(), 0);
}

#[test]
fn coverage_suppressions_skip_pseudo_testing_but_keep_operator_mutations() {
    for kind in ["next", "file"] {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = json!(["src/calc.ts"]);
        let source = format!(
            "/* istanbul ignore {kind} */ export const below = (x: number): boolean => x < 1;\n"
        );
        fs::write(fixture.project.join("src/calc.ts"), &source).unwrap();
        let mut captured = fixture.capture().unwrap();
        captured.config.mutation_operators = vec![MutationOperator::Comparison];
        let receipt = r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,
                complete:true,passed:1,failed:0,errors:0}));"#;
        let setup = &mut captured.config.setups[0];
        setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        setup.test = vec!["node".into(), "-e".into(), receipt.into()];
        setup.coverage.command = vec![
            "node".into(),
            "-e".into(),
            format!(
                r#"
                const fs = require('fs'), path = require('path'), report = {{}};
                if ({has_entry}) {{
                    const name = path.resolve('src/calc.ts');
                    report[name] = {{path:name,statementMap:{{}},s:{{}},branchMap:{{}},b:{{}}}};
                }}
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                {receipt}
            "#,
                has_entry = kind == "next"
            ),
        ];
        let result = captured.assess(AssessmentMode::Check, false).unwrap();
        assert_eq!(result["complete"], true, "{kind}: {result}");
        let function = &result["sources"][0]["result"]["functions"][0];
        assert_eq!(function["status"], "suppressed");
        assert_eq!(function["coverage"], Value::Null);
        assert_eq!(function["pseudoTestStatus"], "not-applicable");
        assert_eq!(function["pseudoTestReason"], "coverage-suppressed");
        assert_eq!(result["pseudoTesting"]["planned"], 0);
        assert_eq!(result["mutation"]["planned"], 2);
        assert_eq!(result["mutation"]["jobsAttempted"], 2);
        assert_eq!(
            fs::read_to_string(fixture.project.join("src/calc.ts")).unwrap(),
            source
        );
        fixture.assert_clean();
    }
}

#[test]
fn partial_suppression_keeps_operator_jobs_and_positive_coverage_pseudo_testing() {
    for covered in [false, true] {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = json!(["src/calc.ts"]);
        let source = "export function below(x: number) { /* istanbul ignore next */ void x; return x < 1; }\n";
        fs::write(fixture.project.join("src/calc.ts"), source).unwrap();
        let mut captured = fixture.capture().unwrap();
        captured.config.mutation_operators = vec![MutationOperator::Comparison];
        let receipt = r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,
                complete:true,passed:1,failed:0,errors:0}));"#;
        let setup = &mut captured.config.setups[0];
        setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        setup.test = vec!["node".into(), "-e".into(), receipt.into()];
        setup.coverage.command = vec![
            "node".into(),
            "-e".into(),
            format!(
                r#"
                const fs = require('fs'), path = require('path'), source = fs.readFileSync('src/calc.ts','utf8');
                const name = path.resolve('src/calc.ts'), start = source.indexOf('return');
                const loc = {{start:{{line:1,column:start}},end:{{line:1,column:start+13}}}};
                const report = {{[name]:{{path:name,statementMap:{{0:loc}},s:{{0:{hits}}},branchMap:{{}},b:{{}}}}}};
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                {receipt}
            "#,
                hits = usize::from(covered)
            ),
        ];
        let result = captured.assess(AssessmentMode::Check, false).unwrap();
        assert_eq!(result["complete"], true, "{result}");
        let function = &result["sources"][0]["result"]["functions"][0];
        assert_eq!(function["status"], "partially-suppressed");
        assert_eq!(function["crap"], Value::Null);
        assert_eq!(function["coverage"], usize::from(covered) as f64);
        assert_eq!(
            function["pseudoTested"],
            if covered { json!(true) } else { Value::Null }
        );
        assert_eq!(result["pseudoTesting"]["planned"], usize::from(covered));
        assert_eq!(result["mutation"]["planned"], 2);
        assert_eq!(result["mutation"]["jobsAttempted"], 2);
        assert_eq!(
            fs::read_to_string(fixture.project.join("src/calc.ts")).unwrap(),
            source
        );
        fixture.assert_clean();
    }
}

#[test]
fn suppression_without_statements_skips_pseudo_testing_only_when_validated() {
    let only = "export function below(x: number) { /* istanbul ignore next */ return x < 1; }\n";
    let whole = "/* istanbul ignore next */ export function below(x: number) { return x < 1; }\n";
    let other =
        "export function below(x: number) { /* istanbul ignore next */ void x; return x < 1; }\n";
    let empty = "{[name]:{path:name,statementMap:{},s:{},branchMap:{},b:{}}}";
    let mismatched = "{[name]:{path:name,statementMap:{0:{}},s:{},branchMap:{},b:{}}}";
    for (case, source, report, validated) in [
        ("validated", only, empty, true),
        ("missing retained statement", other, empty, false),
        ("missing evidence", only, "{}", false),
        ("missing evidence for whole function", whole, "{}", false),
        ("malformed coverage", only, mismatched, false),
    ] {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = json!(["src/calc.ts"]);
        fs::write(fixture.project.join("src/calc.ts"), source).unwrap();
        let mut captured = fixture.capture().unwrap();
        captured.config.mutation_operators = vec![MutationOperator::Comparison];
        let receipt = r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,
                complete:true,passed:1,failed:0,errors:0}));"#;
        let setup = &mut captured.config.setups[0];
        setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
        setup.test = vec!["node".into(), "-e".into(), receipt.into()];
        setup.coverage.command = vec![
            "node".into(),
            "-e".into(),
            format!(
                r#"
                const fs = require('fs'), name = require('path').resolve('src/calc.ts');
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify({report}));
                {receipt}
            "#
            ),
        ];
        let result = captured.assess(AssessmentMode::Check, false).unwrap();
        assert_eq!(result["complete"], validated, "{case}: {result}");
        let function = &result["sources"][0]["result"]["functions"][0];
        assert_eq!(function["coverageSuppressions"], 1, "{case}");
        assert_eq!(function["coverage"], Value::Null, "{case}");
        assert_eq!(function["crap"], Value::Null, "{case}");
        if validated {
            assert_eq!(function["status"], "partially-suppressed");
        } else {
            assert_eq!(function["status"], "unknown", "{case}");
        }
        let (pseudo, reason, planned) = if validated {
            ("not-applicable", json!("coverage-suppressed"), 0)
        } else {
            ("unknown", Value::Null, 1)
        };
        assert_eq!(function["pseudoTestStatus"], pseudo, "{case}");
        assert_eq!(function["pseudoTestReason"], reason, "{case}");
        assert_eq!(result["pseudoTesting"]["planned"], planned, "{case}");
        assert_eq!(result["pseudoTesting"]["unknown"], planned, "{case}");
        assert_eq!(result["mutation"]["planned"], 2, "{case}");
        assert_eq!(result["mutation"]["jobsAttempted"], 2, "{case}");
        fixture.assert_clean();
    }
}

pub(super) struct Fixture {
    pub(super) _directory: OwnedDirectory,
    pub(super) project: PathBuf,
    pub(super) scratch: PathBuf,
    pub(super) config: Value,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let project = directory.0.join("project");
        let scratch = directory.0.join("scratch");
        for path in [
            "src/nested",
            "packages/rules",
            "node_modules/@fixture",
            "tests",
            ".git",
        ] {
            fs::create_dir_all(project.join(path)).unwrap();
        }
        fs::create_dir(&scratch).unwrap();
        fs::write(
            project.join("package.json"),
            r#"{"type":"module","workspaces":["packages/*"]}"#,
        )
        .unwrap();
        fs::write(
            project.join("src/calc.ts"),
            "export const below = (value: number) => value < 3;\n",
        )
        .unwrap();
        fs::write(
            project.join("src/nested/render.tsx"),
            "export const render = () => <div />;\n",
        )
        .unwrap();
        fs::write(
            project.join("src/calc.test.ts"),
            "throw Error('not production source');\n",
        )
        .unwrap();
        fs::write(
            project.join("packages/rules/package.json"),
            r#"{"type":"module","name":"@fixture/rules","exports":"./index.ts"}"#,
        )
        .unwrap();
        fs::write(
            project.join("packages/rules/index.ts"),
            "export const answer = (): number => 42;\n",
        )
        .unwrap();
        fs::write(
            project.join("tests/check.mjs"),
            "// captured, not assessed\n",
        )
        .unwrap();
        fs::write(project.join(".git/config"), "must not copy\n").unwrap();
        create_link(
            "../../packages/rules",
            project.join("node_modules/@fixture/rules"),
        )
        .unwrap();
        let config = json!({
            "source":{"include":["src/**/*.ts","src/**/*.tsx","packages/**/*.ts"],"exclude":["**/*.test.ts"]},
            "capture":["package.json","src","packages","tests","node_modules"],
            "setups":[{"name":"unit","runner":"node","cwd":".",
                "test":["node","-e","require('node:fs').writeFileSync('COMMAND-RAN', 'bad')"],
                "coverage":{"command":["node","-e",r#"
                        const fs = require('fs'), path = require('path'), report = {};
                        for (const file of ['src/calc.ts','src/nested/render.tsx','packages/rules/index.ts']) {
                            const source = fs.readFileSync(file, 'utf8'), name = path.resolve(file);
                            const start = source.indexOf('=>') + 3, end = source.indexOf(';', start);
                            report[name] = {path:name,statementMap:{0:{start:{line:1,column:start},end:{line:1,column:end}}},s:{0:1},branchMap:{},b:{}};
                        }
                        fs.mkdirSync('coverage', {recursive:true});
                        fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                        fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,complete:true,passed:1,failed:0,errors:0}));
                    "#],"report":"coverage/coverage-final.json"}}]
        });
        Self {
            _directory: directory,
            project,
            scratch,
            config,
        }
    }

    pub(super) fn capture(&self) -> Result<CapturedProject, String> {
        let path = self.project.join("seshat.json");
        fs::write(&path, serde_json::to_vec(&self.config).unwrap()).unwrap();
        CapturedProject::capture(&path, &self.scratch, None)
    }

    pub(super) fn assert_clean(&self) {
        assert_eq!(fs::read_dir(&self.scratch).unwrap().count(), 0);
        assert!(!self.project.join("COMMAND-RAN").exists());
    }
}

pub(super) fn swap_during_io(path: &Path, outside: &Path, parent: bool, opened: bool) {
    let replaced = if parent { path.parent().unwrap() } else { path }.to_path_buf();
    let outside = outside.to_path_buf();
    FILE_IO_HOOK.with(|slot| {
        *slot.borrow_mut() = Some((
            // Windows TEMP can use an 8.3 alias that canonical opens expand.
            fs::canonicalize(path).unwrap(),
            opened,
            Box::new(move || {
                if let Err(error) = fs::rename(&replaced, replaced.with_extension("saved")) {
                    // Windows pins open files and their ancestors against replacement.
                    #[cfg(windows)]
                    if matches!(error.raw_os_error(), Some(5 | 32)) {
                        return;
                    }
                    panic!("swap failed: {error}");
                }
                create_link(outside, replaced).unwrap();
            }),
        ));
    });
}

#[test]
fn capture_read_rejects_concurrent_path_swaps() {
    for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = json!(["src/calc.ts"]);
        fixture.config["capture"] = json!(["src/calc.ts"]);
        let outside = fixture._directory.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("calc.ts"), "export const escaped = true;\n").unwrap();
        let source = fixture.project.join("src/calc.ts");
        swap_during_io(
            &source,
            &if parent {
                outside.clone()
            } else {
                outside.join("calc.ts")
            },
            parent,
            opened,
        );
        let captured = fixture.capture();
        if let Ok(captured) = captured {
            assert!(
                !captured
                    .sources
                    .iter()
                    .any(|(_, text)| text.contains("escaped")),
                "capture read outside source"
            );
            drop(captured);
        }
        assert!(
            FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
            "swap hook did not run"
        );
        fixture.assert_clean();
    }
}

#[test]
fn config_read_rejects_concurrent_path_swaps() {
    for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
        let fixture = Fixture::new();
        let config_path = fixture.project.join("seshat.json");
        fs::write(&config_path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
        let outside = fixture._directory.0.join("outside");
        fs::create_dir(&outside).unwrap();
        let mut outside_config = fixture.config.clone();
        outside_config["workers"] = json!(77);
        fs::write(
            outside.join("seshat.json"),
            serde_json::to_vec(&outside_config).unwrap(),
        )
        .unwrap();
        swap_during_io(
            &config_path,
            &if parent {
                outside.clone()
            } else {
                outside.join("seshat.json")
            },
            parent,
            opened,
        );
        if let Ok((_, config)) = load_config(&config_path) {
            assert_eq!(config.workers, 1, "read outside configuration");
        }
        assert!(
            FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
            "swap hook did not run"
        );
        fixture.assert_clean();
    }
}

#[test]
fn workers_have_independent_files_and_rewritten_workspace_links() {
    let fixture = Fixture::new();
    let original = fixture.capture().unwrap();
    let first = original.copy_worker().unwrap();
    let second = original.copy_worker().unwrap();
    for copy in [&first, &second] {
        let link = fs::canonicalize(copy.directory.0.join("node_modules/@fixture/rules")).unwrap();
        assert_eq!(link, copy.directory.0.join("packages/rules"));
        assert_eq!(copy.sources, original.sources);
    }
    let source = Path::new("src/calc.ts");
    fs::write(first.directory.0.join(source), "worker-only change").unwrap();
    assert_eq!(
        fs::read(second.directory.0.join(source)).unwrap(),
        fs::read(original.directory.0.join(source)).unwrap()
    );
    create_link(
        &fixture.project,
        original.directory.0.join("escaped-output"),
    )
    .unwrap();
    assert!(original.copy_worker().is_err());
    for copy in [first, second, original] {
        copy.directory.close().unwrap();
    }
    fixture.assert_clean();
}

#[test]
fn thresholds_are_optional_and_validated_before_capture() {
    let fixture = Fixture::new();
    for thresholds in [
        json!({}),
        json!({"maxCrap":0,"minMutationScore":100}),
        json!({"maxCrap":22.5,"minMutationScore":0}),
        json!({"maxCognitiveComplexity":0}),
        json!({"maxCognitiveComplexity":2.5}),
        json!({"maxCognitiveComplexity":null}),
        json!({"maxCrap":null,"minMutationScore":null}),
        json!({"maxInferredAny":0,"maxTypeEscapes":12}),
        json!({"maxInferredAny":null,"maxTypeEscapes":null}),
    ] {
        let mut config = fixture.config.clone();
        config["thresholds"] = thresholds;
        assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
    }
    for thresholds in [
        Value::Null,
        json!([]),
        json!({"maxCrap":-1}),
        json!({"maxCognitiveComplexity":-1}),
        json!({"maxCognitiveComplexity":"3"}),
        json!({"maxCognitiveComplexity":false}),
        json!({"maxCognitiveComplexity":[]}),
        json!({"minMutationScore":-0.1}),
        json!({"minMutationScore":100.1}),
        json!({"maxCrap":"30"}),
        json!({"minMutationScore":false}),
        json!({"maxCrap":[]}),
        json!({"maxCRAP":30}),
        json!({"maxInferredAny":-1}),
        json!({"maxInferredAny":1.5}),
        json!({"maxInferredAny":"3"}),
        json!({"maxTypeEscapes":-1}),
        json!({"maxTypeEscapes":1.0}),
        json!({"maxTypeEscapes":false}),
        json!({"maxTypeEscapes":[]}),
    ] {
        let mut config = fixture.config.clone();
        config["thresholds"] = thresholds;
        assert!(
            Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
            "accepted {config}"
        );
    }
    let raw = serde_json::to_string(&fixture.config).unwrap();
    for thresholds in [
        r#"{"maxCrap":1e999}"#,
        r#"{"maxCognitiveComplexity":1e999}"#,
        r#"{"maxCognitiveComplexity":NaN}"#,
        r#"{"maxCognitiveComplexity":1,"maxCognitiveComplexity":2}"#,
        r#"{"maxCrap":NaN}"#,
        r#"{"maxCrap":20,"maxCrap":30}"#,
        r#"{"maxInferredAny":1e999}"#,
        r#"{"maxInferredAny":1,"maxInferredAny":2}"#,
        r#"{"maxTypeEscapes":18446744073709551616}"#,
    ] {
        let raw = format!("{{\"thresholds\":{thresholds},{}", &raw[1..]);
        assert!(Config::parse(raw.as_bytes()).is_err());
    }
}

#[test]
fn type_safety_limits_keep_declarations_out_of_assessment_source() {
    let fixture = Fixture::new();
    for name in ["types.d.ts", "types.d.mts", "types.d.cts"] {
        fs::write(
            fixture.project.join("src").join(name),
            "declare const value: any;\n",
        )
        .unwrap();
        let mut config = fixture.config.clone();
        config["source"]["include"] = json!([format!("src/{name}")]);
        config["thresholds"] = json!({"maxInferredAny":0,"maxTypeEscapes":0});
        let path = fixture.project.join("seshat.json");
        fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        let error = CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap))
            .err()
            .unwrap();
        assert!(error.contains("exclude declaration-only source"), "{error}");
    }
    fixture.assert_clean();
}

#[test]
fn timeout_scoring_is_opt_in_and_boolean() {
    let fixture = Fixture::new();
    let parse = |config: &Value| Config::parse(&serde_json::to_vec(config).unwrap());
    assert!(!parse(&fixture.config).unwrap().count_timeouts_as_killed);
    for enabled in [false, true] {
        let mut config = fixture.config.clone();
        config["countTimeoutsAsKilled"] = json!(enabled);
        assert_eq!(parse(&config).unwrap().count_timeouts_as_killed, enabled);
    }
    for invalid in [
        Value::Null,
        json!(0),
        json!(1),
        json!("true"),
        json!([]),
        json!({}),
    ] {
        let mut config = fixture.config.clone();
        config["countTimeoutsAsKilled"] = invalid;
        assert!(parse(&config).unwrap_err().contains("boolean"));
    }
}

#[test]
fn mutant_time_limit_settings_are_optional_and_positive() {
    let fixture = Fixture::new();
    let parse = |key: &str, value: &Value| {
        let mut config = fixture.config.clone();
        config["setups"][0][key] = value.clone();
        Config::parse(&serde_json::to_vec(&config).unwrap())
    };
    let defaults = &Config::parse(&serde_json::to_vec(&fixture.config).unwrap())
        .unwrap()
        .setups[0];
    assert_eq!(defaults.mutant_timeout_factor, 5.0);
    assert_eq!(defaults.mutant_timeout_min_ms, 30_000);
    for factor in [json!(0.1), json!(1.5), json!(5)] {
        let setup = &parse("mutantTimeoutFactor", &factor).unwrap().setups[0];
        assert_eq!(setup.mutant_timeout_factor, factor.as_f64().unwrap());
    }
    let setup = &parse("mutantTimeoutMinMs", &json!(1)).unwrap().setups[0];
    assert_eq!(setup.mutant_timeout_min_ms, 1);
    for (key, invalid) in [
        ("mutantTimeoutFactor", json!(0)),
        ("mutantTimeoutFactor", json!(-1)),
        ("mutantTimeoutFactor", json!("5")),
        ("mutantTimeoutFactor", Value::Null),
        ("mutantTimeoutFactor", json!(true)),
        ("mutantTimeoutMinMs", json!(0)),
        ("mutantTimeoutMinMs", json!(-1)),
        ("mutantTimeoutMinMs", json!(1.5)),
        ("mutantTimeoutMinMs", json!("100")),
        ("mutantTimeoutMinMs", Value::Null),
    ] {
        assert!(parse(key, &invalid).is_err(), "accepted {key}: {invalid}");
    }
}

#[test]
fn mutation_operator_configuration_is_explicit_and_validated() {
    let fixture = Fixture::new();
    let parse = |selection: Value| {
        let mut config = fixture.config.clone();
        config["mutationOperators"] = selection;
        Config::parse(&serde_json::to_vec(&config).unwrap())
    };
    assert_eq!(
        Config::parse(&serde_json::to_vec(&fixture.config).unwrap())
            .unwrap()
            .mutation_operators,
        default_mutation_operators()
    );
    for selection in [
        json!([]),
        json!(["comparison"]),
        json!(["logical", "arithmetic"]),
        json!(["boolean"]),
        json!(["statement"]),
        json!(["optional"]),
        json!(["comparison", "logical", "arithmetic", "boolean"]),
        json!([
            "comparison",
            "logical",
            "arithmetic",
            "boolean",
            "statement"
        ]),
    ] {
        assert!(parse(selection).is_ok());
    }
    for selection in [
        Value::Null,
        json!("logical"),
        json!([true]),
        json!(["Logical"]),
        json!(["unknown"]),
        json!(["logical", "logical"]),
        json!(["boolean", "boolean"]),
        json!(["statement", "statement"]),
        json!(["optional", "optional"]),
    ] {
        assert!(parse(selection).is_err());
    }
}

#[test]
fn assessment_prerequisites_are_checked_before_capture_access() {
    let mut fixture = Fixture::new();
    let path = fixture.project.join("seshat.json");
    // Missing input proves mode validation happens before capture filesystem access.
    fixture.config["capture"] = json!(["missing"]);
    fs::write(&path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
    for mode in [AssessmentMode::Check, AssessmentMode::Mutate] {
        let error = CapturedProject::capture(&path, &fixture.scratch, Some(mode))
            .err()
            .unwrap();
        assert!(error.contains("require an explicit typecheck"), "{error}");
    }
    let error = CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap))
        .err()
        .unwrap();
    assert!(error.contains("missing"), "{error}");
    fixture.config["capture"] = json!(["src", "packages"]);
    fs::write(&path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
    drop(CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap)).unwrap());
    fixture.assert_clean();
}

#[test]
fn reporter_placeholders_are_arguments_only() {
    let fixture = Fixture::new();
    for pointer in [
        "/setups/0/test",
        "/setups/0/typecheck",
        "/setups/0/coverage/command",
    ] {
        for placeholder in ["{seshatReporter}", "{seshatEnvironment}"] {
            let mut config = fixture.config.clone();
            config["setups"][0]["typecheck"] = json!(["node", "-e", ""]);
            *config.pointer_mut(pointer).unwrap() = json!([format!("prefix/{placeholder}")]);
            let error = Config::parse(&serde_json::to_vec(&config).unwrap())
                .err()
                .unwrap();
            assert!(error.contains("not the program"), "{error}");
            *config.pointer_mut(pointer).unwrap() =
                json!(["node", format!("--reporter={placeholder}")]);
            assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
        }
    }
    fixture.assert_clean();
}

#[test]
fn configuration_rejects_ambiguity_before_capture() {
    let fixture = Fixture::new();
    assert!(Config::parse(&serde_json::to_vec(&fixture.config).unwrap()).is_ok());
    for workers in [json!(0), json!(-1), json!(1.5), json!("2"), Value::Null] {
        let mut config = fixture.config.clone();
        config["workers"] = workers;
        assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
    }
    let mutations: Vec<(&str, Value)> = vec![
        ("/typo", json!(true)),
        ("/capture", json!([])),
        ("/capture", json!(["src", "src/calc.ts"])),
        ("/capture", json!(["src/../packages"])),
        ("/capture", json!(["/tmp/project"])),
        ("/capture", json!(["src\\calc.ts"])),
        ("/capture", json!(["."])),
        ("/capture", json!([".git"])),
        ("/source/include", json!([])),
        ("/source/include", json!(["src/**bad"])),
        ("/source/include", json!(["src/*.{ts,tsx}"])),
        ("/source/exclude", json!(["!src/*.ts"])),
        ("/setups", json!([])),
        ("/setups/0/runner", json!("playwright")),
        ("/setups/0/test", json!("node --test")),
        ("/setups/0/test", json!([])),
        ("/setups/0/test", json!(["node", "bad\u{0000}arg"])),
        ("/setups/0/cwd", json!("../outside")),
        ("/setups/0/coverage/report", json!("../../original.ts")),
    ];
    for (pointer, value) in mutations {
        let mut config = fixture.config.clone();
        if pointer == "/typo" {
            config["typo"] = value;
        } else {
            *config.pointer_mut(pointer).unwrap() = value;
        }
        assert!(
            Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
            "accepted {config}"
        );
    }
    let raw = serde_json::to_string(&fixture.config).unwrap();
    for value in [
        json!([]),
        json!("tsc --noEmit"),
        json!(["node", "bad\u{0000}arg"]),
    ] {
        let mut config = fixture.config.clone();
        config["setups"][0]["typecheck"] = value;
        assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
    }
    let mut config = fixture.config.clone();
    config["setups"][0]["typecheckMutants"] = json!(true);
    config["setups"][0]
        .as_object_mut()
        .unwrap()
        .remove("typecheck");
    let error = Config::parse(&serde_json::to_vec(&config).unwrap())
        .err()
        .unwrap();
    assert!(
        error.contains("typecheckMutants requires typecheck"),
        "{error}"
    );
    config["setups"][0]["typecheck"] = json!(["node", "-e", ""]);
    assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
    config["setups"][0]["typecheckMutants"] = json!("yes");
    assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
    let duplicate = raw.replacen("\"capture\":", "\"capture\":[],\"capture\":", 1);
    assert!(Config::parse(duplicate.as_bytes()).is_err());
    let mut repeated = fixture.config.clone();
    repeated["setups"]
        .as_array_mut()
        .unwrap()
        .push(fixture.config["setups"][0].clone());
    assert!(Config::parse(&serde_json::to_vec(&repeated).unwrap()).is_err());
    repeated["setups"][1]["name"] = json!("another");
    assert!(Config::parse(&serde_json::to_vec(&repeated).unwrap()).is_err());
    fixture.assert_clean();
}

#[cfg(unix)]
#[test]
fn non_utf8_names_fail_before_capture_or_reporting() {
    use std::os::unix::ffi::OsStringExt;
    let mut fixture = Fixture::new();
    for byte in [0xfe, 0xff] {
        let mut name = b"value-".to_vec();
        name.push(byte);
        name.extend(b".ts");
        let path = fixture
            .project
            .join("src")
            .join(std::ffi::OsString::from_vec(name));
        if let Err(error) = fs::write(&path, "export const value = 1;") {
            // Some filesystems reject invalid bytes before a capture can encounter them.
            assert_eq!(error.raw_os_error(), Some(libc::EILSEQ));
            assert!(
                load_config(&path)
                    .err()
                    .unwrap()
                    .contains("not valid UTF-8")
            );
            assert!(
                OwnedDirectory::create(&path)
                    .err()
                    .unwrap()
                    .contains("not valid UTF-8")
            );
            assert!(
                super::super::validated_slash_path(&path)
                    .unwrap_err()
                    .contains("not valid UTF-8")
            );
            fixture.assert_clean();
            return;
        }
    }
    assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
    fixture.assert_clean();
    fs::remove_dir_all(fixture.project.join("src")).unwrap();
    fixture.config["source"]["include"] = json!(["packages/**/*.ts"]);
    fixture.config["capture"] = json!(["packages"]);
    let invalid = std::ffi::OsString::from_vec(b"directory-\xff".to_vec());
    let scratch = fixture._directory.0.join(&invalid);
    fs::rename(&fixture.scratch, &scratch).unwrap();
    fixture.scratch = scratch;
    assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
    fixture.assert_clean();
    let project = fixture._directory.0.join("project-parent").join(invalid);
    fs::create_dir(project.parent().unwrap()).unwrap();
    fs::rename(&fixture.project, &project).unwrap();
    fixture.project = project;
    assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
    let source = fixture.project.join("packages/rules/index.ts");
    assert!(
        super::super::validated_slash_path(&source)
            .unwrap_err()
            .contains("not valid UTF-8")
    );
    fixture.assert_clean();
}

#[test]
fn git_case_variants_are_excluded_on_the_actual_filesystem() {
    let fixture = Fixture::new();
    let root = &fixture.project;
    // Probe this directory: macOS and Windows can both use case-sensitive storage.
    let aliases_git = root.join(".GIT/config").exists();
    if !aliases_git {
        fs::create_dir(root.join(".GIT")).unwrap();
        fs::write(root.join(".GIT/private.ts"), "must not copy").unwrap();
    }
    fs::create_dir_all(root.join("src/.GiT")).unwrap();
    fs::write(root.join("src/.GiT/private.ts"), "must not copy").unwrap();
    for scope_only in [true, false] {
        let mut entries = BTreeMap::new();
        walk(root, Path::new(""), scope_only, &mut entries).unwrap();
        assert!(!entries.keys().any(|path| path.components().any(|part| {
            part.as_os_str()
                .to_str()
                .unwrap()
                .eq_ignore_ascii_case(".git")
        })));
        walk(root, Path::new(".GIT"), scope_only, &mut entries).unwrap();
        assert!(!entries.contains_key(Path::new(".GIT")));
    }
    let captured = fixture.capture().unwrap();
    assert!(!captured.directory.0.join("src/.GiT").exists());
    drop(captured);
    fixture.assert_clean();
}

#[test]
fn unicode_names_remain_distinct_and_copies_are_private() {
    let fixture = Fixture::new();
    for name in ["value-🎸.ts", "value-�.ts"] {
        fs::write(
            fixture.project.join("src").join(name),
            "export const value = 1;",
        )
        .unwrap();
    }
    let captured = fixture.capture().unwrap();
    let files = captured.scope().files;
    for name in ["src/value-🎸.ts", "src/value-�.ts"] {
        assert!(files.iter().any(|file| file == name));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&captured.directory.0)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    // A collision must not adopt, truncate or clean up the existing directory.
    let marker = captured.directory.0.join("marker");
    fs::write(&marker, "owned").unwrap();
    assert!(OwnedDirectory::create_path(captured.directory.0.clone()).is_err());
    assert_eq!(fs::read_to_string(marker).unwrap(), "owned");
    drop(captured);
    fixture.assert_clean();
}

// A file held open without delete sharing, as in #306. A plain open would
// lock nothing: Rust shares delete access by default.
#[cfg(windows)]
fn locked_directory(parent: &Path) -> (OwnedDirectory, fs::File) {
    use std::os::windows::fs::OpenOptionsExt;
    let directory = OwnedDirectory::create(parent).unwrap();
    let file = directory.0.join("held");
    fs::write(&file, "").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .unwrap();
    (directory, held)
}

#[cfg(windows)]
#[test]
fn windows_close_waits_out_a_brief_lock() {
    let parent = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
    let (directory, held) = locked_directory(&parent.0);
    let path = directory.0.clone();
    let holder = std::thread::spawn(move || {
        // Longer than std's own retries, which do not sleep.
        std::thread::sleep(Duration::from_millis(200));
        drop(held);
    });
    directory.close().unwrap();
    holder.join().unwrap();
    assert!(!path.exists());
}

#[cfg(windows)]
#[test]
fn windows_close_reports_a_lasting_lock() {
    let parent = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
    let (directory, held) = locked_directory(&parent.0);
    let path = directory.0.clone();
    let error = directory.close().unwrap_err();
    assert!(
        error.starts_with("cleanup ") && error.contains("os error 32"),
        "{error}"
    );
    assert!(path.exists());
    drop(held);
}

#[cfg(windows)]
#[test]
fn windows_literal_paths_reject_device_and_verbatim_only_names() {
    use std::os::windows::ffi::OsStringExt;
    let fixture = Fixture::new();
    let invalid = PathBuf::from(std::ffi::OsString::from_wide(&[0xd800]));
    assert!(
        validate_path(&invalid)
            .unwrap_err()
            .contains("not valid UTF-8")
    );
    for name in [
        "NUL.ts",
        "con",
        "aux.json",
        "PRN",
        "COM1.log",
        "lpt9",
        "COM¹",
        "LPT².txt",
        "CONIN$",
        "CONOUT$",
        "trailing.",
        "trailing ",
        "file:stream",
    ] {
        for pointer in ["/capture", "/setups/0/cwd", "/setups/0/coverage/report"] {
            let mut config = fixture.config.clone();
            *config.pointer_mut(pointer).unwrap() = if pointer == "/capture" {
                json!([name])
            } else {
                json!(name)
            };
            assert!(
                Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
                "accepted {pointer}: {name}"
            );
        }
    }
    for name in ["COM10.ts", "NULL.ts", "普通 🎸.ts"] {
        assert!(validate_path(Path::new(name)).is_ok());
    }
    // Rust's verbatim path can create a real NUL.ts; Node's ordinary spelling is unsafe.
    let source = fs::canonicalize(fixture.project.join("src"))
        .unwrap()
        .join("NUL.ts");
    fs::write(&source, "export const value = 1;").unwrap();
    assert!(fs::metadata(&source).unwrap().is_file());
    assert!(
        fixture
            .capture()
            .err()
            .unwrap()
            .contains("ordinary Windows path")
    );
    fs::remove_file(source).unwrap();
    fixture.assert_clean();
}

#[cfg(windows)]
#[test]
fn windows_capture_inherits_acl_and_respects_denied_creation() {
    let _lock = super::super::platform::test_spawn_lock().lock().unwrap();
    let fixture = Fixture::new();
    let captured = fixture.capture().unwrap();
    let powershell = |path: &Path, script: &str| {
        let result = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("SESHAT_ACL_TEST_PATH", comparable_path(path))
            // CI runs under PowerShell 7; Windows PowerShell needs its own modules.
            .env_remove("PSModulePath")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    powershell(
        &captured.directory.0,
        r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            if ($acl.Access.Count -eq 0 -or @($acl.Access | Where-Object { -not $_.IsInherited }).Count -ne 0) { throw 'capture ACL did not inherit from scratch' }
        "#,
    );
    drop(captured);
    powershell(
        &fixture.scratch,
        r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
            $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($sid, 'CreateDirectories', 'Deny')
            $acl.AddAccessRule($rule)
            Set-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH -AclObject $acl
        "#,
    );
    let denied = OwnedDirectory::create(&fixture.scratch);
    powershell(
        &fixture.scratch,
        r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
            $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($sid, 'CreateDirectories', 'Deny')
            $acl.RemoveAccessRuleSpecific($rule)
            Set-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH -AclObject $acl
        "#,
    );
    assert!(denied.err().unwrap().contains("create capture"));
    OwnedDirectory::create(&fixture.scratch)
        .unwrap()
        .close()
        .unwrap();
    fixture.assert_clean();
}

#[test]
fn deep_capture_preserves_every_directory_and_source() {
    let fixture = Fixture::new();
    let mut relative = PathBuf::from("src");
    for _ in 0..128 {
        relative.push("d");
        fs::create_dir(fixture.project.join(&relative)).unwrap();
    }
    relative.push("deep.ts");
    fs::write(fixture.project.join(&relative), "export const value = 1;").unwrap();
    let captured = fixture.capture().unwrap();
    assert!(captured.sources.iter().any(|(path, _)| path == &relative));
    assert!(captured.directory.0.join(relative).is_file());
    drop(captured);
    fixture.assert_clean();
}

#[test]
fn job_artifact_cleanup_preserves_other_jobs_and_failure_evidence() {
    use super::super::{CommandEvidence, job::JobOutcome};
    use crate::assessment::TestState;
    let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
    let receipt = directory.0.join("job.json");
    let observer = [
        directory.0.join("node-load-job.mjs"),
        directory.0.join("node-load-job.json"),
    ];
    let sidecars = [
        directory.0.join("job.json.load-1.json"),
        directory.0.join("job.json.events-hash"),
    ];
    let keep = [
        "other.json",
        "other.json.load-1.json",
        "node-load-other.mjs",
        "sources.json",
        "node-reporter.mjs",
    ];
    for path in [
        &receipt,
        &observer[0],
        &observer[1],
        &sidecars[0],
        &sidecars[1],
    ] {
        fs::write(path, "evidence").unwrap();
    }
    for name in keep {
        fs::write(directory.0.join(name), "keep").unwrap();
    }
    let receipt_json = json!({"complete":true});
    let evidence = |state| {
        let mut job = JobOutcome::example(None, false);
        job.diagnostic = Some("retained output".into());
        CommandEvidence::example(state, job, receipt_json.clone())
    };
    let mut outcome = evidence(TestState::Passed);
    outcome.job.as_mut().unwrap().cleanup_error = Some("process exit unconfirmed".into());
    outcome.clear_job_artifacts(&receipt, Some(&observer));
    assert!(receipt.exists() && observer[0].exists() && sidecars[0].exists());
    assert_eq!(
        outcome.job.as_ref().unwrap().cleanup_error.as_deref(),
        Some("process exit unconfirmed")
    );
    let mut outcome = evidence(TestState::Passed);
    outcome.clear_job_artifacts(&receipt, Some(&observer));
    outcome.clear_job_artifacts(&receipt, Some(&observer));
    assert!(
        !receipt.exists()
            && observer.iter().all(|p| !p.exists())
            && sidecars.iter().all(|p| !p.exists())
    );
    for name in keep {
        assert!(directory.0.join(name).exists());
    }
    assert!(!outcome.cleanup_failed());
    assert_eq!(outcome.receipt.as_ref(), Some(&receipt_json));
    assert_eq!(
        outcome.job.as_ref().unwrap().diagnostic.as_deref(),
        Some("retained output")
    );
    // An unexpected directory makes unlink fail without deleting its contents.
    fs::create_dir(&receipt).unwrap();
    for state in [
        TestState::Passed,
        TestState::Failed,
        TestState::TimedOut,
        TestState::Cancelled,
    ] {
        let mut outcome = evidence(state);
        outcome.clear_job_artifacts(&receipt, None);
        let job = outcome.job.as_ref().unwrap();
        assert!(
            job.cleanup_error
                .as_deref()
                .unwrap()
                .contains("job artifacts")
        );
        assert_eq!(outcome.receipt.as_ref(), Some(&receipt_json));
        assert_eq!(job.diagnostic.as_deref(), Some("retained output"));
        assert_eq!(
            outcome.state,
            if matches!(state, TestState::Passed | TestState::Failed) {
                TestState::ExecutionError
            } else {
                state
            }
        );
    }
    directory.close().unwrap();
}

#[test]
fn captured_bytes_and_workspace_links_do_not_alias_originals() {
    let fixture = Fixture::new();
    let external = fixture._directory.0.join("hard-linked-input.ts");
    fs::hard_link(fixture.project.join("src/calc.ts"), &external).unwrap();
    let captured = fixture.capture().unwrap();
    assert_eq!(
        captured
            .sources
            .iter()
            .map(|(path, _)| stable_path(path))
            .collect::<Vec<_>>(),
        [
            "packages/rules/index.ts",
            "src/calc.ts",
            "src/nested/render.tsx"
        ]
    );
    assert!(!captured.directory.0.join(".git").exists());
    assert!(!captured.directory.0.join("COMMAND-RAN").exists());
    let link = captured.directory.0.join("node_modules/@fixture/rules");
    assert!(within(
        &captured.directory.0,
        &fs::canonicalize(&link).unwrap()
    ));
    // Mutating both a copied file and a workspace dependency cannot write back.
    fs::write(captured.directory.0.join("src/calc.ts"), "changed\n").unwrap();
    fs::write(link.join("index.ts"), "changed\n").unwrap();
    assert!(fs::read_to_string(&external).unwrap().contains("value < 3"));
    assert!(
        fs::read_to_string(fixture.project.join("packages/rules/index.ts"))
            .unwrap()
            .contains("42")
    );
    // Analysis reads the captured immutable source bytes, not later mutable outputs.
    let report = captured.inspect().unwrap();
    assert_eq!(report["complete"], true);
    assert_eq!(report["commandsRun"], 0);
    assert_eq!(
        report["sources"][1]["analysis"]["mutants"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fixture.assert_clean();
}

#[test]
fn copied_workspace_resolves_with_real_node() {
    #[cfg(windows)]
    let _lock = super::super::platform::test_spawn_lock().lock().unwrap();
    let fixture = Fixture::new();
    let captured = fixture.capture().unwrap();
    let child = std::process::Command::new("node")
        .args([
            "--input-type=module",
            "-e",
            "import {answer} from '@fixture/rules'; if (answer() !== 42) process.exit(1);",
        ])
        .env_remove("NODE_OPTIONS")
        .current_dir(&captured.directory.0)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    drop(captured);
    fixture.assert_clean();
}

#[test]
fn single_package_scope_does_not_require_workspace_capture() {
    let mut fixture = Fixture::new();
    fixture.config["source"]["include"] = json!(["src/**/*.ts", "src/**/*.tsx"]);
    fixture.config["capture"] = json!(["package.json", "src", "tests"]);
    let result = fixture.capture().unwrap().inspect().unwrap();
    assert_eq!(result["complete"], true);
    assert_eq!(result["rewrittenLinks"], 0);
    assert_eq!(result["sources"].as_array().unwrap().len(), 2);
    assert_eq!(result["sources"][0]["path"], "src/calc.ts");
    assert_eq!(result["sources"][1]["path"], "src/nested/render.tsx");
    fixture.assert_clean();
}

#[test]
fn scope_cannot_silently_omit_selected_source() {
    for (include, exclude, capture) in [
        (json!(["src/**/*.ts"]), json!([]), json!(["package.json"])),
        (
            json!(["src/**/*.ts", "absent/**/*.ts"]),
            json!([]),
            json!(["src"]),
        ),
        (json!(["src/**/*.ts"]), json!(["**/*.ts"]), json!(["src"])),
    ] {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = include;
        fixture.config["source"]["exclude"] = exclude;
        fixture.config["capture"] = capture;
        assert!(fixture.capture().is_err());
        fixture.assert_clean();
    }
}

#[test]
fn unsafe_links_fail_and_remove_partial_copies() {
    for kind in ["outside", "dangling", "cycle", "omitted"] {
        let mut fixture = Fixture::new();
        fs::create_dir(fixture.project.join("links")).unwrap();
        fixture.config["capture"]
            .as_array_mut()
            .unwrap()
            .push(json!("links"));
        let link = fixture.project.join("links/link");
        match kind {
            "outside" => {
                let outside = fixture._directory.0.join("outside.txt");
                fs::write(&outside, "untouched").unwrap();
                create_link(&outside, &link).unwrap();
            }
            "dangling" => create_link(Path::new("absent"), &link).unwrap(),
            "cycle" => create_link(Path::new("link"), &link).unwrap(),
            "omitted" => {
                fs::write(fixture.project.join("omitted.txt"), "not captured").unwrap();
                create_link(Path::new("../omitted.txt"), &link).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(fixture.capture().is_err(), "accepted {kind} link");
        fixture.assert_clean();
    }
}

#[test]
fn selected_links_and_link_parents_are_rejected() {
    let mut fixture = Fixture::new();
    create_link(Path::new("calc.ts"), fixture.project.join("src/alias.ts")).unwrap();
    assert!(
        fixture
            .capture()
            .err()
            .unwrap()
            .contains("selected source must not")
    );
    fs::remove_file(fixture.project.join("src/alias.ts")).unwrap();
    create_link(Path::new("src"), fixture.project.join("alias")).unwrap();
    fixture.config["capture"]
        .as_array_mut()
        .unwrap()
        .push(json!("alias/calc.ts"));
    assert!(
        fixture
            .capture()
            .err()
            .unwrap()
            .contains("symbolic-link parent")
    );
    fixture.assert_clean();
}

#[test]
fn invalid_setup_directory_and_nested_scratch_are_rejected() {
    let mut fixture = Fixture::new();
    fixture.config["setups"][0]["cwd"] = json!("not-captured");
    assert!(fixture.capture().is_err());
    fixture.assert_clean();
    fixture.config["setups"][0]["cwd"] = json!(".");
    fixture.scratch = fixture.project.join("scratch");
    fs::create_dir(&fixture.scratch).unwrap();
    assert!(
        fixture
            .capture()
            .err()
            .unwrap()
            .contains("outside the project")
    );
    fixture.assert_clean();
}

#[test]
fn report_paths_reject_links_before_removal_or_reading() {
    let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
    let root = &directory.0;
    fs::write(root.join("original.json"), "{}").unwrap();
    fs::create_dir(root.join("reports")).unwrap();
    create_link(Path::new("original.json"), root.join("linked.json")).unwrap();
    create_link(Path::new("reports"), root.join("linked-parent")).unwrap();
    fs::hard_link(root.join("original.json"), root.join("hard.json")).unwrap();
    for relative in [
        "linked.json",
        "linked-parent/missing.json",
        "hard.json",
        "../outside.json",
    ] {
        for missing_ok in [true, false] {
            assert!(regular_path(root, &root.join(relative), missing_ok).is_err());
        }
    }
    assert!(regular_path(root, &root.join("reports/new.json"), true).is_ok());
    assert_eq!(
        fs::read_to_string(root.join("original.json")).unwrap(),
        "{}"
    );
    directory.close().unwrap();
}
