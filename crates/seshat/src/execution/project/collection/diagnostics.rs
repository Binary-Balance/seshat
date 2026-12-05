// Run diagnostics: runner versions, concurrency and mutation throughput.
use super::SetupCheck;
use super::mutation_report::{MutantOutcome, MutantSetup};
use super::receipts::{SUPPORTED_VERSIONS, stable_version};
use crate::assessment::Verdict;
use crate::execution::{
    CommandEvidence,
    files::RegularFile,
    project::{CapturedProject, Runner, Setup, regular_path, stable_path},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

fn per_second(count: usize, wall_ms: f64) -> Option<f64> {
    (wall_ms.is_finite() && wall_ms > 0.0).then(|| count as f64 / (wall_ms / 1000.0))
}

// Keep raw timeout verdict totals; the counted subset is reported separately.
pub struct UnresolvedBreakdown {
    pub timed_out: usize,
    pub test_timed_out: usize,
    counted_timeouts: usize,
    pub execution_errors: usize,
    pub cancelled: usize,
    pub not_run: usize,
    pub unassessed: usize,
}

impl UnresolvedBreakdown {
    pub(super) fn of(outcomes: &[MutantOutcome]) -> Self {
        let mut breakdown = Self {
            timed_out: 0,
            test_timed_out: 0,
            counted_timeouts: 0,
            execution_errors: 0,
            cancelled: 0,
            not_run: 0,
            unassessed: 0,
        };
        for outcome in outcomes {
            match outcome.verdict {
                Verdict::TimedOut | Verdict::CountedTimeout => {
                    breakdown.timed_out += 1;
                    breakdown.counted_timeouts +=
                        usize::from(outcome.verdict == Verdict::CountedTimeout);
                    let mut tests = outcome.mutant.setups.iter().filter_map(MutantSetup::tests);
                    if tests.clone().any(CommandEvidence::test_timed_out)
                        && !tests.any(|tests| tests.job_timed_out() == Some(true))
                    {
                        breakdown.test_timed_out += 1;
                    }
                }
                Verdict::ExecutionError => breakdown.execution_errors += 1,
                Verdict::Cancelled => breakdown.cancelled += 1,
                Verdict::NotRun => breakdown.not_run += 1,
                Verdict::Unassessed => breakdown.unassessed += 1,
                _ => {}
            }
        }
        breakdown
    }

    fn json(&self) -> Value {
        json!({"timedOut":self.timed_out,"testTimedOut":self.test_timed_out,
            "countedTimeouts":self.counted_timeouts,"executionError":self.execution_errors,
            "cancelled":self.cancelled,"notRun":self.not_run,"unassessed":self.unassessed})
    }
}

/// A mutation phase's `diagnostics`: its pace and what it left unresolved.
pub struct MutationDiagnostics<'a> {
    /// Absent without a measured wall time.
    pub mutants_per_second: Option<f64>,
    pub jobs_per_second: Option<f64>,
    pub worker_time_ms: f64,
    /// At most five, slowest first, with their execution times.
    pub slowest: Vec<(f64, &'a MutantOutcome)>,
    pub unresolved: UnresolvedBreakdown,
}

impl<'a> MutationDiagnostics<'a> {
    pub(super) fn of(outcomes: &'a [MutantOutcome], jobs: usize, wall_ms: f64) -> Self {
        // Completed mutants are those with an execution time.
        let mut slowest: Vec<_> = outcomes
            .iter()
            .filter_map(|outcome| Some((outcome.mutant.execution_ms?, outcome)))
            .collect();
        let completed = slowest.len();
        slowest.sort_by(|(left, _), (right, _)| right.total_cmp(left));
        slowest.truncate(5);
        Self {
            mutants_per_second: per_second(completed, wall_ms),
            jobs_per_second: per_second(jobs, wall_ms),
            worker_time_ms: outcomes
                .iter()
                .filter_map(|outcome| outcome.mutant.execution_ms)
                .sum(),
            slowest,
            unresolved: UnresolvedBreakdown::of(outcomes),
        }
    }

    pub(super) fn json(&self) -> Value {
        json!({
            "throughput": {
                "completedMutantsPerSecond": self.mutants_per_second,
                "jobsPerSecond": self.jobs_per_second,
            },
            "workerTimeMs": self.worker_time_ms,
            "slowestExecutions": self.slowest.iter().map(|(ms, outcome)| json!({
                "id":outcome.mutant.id,"path":outcome.mutant.path,
                "executionMs":ms,"verdict":outcome.verdict.label()})).collect::<Vec<_>>(),
            "unresolvedBreakdown": self.unresolved.json(),
        })
    }
}

pub(super) fn version_comparison(actual: Option<&str>, expected: Option<&str>) -> &'static str {
    let (Some(actual), Some(expected)) = (actual, expected) else {
        return "unavailable";
    };
    if actual == expected {
        "match"
    } else if stable_version(expected).is_some() {
        "mismatch"
    } else {
        "not-comparable"
    }
}

