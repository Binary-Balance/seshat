// A proof session copies a fixture template, then runs a manifest's
// commands against each mutant of its one source file.
use crate::{
    analysis::Analysis,
    assessment::{self, TestState},
    execution::{
        CommandEvidence, Runner, cancellation_signal, check_cancellation, classify,
        files::RegularFile, job, module_path, observe_node_loads, read_json_report,
        validate_command,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;

fn epoch_nanos(now: SystemTime) -> Result<u128, String> {
    now.duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .map_err(|error| format!("system clock precedes Unix epoch: {error}"))
}

fn proof_command(config: &Value, key: &str) -> Result<Vec<String>, String> {
    let args: Vec<String> = serde_json::from_value(config[key].clone())
        .map_err(|_| format!("{key} must be an array of strings"))?;
    validate_command(&args, key)?;
    Ok(args)
}

/// The runner whose receipts a manifest's test command leaves. `Jest` and
/// `Vitest` are those runners' own JSON reports, which give only totals.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProofRunner {
    Node,
    Observed,
    Jest,
    Vitest,
}

impl ProofRunner {
    fn label(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Observed => "observed",
            Self::Jest => "jest",
            Self::Vitest => "vitest",
        }
    }
}

/// Restates a Jest or Vitest JSON report's totals as a Node receipt, so
/// `classify` judges them by the same rules. Such reports carry no
/// completeness or timeout evidence, and any hook-error count is rejected.
fn totals_receipt(report: &Value) -> Value {
    let failed = report["numFailedTests"].as_u64();
    let suites = report["numFailedTestSuites"].as_u64();
    let mut receipt = json!({
        "complete": true,
        "passed": report["numPassedTests"],
        "failed": report["numFailedTests"],
        "errors": suites.map(|n| if failed == Some(0) { n } else { 0 }),
    });
    if let Some(errors) = report.get("testHookErrors") {
        receipt["testHookErrors"] = errors.clone();
    }
    receipt
}

/// A manifest command.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Typecheck,
    Build,
    Test,
}

/// How a session puts each mutant into its source.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Replace,
    Switch,
}

impl Strategy {
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "replace" => Ok(Self::Replace),
            "switch" => Ok(Self::Switch),
            _ => Err("unknown execution strategy".into()),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Switch => "switch",
        }
    }
}

/// A session manifest. It comes from outside the crate, so it is
/// validated once, in a fixed order, before the session starts.
struct Manifest {
    runner: ProofRunner,
    test: Vec<String>,
    build: Option<Vec<String>>,
    typecheck: Option<Vec<String>>,
    timeout: Duration,
    limit: Option<usize>,
    scenario: String,
    template: PathBuf,
    scratch: PathBuf,
    source: &'static str,
}

impl Manifest {
    fn parse(config: &Value) -> Result<Self, String> {
        let runner = match config["runner"].as_str() {
            Some("node") => ProofRunner::Node,
            Some("observed") => ProofRunner::Observed,
            Some("jest") => ProofRunner::Jest,
            Some("vitest") => ProofRunner::Vitest,
            _ => return Err("runner must be node, observed, jest or vitest".into()),
        };
        let test = proof_command(config, "test")?;
        let optional = |key| {
            config
                .get(key)
                .map(|_| proof_command(config, key))
                .transpose()
        };
        let build = optional("build")?;
        let typecheck = optional("typecheck")?;
        let timeout = match config.get("timeoutMs") {
            None => 10000,
            Some(value) => value
                .as_u64()
                .filter(|&ms| ms > 0)
                .ok_or("timeoutMs must be a positive integer")?,
        };
        let limit = match config.get("limit") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or("limit must be a non-negative integer that fits this platform")?,
            ),
        };
        let scenario = match config.get("scenario") {
            None => "normal",
            Some(value) => value
                .as_str()
                .filter(|scenario| !scenario.contains('\0'))
                .ok_or("scenario must be a string without NUL characters")?,
        };
        for key in ["template", "scratch"] {
            if config[key]
                .as_str()
                .is_none_or(|path| path.is_empty() || path.contains('\0'))
            {
                return Err(format!(
                    "{key} must be a non-empty path without NUL characters"
                ));
            }
        }
        let template = fs::canonicalize(config["template"].as_str().ok_or("missing template")?)
            .map_err(|e| e.to_string())?;
        let scratch = fs::canonicalize(config["scratch"].as_str().ok_or("missing scratch")?)
            .map_err(|e| e.to_string())?;
        let source = match config.get("source") {
            None => "subject.tsx",
            Some(value) => match value.as_str() {
                Some("subject.ts") => "subject.ts",
                Some("subject.tsx") => "subject.tsx",
                _ => return Err("proof source must be subject.ts or subject.tsx".into()),
            },
        };
        Ok(Self {
            runner,
            test,
            build,
            typecheck,
            timeout: Duration::from_millis(timeout),
            limit,
            scenario: scenario.to_owned(),
            template,
            scratch,
            source,
        })
    }

    fn command(&self, step: Step) -> &[String] {
        // Sessions run a typecheck or build only when the manifest has one.
        match step {
            Step::Typecheck => self.typecheck.as_deref().unwrap_or_default(),
            Step::Build => self.build.as_deref().unwrap_or_default(),
            Step::Test => &self.test,
        }
    }
}

