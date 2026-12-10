// Select a conservative superset: whole test files that execute any code in the source.
use super::*;
use crate::coverage;
use crate::execution::{CommandEvidence, TestEvidence};

#[derive(Clone)]
pub(super) struct SetupEvidence {
    command: Vec<String>,
    tests: BTreeMap<String, Vec<String>>,
    sources: Vec<SourceEvidence>,
}

#[derive(Clone)]
struct SourceEvidence {
    files: Vec<String>,
    static_hit: bool,
    zero: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Unavailable {
    pub(super) reason: String,
    pub(super) option: Option<String>,
}

impl From<String> for Unavailable {
    fn from(reason: String) -> Self {
        Self {
            reason,
            option: None,
        }
    }
}

impl From<&str> for Unavailable {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl Unavailable {
    fn command(option: Option<&str>) -> Self {
        Self {
            reason: "unsupported-test-command".into(),
            option: option.map(str::to_owned),
        }
    }

    pub(super) fn json(&self) -> Value {
        let mut status = json!({"state":"unavailable","reason":self.reason});
        if let Some(option) = &self.option {
            status["option"] = json!(option);
        }
        status
    }
}

#[derive(Clone)]
pub(super) enum Selection {
    Full(String),
    Files {
        command: Vec<String>,
        files: Vec<String>,
    },
    NoCoverage,
}

impl Selection {
    pub(super) fn json(&self) -> Value {
        match self {
            Self::Full(reason) => json!({"mode":"full","reason":reason}),
            Self::Files { files, .. } => {
                json!({"mode":"selected","basis":"source-file","files":files})
            }
            Self::NoCoverage => json!({"mode":"no-coverage","reason":"verified-zero-coverage"}),
        }
    }
}

fn identity(root: &Path, value: &Value) -> Result<String, String> {
    let path = Path::new(value.as_str().ok_or("invalid-file-identity")?);
    if !path.is_absolute() {
        return Err("invalid-file-identity".into());
    }
    let relative = relative_path(root, path).ok_or("file-outside-capture")?;
    // These checks describe the path in prose; the report needs a stable code.
    super::regular_path(root, path, false).map_err(|_| "unverified-file-identity")?;
    let relative = stable_path(&relative);
    super::relative(&relative, false).map_err(|_| "invalid-file-identity")?;
    Ok(relative)
}

/// Largest test evidence file read. At about 150 bytes a test this holds
/// some 200,000 tests; a larger one turns selection off for the setup.
pub(super) const EVIDENCE_LIMIT: u64 = 32 * 1024 * 1024;

/// Test evidence stays out of the receipt, so that however large it grows it
/// can only turn selection off, never make the job's verdict unreadable.
pub(super) fn read_evidence(
    directory: &Path,
    receipt_path: &Path,
    receipt: &Value,
    id: &str,
) -> TestEvidence {
    let mut name = receipt_path.as_os_str().to_owned();
    name.push(".selection");
    let path = PathBuf::from(name);
    if matches!(fs::symlink_metadata(&path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        // An adapter that read more than the limit from its own files says so.
        return Err(if receipt["selectionEvidence"] == "too-large" {
            "test-evidence-too-large"
        } else {
            "missing-test-files"
        });
    }
    let bytes = super::regular_path(directory, &path, false)
        .and_then(|()| RegularFile::open(&path, false)?.read(EVIDENCE_LIMIT + 1))
        .map_err(|_| "invalid-test-evidence")?;
    if bytes.len() as u64 > EVIDENCE_LIMIT {
        return Err("test-evidence-too-large");
    }
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(|evidence| evidence["version"] == 1 && evidence["executionId"] == id)
        .ok_or("invalid-test-evidence")
}

fn tests(
    root: &Path,
    receipt: &Value,
    evidence: Option<&TestEvidence>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let evidence = evidence
        .ok_or("missing-test-files")?
        .as_ref()
        .map_err(|code| *code)?;
    let mut result = BTreeMap::new();
    let mut executed = 0;
    for row in evidence["files"].as_array().ok_or("missing-test-files")? {
        let file = identity(root, &row["file"])?;
        let mut ids = Vec::new();
        for id in row["tests"].as_array().ok_or("missing-executed-tests")? {
            let id = id.as_str().filter(|id| !id.is_empty());
            ids.push(id.ok_or("invalid-test-id")?.to_owned());
        }
        ids.sort();
        executed += ids.len() as u64;
        // A listed file that ran no test cannot confirm a later selected run.
        if ids.is_empty() {
            return Err("executed-test-count-mismatch".into());
        }
        if result.insert(file, ids).is_some() {
            return Err("duplicate-test-file".into());
        }
    }
    if result.is_empty() {
        return Err("empty-test-files".into());
    }
    if receipt["passed"]
        .as_u64()
        .zip(receipt["failed"].as_u64())
        .and_then(|(passed, failed)| passed.checked_add(failed))
        != Some(executed)
    {
        return Err("executed-test-count-mismatch".into());
    }
    Ok(result)
}

fn executed_tests(
    root: &Path,
    job: &CommandEvidence,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    tests(
        root,
        job.report().unwrap_or(&Value::Null),
        job.test_evidence.as_ref(),
    )
}

fn runner_command(args: &[String], runner: &Runner) -> Result<Vec<String>, Unavailable> {
    let mut offset = runner
        .arguments_start(args)
        .ok_or_else(|| Unavailable::command(None))?;
    // Vitest applies file filters only under `vitest run`, so `run` is required and kept.
    if matches!(runner, Runner::Vitest) {
        if args.get(offset).is_none_or(|arg| arg != "run") {
            return Err(Unavailable::command(None));
        }
        offset += 1;
    }
    let mut command = args[..offset].to_vec();
    let (values, switches): (&[&str], &[&str]) = match runner {
        Runner::Jest => (
            &[
                "--config",
                "--env",
                "--testEnvironment",
                "--reporters",
                "--maxWorkers",
                "--maxConcurrency",
                "--testTimeout",
            ],
            &[
                "--runInBand",
                "--runTestsByPath",
                "--no-cache",
                "--no-colors",
                "--ci",
            ],
        ),
        Runner::Node => (
            &[
                "--test-concurrency",
                "--test-timeout",
                "--test-reporter",
                "--test-reporter-destination",
            ],
            &[],
        ),
        Runner::Vitest => (
            &[
                "--config",
                "--exclude",
                "--reporter",
                "--maxWorkers",
                "--maxConcurrency",
                "--pool",
                "--testTimeout",
                "--hookTimeout",
            ],
            &["--no-file-parallelism", "--no-color", "--isolate"],
        ),
    };
    let mut arguments = args[offset..].iter();
    while let Some(arg) = arguments.next() {
        if !arg.starts_with('-') {
            // Replace existing positional file filters; retain all runner configuration.
            continue;
        }
        let (flag, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        if values.contains(&flag) {
            command.push(arg.clone());
            if value.is_none() {
                let value = arguments
                    .next()
                    .filter(|value| !value.starts_with('-'))
                    .ok_or_else(|| Unavailable::command(Some(flag)))?;
                command.push(value.clone());
            }
        } else if value.is_none() && switches.contains(&flag) {
            if flag != "--runTestsByPath" {
                command.push(arg.clone());
            }
        } else {
            // Unknown options can consume a following file name or alter the test workload.
            return Err(Unavailable::command(Some(flag)));
        }
    }
    if matches!(runner, Runner::Jest) {
        command.push("--runTestsByPath".into());
    }
    Ok(command)
}

impl SetupEvidence {
    pub(super) fn collect(
        project: &CapturedProject,
        setup: &Setup,
        baseline: Option<&CommandEvidence>,
        covered: &CommandEvidence,
        coverage: &Value,
    ) -> Result<Self, Unavailable> {
        if !project.config.test_selection {
            return Err("disabled".into());
        }
        let command = runner_command(&setup.test, &setup.runner)?;
        // Positional filters must not widen the baseline workload through substring matching.
        let root = &project.directory.0;
        let baseline_tests = executed_tests(root, baseline.ok_or("missing-test-files")?)?;
        if executed_tests(root, covered)? != baseline_tests {
            return Err("coverage-workload-mismatch".into());
        }
        let attribution = match &covered.test_evidence {
            Some(Ok(evidence)) => &evidence["fileCoverage"],
            _ => &Value::Null,
        };
        if attribution["version"] != 1 || attribution["complete"] != true {
            return Err("attribution-unavailable".into());
        }
        let rows = attribution["files"]
            .as_array()
            .ok_or("invalid-file-attribution")?;
        let mut zero_sources = Vec::new();
        for (relative, source) in &project.sources {
            let path = stable_path(&root.join(relative));
            let analysis = Analysis::inspect(&path, source)?;
            if !coverage::attribute(&analysis, &path, source, [coverage]).complete {
                return Err("source-coverage-unavailable".into());
            }
            let counts = coverage[&path]["s"]
                .as_object()
                .ok_or("source-coverage-unavailable")?;
            zero_sources
                .push(!counts.is_empty() && counts.values().all(|count| count.as_u64() == Some(0)));
        }
        // A scan per attributed source cost more than the entry's file checks.
        // Reversed so that, as with a scan, the first of equal keys wins.
        let source_indexes: BTreeMap<_, _> = project
            .sources
            .iter()
            .enumerate()
            .rev()
            .map(|(index, (path, _))| (path_key(path), index))
            .collect();
        let mut seen = BTreeSet::new();
        let mut sources: Vec<_> = project
            .sources
            .iter()
            .map(|_| SourceEvidence {
                files: Vec::new(),
                static_hit: false,
                zero: false,
            })
            .collect();
        for row in rows {
            let file = identity(root, &row["file"])?;
            if !baseline_tests.contains_key(&file) || !seen.insert(file.clone()) {
                return Err("attribution-file-mismatch".into());
            }
            let entries = row["sources"]
                .as_array()
                .ok_or("invalid-source-attribution")?;
            let mut seen_sources = BTreeSet::new();
            for entry in entries {
                let path = identity(root, &entry["path"])?;
                let index = *source_indexes
                    .get(&path_key(Path::new(&path)))
                    .ok_or("unexpected-attribution-source")?;
                if !seen_sources.insert(index) {
                    return Err("duplicate-attribution-source".into());
                }
                sources[index].static_hit |=
                    entry["static"].as_bool().ok_or("invalid-static-coverage")?;
                if entry["hit"].as_bool().ok_or("invalid-runtime-coverage")? {
                    sources[index].files.push(file.clone());
                }
            }
            // An isolated file can omit an unimported source. The full mapped report
            // above must establish its instrumentation before we use that omission.
        }
        if seen.len() != baseline_tests.len() {
            return Err("missing-file-attribution".into());
        }
        for (zero, evidence) in zero_sources.into_iter().zip(&mut sources) {
            evidence.files.sort();
            evidence.zero = zero && !evidence.static_hit && evidence.files.is_empty();
        }
        Ok(Self {
            command,
            tests: baseline_tests,
            sources,
        })
    }

    #[cfg(test)]
    pub(super) fn unexecuted(sources: usize) -> Self {
        let source = SourceEvidence {
            files: Vec::new(),
            static_hit: false,
            zero: true,
        };
        Self {
            command: Vec::new(),
            tests: BTreeMap::new(),
            sources: vec![source; sources],
        }
    }

    pub(super) fn select(&self, root: &Path, source: usize, runtime: bool) -> Selection {
        if !runtime {
            return Selection::Full("module-level-code".into());
        }
        let evidence = &self.sources[source];
        if evidence.static_hit {
            return Selection::Full("module-load-coverage".into());
        }
        if evidence.zero {
            return Selection::NoCoverage;
        }
        if evidence.files.is_empty() {
            return Selection::Full("runtime-attribution-unavailable".into());
        }
        let mut command = self.command.clone();
        for file in &evidence.files {
            command.push(stable_path(&root.join(file)));
        }
        Selection::Files {
            command,
            files: evidence.files.clone(),
        }
    }

    pub(super) fn verifies(&self, root: &Path, job: &CommandEvidence, selected: &[String]) -> bool {
        let Ok(observed) = executed_tests(root, job) else {
            return false;
        };
        let expected: Option<BTreeMap<_, _>> = selected
            .iter()
            .map(|file| Some((file.clone(), self.tests.get(file)?.clone())))
            .collect();
        expected.is_some_and(|expected| observed == expected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_identity_failures_use_stable_codes() {
        let fixture = super::super::tests::Fixture::new();
        let root = fixture.project.canonicalize().unwrap();
        assert_eq!(
            identity(&root, &json!(root.join("src/calc.ts"))).unwrap(),
            "src/calc.ts"
        );
        for (value, code) in [
            (json!(1), "invalid-file-identity"),
            (json!("src/calc.ts"), "invalid-file-identity"),
            (
                json!(root.parent().unwrap().join("outside.ts")),
                "file-outside-capture",
            ),
            (
                json!(root.join("src/missing.ts")),
                "unverified-file-identity",
            ),
            (
                json!(root.join("node_modules/@fixture/rules/index.ts")),
                "unverified-file-identity",
            ),
        ] {
            assert_eq!(identity(&root, &value).unwrap_err(), code, "{value}");
        }
    }

    #[test]
    fn unusable_test_evidence_reports_why() {
        let fixture = super::super::tests::Fixture::new();
        let root = fixture.project.canonicalize().unwrap();
        let receipt = root.join("job.json");
        let path = root.join("job.json.selection");
        let read = |receipt_json: &Value| read_evidence(&root, &receipt, receipt_json, "job");
        assert_eq!(read(&json!({})), Err("missing-test-files"));
        assert_eq!(
            read(&json!({"selectionEvidence":"too-large"})),
            Err("test-evidence-too-large")
        );
        let valid = json!({"version":1,"executionId":"job","files":[]});
        fs::write(&path, valid.to_string()).unwrap();
        assert_eq!(read(&json!({})), Ok(valid));
        for invalid in [
            "{".to_owned(),
            json!({"version":2,"executionId":"job"}).to_string(),
            json!({"version":1,"executionId":"another job"}).to_string(),
        ] {
            fs::write(&path, &invalid).unwrap();
            assert_eq!(read(&json!({})), Err("invalid-test-evidence"), "{invalid}");
        }
        // One byte over the limit, without writing 32 MiB.
        fs::File::create(&path)
            .unwrap()
            .set_len(EVIDENCE_LIMIT + 1)
            .unwrap();
        assert_eq!(read(&json!({})), Err("test-evidence-too-large"));
    }

    #[test]
    fn filtering_preserves_supported_options_and_rejects_unknown_workloads() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
        };
        let vitest_command = |args: &[String]| runner_command(args, &Runner::Vitest);
        assert_eq!(
            vitest_command(&args(&[
                "node",
                "node_modules/vitest/vitest.mjs",
                "run",
                "tests",
                "--config",
                "vitest.config.mjs",
                "--maxWorkers=1"
            ]))
            .unwrap(),
            args(&[
                "node",
                "node_modules/vitest/vitest.mjs",
                "run",
                "--config",
                "vitest.config.mjs",
                "--maxWorkers=1"
            ])
        );
        for exclude in [
            vec!["--exclude", "**/*.db.test.ts"],
            vec!["--exclude=**/*.db.test.ts"],
        ] {
            let mut command = args(&["vitest", "run"]);
            command.extend(args(&exclude));
            let mut filtered = command.clone();
            filtered.push("tests".into());
            assert_eq!(vitest_command(&filtered).unwrap(), command);
        }
        for command in [
            vec!["npm", "test"],
            vec!["vitest", "run", "--changed"],
            vec!["vitest", "run", "--config"],
            vec!["vitest", "run", "--exclude"],
            vec!["vitest", "run", "--exclude", "--changed"],
            vec!["vitest", "run", "--reporter", "--changed"],
            vec!["vitest", "run", "--shard=1/2"],
            vec!["vitest", "watch"],
        ] {
            let unavailable = vitest_command(&args(&command)).unwrap_err();
            assert_eq!(
                unavailable.reason, "unsupported-test-command",
                "{command:?}"
            );
            assert_eq!(
                unavailable.option.as_deref(),
                command
                    .iter()
                    .find(|arg| arg.starts_with('-'))
                    .map(|arg| arg.split('=').next().unwrap()),
                "{command:?}"
            );
        }
    }

    #[test]
    fn jest_and_node_filters_use_exact_files_and_reject_changed_workloads() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            runner_command(
                &args(&[
                    "node",
                    "node_modules/jest/bin/jest.js",
                    "tests/a.test.tsx",
                    "--runInBand",
                    "--config=jest.config.cjs",
                    "--env={seshatEnvironment}",
                    "--reporters={seshatReporter}"
                ]),
                &Runner::Jest
            )
            .unwrap(),
            args(&[
                "node",
                "node_modules/jest/bin/jest.js",
                "--runInBand",
                "--config=jest.config.cjs",
                "--env={seshatEnvironment}",
                "--reporters={seshatReporter}",
                "--runTestsByPath"
            ])
        );
        assert_eq!(
            runner_command(
                &args(&[
                    "node",
                    "--test",
                    "--test-concurrency=2",
                    "tests/a.mjs",
                    "--test-reporter",
                    "{seshatReporter}",
                    "tests/b.mjs"
                ]),
                &Runner::Node
            )
            .unwrap(),
            args(&[
                "node",
                "--test",
                "--test-concurrency=2",
                "--test-reporter",
                "{seshatReporter}"
            ])
        );
        for (runner, command) in [
            (Runner::Jest, vec!["jest", "--testNamePattern=one"]),
            (Runner::Jest, vec!["jest", "--shard=1/2"]),
            (Runner::Jest, vec!["jest", "--config", "--runInBand"]),
            (
                Runner::Node,
                vec!["node", "--test", "--test-name-pattern=one"],
            ),
            (Runner::Node, vec!["node", "--test", "--test-only"]),
            (
                Runner::Node,
                vec!["node", "--test", "--test-isolation=none"],
            ),
            (
                Runner::Node,
                vec!["node", "--test", "--test-rerun-failures=failures.json"],
            ),
            (Runner::Node, vec!["node", "wrapper.mjs", "--test"]),
        ] {
            assert_eq!(
                runner_command(&args(&command), &runner).unwrap_err().reason,
                "unsupported-test-command",
                "{command:?}"
            );
        }
    }

    #[test]
    fn attribution_requires_matching_workloads_and_complete_source_evidence() {
        let fixture = super::super::tests::Fixture::new();
        let mut project = fixture.capture().unwrap();
        project
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        project.config.setups[0].runner = Runner::Vitest;
        project.config.setups[0].test = vec!["vitest".into(), "run".into()];
        let root = &project.directory.0;
        let test_file = stable_path(&root.join("tests/check.mjs"));
        // A job as selection sees it: the receipt's counts and the evidence file.
        let ran = |passed: u64, evidence: &Value| {
            let mut job = CommandEvidence::error(String::new());
            job.receipt = Some(json!({"passed":passed,"failed":0}));
            job.test_evidence = Some(Ok(evidence.clone()));
            job
        };
        let executed = json!({"files":[{"file":test_file,"tests":["checks the value"]}]});
        let baseline = ran(1, &executed);
        let mut receipt = executed.clone();
        let (source_path, source) = &project.sources[0];
        let path = stable_path(&root.join(source_path));
        let start = source.find("=>").unwrap() + 3;
        let end = source.find(';').unwrap();
        let coverage = json!({path.clone():{"path":path,"statementMap":{"0":{
            "start":{"line":1,"column":start},"end":{"line":1,"column":end}}},
            "s":{"0":1},"branchMap":{},"b":{}}});
        receipt["fileCoverage"] = json!({"version":1,"complete":true,"files":[{"file":test_file,
            "sources":project.sources.iter().map(|(path,_)| json!({"path":stable_path(&root.join(path)),"hit":true,"static":false})).collect::<Vec<_>>()}]});
        let collect_with = |receipt: &Value, coverage: &Value| {
            SetupEvidence::collect(
                &project,
                &project.config.setups[0],
                Some(&baseline),
                &ran(1, receipt),
                coverage,
            )
        };
        let collect = |receipt: &Value| collect_with(receipt, &coverage);
        let evidence = collect(&receipt).unwrap();
        let selected = match evidence.select(root, 0, true) {
            Selection::Files { files, .. } => files,
            _ => panic!("verified source should select its test file"),
        };
        assert!(evidence.verifies(root, &baseline, &selected));
        let mut different = executed.clone();
        different["files"][0]["tests"][0] = json!("different test with the same count");
        assert!(!evidence.verifies(root, &ran(1, &different), &selected));
        assert!(matches!(
            evidence.select(root, 0, false),
            Selection::Full(_)
        ));
        for field in ["complete", "files"] {
            let mut invalid = receipt.clone();
            invalid["fileCoverage"][field] = Value::Null;
            assert!(collect(&invalid).is_err());
        }
        let mut missing_source = receipt.clone();
        missing_source["fileCoverage"]["files"][0]["sources"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(
            matches!(collect(&missing_source).unwrap().select(root, 0, true), Selection::Full(reason) if reason == "runtime-attribution-unavailable")
        );
        let mut zero = coverage.clone();
        zero[&path]["s"]["0"] = json!(0);
        assert!(matches!(
            collect_with(&missing_source, &zero)
                .unwrap()
                .select(root, 0, true),
            Selection::NoCoverage
        ));
        assert!(collect_with(&missing_source, &json!({})).is_err());
        let mut missing_test = receipt.clone();
        missing_test["files"][0]["tests"] = json!([]);
        assert_eq!(
            collect(&missing_test).err().unwrap().reason,
            "executed-test-count-mismatch"
        );
        assert!(!evidence.verifies(root, &ran(0, &missing_test), &selected));
        // The adapter's own reason for unusable evidence reaches the report.
        let mut too_large = ran(1, &receipt);
        too_large.test_evidence = Some(Err("test-evidence-too-large"));
        assert!(!evidence.verifies(root, &too_large, &selected));
        let unavailable = SetupEvidence::collect(
            &project,
            &project.config.setups[0],
            Some(&baseline),
            &too_large,
            &coverage,
        );
        assert_eq!(unavailable.err().unwrap().reason, "test-evidence-too-large");
        let mut twice = receipt.clone();
        let row = twice["files"][0].clone();
        twice["files"].as_array_mut().unwrap().push(row);
        assert_eq!(collect(&twice).err().unwrap().reason, "duplicate-test-file");
        let mut unexpected = receipt.clone();
        unexpected["fileCoverage"]["files"][0]["sources"][0]["path"] = json!(test_file);
        assert_eq!(
            collect(&unexpected).err().unwrap().reason,
            "unexpected-attribution-source"
        );
        let mut duplicate = receipt.clone();
        let sources = &mut duplicate["fileCoverage"]["files"][0]["sources"];
        let entry = sources[0].clone();
        sources.as_array_mut().unwrap().push(entry);
        assert_eq!(
            collect(&duplicate).err().unwrap().reason,
            "duplicate-attribution-source"
        );
        let mut static_receipt = receipt;
        static_receipt["fileCoverage"]["files"][0]["sources"][0]["static"] = json!(true);
        assert!(
            matches!(collect(&static_receipt).unwrap().select(root, 0, true), Selection::Full(reason) if reason == "module-load-coverage")
        );
    }
}
