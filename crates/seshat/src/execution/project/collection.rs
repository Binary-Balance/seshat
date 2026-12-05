// Assessment orchestration: check the unchanged sources, attribute their
// coverage, then run the mutation phases.
mod diagnostics;
#[cfg(test)]
mod examples;
mod guards;
mod jobs;
mod mutation;
mod mutation_report;
mod receipts;

pub use diagnostics::{Diagnostics, RunnerVersion, UnresolvedBreakdown};
use guards::validate_coverage_report;
pub use jobs::{CompilerStrictness, FindingState, InferredAnySummary};
use jobs::{HelperFindings, JobKind, attribute_inferred_any};
use mutation::{MutationContext, MutationKind};
#[cfg(test)]
pub use mutation_report::OperatorCount;
use mutation_report::WorkerPhase;
pub use mutation_report::{MutantOutcome, MutantSetup, MutationReport, PseudoTestingReport};
pub(crate) use receipts::SUPPORTED_VERSIONS;

use super::{
    AssessmentMode, CapturedProject, history, path_key, regular_path, selection, stable_path,
};
use crate::analysis::Analysis;
use crate::assessment::{PseudoTest, TestState};
use crate::coverage;
use crate::execution::{CommandEvidence, cancellation_signal};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, time::Instant};

struct Progress {
    enabled: bool,
    started: Instant,
}

impl Progress {
    fn phase(&self, message: std::fmt::Arguments<'_>) {
        if self.enabled {
            let _ = writeln!(
                std::io::stderr().lock(),
                "seshat: {:.1}s {message}",
                self.started.elapsed().as_secs_f64()
            );
        }
    }
}

/// One setup's checks of the unchanged sources: a row of the report's `setups`.
pub struct SetupCheck {
    pub name: String,
    /// The compiler findings helper's strictness settings, with its job.
    pub compiler_strictness: Option<CompilerStrictness>,
    pub inferred_any: Option<InferredAnySummary>,
    pub typecheck: Check,
    pub baseline: Check,
    pub coverage: Check,
    pub selection: SetupSelection,
    pub timings: SetupTimings,
    pub mutant_timeout_ms: Option<u64>,
    pub uncapped_mutant_timeout_ms: Option<u64>,
}

pub enum Check {
    NotRun,
    /// The compiler findings helper already ran every check this typecheck would.
    Reused,
    Ran(Box<CommandEvidence>),
}

/// Whether this setup's mutants can run selected test files.
pub enum SetupSelection {
    NotRequested,
    NotRun,
    Available,
    Unavailable(selection::Unavailable),
}

impl SetupSelection {
    /// Why mutants run the full test command, and the option that prevented selection.
    pub fn unavailable(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Unavailable(fallback) => Some((&fallback.reason, fallback.option.as_deref())),
            Self::NotRequested | Self::NotRun | Self::Available => None,
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::NotRequested => json!({"state":"not-requested"}),
            Self::NotRun => json!({"state":"not-run"}),
            Self::Available => json!({"state":"available"}),
            Self::Unavailable(fallback) => fallback.json(),
        }
    }
}

#[derive(Default)]
pub struct SetupTimings {
    pub compiler_strictness_ms: Option<f64>,
    pub typecheck_ms: Option<f64>,
    pub baseline_ms: Option<f64>,
    pub coverage_ms: Option<f64>,
}

impl SetupCheck {
    fn not_run(name: &str, mutate: bool) -> Self {
        Self {
            name: name.into(),
            compiler_strictness: None,
            inferred_any: None,
            typecheck: Check::NotRun,
            baseline: Check::NotRun,
            coverage: Check::NotRun,
            selection: if mutate {
                SetupSelection::NotRun
            } else {
                SetupSelection::NotRequested
            },
            timings: SetupTimings::default(),
            mutant_timeout_ms: None,
            uncapped_mutant_timeout_ms: None,
        }
    }