fn json_file(root: &Path, path: &Path) -> Option<Value> {
    regular_path(root, path, false).ok()?;
    serde_json::from_slice(&RegularFile::open(path, false).ok()?.read(u64::MAX).ok()?).ok()
}

fn nearest_json(root: &Path, cwd: &str, name: &str) -> Option<(PathBuf, Value)> {
    let mut directory = root.join(cwd);
    loop {
        let path = directory.join(name);
        if let Some(value) = json_file(root, &path) {
            return Some((directory, value));
        }
        if directory == root || !directory.pop() {
            return None;
        }
    }
}

fn declared_version<'a>(package: &'a Value, name: &str) -> Option<&'a str> {
    [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ]
    .iter()
    .find_map(|section| package[*section][name].as_str())
}

fn locked_version(
    root: &Path,
    setup_cwd: &str,
    lock_directory: &Path,
    lock: &Value,
    name: &str,
) -> Option<String> {
    if let Some(version) = lock["dependencies"][name]["version"].as_str() {
        return Some(version.to_string());
    }
    let packages = lock["packages"].as_object()?;
    let setup = root.join(setup_cwd);
    let prefix = stable_path(setup.strip_prefix(lock_directory).ok()?);
    let prefix = prefix.trim_matches('/');
    let prefix = if prefix == "." { "" } else { prefix };
    let mut keys = vec![format!("node_modules/{name}")];
    if !prefix.is_empty() {
        keys.insert(0, format!("{prefix}/node_modules/{name}"));
    }
    let versions: BTreeSet<_> = keys
        .iter()
        .filter_map(|key| packages.get(key)?.get("version")?.as_str())
        .collect();
    (versions.len() == 1).then(|| versions.into_iter().next().unwrap().to_string())
}

fn actual_version<'a>(report: Option<&'a Value>, runner: Runner, package: &str) -> Option<&'a str> {
    let report = report?;
    if matches!(runner, Runner::Jest) && report["environment"]["name"] == package {
        return report["environment"]["version"].as_str();
    }
    // The legacy top-level receipt fields are cwd lookups kept for assessment compatibility.
    match runner {
        Runner::Jest | Runner::Vitest => report["actual"][package].as_str(),
        Runner::Node => None,
    }
}

fn runner_packages(runner: Runner, report: Option<&Value>) -> &'static [&'static str] {
    if matches!(runner, Runner::Jest) {
        match report.and_then(|report| report["environment"]["name"].as_str()) {
            Some("jest-environment-node") => return &["jest", "jest-environment-node"],
            Some("jest-environment-jsdom") => return &["jest", "jest-environment-jsdom"],
            _ => {}
        }
    }
    match runner {
        Runner::Node => &[],
        Runner::Jest => &["jest", "jest-expo"],
        Runner::Vitest => &["vitest"],
    }
}

/// The receipt's browser entry, and whether the browser proof covers it
/// (#293). Other setups still run; the flag is their warning.
pub(super) fn browser_support(report: Option<&Value>) -> Option<(Value, bool)> {
    // Only Vitest receipts have this entry's shape validated.
    let browser = report
        .and_then(|report| report["browser"].get(0))
        .filter(|browser| browser.is_object())?;
    let supported = browser["provider"] == "playwright"
        && matches!(browser["name"].as_str(), Some("chromium" | "firefox"))
        && browser["headless"] == true
        && browser["defaultLaunch"] == true;
    Some((browser.clone(), supported))
}

/// Why the import-failure observer is inactive, if it is.
fn observer_inactive(runner: Runner, node: Option<&str>) -> Option<&'static str> {
    // Match node-load-observer.mjs; latest-node CI verifies the attribution route.
    if !matches!(runner, Runner::Node) {
        Some("runner")
    } else if !node
        .and_then(stable_version)
        .is_some_and(|version| SUPPORTED_VERSIONS.supports_node(version))
    {
        Some("node-version")
    } else {
        None
    }
}

