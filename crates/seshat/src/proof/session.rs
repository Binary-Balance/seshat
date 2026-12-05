// A proof session copies a fixture template, then runs a manifest's
// commands against each mutant of its one source file.
use crate::{
    analysis::Analysis,
    assessment::{self, TestState},
    execution::{
        CommandEvidence, cancellation_signal, check_cancellation, classify, files::RegularFile,
        job, module_path, observe_node_loads, read_json_report, validate_command,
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

pub struct Session {
    root: PathBuf,
    config: Value,
    source: String,
    source_path: PathBuf,
}

impl Session {
    pub fn capture(config: Value) -> Result<Self, String> {
        check_cancellation()?;
        if !matches!(
            config["runner"].as_str(),
            Some("node" | "observed" | "jest" | "vitest")
        ) {
            return Err("runner must be node, observed, jest or vitest".into());
        }
        for key in ["test", "build", "typecheck"] {
            if key == "test" || config.get(key).is_some() {
                proof_command(&config, key)?;
            }
        }
        if let Some(timeout) = config.get("timeoutMs")
            && timeout.as_u64().is_none_or(|value| value == 0)
        {
            return Err("timeoutMs must be a positive integer".into());
        }
        if let Some(limit) = config.get("limit")
            && limit
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .is_none()
        {
            return Err("limit must be a non-negative integer that fits this platform".into());
        }
        if config.get("scenario").is_some_and(|value| {
            value
                .as_str()
                .is_none_or(|scenario| scenario.contains('\0'))
        }) {
            return Err("scenario must be a string without NUL characters".into());
        }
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
        let parent = fs::canonicalize(config["scratch"].as_str().ok_or("missing scratch")?)
            .map_err(|e| e.to_string())?;
        let source_file = match config.get("source") {
            None => "subject.tsx",
            Some(value) => match value.as_str() {
                Some("subject.ts") => "subject.ts",
                Some("subject.tsx") => "subject.tsx",
                _ => return Err("proof source must be subject.ts or subject.tsx".into()),
            },
        };
        let stamp = epoch_nanos(SystemTime::now())?;
        let root = parent.join(format!("session-{}-{stamp}", std::process::id()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&root).map_err(|e| e.to_string())?;
        let mut session = Self {
            source_path: root.join(source_file),
            root,
            config: config.clone(),
            source: String::new(),
        };
        for entry in fs::read_dir(template).map_err(|e| e.to_string())? {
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

    fn command(&self, key: &str, id: Option<usize>) -> Result<CommandEvidence, String> {
        if cancellation_signal() != 0 {
            return Ok(CommandEvidence {
                state: TestState::Cancelled,
                job: None,
                browser_never_connected: false,
                browser_retry: None,
                source_error: None,
                evidence_error: None,
                receipt: None,
                details: json!({"cancelled":true,"exit":null,"ms":0}),
            });
        }
        // Commands append paths such as @ROOT@/check.cjs; Node rejects that
        // mixed separator form after a Windows verbatim prefix.
        let root = module_path(&self.root)?;
        let args: Vec<_> = proof_command(&self.config, key)?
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
            .env(
                "SESHAT_PROOF_SCENARIO",
                self.config["scenario"].as_str().unwrap_or("normal"),
            );
        let observer = if key == "test" && self.config["runner"] == "node" {
            let source =
                String::from_utf8(RegularFile::open(&self.source_path, false)?.read(u64::MAX)?)
                    .map_err(|e| e.to_string())?;
            let id = format!("{}-{}", std::process::id(), epoch_nanos(SystemTime::now())?);
            let sources = [(self.source_path.as_path(), source.as_str())];
            Some(observe_node_loads(&mut command, &sources, &receipt, &id)?)
        } else {
            None
        };
        let timeout = Duration::from_millis(self.config["timeoutMs"].as_u64().unwrap_or(10000));
        let job = job::run(&mut command, timeout)?;
        let mut report = Value::Null;
        let mut evidence_error = None;
        if !job.cancelled && (key == "test" || receipt.exists()) {
            match read_json_report(&receipt) {
                Ok(read) => report = read,
                Err(error) => evidence_error = Some(error),
            }
        }
        let state = if job.cancelled {
            TestState::Cancelled
        } else if key != "test" {
            if job.exit == Some(0) && !job.timed_out && job.is_clean() && evidence_error.is_none() {
                TestState::Passed
            } else {
                TestState::ExecutionError
            }
        } else {
            classify(self.config["runner"].as_str().unwrap(), &job, &report)
        };
        let mut outcome = CommandEvidence {
            state,
            job: Some(job),
            browser_never_connected: false,
            browser_retry: None,
            source_error: None,
            evidence_error,
            receipt: Some(report),
            details: json!({}),
        };
        outcome.clear_job_artifacts(&receipt, observer.as_ref());
        Ok(outcome)
    }

    /// The build's evidence, or `None` when there is no build to run:
    /// direct-loading runners have no separate build process.
    fn build(&self, id: Option<usize>) -> Result<Option<CommandEvidence>, String> {
        if cancellation_signal() == 0 && self.config.get("build").is_none() {
            return Ok(None);
        }
        self.command("build", id).map(Some)
    }

    pub fn execute(self, strategy: &str) -> Result<Value, String> {
        if !matches!(strategy, "switch" | "replace") {
            return Err("unknown execution strategy".into());
        }
        let analysis = Analysis::inspect(self.source_path.to_str().unwrap(), &self.source)?;
        let started = Instant::now();
        let typecheck = if self.config.get("typecheck").is_some() {
            let check = self.command("typecheck", None)?;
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
        let baseline = self.command("test", None)?;
        if baseline.state != TestState::Passed {
            return Ok(
                json!({"complete":false,"phase":"original-baseline","evidence":baseline.into_json()}),
            );
        }
        let mut prepared_baseline = None;
        if strategy == "switch" {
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
            let baseline = self.command("test", None)?;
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
        let count = self.config["limit"]
            .as_u64()
            .map(|n| n as usize)
            .unwrap_or(analysis.count())
            .min(analysis.count());
        for id in 0..count {
            if cancellation_signal() != 0 {
                break;
            }
            if strategy == "replace" {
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
            let test = self.command("test", Some(id))?;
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
        result["strategy"] = json!(strategy);
        result["runner"] = self.config["runner"].clone();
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
}