    fn json(self) -> Value {
        let timings = &self.timings;
        json!({"name":self.name,
            "compilerStrictness":self.compiler_strictness.as_ref().map(CompilerStrictness::json),
            "inferredAny":self.inferred_any.as_ref().map(InferredAnySummary::json),
            "typecheck":self.typecheck.json(),
            "baseline":self.baseline.json(),"coverage":self.coverage.json(),
            "selection":self.selection.json(),"timings":{"compilerStrictnessMs":timings.compiler_strictness_ms,
                "typecheckMs":timings.typecheck_ms,"baselineMs":timings.baseline_ms,
                "coverageMs":timings.coverage_ms},
            "mutantTimeoutMs":self.mutant_timeout_ms,
            "uncappedMutantTimeoutMs":self.uncapped_mutant_timeout_ms})
    }
}

impl Check {
    fn evidence(&self) -> Option<&CommandEvidence> {
        match self {
            Check::Ran(evidence) => Some(evidence),
            Check::NotRun | Check::Reused => None,
        }
    }

    pub fn state(&self) -> TestState {
        match self {
            Check::NotRun => TestState::NotRun,
            Check::Reused => TestState::Passed,
            Check::Ran(evidence) => evidence.state,
        }
    }

    /// Why the runner's receipt could not be used.
    pub fn evidence_error(&self) -> Option<&str> {
        self.evidence()?.evidence_error.as_deref()
    }

    /// The Vitest browser setup file's own failure, from the receipt.
    pub fn adapter_error(&self) -> Option<&str> {
        self.evidence()?.report()?["adapterError"].as_str()
    }

    fn json(self) -> Value {
        match self {
            Check::NotRun => json!({"state":"not-run"}),
            Check::Reused => json!({"state":"passed","reusedFrom":"compilerStrictness"}),
            Check::Ran(evidence) => evidence.into_json(),
        }
    }
}

struct OriginalChecks {
    setups: Vec<SetupCheck>,
    baselines: Vec<TestState>,
    reports: Vec<Value>,
    inferred_sources: Vec<Value>,
    jobs: u64,
    complete: bool,
}

// A source's coverage, or why it could not be analyzed.
pub struct SourceAttribution {
    pub path: String,
    pub result: Result<coverage::CoverageResult, String>,
}

impl SourceAttribution {
    fn json(&self) -> Value {
        match &self.result {
            Ok(result) => json!({"path":self.path,"result":result.json()}),
            Err(error) => json!({"path":self.path,"error":error}),
        }
    }
}

struct Attribution {
    sources: Vec<SourceAttribution>,
    complete: bool,
    ms: f64,
}

struct MutationAssessment {
    pseudo_testing: PseudoTestingReport,
    mutation: MutationReport,
    complete: bool,
    jobs: u64,
}

/// What `check`, `crap` or `mutate` found: the report's `result`.
pub struct Assessment {
    mode: AssessmentMode,
    complete: bool,
    jobs_attempted: u64,
    sources: Vec<SourceAttribution>,
    setups: Vec<SetupCheck>,
    timings: PhaseTimings,
    diagnostics: Diagnostics,
    execution_ms: f64,
    cleanup_error: Option<String>,
    /// Absent for `crap`.
    phases: Option<MutationAssessment>,
    /// Set when configured, after quality thresholds are evaluated.
    ranking: Option<history::Ranking>,
}

/// The report's `phaseTimings`. A phase that did not run has no time.
pub struct PhaseTimings {
    pub analysis_ms: f64,
    pub preparation_ms: f64,
    pub compiler_strictness_ms: Option<f64>,
    pub typecheck_ms: Option<f64>,
    pub baseline_ms: Option<f64>,
    pub coverage_ms: Option<f64>,
    pub attribution_ms: f64,
    pub cleanup_ms: f64,
}

impl Assessment {
    pub fn complete(&self) -> bool {
        self.complete
    }

    pub fn sources(&self) -> &[SourceAttribution] {
        &self.sources
    }

    pub fn setups(&self) -> &[SetupCheck] {
        &self.setups
    }

    pub fn execution_ms(&self) -> f64 {
        self.execution_ms
    }

    pub fn jobs_attempted(&self) -> u64 {
        self.jobs_attempted
    }

    pub fn timings(&self) -> &PhaseTimings {
        &self.timings
    }

    pub fn diagnostics(&self) -> &Diagnostics {
        &self.diagnostics
    }

    pub fn cleanup_error(&self) -> Option<&str> {
        self.cleanup_error.as_deref()
    }