pub struct Session {
    root: PathBuf,
    config: Manifest,
    source: String,
    source_path: PathBuf,
}

impl Session {
    pub fn capture(config: Value) -> Result<Self, String> {
        check_cancellation()?;
        let config = Manifest::parse(&config)?;
        let stamp = epoch_nanos(SystemTime::now())?;
        let root = config
            .scratch
            .join(format!("session-{}-{stamp}", std::process::id()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&root).map_err(|e| e.to_string())?;
        let mut session = Self {
            source_path: root.join(config.source),
            root,
            config,
            source: String::new(),
        };
        for entry in fs::read_dir(&session.config.template).map_err(|e| e.to_string())? {
            check_cancellation()?;
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                return Err("proof template must contain only regular files".into());
            }
            RegularFile::open(&entry.path(), false)?
                .copy_to(&session.root.join(entry.file_name()))?;
        }
        session.source =
            String::from_utf8(RegularFile::open(&session.source_path, false)?.read(u64::MAX)?)
                .map_err(|e| e.to_string())?;
        Ok(session)
    }

    fn command(&self, step: Step, id: Option<usize>) -> Result<CommandEvidence, String> {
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
                details: json!({"cancelled":true,"exit":null,"ms":0}),
            });
        }
        // Commands append paths such as @ROOT@/check.cjs; Node rejects that
        // mixed separator form after a Windows verbatim prefix.
        let root = module_path(&self.root)?;
        let args: Vec<_> = self
            .config
            .command(step)
            .iter()
            .map(|arg| arg.replace("@ROOT@", &root))
            .collect();
        let (program, args) = args.split_first().ok_or("empty command")?;
        let receipt = self.root.join("receipt.json");
        if receipt.exists() {
            fs::remove_file(&receipt).map_err(|e| e.to_string())?;
        }
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(&self.root)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .env(
                "SESHAT_MUTANT_ID",
                id.map(|n| n.to_string()).unwrap_or_else(|| "-1".into()),
            )
            .env("SESHAT_RECEIPT", &receipt)
            .env("SESHAT_PROOF_SCENARIO", &self.config.scenario);
        let observer = if step == Step::Test && self.config.runner == ProofRunner::Node {
            let source =
                String::from_utf8(RegularFile::open(&self.source_path, false)?.read(u64::MAX)?)
                    .map_err(|e| e.to_string())?;
            let id = format!("{}-{}", std::process::id(), epoch_nanos(SystemTime::now())?);
            let sources = [(self.source_path.as_path(), source.as_str())];
            Some(observe_node_loads(&mut command, &sources, &receipt, &id)?)
        } else {
            None
        };
        let job = job::run(&mut command, self.config.timeout)?;
        let mut report = Value::Null;
        let mut evidence_error = None;
        if !job.cancelled && (step == Step::Test || receipt.exists()) {
            match read_json_report(&receipt) {
                Ok(read) => report = read,
                Err(error) => evidence_error = Some(error),
            }
        }
        let state = if job.cancelled {
            TestState::Cancelled
        } else if step != Step::Test {
            if job.exit == Some(0) && !job.timed_out && job.is_clean() && evidence_error.is_none() {
                TestState::Passed
            } else {
                TestState::ExecutionError
            }
        } else {
            match self.config.runner {
                ProofRunner::Node => classify(&Runner::Node, &job, &report),
                // An observed receipt names its runner.
                ProofRunner::Observed if report["runner"] == "jest" => {
                    classify(&Runner::Jest, &job, &report)
                }
                ProofRunner::Observed => classify(&Runner::Vitest, &job, &report),
                ProofRunner::Jest | ProofRunner::Vitest => {
                    classify(&Runner::Node, &job, &totals_receipt(&report))
                }
            }
        };
        let mut outcome = CommandEvidence {
            state,
            job: Some(job),
            browser_never_connected: false,
            browser_retry: None,
            source_error: None,
            evidence_error,
            receipt: Some(report),
            test_evidence: None,
            details: json!({}),
        };
        outcome.clear_job_artifacts(&receipt, observer.as_ref());
        Ok(outcome)
    }

    /// The build's evidence, or `None` when there is no build to run:
    /// direct-loading runners have no separate build process.
    fn build(&self, id: Option<usize>) -> Result<Option<CommandEvidence>, String> {
        if cancellation_signal() == 0 && self.config.build.is_none() {
            return Ok(None);
        }
        self.command(Step::Build, id).map(Some)
    }

    pub fn execute(self, strategy: Strategy) -> Result<Value, String> {
        let analysis = Analysis::inspect(self.source_path.to_str().unwrap(), &self.source)?;
        let started = Instant::now();
        let typecheck = if self.config.typecheck.is_some() {
            let check = self.command(Step::Typecheck, None)?;
            if check.state != TestState::Passed {
                return Ok(
                    json!({"complete":false,"phase":"original-typecheck","evidence":check.into_json()}),
                );
            }
            Some(check.into_json())
        } else {
            None
        };
        let mut builds = 0;
        if let Some(build) = self.build(None)? {
            if build.state != TestState::Passed {
                return Ok(
                    json!({"complete":false,"phase":"original-build","evidence":build.into_json()}),
                );
            }
            builds += 1;
        }
        let baseline = self.command(Step::Test, None)?;
        if baseline.state != TestState::Passed {
            return Ok(
                json!({"complete":false,"phase":"original-baseline","evidence":baseline.into_json()}),
            );
        }
        let mut prepared_baseline = None;
        if strategy == Strategy::Switch {
            RegularFile::open(&self.source_path, true)?
                .write(analysis.switched(&self.source)?.as_bytes())?;
            if let Some(prepared) = self.build(None)? {
                builds += 1;
                if prepared.state != TestState::Passed {
                    return Ok(
                        json!({"complete":false,"phase":"prepared-build","evidence":prepared.into_json()}),
                    );
                }
            }
            let baseline = self.command(Step::Test, None)?;
            if baseline.state != TestState::Passed {
                return Ok(
                    json!({"complete":false,"phase":"prepared-baseline","evidence":baseline.into_json()}),
                );
            }
            prepared_baseline = Some(baseline.into_json());
        }
        let mut executions = Vec::new();
        let mut evidence = Vec::new();
        let execution_start = Instant::now();
        let count = self
            .config
            .limit
            .unwrap_or(analysis.count())
            .min(analysis.count());
        for id in 0..count {
            if cancellation_signal() != 0 {
                break;
            }
            if strategy == Strategy::Replace {
                RegularFile::open(&self.source_path, true)?
                    .write(analysis.replace(&self.source, id)?.as_bytes())?;
                if let Some(build) = self.build(Some(id))? {
                    builds += 1;
                    if build.state != TestState::Passed {
                        executions.push(vec![build.state]);
                        let cleanup_failed = build.cleanup_failed();
                        evidence.push(build.into_json());
                        if cleanup_failed {
                            break;
                        }
                        continue;
                    }
                }
            }
            let test = self.command(Step::Test, Some(id))?;
            executions.push(vec![test.state]);
            let cleanup_failed = test.cleanup_failed();
            evidence.push(test.into_json());
            if cleanup_failed {
                break;
            }
        }
        let assessed = assessment::mutation(&[baseline.state], count, &executions, &[]);
        let outcomes: Vec<_> = assessed.outcomes.iter().enumerate()
            .map(|(id, verdict)| json!({"id":id,"verdict":verdict.label(),"evidence":evidence.get(id)}))
            .collect();
        let mut result = json!({"complete":assessed.complete,"killed":assessed.killed,
            "survived":assessed.survived,"score":assessed.score,"outcomes":outcomes});
        result["executionMs"] = json!(execution_start.elapsed().as_secs_f64() * 1000.0);
        result["totalMs"] = json!(started.elapsed().as_secs_f64() * 1000.0);
        result["builds"] = json!(builds);
        result["baseline"] = baseline.into_json();
        result["preparedBaseline"] = json!(prepared_baseline);
        result["typecheck"] = json!(typecheck);
        result["strategy"] = json!(strategy.label());
        result["runner"] = json!(self.config.runner.label());
        Ok(result)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.root) {
            let _ = writeln!(
                std::io::stderr().lock(),
                "proof cleanup failed for {}: {e}",
                self.root.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn runner_totals_are_judged_as_node_receipts() {
        let totals = |passed, failed, suites| json!({"numPassedTests":passed,"numFailedTests":failed,"numFailedTestSuites":suites});
        let judge = |exit, report: &Value| {
            classify(
                &Runner::Node,
                &job::JobOutcome::example(Some(exit), false),
                &totals_receipt(report),
            )
        };
        assert_eq!(judge(0, &totals(1, 0, 0)), TestState::Passed);
        assert_eq!(judge(1, &totals(0, 1, 1)), TestState::Failed);
        // A failed suite without a failed test did not load or set up.
        assert_eq!(judge(1, &totals(1, 0, 1)), TestState::ExecutionError);
        assert_eq!(
            judge(0, &json!({"numPassedTests":1,"numFailedTests":0})),
            TestState::ExecutionError
        );
        let mut hooks = totals(0, 1, 1);
        hooks["testHookErrors"] = json!(0);
        assert_eq!(judge(1, &hooks), TestState::ExecutionError);
    }
}
