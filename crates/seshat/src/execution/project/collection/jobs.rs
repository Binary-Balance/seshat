// Running one job, and the compiler findings helper with its typed receipt.
use super::SetupCheck;
use super::guards::read_report;
use super::receipts::{SUPPORTED_VERSIONS_JSON, validate_runner_receipt};
use crate::analysis::Analysis;
use crate::assessment::TestState;
use crate::coverage::{self, InferredAny, InferredAnyFindings};
use crate::execution::project::selection;
use crate::execution::{
    CommandEvidence, cancellation_signal, classify,
    files::RegularFile,
    job, job_failure, module_file_url, module_path, observe_node_loads,
    project::{
        CapturedProject, OwnedDirectory, Runner, Setup, is_node, regular_path, stable_path, within,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// What the compiler findings helper reported, and whether it could be cleaned up.
pub(super) struct CompilerFindings {
    pub(super) finding: HelperFindings,
    /// The helper ran as a job and counts as one.
    pub(super) attempted: bool,
    /// Its process or files may remain, so no later job may start.
    pub(super) lifecycle_error: Option<String>,
}

/// Whether the compiler findings helper could report a finding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingState {
    Known,
    // Setup rows without findings exist only in tests; they show as unknown.
    #[default]
    Unknown,
}

impl FindingState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Known => "known",
            Self::Unknown => "unknown",
        }
    }
}

/// The compiler's strictness settings from the helper's receipt, or the
/// unknown form when the helper did not run or its receipt was unusable.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompilerStrictness {
    pub state: FindingState,
    pub compiler_version: Option<String>,
    pub config: Option<String>,
    config_source: Option<String>,
    options: Option<BTreeMap<String, Option<bool>>>,
    pub disabled: Option<Vec<String>>,
    pub unsupported: Vec<String>,
    pub enabled_bypass_options: Option<Vec<String>>,
    pub error: Option<String>,
    /// The helper's job, once it ran.
    #[serde(skip)]
    job: Option<job::JobOutcome>,
}

impl CompilerStrictness {
    pub fn unknown(error: &str) -> Self {
        Self {
            error: Some(error.into()),
            ..Self::default()
        }
    }

    pub(super) fn json(&self) -> Value {
        let mut value = json!({"state":self.state.label(),
            "compilerVersion":self.compiler_version,"config":self.config,
            "configSource":self.config_source,"options":self.options,
            "disabled":self.disabled,"unsupported":self.unsupported,
            "enabledBypassOptions":self.enabled_bypass_options,"error":self.error});
        if let Some(job) = &self.job {
            value["job"] = job.json();
        }
        value
    }
}

/// The helper's inferred-any summary, without its per-source findings.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InferredAnySummary {
    pub state: FindingState,
    pub error: Option<String>,
    /// As the helper wrote it, so the report repeats it exactly.
    pub ms: Option<serde_json::Number>,
}

impl InferredAnySummary {
    pub(super) fn json(&self) -> Value {
        json!({"state":self.state.label(),"error":self.error,"ms":self.ms})
    }
}

/// One setup's findings from the compiler findings helper.
pub(super) struct HelperFindings {
    pub(super) strictness: CompilerStrictness,
    pub(super) inferred_any: InferredAnySummary,
    /// Per-source inferred-any findings, checked when attributed. Null
    /// unless the summary is known.
    pub(super) sources: Value,
    /// The helper ran and passed every check the setup's typecheck would.
    pub(super) typechecked: bool,
}

impl HelperFindings {
    pub(super) fn unknown(error: &str) -> Self {
        Self::without_inferred_any(CompilerStrictness::unknown(error), false)
    }

    fn without_inferred_any(strictness: CompilerStrictness, typechecked: bool) -> Self {
        Self {
            inferred_any: InferredAnySummary {
                error: strictness.error.clone(),
                ..InferredAnySummary::default()
            },
            strictness,
            sources: Value::Null,
            typechecked,
        }
    }