    /// Absent for `crap`.
    pub fn mutation(&self) -> Option<&MutationReport> {
        self.phases.as_ref().map(|phases| &phases.mutation)
    }

    /// Absent for `crap`.
    pub fn pseudo_testing(&self) -> Option<&PseudoTestingReport> {
        self.phases.as_ref().map(|phases| &phases.pseudo_testing)
    }

    /// The operator mutation score, absent for `crap` or an incomplete phase.
    pub fn mutation_score(&self) -> Option<f64> {
        self.mutation().and_then(MutationReport::score)
    }

    pub fn ranking(&self) -> Option<&history::Ranking> {
        self.ranking.as_ref()
    }

    /// Orders sources by how many examined commits changed them, most first.
    pub fn rank(&mut self, ranking: history::Ranking) {
        if let Some(changes) = ranking.changes() {
            self.sources.sort_by(|left, right| {
                changes
                    .get(&right.path)
                    .cmp(&changes.get(&left.path))
                    .then_with(|| left.path.cmp(&right.path))
            });
        }
        self.ranking = Some(ranking);
    }

    /// Files may remain, so the run and its phases are incomplete.
    fn cleanup_failed(&mut self, error: String) {
        self.cancel();
        self.cleanup_error = Some(error);
    }

    /// Cancellation leaves every phase incomplete, so no score is reported.
    pub fn cancel(&mut self) {
        self.complete = false;
        if let Some(phases) = &mut self.phases {
            phases.mutation.complete = false;
            phases.pseudo_testing.extreme.complete = false;
        }
    }

    pub fn json(self) -> Value {
        let timings = &self.timings;
        let mut result = json!({"phase":match self.mode {
                AssessmentMode::Check => "check",
                AssessmentMode::Crap => "crap",
                AssessmentMode::Mutate => "mutate",
            },
            "complete":self.complete,"jobsAttempted":self.jobs_attempted,
            "sources":self.sources.iter().map(|source| {
                let mut row = source.json();
                if let Some(changes) = self.ranking.as_ref().and_then(history::Ranking::changes) {
                    row["changedCommits"] = json!(changes.get(&source.path));
                }
                row
            }).collect::<Vec<_>>(),
            "setups":self.setups.into_iter().map(SetupCheck::json).collect::<Vec<_>>(),
            "phaseTimings":{"analysisMs":timings.analysis_ms,"preparationMs":timings.preparation_ms,
                "compilerStrictnessMs":timings.compiler_strictness_ms,
                "typecheckMs":timings.typecheck_ms,"baselineMs":timings.baseline_ms,
                "coverageMs":timings.coverage_ms,"attributionMs":timings.attribution_ms,
                "cleanupMs":timings.cleanup_ms},
            "diagnostics":self.diagnostics.json(),"executionMs":self.execution_ms});
        if let Some(error) = self.cleanup_error {
            result["cleanupError"] = json!(error);
        }
        if let Some(ranking) = &self.ranking {
            result["historyRanking"] = ranking.json();
        }
        if let Some(phases) = self.phases {
            result["mutation"] = phases.mutation.json();
            result["pseudoTesting"] = phases.pseudo_testing.json();
        }
        result
    }
}

impl CapturedProject {
    #[cfg(test)]
    pub fn assess(self, mode: AssessmentMode, show_progress: bool) -> Result<Value, String> {
        self.assess_with_strategy(mode, show_progress, false)
            .map(Assessment::json)
    }