/// The report's `diagnostics`: each setup's runner versions and concurrency.
pub struct Diagnostics {
    pub runner_versions: Vec<RunnerVersion>,
    pub configured_workers: usize,
    /// Absent when mutation was not requested.
    pub workers_used: Option<usize>,
    /// Each setup's test command, then its coverage command.
    pub runners: Vec<RunnerConcurrency>,
}

/// One row of `runnerVersions`.
pub struct RunnerVersion {
    pub setup: String,
    pub(super) runner: &'static str,
    /// As the runner's receipt reported it.
    pub node: Option<String>,
    pub(super) node_declared: Option<String>,
    pub packages: Vec<PackageVersion>,
    /// Why the import-failure observer is inactive, if it is.
    pub observer_inactive: Option<&'static str>,
    /// The receipt's browser entry, and whether the browser proof covers it.
    pub browser: Option<(Value, bool)>,
}

pub struct PackageVersion {
    pub name: &'static str,
    pub actual: Option<String>,
    pub declared: Option<String>,
    pub locked: Option<String>,
}

/// One row of `concurrency.runners`.
pub struct RunnerConcurrency {
    pub setup: String,
    runner: &'static str,
    pub command: &'static str,
    pub effective: Option<usize>,
    /// The option or configuration the count came from.
    source: Option<&'static str>,
}

impl PackageVersion {
    pub fn declared_comparison(&self) -> &'static str {
        version_comparison(self.actual.as_deref(), self.declared.as_deref())
    }

    pub fn locked_comparison(&self) -> &'static str {
        version_comparison(self.actual.as_deref(), self.locked.as_deref())
    }
}

impl RunnerConcurrency {
    pub fn state(&self) -> &'static str {
        if self.effective.is_some() {
            "known"
        } else {
            "unavailable"
        }
    }
}

impl Diagnostics {
    pub fn seshat_state(&self) -> &'static str {
        if self.workers_used.is_some() {
            "known"
        } else {
            "not-requested"
        }
    }

    pub(super) fn json(&self) -> Value {
        let runner_versions: Vec<_> = self
            .runner_versions
            .iter()
            .map(|version| {
                let node = version.node.as_deref();
                let declared = version.node_declared.as_deref();
                let packages: Vec<_> = version
                    .packages
                    .iter()
                    .map(|package| {
                        json!({"name":package.name,"actual":package.actual,
                            "declared":package.declared,"locked":package.locked,
                            "declaredComparison":package.declared_comparison(),
                            "lockedComparison":package.locked_comparison()})
                    })
                    .collect();
                let browser = version.browser.as_ref().map(|(browser, supported)| {
                    let mut browser = browser.clone();
                    browser["supported"] = json!(supported);
                    browser
                });
                json!({"setup":version.setup,"runner":version.runner,
                    "runtime":{"node":node,"declared":declared,
                        "declaredComparison":version_comparison(node, declared)},
                    "packages":packages,
                    "importFailureObserver":{
                        "state":if version.observer_inactive.is_none() { "active" } else { "inactive" },
                        "reason":version.observer_inactive},
                    "browser":browser})
            })
            .collect();
        let runners: Vec<_> = self
            .runners
            .iter()
            .map(|runner| {
                json!({"setup":runner.setup,"runner":runner.runner,"command":runner.command,
                    "effectiveWorkers":runner.effective,"state":runner.state(),
                    "source":runner.source})
            })
            .collect();
        json!({
            "runnerVersions":runner_versions,
            "concurrency":{
                "seshat":{"configuredWorkers":self.configured_workers,
                    "effectiveWorkers":self.workers_used,"state":self.seshat_state()},
                "runners":runners,
            }
        })
    }
}

fn numeric_flag(args: &[String], name: &str) -> Option<Option<usize>> {
    let prefix = format!("{name}=");
    let mut found = false;
    let mut value = None;
    let mut conflict = false;
    for (index, arg) in args.iter().enumerate() {
        let parsed = if arg == name {
            Some(
                args.get(index + 1)
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|value| *value > 0),
            )
        } else {
            arg.strip_prefix(&prefix)
                .map(|raw| raw.parse::<usize>().ok().filter(|value| *value > 0))
        };
        if let Some(parsed) = parsed {
            if found && value != parsed {
                conflict = true;
            }
            found = true;
            value = parsed;
        }
    }
    if conflict {
        Some(None)
    } else {
        found.then_some(value)
    }
}