    /// Checks the receipt written by `compiler-strictness.cjs`. The helper
    /// loads the project's own TypeScript, which can write anything there.
    fn from_receipt(mut receipt: Value) -> Result<Self, String> {
        let fields = receipt
            .as_object_mut()
            .ok_or("compiler strictness receipt is not an object")?;
        let typecheck = fields.remove("typecheck");
        let inferred_any = fields.remove("inferredAny");
        let invalid =
            |error: serde_json::Error| format!("invalid compiler strictness receipt: {error}");
        let strictness: CompilerStrictness = serde_json::from_value(receipt).map_err(invalid)?;
        let typechecked =
            strictness.state == FindingState::Known && typecheck == Some(json!("passed"));
        // A summary that is not an object leaves inferred any unknown, as when it is absent.
        let Some(mut summary) = inferred_any.filter(Value::is_object) else {
            return Ok(Self::without_inferred_any(strictness, typechecked));
        };
        let sources = summary.as_object_mut().unwrap().remove("sources");
        let inferred_any: InferredAnySummary = serde_json::from_value(summary).map_err(invalid)?;
        Ok(Self {
            sources: match inferred_any.state {
                FindingState::Known => sources.unwrap_or(Value::Null),
                FindingState::Unknown => Value::Null,
            },
            strictness,
            inferred_any,
            typechecked,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum JobKind<'a> {
    Test,
    // The setup's own baseline before mutation, whose tests selection compares.
    Baseline,
    // A mutant's test job, stopped at its setup's mutant limit. The flag is
    // set when other workers must not start more jobs.
    Mutant(Duration, &'a AtomicBool),
    // The same on selected test files, whose tests must be confirmed.
    SelectedMutant(Duration, &'a AtomicBool),
    // The flag is set before mutation, when selection compares its tests.
    Coverage(&'a Path, bool),
    Typecheck,
}

impl JobKind<'_> {
    /// Whether selection compares the tests this job ran. Any other job
    /// would read and hold its list for nothing.
    fn compares_tests(self) -> bool {
        matches!(
            self,
            Self::Baseline | Self::Coverage(_, true) | Self::SelectedMutant(..)
        )
    }

    /// Whether other workers have been told to start no more jobs.
    fn stopped(self) -> bool {
        matches!(self, Self::Mutant(_, stopped) | Self::SelectedMutant(_, stopped)
            if stopped.load(Ordering::Relaxed))
    }
}

/// A job's command, ready to run, and what must outlive the run.
struct AttemptCommand {
    command: Command,
    receipt: PathBuf,
    temporary: OwnedDirectory,
    observer: Option<[PathBuf; 2]>,
}

fn wait_for_browser_processes(evidence: &Path, receipt: &Path) -> Result<usize, String> {
    let path = receipt.with_file_name(format!(
        "{}.browser-processes",
        receipt.file_name().unwrap().to_str().unwrap()
    ));
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }
    let pids: Vec<u32> = serde_json::from_value(read_report(evidence, &path)?)
        .map_err(|error| format!("invalid browser process evidence: {error}"))?;
    crate::execution::platform::wait_for_detached_processes(&pids)?;
    Ok(pids.len())
}

fn direct_typescript(args: &[String]) -> Option<(&str, &[String])> {
    if !is_node(args.first()?) {
        return None;
    }
    let script = args.get(1)?;
    let path = Path::new(script);
    let filename = path.file_name()?.to_str()?;
    let directory = path.parent()?.file_name()?.to_str()?;
    let package = path.parent()?.parent()?.file_name()?.to_str()?;
    ((filename == "tsc" && directory == "bin" || filename == "tsc.js" && directory == "lib")
        && package == "typescript")
        .then_some((script, &args[2..]))
}

pub(super) fn attribute_inferred_any(
    analysis: &Analysis,
    source: &str,
    path: &str,
    setups: &[SetupCheck],
    findings: &[Value],
    measured: &mut coverage::CoverageResult,
) {
    let mut rows = vec![Vec::new(); analysis.scopes.len() + 1];
    for (setup, findings) in setups.iter().zip(findings) {
        let finding = findings
            .as_array()
            .and_then(|sources| sources.iter().find(|source| source["path"] == path));
        let mut state = finding
            .and_then(|source| source["state"].as_str())
            .unwrap_or("unknown");
        let mut locations = vec![Vec::new(); rows.len()];
        if state == "known" {
            let valid = finding
                .and_then(|source| source["locations"].as_array())
                .is_some_and(|found| {
                    found.iter().all(|location| {
                        let Some(start) = location["start"]
                            .as_u64()
                            .and_then(|value| u32::try_from(value).ok())
                        else {
                            return false;
                        };
                        let Some(end) = location["end"]
                            .as_u64()
                            .and_then(|value| usize::try_from(value).ok())
                        else {
                            return false;
                        };
                        if start as usize >= end
                            || end > source.len()
                            || !source.is_char_boundary(start as usize)
                            || !source.is_char_boundary(end)
                        {
                            return false;
                        }
                        let owner = analysis.owner(start).unwrap_or(analysis.scopes.len());
                        locations[owner].push(location.clone());
                        true
                    })
                });
            if !valid {
                state = "unknown";
            }
        }
        for (rows, locations) in rows.iter_mut().zip(locations) {
            rows.push(InferredAny {
                setup: setup.name.clone(),
                findings: if state == "known" {
                    InferredAnyFindings::Known(locations)
                } else {
                    InferredAnyFindings::Unavailable(state.into())
                },
            });
        }
    }
    measured.type_safety.inferred_any = rows.pop();
    for (function, findings) in measured.functions.iter_mut().zip(rows) {
        function.inferred_any = Some(findings);
    }
}

/// The attempt's state, from the job and, except for a typecheck, the runner's
/// receipt. Returns the receipt it read, or why it could not be used.
fn attempt_state(
    setup: &Setup,
    kind: JobKind<'_>,
    job: &job::JobOutcome,
    evidence: &Path,
    receipt: &Path,
    id: &str,
) -> (TestState, Option<Value>, Option<String>) {
    let mut runner_receipt = None;
    let mut evidence_error = None;
    let state = if matches!(kind, JobKind::Typecheck) {
        // A compiler's exit code is validation evidence, never a mutant kill.
        job_failure(job).unwrap_or(if job.exit == Some(0) {
            TestState::Passed
        } else {
            TestState::ExecutionError
        })
    } else {
        match read_report(evidence, receipt).and_then(|report| {
            validate_runner_receipt(&report, &setup.runner, id)?;
            Ok(report)
        }) {
            Ok(report) => {
                let state = classify(&setup.runner, job, &report);
                runner_receipt = Some(report);
                state
            }
            Err(error) => {
                evidence_error = Some(error);
                job_failure(job).unwrap_or(TestState::ExecutionError)
            }
        }
    };
    (state, runner_receipt, evidence_error)
}

impl CapturedProject {
    pub(super) fn prepare_evidence(&self) -> Result<OwnedDirectory, String> {
        let evidence = OwnedDirectory::create(self.directory.0.parent().unwrap())?;
        for (name, content) in [
            (
                "node-reporter.mjs",
                include_str!("../../../../adapters/node-reporter.mjs"),
            ),
            (
                "node-file-coverage.mjs",
                include_str!("../../../../adapters/node-file-coverage.mjs"),
            ),
            (
                "coverage-observer.cjs",
                include_str!("../../../../adapters/coverage-observer.cjs"),
            ),
            (
                "vitest-reporter.mjs",
                include_str!("../../../../adapters/vitest-reporter.mjs"),
            ),
            (
                "vitest-runner.mjs",
                include_str!("../../../../adapters/vitest-runner.mjs"),
            ),
            (
                "vitest-browser-plugin.mjs",
                include_str!("../../../../adapters/vitest-browser-plugin.mjs"),
            ),
            (
                "vitest-browser-setup.mjs",
                include_str!("../../../../adapters/vitest-browser-setup.mjs"),
            ),
            (
                "jest-reporter.cjs",
                include_str!("../../../../adapters/jest-reporter.cjs"),
            ),
            (
                "jest-config.cjs",
                include_str!("../../../../adapters/jest-config.cjs"),
            ),
            (
                "jest-expo-environment.cjs",
                include_str!("../../../../adapters/jest-expo-environment.cjs"),
            ),
            (
                "compiler-strictness.cjs",
                include_str!("../../../../adapters/compiler-strictness.cjs"),
            ),
            ("supported-versions.json", SUPPORTED_VERSIONS_JSON),
        ] {
            fs::write(evidence.0.join(name), content).map_err(|e| e.to_string())?;
        }
        let paths: Vec<_> = self
            .sources
            .iter()
            .map(|(path, _)| stable_path(&self.directory.0.join(path)))
            .collect();
        fs::write(
            evidence.0.join("sources.json"),
            serde_json::to_vec(&paths).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        Ok(evidence)
    }

    pub(super) fn unchanged(&self) -> Result<(), String> {
        for (index, (relative, original)) in self.sources.iter().enumerate() {
            let expected = self.expected_source(index, original);
            let path = self.directory.0.join(relative);
            regular_path(&self.directory.0, &path, false)?;
            if RegularFile::open(&path, false)?.read(u64::MAX)? != expected.as_bytes() {
                return Err(format!(
                    "captured source changed during execution: {}",
                    relative.display()
                ));
            }
        }
        Ok(())
    }

    fn expected_source<'a>(&'a self, index: usize, original: &'a str) -> &'a str {
        if let Some((active, source)) = &self.active_edit
            && *active == index
        {
            return source;
        }
        self.prepared_sources
            .as_ref()
            .and_then(|sources| sources.get(index))
            .map_or(original, String::as_str)
    }

    pub(super) fn run_job(
        &self,
        setup: &Setup,
        args: &[String],
        evidence: &Path,
        id: &str,
        kind: JobKind<'_>,
    ) -> Result<CommandEvidence, String> {
        let first = self.run_attempt(setup, args, evidence, id, kind)?;
        // A browser page that never ran a test file tested nothing, and Vitest
        // causes this itself now and then (vitest-dev/vitest#10166), so try once
        // more. Only after a clean stop, as before any further job. Remove the
        // retry once Vitest fixes the bug (#299).
        let stopped = kind.stopped();
        if !first.browser_never_connected
            || !first.can_continue_mutation()
            || stopped
            || cancellation_signal() != 0
        {
            return Ok(first);
        }
        let mut retried = self.run_attempt(setup, args, evidence, &format!("{id}-retry"), kind)?;
        retried.browser_retry = Some(Box::new(first));
        Ok(retried)
    }

    fn run_attempt(
        &self,
        setup: &Setup,
        args: &[String],
        evidence: &Path,
        id: &str,
        kind: JobKind<'_>,
    ) -> Result<CommandEvidence, String> {
        if cancellation_signal() != 0 {
            return Ok(CommandEvidence {
                state: TestState::Cancelled,
                job: None,
                browser_never_connected: false,
                browser_retry: None,
                source_error: None,
                evidence_error: None,
                receipt: None,
                test_evidence: None,
                details: json!({"cancelled":true}),
            });
        }
        let AttemptCommand {
            mut command,
            receipt,
            temporary,
            observer,
        } = self.attempt_command(setup, args, evidence, id, kind)?;
        let timeout = match kind {
            JobKind::Mutant(limit, _) | JobKind::SelectedMutant(limit, _) => limit,
            _ => Duration::from_millis(setup.timeout_ms),
        };
        let mut job = job::run(&mut command, timeout)?;
        let mut result = json!({});
        match wait_for_browser_processes(evidence, &receipt) {
            Ok(count) if count > 0 => result["detachedProcesses"] = json!(count),
            Err(error) => {
                job.cleanup_error.get_or_insert(error);
            }
            _ => {}
        }
        if let Err(error) = temporary.close() {
            job.cleanup_error.get_or_insert(error);
        }
        // The Vitest reporter removes this once the page queues a test file.
        let browser_never_connected =
            fs::symlink_metadata(evidence.join(format!("{id}.json.browser-waiting"))).is_ok();
        let (mut state, runner_receipt, evidence_error) =
            attempt_state(setup, kind, &job, evidence, &receipt, id);
        // Read before the job's files are cleared.
        let test_evidence = kind.compares_tests().then(|| {
            let report = runner_receipt.as_ref().unwrap_or(&Value::Null);
            selection::read_evidence(evidence, &receipt, report, id)
        });
        let source_error = self.unchanged().err();
        if source_error.is_some() {
            state = TestState::ExecutionError;
        }
        let mut outcome = CommandEvidence {
            state,
            job: Some(job),
            browser_never_connected,
            browser_retry: None,
            source_error,
            evidence_error,
            receipt: runner_receipt,
            test_evidence,
            details: result,
        };
        outcome.clear_job_artifacts(&receipt, observer.as_ref());
        // Keep successful runs compact and avoid printing ordinary test logs by default.
        if outcome.state == TestState::Passed
            && let Some(job) = &mut outcome.job
        {
            job.diagnostic = None;
        }
        Ok(outcome)
    }

    // Checks the copy, then builds the job's command with its receipt path,
    // temporary directory and, for Node jobs, its load observer.
    fn attempt_command(
        &self,
        setup: &Setup,
        args: &[String],
        evidence: &Path,
        id: &str,
        kind: JobKind<'_>,
    ) -> Result<AttemptCommand, String> {
        self.unchanged()?;
        let cwd = fs::canonicalize(self.directory.0.join(&setup.cwd)).map_err(|e| e.to_string())?;
        if !within(&self.directory.0, &cwd) || !cwd.is_dir() {
            return Err("setup cwd escaped captured project".into());
        }
        let reporter = evidence.join(match setup.runner {
            Runner::Jest => "jest-reporter.cjs",
            Runner::Vitest => "vitest-reporter.mjs",
            Runner::Node => "node-reporter.mjs",
        });
        // Jest and Vitest resolve runner/reporters as filesystem references from their configured
        // root. Node's test loader instead parses the reporter as an ESM specifier, so its
        // Windows drive path must be a file URL.
        let reporter = match setup.runner {
            Runner::Node => module_file_url(&reporter)?,
            Runner::Jest | Runner::Vitest => module_path(&reporter)?,
        };
        let environment = module_path(&evidence.join("jest-expo-environment.cjs"))?;
        let vitest_runner = module_path(&evidence.join("vitest-runner.mjs"))?;
        // The config loads the plugin with import(), which needs a file URL on Windows.
        let vitest_browser = module_file_url(&evidence.join("vitest-browser-plugin.mjs"))?;
        let receipt = evidence.join(format!("{id}.json"));
        let arguments: Vec<_> = args[1..]
            .iter()
            .map(|arg| {
                arg.replace("{seshatReporter}", &reporter)
                    .replace("{seshatEnvironment}", &environment)
            })
            .collect();
        // Killed runners cannot remove browser profiles and other temporary files.
        let temporary = OwnedDirectory::create(&self.directory.0)?;
        let temporary_path = module_path(&temporary.0)?;
        let mut command = Command::new(&args[0]);
        command
            .args(&arguments)
            .current_dir(&cwd)
            .env("PWD", &cwd)
            .env("TMPDIR", &temporary_path)
            .env("TEMP", &temporary_path)
            .env("TMP", &temporary_path)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .env_remove("SESHAT_MUTANT_ID")
            .env_remove("SESHAT_LOAD_CONTEXT")
            .env_remove("SESHAT_NODE_TEST_PARENT")
            .env_remove("SESHAT_NODE_ISTANBUL")
            .env_remove("SESHAT_COVERAGE_REPORT")
            .env_remove("SESHAT_JEST_ENVIRONMENT")
            .env_remove("SESHAT_JEST_CONFIG_MS")
            .env("SESHAT_EXECUTION_ID", id)
            .env("SESHAT_RECEIPT", &receipt)
            .env(
                "SESHAT_TEST_SELECTION",
                if self.config.test_selection { "1" } else { "0" },
            )
            .env("SESHAT_NODE_REPORTER", &reporter)
            .env("SESHAT_VITEST_RUNNER", &vitest_runner)
            .env("SESHAT_VITEST_BROWSER", &vitest_browser)
            .env("SESHAT_SOURCES", evidence.join("sources.json"))
            .env(
                "SESHAT_TEST_EVIDENCE_LIMIT",
                selection::EVIDENCE_LIMIT.to_string(),
            );
        if matches!(setup.runner, Runner::Jest)
            && !matches!(kind, JobKind::Typecheck)
            && args.iter().any(|arg| arg.contains("{seshatEnvironment}"))
        {
            command.env(
                "NODE_OPTIONS",
                format!(
                    "--require={}",
                    serde_json::to_string(&module_path(&evidence.join("jest-config.cjs"))?)
                        .unwrap()
                ),
            );
        }
        if let Some(id) = self.active_mutant {
            command.env("SESHAT_MUTANT_ID", id.to_string());
        }
        if let JobKind::Coverage(path, _) = kind {
            command.env("SESHAT_COVERAGE_REPORT", path);
        }
        let observer =
            if matches!(setup.runner, Runner::Node) && !matches!(kind, JobKind::Typecheck) {
                // Keep the observer present in baseline, coverage and mutant processes.
                let indices: Vec<_> = if self.prepared_sources.is_some() {
                    (0..self.sources.len()).collect()
                } else {
                    vec![self.active_edit.as_ref().map_or(0, |(index, _)| *index)]
                };
                let paths: Vec<_> = indices
                    .iter()
                    .map(|index| self.directory.0.join(&self.sources[*index].0))
                    .collect();
                let sources: Vec<_> = paths
                    .iter()
                    .zip(indices)
                    .map(|(path, index)| {
                        (
                            path.as_path(),
                            self.expected_source(index, &self.sources[index].1),
                        )
                    })
                    .collect();
                Some(observe_node_loads(&mut command, &sources, &receipt, id)?)
            } else {
                None
            };
        if matches!(setup.runner, Runner::Node)
            && self.config.test_selection
            && matches!(kind, JobKind::Coverage(..))
        {
            // Keep the load observer and attribution preload together in real test children.
            let existing = command
                .get_envs()
                .find_map(|(key, value)| {
                    (key == "NODE_OPTIONS")
                        .then(|| value.map(|value| value.to_string_lossy().into_owned()))
                        .flatten()
                })
                .unwrap_or_default();
            command.env(
                "NODE_OPTIONS",
                format!(
                    "{existing} --import={}",
                    module_file_url(&evidence.join("node-file-coverage.mjs"))?
                ),
            );
        }
        Ok(AttemptCommand {
            command,
            receipt,
            temporary,
            observer,
        })
    }

    pub(super) fn compiler_strictness(
        &self,
        setup: &Setup,
        evidence: &Path,
        index: usize,
    ) -> CompilerFindings {
        let unknown = HelperFindings::unknown;
        let Some((compiler, args)) = setup.typecheck.as_deref().and_then(direct_typescript) else {
            return CompilerFindings {
                finding: unknown(
                    "compiler reporting requires a direct node invocation of typescript/bin/tsc or typescript/lib/tsc.js",
                ),
                attempted: false,
                lifecycle_error: None,
            };
        };
        let context = evidence.join(format!("strictness-{index}-context.json"));
        let receipt = evidence.join(format!("strictness-{index}.json"));
        let mut attempted = false;
        let mut lifecycle_error = None;
        let mut job = None;
        let run = || -> Result<HelperFindings, String> {
            self.unchanged()?;
            let cwd = fs::canonicalize(self.directory.0.join(&setup.cwd))
                .map_err(|error| error.to_string())?;
            if !within(&self.directory.0, &cwd) || !cwd.is_dir() {
                return Err("setup cwd escaped captured project".into());
            }
            fs::write(
                &context,
                serde_json::to_vec(&json!({"compiler":compiler,"args":args,
                "root":module_path(&self.directory.0)?,
                "sources":self.sources.iter().map(|(path, _)| stable_path(path)).collect::<Vec<_>>()}))
                .unwrap(),
            )
            .map_err(|error| error.to_string())?;
            let temporary = OwnedDirectory::create(&self.directory.0)?;
            let temporary_path = module_path(&temporary.0)?;
            let mut command = Command::new(&setup.typecheck.as_ref().unwrap()[0]);
            command
                .args([
                    module_path(&evidence.join("compiler-strictness.cjs"))?,
                    module_path(&context)?,
                    module_path(&receipt)?,
                ])
                .current_dir(&cwd)
                .env("PWD", &cwd)
                .env("TMPDIR", &temporary_path)
                .env("TEMP", &temporary_path)
                .env("TMP", &temporary_path)
                .env_remove("NODE_OPTIONS")
                .env_remove("NODE_PATH");
            attempted = true;
            let job = job.insert(job::run(
                &mut command,
                Duration::from_millis(setup.timeout_ms),
            )?);
            // As for any job, a temporary directory that cannot be removed is a cleanup failure.
            if let Err(error) = temporary.close() {
                job.cleanup_error.get_or_insert(error);
            }
            // An unconfirmed exit or a pipe still held open means part of the helper may remain.
            lifecycle_error = job
                .cleanup_error
                .as_ref()
                .or(job.pipe_error.as_ref())
                .map(|error| format!("compiler findings helper cleanup failed: {error}"));
            // From here every outcome keeps the job record.
            let result = if let Err(error) = self.unchanged() {
                unknown(&error)
            } else if job.exit == Some(0) && !job.timed_out && job.is_clean() {
                read_report(evidence, &receipt)
                    .and_then(HelperFindings::from_receipt)
                    .unwrap_or_else(|error| unknown(&error))
            } else {
                unknown("compiler strictness helper did not complete successfully")
            };
            Ok(result)
        };
        let mut run = run;
        let mut result = run().unwrap_or_else(|error| unknown(&error));
        for path in [&context, &receipt] {
            if path.exists()
                && let Err(error) = fs::remove_file(path)
            {
                // Recorded on the job, as an artifact that any other job cannot remove.
                let error = format!("remove strictness evidence: {error}");
                if let Some(job) = &mut job {
                    job.cleanup_error.get_or_insert(error.clone());
                }
                lifecycle_error
                    .get_or_insert(format!("compiler findings helper cleanup failed: {error}"));
            }
        }
        if let Some(error) = &lifecycle_error {
            // Findings from a helper that could not be cleaned up are not used.
            result = unknown(error);
        }
        result.strictness.job = job;
        CompilerFindings {
            finding: result,
            attempted,
            lifecycle_error,
        }
    }
}

#[cfg(test)]
mod tests;