    fn check_originals(
        &mut self,
        evidence: &Path,
        mutate: bool,
        mut complete: bool,
        progress: &Progress,
    ) -> OriginalChecks {
        let mut setups = Vec::new();
        let mut baselines = vec![TestState::NotRun; self.config.setups.len()];
        let mut reports = Vec::new();
        let mut inferred_sources = Vec::new();
        let mut helper_typechecks = Vec::new();
        let mut commands_run = 0;
        // An input error stops every job, this helper included. So does a
        // helper that could not be cleaned up, as for any other job.
        let mut blocked = (!complete).then_some("a source has an input error");
        for (index, setup) in self.config.setups.iter().enumerate() {
            let phase_started = Instant::now();
            let (findings, attempted) = if let Some(reason) = blocked {
                (
                    HelperFindings::unknown(&format!("not run: {reason}")),
                    false,
                )
            } else {
                progress.phase(format_args!("compiler findings {:?}", setup.name));
                let findings = self.compiler_strictness(setup, evidence, index);
                if findings.lifecycle_error.is_some() {
                    complete = false;
                    blocked = Some("an earlier compiler findings helper could not be cleaned up");
                }
                (findings.finding, findings.attempted)
            };
            helper_typechecks.push(findings.typechecked);
            inferred_sources.push(findings.sources);
            let mut row = SetupCheck::not_run(&setup.name, mutate);
            row.inferred_any = Some(findings.inferred_any);
            row.compiler_strictness = Some(findings.strictness);
            if attempted {
                commands_run += 1;
                row.timings.compiler_strictness_ms =
                    Some(phase_started.elapsed().as_secs_f64() * 1000.0);
            }
            setups.push(row);
        }
        for (index, setup) in self.config.setups.iter().enumerate() {
            if cancellation_signal() != 0 {
                complete = false;
            }
            if !complete {
                break;
            }
            if helper_typechecks[index] {
                // The compiler findings helper already ran every check this tsc command would.
                setups[index].typecheck = Check::Reused;
            } else if let Some(args) = &setup.typecheck {
                progress.phase(format_args!("typecheck {:?}", setup.name));
                let phase_started = Instant::now();
                let id = format!(
                    "{}-{index}-typecheck",
                    evidence.file_name().unwrap().to_str().unwrap()
                );
                commands_run += 1;
                let checked = self
                    .run_job(setup, args, evidence, &id, JobKind::Typecheck)
                    .unwrap_or_else(CommandEvidence::error);
                complete = checked.state == TestState::Passed;
                setups[index].typecheck = Check::Ran(Box::new(checked));
                setups[index].timings.typecheck_ms =
                    Some(phase_started.elapsed().as_secs_f64() * 1000.0);
                if !complete {
                    break;
                }
            }
            let run = || -> Result<CommandEvidence, String> {
                let id = format!(
                    "{}-{index}-baseline",
                    evidence.file_name().unwrap().to_str().unwrap()
                );
                self.run_job(setup, &setup.test, evidence, &id, JobKind::Test)
            };
            progress.phase(format_args!("baseline {:?}", setup.name));
            let phase_started = Instant::now();
            let baseline = run().unwrap_or_else(CommandEvidence::error);
            setups[index].timings.baseline_ms =
                Some(phase_started.elapsed().as_secs_f64() * 1000.0);
            baselines[index] = baseline.state;
            commands_run += baseline.attempts() as u64;
            setups[index].baseline = Check::Ran(Box::new(baseline));
            if baselines[index] != TestState::Passed {
                complete = false;
                break;
            }
            let collect =
                || -> Result<(CommandEvidence, Value), String> {
                    let cwd = fs::canonicalize(self.directory.0.join(&setup.cwd))
                        .map_err(|e| e.to_string())?;
                    let path = cwd.join(&setup.coverage.report);
                    regular_path(&self.directory.0, &path, true)?;
                    if self.sources.iter().any(|(source, _)| {
                        path_key(&self.directory.0.join(source)) == path_key(&path)
                    }) {
                        return Err("coverage report destination is assessment source".into());
                    }
                    // Only discard the configured output inside our copy, never in the checkout.
                    if path.exists() {
                        fs::remove_file(&path).map_err(|e| e.to_string())?;
                    }
                    let id = format!(
                        "{}-{index}-coverage",
                        evidence.file_name().unwrap().to_str().unwrap()
                    );
                    let mut result = self.run_job(
                        setup,
                        &setup.coverage.command,
                        evidence,
                        &id,
                        JobKind::Coverage(&path),
                    )?;
                    if result.state != TestState::Passed {
                        return Ok((result, Value::Null));
                    }
                    match validate_coverage_report(&self.directory.0, &path) {
                        Ok(report) => Ok((result, report)),
                        Err(error) => {
                            result.state = TestState::ExecutionError;
                            result.details["coverageError"] = json!(error);
                            Ok((result, Value::Null))
                        }
                    }
                };
            progress.phase(format_args!("coverage {:?}", setup.name));
            let phase_started = Instant::now();
            let coverage = match collect() {
                Ok((result, report)) => {
                    complete = result.state == TestState::Passed;
                    if complete && mutate {
                        let baseline = setups[index].baseline.evidence();
                        self.test_selection[index] = selection::SetupEvidence::collect(
                            self,
                            setup,
                            baseline
                                .and_then(CommandEvidence::report)
                                .unwrap_or(&Value::Null),
                            result.report().unwrap_or(&Value::Null),
                            &report,
                        );
                        setups[index].selection = match &self.test_selection[index] {
                            Ok(_) => SetupSelection::Available,
                            Err(fallback) => SetupSelection::Unavailable(fallback.clone()),
                        };
                    }
                    if complete {
                        reports.push(report);
                    }
                    result
                }
                Err(error) => {
                    complete = false;
                    CommandEvidence::error(error)
                }
            };
            commands_run += coverage.attempts() as u64;
            setups[index].coverage = Check::Ran(Box::new(coverage));
            setups[index].timings.coverage_ms =
                Some(phase_started.elapsed().as_secs_f64() * 1000.0);
        }
        OriginalChecks {
            setups,
            baselines,
            reports,
            inferred_sources,
            jobs: commands_run,
            complete,
        }
    }