fn runner_option_args(args: &[String]) -> &[String] {
    args.split(|arg| arg == "--").next().unwrap_or(args)
}

fn direct_runner_args<'a>(runner: &Runner, args: &'a [String]) -> Option<&'a [String]> {
    Some(runner_option_args(&args[runner.arguments_start(args)?..]))
}

fn runner_concurrency(
    setup: &Setup,
    args: &[String],
    command: &'static str,
    report: Option<&Value>,
) -> RunnerConcurrency {
    let (value, source) = if let Some(runner_args) = direct_runner_args(&setup.runner, args) {
        match setup.runner {
            Runner::Node => (
                numeric_flag(runner_args, "--test-concurrency"),
                Some("--test-concurrency"),
            ),
            Runner::Jest => {
                let in_band = runner_args
                    .iter()
                    .any(|arg| arg == "--runInBand" || arg == "-i");
                let max_workers = numeric_flag(runner_args, "--maxWorkers");
                let value = match (in_band, max_workers) {
                    (true, None) => Some(Some(1)),
                    (true, Some(_)) => Some(None),
                    (false, value) => value,
                };
                (
                    value,
                    Some(if in_band {
                        "--runInBand"
                    } else {
                        "--maxWorkers"
                    }),
                )
            }
            Runner::Vitest => {
                let cli_value = numeric_flag(runner_args, "--maxWorkers")
                    .or_else(|| numeric_flag(runner_args, "--max-workers"));
                let observed = report
                    .and_then(|report| report["maxWorkers"].as_u64())
                    .and_then(|workers| usize::try_from(workers).ok())
                    .filter(|workers| *workers > 0)
                    .map(Some)
                    .or_else(|| cli_value.map(|_| None));
                (
                    observed,
                    if report.is_some_and(|report| report["maxWorkers"].is_u64()) {
                        Some("resolved-config")
                    } else {
                        Some("--maxWorkers")
                    },
                )
            }
        }
    } else {
        (None, None)
    };
    RunnerConcurrency {
        setup: setup.name.clone(),
        runner: setup.runner.label(),
        command,
        effective: value.flatten(),
        source: value.and(source),
    }
}

impl CapturedProject {
    /// `workers_used` is absent when mutation was not requested.
    pub(super) fn diagnostics(
        &self,
        setups: &[SetupCheck],
        workers_used: Option<usize>,
    ) -> Diagnostics {
        let mut runner_versions = Vec::new();
        let mut runners = Vec::new();
        for (config, result) in self.config.setups.iter().zip(setups) {
            let test_report = result.baseline.evidence().and_then(CommandEvidence::report);
            let coverage_report = result.coverage.evidence().and_then(CommandEvidence::report);
            let report = test_report.or(coverage_report);
            let package = nearest_json(&self.directory.0, &config.cwd, "package.json");
            let lock = nearest_json(&self.directory.0, &config.cwd, "package-lock.json");
            let node = report.and_then(|value| value["node"].as_str());
            let packages = runner_packages(config.runner.clone(), report)
                .iter()
                .map(|name| PackageVersion {
                    name,
                    actual: actual_version(report, config.runner.clone(), name).map(str::to_owned),
                    declared: package
                        .as_ref()
                        .and_then(|(_, value)| declared_version(value, name))
                        .map(str::to_owned),
                    locked: lock.as_ref().and_then(|(directory, value)| {
                        locked_version(&self.directory.0, &config.cwd, directory, value, name)
                    }),
                })
                .collect();
            runner_versions.push(RunnerVersion {
                setup: config.name.clone(),
                runner: config.runner.label(),
                node: node.map(str::to_owned),
                node_declared: package
                    .as_ref()
                    .and_then(|(_, value)| value["engines"]["node"].as_str())
                    .map(str::to_owned),
                packages,
                observer_inactive: observer_inactive(config.runner.clone(), node),
                browser: browser_support(report),
            });
            runners.push(runner_concurrency(
                config,
                &config.test,
                "test",
                test_report,
            ));
            runners.push(runner_concurrency(
                config,
                &config.coverage.command,
                "coverage",
                coverage_report,
            ));
        }
        Diagnostics {
            runner_versions,
            configured_workers: self.config.workers,
            workers_used,
            runners,
        }
    }
}

#[cfg(test)]
mod tests;