    fn attribute_sources(
        &self,
        facts: &[Result<Analysis, String>],
        checks: &OriginalChecks,
        progress: &Progress,
    ) -> Attribution {
        let OriginalChecks {
            setups,
            reports,
            inferred_sources,
            ..
        } = checks;
        let mut complete = checks.complete;
        progress.phase(format_args!("coverage attribution"));
        let attribution_started = Instant::now();
        let sources: Vec<_> = self
            .sources
            .iter()
            .zip(facts)
            .map(|((relative, source), analysis)| {
                let path = self.directory.0.join(relative);
                let result = match analysis {
                    Err(error) => Err(error.clone()),
                    Ok(analysis) => {
                        // A setup may cover a different package. Merge only its entries for this file;
                        // failed collection still makes the whole run incomplete above.
                        let applicable = reports.iter().filter(|report| {
                            analysis.coverage_ignored_file
                                || report.get(stable_path(&path)).is_some()
                        });
                        let mut measured =
                            coverage::attribute(analysis, &stable_path(&path), source, applicable);
                        attribute_inferred_any(
                            analysis,
                            source,
                            &stable_path(relative),
                            setups,
                            inferred_sources,
                            &mut measured,
                        );
                        complete &= measured.complete;
                        Ok(measured)
                    }
                };
                SourceAttribution {
                    path: stable_path(relative),
                    result,
                }
            })
            .collect();
        Attribution {
            sources,
            complete,
            ms: attribution_started.elapsed().as_secs_f64() * 1000.0,
        }
    }

    fn assess_mutations(
        &mut self,
        facts: &[Result<Analysis, String>],
        sources: &mut [SourceAttribution],
        checks: &mut OriginalChecks,
        evidence: &Path,
        switching: bool,
        progress: &Progress,
    ) -> MutationAssessment {
        // Attribution affects CRAP completeness, not the established baseline.
        let mutation_ready = checks.complete;
        let setups = &mut checks.setups;
        let mut complete = true;
        let mut commands_run = 0;
        let mut extreme_planned = 0;
        for (source, fact) in sources.iter_mut().zip(facts) {
            if let (Ok(analysis), Ok(measured)) = (fact, &mut source.result) {
                for (function, scope) in measured.functions.iter_mut().zip(&analysis.scopes) {
                    let reason = scope
                        .extreme_skip
                        .or_else(|| {
                            (function.status() == coverage::CoverageStatus::Suppressed)
                                .then_some("coverage-suppressed")
                        })
                        .or_else(|| {
                            (mutation_ready && function.coverage == Some(0.0))
                                .then_some("zero-coverage")
                        });
                    function.pseudo_test =
                        Some(reason.map_or(PseudoTest::Unknown, PseudoTest::NotApplicable));
                    extreme_planned += usize::from(reason.is_none());
                }
            }
        }
        let operator_planned: usize = facts.iter().flatten().map(Analysis::count).sum();
        let limit = if mutation_ready {
            self.config
                .workers
                .min(extreme_planned.max(operator_planned))
        } else {
            0
        };
        let mut workers = self.prepare_workers(limit, progress);
        let ready = mutation_ready && workers.ready;
        // One limit per setup for both phases. A worker copy's baseline can
        // be slower than the original's, so the slowest of them sets it.
        // Kept uncapped so a deadline shows whether timeoutMs cut it short.
        let mutant_timeouts: Vec<u64> = self
            .config
            .setups
            .iter()
            .zip(setups.iter())
            .map(|(setup, row)| {
                let slowest = workers
                    .baselines
                    .iter()
                    // Worker typechecks share this list; only test runs are baselines.
                    .filter(|check| {
                        check.setup == setup.name && matches!(check.phase, WorkerPhase::Baseline)
                    })
                    .map(|check| &check.evidence)
                    .chain(row.baseline.evidence())
                    .filter_map(CommandEvidence::ms)
                    .fold(0.0, f64::max);
                ((slowest * setup.mutant_timeout_factor).ceil() as u64)
                    .max(setup.mutant_timeout_min_ms)
            })
            .collect();
        progress.phase(format_args!("extreme mutation using source replacement"));
        let context = MutationContext {
            facts,
            baselines: &checks.baselines,
            evidence,
            progress,
            mutant_timeouts: &mutant_timeouts,
        };
        let (mut extreme, can_continue) = self.mutate(
            &context,
            ready,
            MutationKind::Extreme { sources },
            &mut workers,
        );
        let operator_ready = ready && can_continue;
        let extreme_execution_complete = extreme.complete;
        commands_run += extreme.jobs() as u64;
        for outcome in &extreme.outcomes {
            let mutant = &outcome.mutant;
            let function = &mut sources[mutant.source_index]
                .result
                .as_mut()
                .unwrap()
                .functions[mutant.local_id];
            function.pseudo_test = Some(match outcome.pseudo_tested() {
                Some(true) => PseudoTest::PseudoTested,
                Some(false) => PseudoTest::Checked,
                None => PseudoTest::Unknown,
            });
        }
        let functions = sources
            .iter()
            .filter_map(|source| source.result.as_ref().ok())
            .flat_map(|measured| &measured.functions);
        let mut pseudo_tested = 0;
        let mut checked = 0;
        let mut unknown = 0;
        for function in functions {
            match function.pseudo_test {
                Some(PseudoTest::PseudoTested) => pseudo_tested += 1,
                Some(PseudoTest::Checked) => checked += 1,
                Some(PseudoTest::Unknown) => unknown += 1,
                _ => {}
            }
        }
        if unknown > 0 {
            extreme.complete = false;
        }
        complete &= extreme.complete;
        let pseudo_testing = PseudoTestingReport {
            extreme,
            pseudo_tested,
            checked,
            unknown,
        };
        let (mut mutation, _) = self.mutate(
            &context,
            operator_ready,
            MutationKind::Operators { switching },
            &mut workers,
        );
        if !extreme_execution_complete {
            mutation.complete = false;
        }
        complete &= mutation.complete;
        commands_run += mutation.jobs() as u64;
        for outcome in &mutation.outcomes {
            let mutant = &outcome.mutant;
            if !mutant.declared() {
                continue;
            }
            sources[mutant.source_index]
                .result
                .as_mut()
                .unwrap()
                .resolve_declaration(mutant.local_id, outcome.verdict.declaration_status());
        }
        // Report a limit only for setups where a mutant job ran under it.
        for (index, (setup, config)) in setups.iter_mut().zip(&self.config.setups).enumerate() {
            let jobs: Vec<_> = pseudo_testing
                .extreme
                .outcomes
                .iter()
                .chain(&mutation.outcomes)
                .map(|outcome| &outcome.mutant.setups[index])
                .collect();
            if jobs
                .iter()
                .any(|job| job.jobs_attempted().is_some_and(|count| count > 0))
            {
                setup.mutant_timeout_ms = Some(mutant_timeouts[index].min(config.timeout_ms));
            }
            // Tell opted-in users which timeoutMs would let these deadlines count.
            if self.config.count_timeouts_as_killed
                && mutant_timeouts[index] > config.timeout_ms
                && jobs.iter().filter_map(|job| job.tests()).any(|tests| {
                    tests.job_timed_out() == Some(true) && !tests.browser_never_connected
                })
            {
                setup.uncapped_mutant_timeout_ms = Some(mutant_timeouts[index]);
            }
        }
        MutationAssessment {
            pseudo_testing,
            mutation,
            complete,
            jobs: commands_run,
        }
    }

    pub fn assess_with_strategy(
        mut self,
        mode: AssessmentMode,
        show_progress: bool,
        switching: bool,
    ) -> Result<Assessment, String> {
        let mutate = mode != AssessmentMode::Crap;
        self.config.validate_mode(mode)?;
        // Switching writes every mutant into one prepared source, so a
        // typecheck would never see the active mutant on its own.
        if switching
            && self
                .config
                .setups
                .iter()
                .any(|setup| setup.typecheck_mutants)
        {
            return Err("typecheckMutants is not available with --experimental-switching".into());
        }
        self.test_selection = vec![Err("attribution-unavailable".into()); self.config.setups.len()];
        let started = Instant::now();
        let progress = Progress {
            enabled: show_progress,
            started,
        };
        progress.phase(format_args!(
            "analysis: {} source file(s)",
            self.sources.len()
        ));
        let facts: Vec<_> = self
            .sources
            .iter()
            .map(|(path, source)| {
                Analysis::inspect_declared(
                    &stable_path(path),
                    source,
                    &self.config.mutation_operators,
                )
            })
            .collect();
        let analysis_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut complete = facts.iter().all(Result::is_ok);
        progress.phase(format_args!("preparing runner evidence"));
        let preparation_started = Instant::now();
        let evidence = self.prepare_evidence()?;
        let preparation_ms = preparation_started.elapsed().as_secs_f64() * 1000.0;
        let mut checks = self.check_originals(&evidence.0, mutate, complete, &progress);
        let total = |ms: fn(&SetupTimings) -> Option<f64>| {
            checks
                .setups
                .iter()
                .filter_map(|setup| ms(&setup.timings))
                .reduce(|sum, ms| sum + ms)
        };
        let mut timings = PhaseTimings {
            analysis_ms,
            preparation_ms,
            compiler_strictness_ms: total(|timings| timings.compiler_strictness_ms),
            typecheck_ms: total(|timings| timings.typecheck_ms),
            baseline_ms: total(|timings| timings.baseline_ms),
            coverage_ms: total(|timings| timings.coverage_ms),
            attribution_ms: 0.0,
            cleanup_ms: 0.0,
        };
        let mut attribution = self.attribute_sources(&facts, &checks, &progress);
        complete = attribution.complete;
        timings.attribution_ms = attribution.ms;
        let mut commands_run = checks.jobs;
        let phases = if mutate {
            let phases = self.assess_mutations(
                &facts,
                &mut attribution.sources,
                &mut checks,
                &evidence.0,
                switching,
                &progress,
            );
            complete &= phases.complete;
            commands_run += phases.jobs;
            Some(phases)
        } else {
            None
        };
        let workers_used = phases.as_ref().map(|phases| phases.mutation.workers_used);
        let diagnostics = self.diagnostics(&checks.setups, workers_used);
        let mut assessment = Assessment {
            mode,
            complete,
            jobs_attempted: commands_run,
            sources: attribution.sources,
            setups: checks.setups,
            timings,
            diagnostics,
            execution_ms: started.elapsed().as_secs_f64() * 1000.0,
            cleanup_error: None,
            phases,
            ranking: None,
        };
        progress.phase(format_args!("cleanup"));
        let cleanup_started = Instant::now();
        for directory in [evidence, self.directory] {
            if let Err(error) = directory.close() {
                assessment.cleanup_failed(error);
            }
        }
        assessment.timings.cleanup_ms = cleanup_started.elapsed().as_secs_f64() * 1000.0;
        progress.phase(format_args!(
            "assessment finished: complete={}",
            assessment.complete
        ));
        Ok(assessment)
    }
}

#[cfg(test)]
mod tests;
