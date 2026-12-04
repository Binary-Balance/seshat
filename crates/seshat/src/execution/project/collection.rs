use super::*;
use crate::{
    assessment::{self, PseudoTest, TestState, Verdict},
    coverage::{self, InferredAny, InferredAnyFindings},
    execution::{
        CommandEvidence, cancellation_signal, classify, job, job_failure, module_file_url,
        module_path, observe_node_loads,
    },
};
use std::{
    io::Write,
    process::Command,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
mod examples;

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

#[derive(Default)]
struct MutationProgress {
    started: usize,
    completed: usize,
    last_output: Option<Instant>,
    timed_out: usize,
    counted_timeouts: usize,
    execution_errors: usize,
    cancelled: usize,
    not_run: usize,
}

impl MutationProgress {
    fn update(
        &mut self,
        progress: &Progress,
        total: usize,
        finished: bool,
        states: &[TestState],
        setup_count: usize,
        label: &str,
    ) {
        if finished {
            self.completed += 1;
            let missing_setup = states.len() < setup_count || states.contains(&TestState::NotRun);
            if states.contains(&TestState::ExecutionError) {
                self.execution_errors += 1;
            } else if states.contains(&TestState::Cancelled) {
                self.cancelled += 1;
            } else if states.contains(&TestState::CompileError) {
                // Resolved: later setups are skipped, not missing.
            } else if states.contains(&TestState::TimedOut)
                || states.contains(&TestState::CountedTimeout) && missing_setup
            {
                self.timed_out += 1;
            } else if missing_setup {
                self.not_run += 1;
            } else if states.contains(&TestState::CountedTimeout) {
                self.counted_timeouts += 1;
            }
        } else {
            self.started += 1;
        }
        // Event-driven and capped at four updates/second; no polling thread or test changes.
        if self
            .last_output
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(250))
            || self.completed == total
        {
            progress.phase(format_args!(
                "{label}: completed {}/{total}, running {}, remaining {}, unresolved timed-out {}, execution-error {}, cancelled {}, not-run {}",
                self.completed,
                self.started - self.completed,
                total - self.started,
                self.timed_out,
                self.execution_errors,
                self.cancelled,
                self.not_run
            ));
            if self.counted_timeouts > 0 {
                progress.phase(format_args!(
                    "{label}: {} timeouts counted as killed",
                    self.counted_timeouts
                ));
            }
            self.last_output = Some(Instant::now());
        }
    }
}

/// What running one mutant produced, recorded on its `Mutant` afterwards.
struct MutantExecution {
    setups: Vec<MutantSetup>,
    execution_ms: f64,
    preparation_error: Option<String>,
    restoration_error: Option<String>,
    states: Vec<TestState>,
    jobs: usize,
    can_continue: bool,
}

/// A planned mutant and, once it has run, its evidence.
pub struct Mutant {
    /// Its position in the plan.
    pub id: usize,
    source_index: usize,
    local_id: usize,
    pub path: String,
    pub offset: usize,
    pub original: String,
    pub replacement: &'static str,
    kind: MutantKind,
    /// One per configured setup, in configuration order.
    pub setups: Vec<MutantSetup>,
    /// Absent until the mutant has run.
    execution_ms: Option<f64>,
    preparation_error: Option<String>,
    restoration_error: Option<String>,
}

enum MutantKind {
    /// A function body replaced for pseudo-testing.
    Extreme {
        name: String,
        start: u32,
        coverage: Option<f64>,
    },
    Operator {
        operator: MutationOperator,
        equivalence: Option<Equivalence>,
    },
}

/// The project's declaration that an operator mutant cannot change behaviour.
struct Equivalence {
    start: u32,
    end: u32,
    reason: String,
}

impl Mutant {
    /// The function an extreme mutant replaces.
    pub fn extreme_name(&self) -> Option<&str> {
        match &self.kind {
            MutantKind::Extreme { name, .. } => Some(name),
            MutantKind::Operator { .. } => None,
        }
    }

    fn extreme(&self) -> bool {
        matches!(self.kind, MutantKind::Extreme { .. })
    }

    fn declared(&self) -> bool {
        matches!(
            self.kind,
            MutantKind::Operator {
                equivalence: Some(_),
                ..
            }
        )
    }

    fn record(&mut self, execution: MutantExecution) {
        self.setups = execution.setups;
        self.execution_ms = Some(execution.execution_ms);
        self.preparation_error = execution.preparation_error;
        self.restoration_error = execution.restoration_error;
    }
}

/// One setup's part in a mutant: a row of the mutant's `setups`.
pub struct MutantSetup {
    name: String,
    tests: MutantTests,
    /// The mutant's opted-in typecheck. The tests do not run if it fails.
    typecheck: Option<CommandEvidence>,
}

enum MutantTests {
    NotRun,
    /// This setup's tests executed nothing in the source.
    NoCoverage,
    Ran {
        evidence: Box<CommandEvidence>,
        selection: MutantSelection,
        jobs: usize,
    },
}

/// Which tests a mutant's job ran: a setup row's `selection`.
enum MutantSelection {
    Planned(selection::Selection),
    /// The runner did not confirm the selected files' tests, so the full
    /// command ran again.
    NotConfirmed {
        files: Vec<String>,
        attempt: Box<CommandEvidence>,
    },
}

impl MutantSelection {
    fn json(self) -> Value {
        match self {
            Self::Planned(selection) => selection.json(),
            Self::NotConfirmed { files, attempt } => {
                json!({"mode":"full","reason":"selection-not-confirmed",
                    "requestedFiles":files,"selectedAttempt":attempt.into_json()})
            }
        }
    }
}

impl MutantSetup {
    pub fn not_run(name: &str) -> Self {
        Self {
            name: name.into(),
            tests: MutantTests::NotRun,
            typecheck: None,
        }
    }

    /// The test job, when one ran.
    fn tests(&self) -> Option<&CommandEvidence> {
        match &self.tests {
            MutantTests::Ran { evidence, .. } => Some(evidence),
            MutantTests::NotRun | MutantTests::NoCoverage => None,
        }
    }

    /// A failed typecheck stopped the tests, so it is the setup's state.
    /// `None` when this setup's tests executed nothing in the source.
    pub fn state(&self) -> Option<TestState> {
        if let Some(typecheck) = &self.typecheck
            && typecheck.state != TestState::Passed
        {
            return Some(typecheck.state);
        }
        match &self.tests {
            MutantTests::NotRun => Some(TestState::NotRun),
            MutantTests::NoCoverage => None,
            MutantTests::Ran { evidence, .. } => Some(evidence.state),
        }
    }

    pub fn timed_out(&self) -> bool {
        matches!(
            self.state(),
            Some(TestState::TimedOut | TestState::CountedTimeout)
        )
    }

    /// The test job reached its deadline.
    pub fn job_timed_out(&self) -> bool {
        self.tests().and_then(CommandEvidence::job_timed_out) == Some(true)
    }

    /// The runner reported a test timeout before any deadline.
    pub fn test_timed_out(&self) -> bool {
        self.tests().is_some_and(CommandEvidence::test_timed_out)
    }

    /// Absent when nothing was tried for this setup.
    fn jobs_attempted(&self) -> Option<usize> {
        let tests = match &self.tests {
            MutantTests::NotRun => None,
            MutantTests::NoCoverage => Some(0),
            MutantTests::Ran { jobs, .. } => Some(*jobs),
        };
        match self.typecheck {
            Some(_) => Some(tests.unwrap_or(0) + 1),
            None => tests,
        }
    }

    fn json(self) -> Value {
        let jobs_attempted = self.jobs_attempted();
        let state = self.state().map_or("no-coverage", TestState::label);
        let mut row = match self.tests {
            MutantTests::NotRun => json!({}),
            MutantTests::NoCoverage => json!({"selection":selection::Selection::NoCoverage.json()}),
            MutantTests::Ran {
                evidence,
                selection,
                ..
            } => {
                let mut row = evidence.into_json();
                row["selection"] = selection.json();
                row
            }
        };
        row["name"] = json!(self.name);
        row["state"] = json!(state);
        if let Some(jobs) = jobs_attempted {
            row["jobsAttempted"] = json!(jobs);
        }
        if let Some(typecheck) = self.typecheck {
            row["typecheck"] = typecheck.into_json();
        }
        row
    }
}

/// A mutant with its verdict: a row of a report's `outcomes`.
pub struct MutantOutcome {
    pub mutant: Mutant,
    pub verdict: Verdict,
}

impl MutantOutcome {
    /// Extreme mutation's finding for the function; `None` for operator mutants.
    fn pseudo_tested(&self) -> Option<bool> {
        match self.mutant.kind {
            MutantKind::Extreme { coverage, .. } => {
                assessment::pseudo_tested(coverage, self.verdict)
            }
            MutantKind::Operator { .. } => None,
        }
    }

    fn json(self) -> Value {
        let pseudo_tested = self.pseudo_tested();
        let Mutant {
            id,
            local_id,
            path,
            offset,
            original,
            replacement,
            kind,
            setups,
            execution_ms,
            preparation_error,
            restoration_error,
            ..
        } = self.mutant;
        let mut row = json!({"id":id,"localId":local_id,"offset":offset,"original":original,
            "replacement":replacement,"path":path,
            "setups":setups.into_iter().map(MutantSetup::json).collect::<Vec<_>>(),
            "verdict":self.verdict.label(),
            "countedAsKilled":self.verdict == Verdict::CountedTimeout});
        match kind {
            MutantKind::Extreme {
                name,
                start,
                coverage,
            } => {
                row["kind"] = json!("extreme");
                row["name"] = json!(name);
                row["start"] = json!(start);
                row["coverage"] = json!(coverage);
                row["pseudoTested"] = json!(pseudo_tested);
            }
            MutantKind::Operator {
                operator,
                equivalence,
            } => {
                row["kind"] = json!(operator);
                row["equivalence"] = json!(equivalence.map(|declared| json!({
                    "start":declared.start,"end":declared.end,"reason":declared.reason,
                    "status":self.verdict.declaration_status().label()
                })));
            }
        }
        if let Some(ms) = execution_ms {
            row["executionMs"] = json!(ms);
        }
        if let Some(error) = preparation_error {
            row["preparationError"] = json!(error);
        }
        if let Some(error) = restoration_error {
            row["restorationError"] = json!(error);
        }
        row
    }
}

/// One mutation phase's result: the report's `mutation`, or the base of its
/// `pseudoTesting`.
pub struct MutationReport {
    pub switching: bool,
    complete: bool,
    pub killed: usize,
    pub survived: usize,
    pub counted_timeouts: usize,
    pub equivalent: usize,
    pub compile_errors: usize,
    score: Option<f64>,
    pub outcomes: Vec<MutantOutcome>,
    jobs_attempted: usize,
    execution_ms: f64,
    pub workers_requested: usize,
    pub workers_used: usize,
    worker_baselines: Vec<WorkerCheck>,
    pub worker_preparation_ms: f64,
    pub mutation_wall_ms: f64,
    pub worker_cleanup_ms: f64,
    pub error: Option<String>,
    /// Reported only when switching.
    prepared_baselines: Vec<WorkerCheck>,
    pub switch_preparation_ms: Option<f64>,
    pub prepared_baseline_ms: Option<f64>,
    /// The operator phase's counts; absent for extreme mutation.
    pub operators: Option<OperatorSummary>,
}

pub struct OperatorSummary {
    enabled: Vec<MutationOperator>,
    pub counts: Vec<OperatorCount>,
}

impl MutationReport {
    pub fn strategy(&self) -> &'static str {
        if self.switching { "switch" } else { "replace" }
    }

    pub fn complete(&self) -> bool {
        self.complete
    }

    /// Reported only while the phase is complete.
    pub fn score(&self) -> Option<f64> {
        self.score.filter(|_| self.complete)
    }

    pub fn planned(&self) -> usize {
        self.outcomes.len()
    }

    pub fn completed(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| outcome.mutant.execution_ms.is_some())
            .count()
    }

    pub fn not_run(&self) -> usize {
        self.planned() - self.completed()
    }

    pub fn unresolved(&self) -> usize {
        self.planned()
            - (self.killed
                + self.survived
                + self.counted_timeouts
                + self.equivalent
                + self.compile_errors)
    }

    /// Declared equivalents that the tests killed.
    pub fn stale_declarations(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| {
                outcome.mutant.declared()
                    && outcome.verdict.declaration_status() == assessment::DeclarationStatus::Stale
            })
            .count()
    }

    pub fn restoration_error(&self) -> Option<&str> {
        self.outcomes
            .iter()
            .find_map(|outcome| outcome.mutant.restoration_error.as_deref())
    }

    pub fn worker_baseline_jobs(&self) -> usize {
        attempts(&self.worker_baselines)
    }

    pub fn prepared_baseline_jobs(&self) -> usize {
        attempts(&self.prepared_baselines)
    }

    /// Every job the phase ran, including worker and prepared baselines.
    fn jobs(&self) -> usize {
        self.jobs_attempted + self.worker_baseline_jobs() + self.prepared_baseline_jobs()
    }

    pub fn diagnostics(&self) -> MutationDiagnostics<'_> {
        MutationDiagnostics::of(&self.outcomes, self.jobs_attempted, self.mutation_wall_ms)
    }

    fn json(self) -> Value {
        let diagnostics = self.diagnostics().json();
        let mut result = json!({"strategy":self.strategy(),
            "complete":self.complete,"planned":self.planned(),
            "killed":self.killed,"survived":self.survived,"countedTimeouts":self.counted_timeouts,
            "score":self.score(),
            "jobsAttempted":self.jobs_attempted,"executionMs":self.execution_ms,
            "workersRequested":self.workers_requested,"workersUsed":self.workers_used,
            "workerBaselineJobs":self.worker_baseline_jobs(),
            "workerPreparationMs":self.worker_preparation_ms,"mutationWallMs":self.mutation_wall_ms,
            "workerCleanupMs":self.worker_cleanup_ms,"completed":self.completed(),
            "notRun":self.not_run(),"unresolved":self.unresolved(),
            "diagnostics":diagnostics,
            "error":self.error,"restorationError":self.restoration_error()});
        let stale_declarations = self.stale_declarations();
        result["outcomes"] = self.outcomes.into_iter().map(MutantOutcome::json).collect();
        result["workerBaselines"] = self
            .worker_baselines
            .into_iter()
            .map(WorkerCheck::json)
            .collect();
        if self.switching {
            result["preparedBaselineJobs"] = json!(attempts(&self.prepared_baselines));
            result["preparedBaselines"] = self
                .prepared_baselines
                .into_iter()
                .map(WorkerCheck::json)
                .collect();
            result["switchPreparationMs"] = json!(self.switch_preparation_ms);
            result["preparedBaselineMs"] = json!(self.prepared_baseline_ms);
        }
        if let Some(operators) = self.operators {
            result["equivalent"] = json!(self.equivalent);
            result["compileErrors"] = json!(self.compile_errors);
            result["staleDeclarations"] = json!(stale_declarations);
            result["enabledOperators"] = json!(operators.enabled);
            result["perOperator"] = json!(
                operators
                    .counts
                    .iter()
                    .map(OperatorCount::json)
                    .collect::<Vec<_>>()
            );
        }
        result
    }
}

// Jobs run for these checks, including browser retries.
fn attempts(checks: &[WorkerCheck]) -> usize {
    checks.iter().map(|check| check.evidence.attempts()).sum()
}

/// The report's `pseudoTesting`: the extreme phase and its findings for
/// the functions it planned.
pub struct PseudoTestingReport {
    pub extreme: MutationReport,
    pub pseudo_tested: usize,
    pub checked: usize,
    pub unknown: usize,
}

impl PseudoTestingReport {
    fn json(self) -> Value {
        let mut result = self.extreme.json();
        // Extreme mutants find pseudo-tested functions; they are not scored.
        result.as_object_mut().unwrap().remove("score");
        result["pseudoTested"] = json!(self.pseudo_tested);
        result["checked"] = json!(self.checked);
        result["unknown"] = json!(self.unknown);
        result
    }
}

/// One operator's row of the report's `perOperator`.
pub struct OperatorCount {
    pub operator: &'static str,
    kind: MutationOperator,
    pub eligible_sites: usize,
    pub excluded_sites: usize,
    pub planned: usize,
    pub equivalent: usize,
    pub compile_errors: usize,
    pub completed: usize,
    pub jobs_attempted: usize,
    execution_ms: f64,
}

impl OperatorCount {
    fn json(&self) -> Value {
        json!({"operator":self.operator,"kind":self.kind,"eligibleSites":self.eligible_sites,
            "excludedSites":self.excluded_sites,"planned":self.planned,
            "equivalent":self.equivalent,"compileErrors":self.compile_errors,
            "completed":self.completed,"jobsAttempted":self.jobs_attempted,
            "executionMs":self.execution_ms})
    }
}

// Prepared once, before the extreme phase, so both phases reuse the copies and
// their baselines instead of copying the project and checking it again.
struct Workers {
    copies: Vec<(CapturedProject, OwnedDirectory)>,
    baselines: Vec<WorkerCheck>,
    ready: bool,
    error: Option<String>,
    preparation_ms: f64,
}

struct MutationContext<'a> {
    facts: &'a [Result<Analysis, String>],
    baselines: &'a [TestState],
    evidence: &'a Path,
    progress: &'a Progress,
    mutant_timeouts: &'a [u64],
}

struct MutantJob<'a> {
    evidence: &'a Path,
    switching: bool,
    mutant_timeouts: &'a [u64],
    stopped: &'a AtomicBool,
}

struct MutationPlan {
    mutants: Vec<Mutant>,
    switching: bool,
    operators: bool,
}

impl MutationPlan {
    fn label(&self) -> &'static str {
        if self.operators {
            "mutation"
        } else {
            "extreme"
        }
    }
}

/// A check of a copy's unchanged or prepared sources before its mutants run:
/// a row of the report's `workerBaselines` or `preparedBaselines`.
struct WorkerCheck {
    setup: String,
    /// Absent for the primary copy's prepared baseline.
    worker: Option<usize>,
    phase: WorkerPhase,
    evidence: CommandEvidence,
}

enum WorkerPhase {
    /// The setup's tests on the copy's unchanged sources. Its time helps set
    /// the setup's mutant limit.
    Baseline,
    /// The setup's typecheck on the copy's unchanged sources, so a mutant's
    /// typecheck failure counts as the mutant's.
    Typecheck,
    /// The setup's tests on sources prepared for switching.
    PreparedBaseline,
}

impl WorkerCheck {
    fn json(self) -> Value {
        let mut row = self.evidence.into_json();
        row["name"] = json!(self.setup);
        if let Some(worker) = self.worker {
            row["worker"] = json!(worker);
        }
        match self.phase {
            WorkerPhase::Baseline => {}
            WorkerPhase::Typecheck => row["phase"] = json!("typecheck"),
            WorkerPhase::PreparedBaseline => row["phase"] = json!("prepared-baseline"),
        }
        row
    }
}

struct MutationPreparation {
    worker_baselines: Vec<WorkerCheck>,
    prepared_baselines: Vec<WorkerCheck>,
    prepared_baseline_ms: Option<f64>,
    switch_preparation_ms: Option<f64>,
    preparation_ms: f64,
    worker_ready: bool,
    worker_limit: usize,
    run_error: Option<String>,
}

struct MutationSchedule {
    executions: Vec<Vec<TestState>>,
    jobs_attempted: usize,
    workers_used: usize,
    scheduling_ms: f64,
    stopped: bool,
    run_error: Option<String>,
}

/// What the compiler findings helper reported, and whether it could be cleaned up.
struct CompilerFindings {
    finding: HelperFindings,
    /// The helper ran as a job and counts as one.
    attempted: bool,
    /// Its process or files may remain, so no later job may start.
    lifecycle_error: Option<String>,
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

    fn json(&self) -> Value {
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
    fn json(&self) -> Value {
        json!({"state":self.state.label(),"error":self.error,"ms":self.ms})
    }
}

/// One setup's findings from the compiler findings helper.
struct HelperFindings {
    strictness: CompilerStrictness,
    inferred_any: InferredAnySummary,
    /// Per-source inferred-any findings, checked when attributed. Null
    /// unless the summary is known.
    sources: Value,
    /// The helper ran and passed every check the setup's typecheck would.
    typechecked: bool,
}

impl HelperFindings {
    fn unknown(error: &str) -> Self {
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

enum MutationKind<'a> {
    Operators { switching: bool },
    Extreme { sources: &'a [SourceAttribution] },
}

#[derive(Clone, Copy)]
enum JobKind<'a> {
    Test,
    // A mutant's test job, stopped at its setup's mutant limit. The flag is
    // set when other workers must not start more jobs.
    Mutant(Duration, &'a AtomicBool),
    Coverage(&'a Path),
    Typecheck,
}

// Reject existing output links before removing stale evidence or reading data.
fn independent_file(path: &Path) -> Result<bool, String> {
    RegularFile::open(path, false)?
        .independent()
        .map_err(|e| e.to_string())
}

pub(super) fn regular_path(root: &Path, path: &Path, missing_ok: bool) -> Result<(), String> {
    validate_path(root)?;
    validate_path(path)?;
    let root_type = fs::symlink_metadata(root)
        .map_err(|e| e.to_string())?
        .file_type();
    if !root_type.is_dir() {
        return Err("captured root is no longer a real directory".into());
    }
    let relative = relative_path(root, path).ok_or("path escapes captured project")?;
    let mut current = root.to_path_buf();
    let components = relative.components().collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err("non-normal path in captured project".into());
        }
        current.push(component.as_os_str());
        let final_component = index + 1 == components.len();
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if is_link(&metadata) || (!final_component && !metadata.is_dir()) {
                    return Err(format!("unsafe path: {}", relative.display()));
                }
                if final_component && (!metadata.is_file() || !independent_file(&current)?) {
                    return Err(format!(
                        "expected independent regular file: {}",
                        relative.display()
                    ));
                }
            }
            Err(error) if missing_ok && error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(());
            }
            Err(error) => return Err(format!("{}: {error}", relative.display())),
        }
    }
    Ok(())
}

fn read_report(root: &Path, path: &Path) -> Result<Value, String> {
    regular_path(root, path, false)?;
    crate::execution::read_json_report(path)
}

fn validate_coverage_report(root: &Path, path: &Path) -> Result<Value, String> {
    let report = read_report(root, path)?;
    let entries = report
        .as_object()
        .ok_or("coverage report must be an Istanbul file map")?;
    let mut normalized = serde_json::Map::new();
    for (name, file) in entries {
        // Validate containment and file identity before normalizing coverage keys. Windows
        // runners can emit an ordinary path for a file Rust canonicalized with a verbatim prefix.
        let Some(entry_path) = file["path"].as_str() else {
            return Err(
                "coverage contains a path outside the captured project or a mismatched file identity".into(),
            );
        };
        validate_path(Path::new(name))?;
        validate_path(Path::new(entry_path))?;
        if !within(root, Path::new(name)) || !same_path_identity(name, entry_path) {
            return Err(
                "coverage contains a path outside the captured project or a mismatched file identity".into(),
            );
        }
        regular_path(root, Path::new(name), false)?;
        // Resolve spelling aliases only after rejecting links and non-normal paths.
        let canonical = fs::canonicalize(name).map_err(|e| e.to_string())?;
        validate_path(&canonical)?;
        let identity = stable_path(&canonical);
        let mut file = file.clone();
        file["path"] = json!(identity);
        if normalized.insert(identity, file).is_some() {
            return Err("coverage contains duplicate normalized file identities".into());
        }
    }
    Ok(Value::Object(normalized))
}

/// Parses a plain `major.minor.patch` version. Prereleases, build metadata and
/// non-canonical numbers such as `024` are rejected.
fn stable_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|part| {
        part.parse::<u32>()
            .ok()
            .filter(|number| number.to_string() == part)
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

const SUPPORTED_VERSIONS_JSON: &str = include_str!("../../../adapters/supported-versions.json");

/// Runner and Node versions Seshat has verified. The Jest adapters read the
/// same file from beside them, so each version is written once.
pub(crate) static SUPPORTED_VERSIONS: LazyLock<SupportedVersions> = LazyLock::new(|| {
    serde_json::from_str(SUPPORTED_VERSIONS_JSON).expect("supported-versions.json is valid")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SupportedVersions {
    jest: String,
    jest_expo: Vec<String>,
    /// `>=minimum <major`, shown as written in messages.
    pub(crate) node: String,
}

impl SupportedVersions {
    fn supports_node(&self, version: [u32; 3]) -> bool {
        let (minimum, below) = self
            .node
            .strip_prefix(">=")
            .and_then(|range| range.split_once(" <"))
            .and_then(|(minimum, below)| {
                Some((stable_version(minimum)?, below.parse::<u32>().ok()?))
            })
            .expect("supported Node range has the form >=x.y.z <major");
        version >= minimum && version[0] < below
    }
}

fn validate_runner_receipt(report: &Value, runner: &Runner, id: &str) -> Result<(), String> {
    if report["version"] != 1 {
        return Err("runner receipt has invalid format version: expected 1".into());
    }
    if report["executionId"] != id {
        return Err("runner receipt has wrong execution identity".into());
    }
    let correct_runner = match runner {
        Runner::Node => report.get("runner").is_none(),
        Runner::Jest => report["runner"] == "jest",
        Runner::Vitest => report["runner"] == "vitest",
    };
    if !correct_runner {
        return Err(format!(
            "runner receipt does not match configured {} runner",
            runner.label()
        ));
    }
    let version = |value: &Value, component: &str, supported: &[String]| {
        let actual = value
            .as_str()
            .ok_or_else(|| format!("runner receipt has missing or invalid {component} version"))?;
        if !supported.iter().any(|version| version == actual) {
            return Err(format!(
                "unsupported {component} version {actual:?}; supported: {}",
                supported.join(", ")
            ));
        }
        Ok(())
    };
    let node = report["node"]
        .as_str()
        .ok_or("runner receipt has missing or invalid Node.js version")?;
    let supported = &*SUPPORTED_VERSIONS;
    let parsed =
        stable_version(node).ok_or("runner receipt has missing or invalid Node.js version")?;
    // Runner receipts and the load observer use the same supported Node range.
    if !supported.supports_node(parsed) {
        return Err(format!(
            "unsupported Node.js version {node:?}; supported: {}",
            supported.node
        ));
    }
    // The adapter uses Vitest internals, so other majors and prereleases stay
    // rejected until they are tested.
    let vitest = |value: &Value, component: &str| {
        let actual = value
            .as_str()
            .ok_or_else(|| format!("runner receipt has missing or invalid {component} version"))?;
        if !matches!(stable_version(actual), Some([5, _, _])) {
            return Err(format!(
                "unsupported {component} version {actual:?}; supported: >=5.0.0 <6"
            ));
        }
        Ok(())
    };
    match runner {
        Runner::Node => Ok(()),
        Runner::Jest => {
            // cwd-resolved versions alone do not establish which runner executed.
            let jest = std::slice::from_ref(&supported.jest);
            version(&report["actual"]["jest"], "Jest", jest)?;
            version(&report["jest"], "cwd Jest", jest)?;
            if report["environment"]["kind"] == "plain" {
                if !matches!(
                    report["environment"]["name"].as_str(),
                    Some("jest-environment-node" | "jest-environment-jsdom")
                ) {
                    return Err("unsupported plain Jest environment".into());
                }
                return version(&report["environment"]["version"], "Jest environment", jest);
            }
            version(
                &report["actual"]["jest-expo"],
                "jest-expo",
                &supported.jest_expo,
            )?;
            version(&report["expo"], "cwd jest-expo", &supported.jest_expo)
        }
        Runner::Vitest => {
            vitest(&report["actual"]["vitest"], "Vitest")?;
            vitest(&report["vitest"], "reported Vitest")?;
            browser_setup(&report["browser"])
        }
    }
}

/// Browser mode was proved with one browser instance and Vitest's default
/// isolation (#293). Node-mode receipts have no `browser` entry.
fn browser_setup(browser: &Value) -> Result<(), String> {
    let projects = match browser {
        Value::Null => return Ok(()),
        Value::Array(projects) => projects,
        _ => return Err("runner receipt has invalid browser projects".into()),
    };
    if projects.len() != 1 {
        return Err(format!(
            "unsupported Vitest browser setup: {} browser instances; supported: 1",
            projects.len()
        ));
    }
    if projects[0]["isolate"] != true {
        return Err(format!(
            "unsupported Vitest browser setup: isolate {}; supported: true",
            projects[0]["isolate"]
        ));
    }
    Ok(())
}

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
    fn of(outcomes: &[MutantOutcome]) -> Self {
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
    fn of(outcomes: &'a [MutantOutcome], jobs: usize, wall_ms: f64) -> Self {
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

    fn json(&self) -> Value {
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

fn operator_counts(
    facts: &[Result<Analysis, String>],
    outcomes: &[MutantOutcome],
) -> Vec<OperatorCount> {
    let mut counts = BTreeMap::new();
    for analysis in facts.iter().flatten() {
        for (&operator, sites) in &analysis.operator_sites {
            let count = counts.entry(operator).or_insert(OperatorCount {
                operator,
                kind: sites.kind,
                eligible_sites: 0,
                excluded_sites: 0,
                planned: 0,
                equivalent: 0,
                compile_errors: 0,
                completed: 0,
                jobs_attempted: 0,
                execution_ms: 0.0,
            });
            count.eligible_sites += sites.eligible;
            count.excluded_sites += sites.excluded;
        }
    }
    for outcome in outcomes {
        let mutant = &outcome.mutant;
        let count = counts.get_mut(mutant.original.as_str()).unwrap();
        count.planned += 1;
        count.equivalent += usize::from(outcome.verdict == Verdict::Equivalent);
        count.compile_errors += usize::from(outcome.verdict == Verdict::CompileError);
        if let Some(ms) = mutant.execution_ms {
            count.completed += 1;
            count.execution_ms += ms;
        }
        count.jobs_attempted += mutant
            .setups
            .iter()
            .filter_map(MutantSetup::jobs_attempted)
            .sum::<usize>();
    }
    counts.into_values().collect()
}

fn version_comparison(actual: Option<&str>, expected: Option<&str>) -> &'static str {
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
fn browser_support(report: Option<&Value>) -> Option<(Value, bool)> {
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
    runner: &'static str,
    /// As the runner's receipt reported it.
    pub node: Option<String>,
    node_declared: Option<String>,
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

    fn json(&self) -> Value {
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

fn attribute_inferred_any(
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
    fn diagnostics(&self, setups: &[SetupCheck], workers_used: Option<usize>) -> Diagnostics {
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

    fn prepare_evidence(&self) -> Result<OwnedDirectory, String> {
        let evidence = OwnedDirectory::create(self.directory.0.parent().unwrap())?;
        for (name, content) in [
            (
                "node-reporter.mjs",
                include_str!("../../../adapters/node-reporter.mjs"),
            ),
            (
                "node-file-coverage.mjs",
                include_str!("../../../adapters/node-file-coverage.mjs"),
            ),
            (
                "coverage-observer.cjs",
                include_str!("../../../adapters/coverage-observer.cjs"),
            ),
            (
                "vitest-reporter.mjs",
                include_str!("../../../adapters/vitest-reporter.mjs"),
            ),
            (
                "vitest-runner.mjs",
                include_str!("../../../adapters/vitest-runner.mjs"),
            ),
            (
                "vitest-browser-plugin.mjs",
                include_str!("../../../adapters/vitest-browser-plugin.mjs"),
            ),
            (
                "vitest-browser-setup.mjs",
                include_str!("../../../adapters/vitest-browser-setup.mjs"),
            ),
            (
                "jest-reporter.cjs",
                include_str!("../../../adapters/jest-reporter.cjs"),
            ),
            (
                "jest-config.cjs",
                include_str!("../../../adapters/jest-config.cjs"),
            ),
            (
                "jest-expo-environment.cjs",
                include_str!("../../../adapters/jest-expo-environment.cjs"),
            ),
            (
                "compiler-strictness.cjs",
                include_str!("../../../adapters/compiler-strictness.cjs"),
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

    fn unchanged(&self) -> Result<(), String> {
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

    fn run_job(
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
        let stopped =
            matches!(kind, JobKind::Mutant(_, stopped) if stopped.load(Ordering::Relaxed));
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
                details: json!({"cancelled":true}),
            });
        }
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
            .env("SESHAT_SOURCES", evidence.join("sources.json"));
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
        if let JobKind::Coverage(path) = kind {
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
            && matches!(kind, JobKind::Coverage(_))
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
        let timeout = match kind {
            JobKind::Mutant(limit, _) => limit,
            _ => Duration::from_millis(setup.timeout_ms),
        };
        let mut job = job::run(&mut command, timeout)?;
        let mut result = json!({});
        let mut runner_receipt = None;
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
        let mut evidence_error = None;
        let mut state = if matches!(kind, JobKind::Typecheck) {
            // A compiler's exit code is validation evidence, never a mutant kill.
            job_failure(&job).unwrap_or(if job.exit == Some(0) {
                TestState::Passed
            } else {
                TestState::ExecutionError
            })
        } else {
            match read_report(evidence, &receipt).and_then(|report| {
                validate_runner_receipt(&report, &setup.runner, id)?;
                Ok(report)
            }) {
                Ok(report) => {
                    let state = classify(
                        match setup.runner {
                            Runner::Node => "node",
                            _ => "observed",
                        },
                        &job,
                        &report,
                    );
                    runner_receipt = Some(report);
                    state
                }
                Err(error) => {
                    evidence_error = Some(error);
                    job_failure(&job).unwrap_or(TestState::ExecutionError)
                }
            }
        };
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

    fn compiler_strictness(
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

    fn replace_source(&mut self, index: usize, replacement: Option<String>) -> Result<(), String> {
        let (relative, original) = &self.sources[index];
        let path = self.directory.0.join(relative);
        RegularFile::open(&path, true)?
            .write(replacement.as_deref().unwrap_or(original).as_bytes())?;
        self.active_edit = replacement.map(|source| (index, source));
        Ok(())
    }

    fn install_prepared_sources(&mut self, prepared: &[String]) -> Result<(), String> {
        if prepared.len() != self.sources.len() {
            return Err("prepared source count differs from captured source scope".into());
        }
        self.unchanged()?;
        for ((relative, _), source) in self.sources.iter().zip(prepared) {
            RegularFile::open(&self.directory.0.join(relative), true)?.write(source.as_bytes())?;
        }
        self.active_edit = None;
        self.active_mutant = None;
        self.prepared_sources = Some(prepared.to_vec());
        self.unchanged()
    }

    fn run_prepared_baselines(
        &self,
        evidence: &Path,
        label: &str,
        worker: Option<usize>,
        progress: &Progress,
    ) -> (Vec<WorkerCheck>, bool) {
        let mut rows = Vec::new();
        let mut ready = true;
        for (index, setup) in self.config.setups.iter().enumerate() {
            if cancellation_signal() != 0 {
                ready = false;
                break;
            }
            let id = format!(
                "{}-{label}-baseline-{index}",
                evidence.file_name().unwrap().to_str().unwrap()
            );
            progress.phase(format_args!("{label} baseline {:?}", setup.name));
            let checked = self
                .run_job(setup, &setup.test, evidence, &id, JobKind::Test)
                .unwrap_or_else(CommandEvidence::error);
            ready &= checked.state == TestState::Passed;
            rows.push(WorkerCheck {
                setup: setup.name.clone(),
                worker,
                phase: WorkerPhase::PreparedBaseline,
                evidence: checked,
            });
            if !ready {
                break;
            }
        }
        (rows, ready)
    }

    fn run_mutant(
        &mut self,
        analysis: &Analysis,
        mutant: &Mutant,
        job: &MutantJob<'_>,
    ) -> MutantExecution {
        let MutantJob {
            evidence,
            switching,
            mutant_timeouts,
            stopped,
        } = *job;
        let started = Instant::now();
        let source_index = mutant.source_index;
        let offset = mutant.offset;
        let runtime = analysis.scopes.iter().any(|scope| {
            !scope.implicit
                && scope.body.start as usize <= offset
                && offset < scope.body.end as usize
        });
        let declared = mutant.declared();
        let selections: Vec<_> = self
            .test_selection
            .iter()
            .map(|evidence| match evidence {
                Ok(evidence) => match evidence.select(&self.directory.0, source_index, runtime) {
                    // A declaration claims no test can detect this mutant. Skipping
                    // uncovered code would accept that claim without any evidence.
                    selection::Selection::NoCoverage if declared => {
                        selection::Selection::Full("declared-equivalent".into())
                    }
                    selection => selection,
                },
                Err(fallback) => selection::Selection::Full(fallback.reason.clone()),
            })
            .collect();
        // Extreme body replacements rarely fit the declared return type, so
        // checking them would hide pseudo-tested functions.
        let check_types = !mutant.extreme()
            && self
                .config
                .setups
                .iter()
                .any(|setup| setup.typecheck_mutants);
        let mut setups: Vec<_> = self
            .config
            .setups
            .iter()
            .map(|setup| MutantSetup::not_run(&setup.name))
            .collect();
        // With no job to run, skip writing and restoring the mutant source.
        if !check_types
            && !selections.is_empty()
            && selections
                .iter()
                .all(|choice| matches!(choice, selection::Selection::NoCoverage))
        {
            for setup in &mut setups {
                setup.tests = MutantTests::NoCoverage;
            }
            return MutantExecution {
                setups,
                execution_ms: started.elapsed().as_secs_f64() * 1000.0,
                preparation_error: None,
                restoration_error: None,
                states: vec![TestState::Passed; self.config.setups.len()],
                jobs: 0,
                can_continue: true,
            };
        }
        let prepared = if switching {
            self.unchanged().and_then(|()| {
                if self.prepared_sources.is_none() {
                    return Err("switching source was not prepared".into());
                }
                self.active_mutant = Some(mutant.id);
                Ok(())
            })
        } else {
            self.unchanged()
                .and_then(|()| {
                    let source = &self.sources[source_index].1;
                    if mutant.extreme() {
                        analysis.replace_extreme(source, mutant.local_id)
                    } else {
                        analysis.replace(source, mutant.local_id)
                    }
                })
                .and_then(|source| self.replace_source(source_index, Some(source)))
        };
        if let Err(error) = prepared {
            return MutantExecution {
                setups,
                execution_ms: started.elapsed().as_secs_f64() * 1000.0,
                preparation_error: Some(error),
                restoration_error: None,
                states: vec![TestState::ExecutionError; self.config.setups.len()],
                jobs: 0,
                can_continue: false,
            };
        }
        let mut states = Vec::new();
        let mut jobs = 0;
        let mut can_continue = true;
        for (index, setup) in self.config.setups.iter().enumerate() {
            if !check_types || !setup.typecheck_mutants {
                continue;
            }
            if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                states = vec![TestState::NotRun; self.config.setups.len()];
                break;
            }
            let id = format!(
                "{}-mutant-{}-{index}-typecheck",
                evidence.file_name().unwrap().to_str().unwrap(),
                mutant.id
            );
            let mut checked = self
                .run_job(
                    setup,
                    setup.typecheck.as_ref().unwrap(),
                    evidence,
                    &id,
                    JobKind::Typecheck,
                )
                .unwrap_or_else(CommandEvidence::error);
            jobs += 1;
            // The original source passed this typecheck, so a clean rejection
            // now is the mutant's doing. Infrastructure failures stay errors.
            if checked.state == TestState::ExecutionError
                && checked
                    .job
                    .as_ref()
                    .is_some_and(|job| job.exit.is_some_and(|exit| exit != 0))
                && checked.can_continue_mutation()
            {
                checked.state = TestState::CompileError;
            }
            let rejected = checked.state != TestState::Passed;
            if rejected {
                can_continue &= checked.can_continue_mutation();
                states = vec![TestState::NotRun; self.config.setups.len()];
                states[index] = checked.state;
            }
            setups[index].typecheck = Some(checked);
            if rejected {
                break;
            }
        }
        // A typecheck rejected the mutant or did not finish, so its tests do not run.
        let skip_tests = !states.is_empty();
        for (index, setup) in self.config.setups.iter().enumerate() {
            if skip_tests {
                break;
            }
            let args = match &selections[index] {
                selection::Selection::Files { command, .. } => command,
                selection::Selection::Full(_) => &setup.test,
                // This setup's tests executed nothing in the source, so the mutant cannot
                // change their result. Other setups' coverage does not alter that.
                selection::Selection::NoCoverage => {
                    setups[index].tests = MutantTests::NoCoverage;
                    states.push(TestState::Passed);
                    continue;
                }
            };
            if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                break;
            }
            let id = format!(
                "{}-{}-{}-{index}",
                evidence.file_name().unwrap().to_str().unwrap(),
                if mutant.extreme() {
                    "extreme"
                } else {
                    "mutant"
                },
                mutant.id
            );
            let mut selection = MutantSelection::Planned(selections[index].clone());
            let jobs_before = jobs;
            // A deadline can count only if the job ran to the derived limit,
            // not when a lower timeoutMs cut it short.
            let at_mutant_limit = mutant_timeouts[index] <= setup.timeout_ms;
            let limit = Duration::from_millis(mutant_timeouts[index].min(setup.timeout_ms));
            let mut observed = self
                .run_job(setup, args, evidence, &id, JobKind::Mutant(limit, stopped))
                .unwrap_or_else(CommandEvidence::error);
            jobs += observed.attempts();
            if let selection::Selection::Files { files, .. } = &selections[index]
                && observed.state != TestState::ExecutionError
                && observed.job_timed_out() == Some(false)
                && observed.can_continue_mutation()
                && !self.test_selection[index].as_ref().unwrap().verifies(
                    &self.directory.0,
                    observed.report().unwrap_or(&Value::Null),
                    files,
                )
            {
                // Never accept a filtered verdict unless the runner confirms the same tests.
                selection = MutantSelection::NotConfirmed {
                    files: files.clone(),
                    attempt: Box::new(observed),
                };
                observed = self
                    .run_job(
                        setup,
                        &setup.test,
                        evidence,
                        &format!("{id}-full"),
                        JobKind::Mutant(limit, stopped),
                    )
                    .unwrap_or_else(CommandEvidence::error);
                jobs += observed.attempts();
            }
            states.push(
                observed.assessment_state(self.config.count_timeouts_as_killed, at_mutant_limit),
            );
            can_continue &= observed.can_continue_mutation();
            let cleanup_failed = observed.cleanup_failed();
            setups[index].tests = MutantTests::Ran {
                evidence: Box::new(observed),
                selection,
                jobs: jobs - jobs_before,
            };
            if cleanup_failed {
                // Preserve pending setup rows and prevent other workers starting more jobs.
                stopped.store(true, Ordering::Relaxed);
                break;
            }
        }
        // Restore after every outcome, but never follow a rewritten source link.
        let restoration_error = if switching {
            self.active_mutant = None;
            self.unchanged().err()
        } else {
            self.replace_source(source_index, None)
                .and_then(|()| self.unchanged())
                .err()
        };
        MutantExecution {
            setups,
            execution_ms: started.elapsed().as_secs_f64() * 1000.0,
            preparation_error: None,
            restoration_error,
            states,
            jobs,
            can_continue,
        }
    }

    fn prepare_workers(&self, limit: usize, progress: &Progress) -> Workers {
        progress.phase(format_args!(
            "worker preparation: {limit} worker(s), {} requested",
            self.config.workers
        ));
        let started = Instant::now();
        let mut workers = Workers {
            copies: Vec::new(),
            baselines: Vec::new(),
            ready: true,
            error: None,
            preparation_ms: 0.0,
        };
        for worker_id in 1..limit {
            progress.phase(format_args!("preparing worker {worker_id}"));
            let prepared = (|| {
                self.unchanged()?;
                let worker = self.copy_worker()?;
                let receipts = worker.prepare_evidence()?;
                Ok::<_, String>((worker, receipts))
            })();
            let (worker, receipts) = match prepared {
                Ok(prepared) => prepared,
                Err(error) => {
                    workers.error = Some(error);
                    workers.ready = false;
                    break;
                }
            };
            for (index, setup) in worker.config.setups.iter().enumerate() {
                if cancellation_signal() != 0 {
                    workers.ready = false;
                    break;
                }
                let id = format!(
                    "{}-worker-{worker_id}-baseline-{index}",
                    receipts.0.file_name().unwrap().to_str().unwrap()
                );
                progress.phase(format_args!("worker {worker_id} baseline {:?}", setup.name));
                // A mutant typecheck failure counts as the mutant's only if this
                // copy's unchanged source passes the same command.
                let typecheck = setup
                    .typecheck
                    .as_ref()
                    .filter(|_| setup.typecheck_mutants)
                    .map(|args| (args, JobKind::Typecheck, WorkerPhase::Typecheck));
                for (args, kind, phase) in typecheck.into_iter().chain([(
                    &setup.test,
                    JobKind::Test,
                    WorkerPhase::Baseline,
                )]) {
                    let job_id = match phase {
                        WorkerPhase::Typecheck => format!("{id}-typecheck"),
                        _ => id.clone(),
                    };
                    let checked = worker
                        .run_job(setup, args, &receipts.0, &job_id, kind)
                        .unwrap_or_else(CommandEvidence::error);
                    workers.ready &= checked.state == TestState::Passed;
                    workers.baselines.push(WorkerCheck {
                        setup: setup.name.clone(),
                        worker: Some(worker_id),
                        phase,
                        evidence: checked,
                    });
                    if !workers.ready {
                        break;
                    }
                }
                if !workers.ready {
                    break;
                }
            }
            workers.copies.push((worker, receipts));
            if !workers.ready {
                break;
            }
        }
        workers.preparation_ms = started.elapsed().as_secs_f64() * 1000.0;
        workers
    }

    fn plan_mutation(
        &self,
        facts: &[Result<Analysis, String>],
        kind: MutationKind<'_>,
    ) -> MutationPlan {
        let (switching, extreme_sources) = match kind {
            MutationKind::Operators { switching } => (switching, None),
            MutationKind::Extreme { sources } => (false, Some(sources)),
        };
        let mut mutants = Vec::new();
        let mut plan = |source_index: usize,
                        local_id: usize,
                        offset: usize,
                        original: &str,
                        replacement: &'static str,
                        kind: MutantKind| {
            mutants.push(Mutant {
                id: mutants.len(),
                source_index,
                local_id,
                path: stable_path(&self.sources[source_index].0),
                offset,
                original: original.into(),
                replacement,
                kind,
                setups: self
                    .config
                    .setups
                    .iter()
                    .map(|setup| MutantSetup::not_run(&setup.name))
                    .collect(),
                execution_ms: None,
                preparation_error: None,
                restoration_error: None,
            });
        };
        for (source_index, fact) in facts.iter().enumerate() {
            if let Ok(analysis) = fact {
                if let Some(sources) = extreme_sources {
                    let functions = &sources[source_index].result.as_ref().unwrap().functions;
                    for (index, scope) in analysis.scopes.iter().enumerate() {
                        let function = &functions[index];
                        if matches!(function.pseudo_test, Some(PseudoTest::NotApplicable(_))) {
                            continue;
                        }
                        let body = scope.body.start as usize..scope.body.end as usize;
                        plan(
                            source_index,
                            index,
                            body.start,
                            &self.sources[source_index].1[body],
                            analysis.extreme_body(scope),
                            MutantKind::Extreme {
                                name: scope.name.clone(),
                                start: scope.span.start,
                                coverage: function.coverage,
                            },
                        );
                    }
                    continue;
                }
                for operator in &analysis.operators {
                    for (alternative, replacement) in operator.replacements.iter().enumerate() {
                        let local_id = operator.first_id + alternative;
                        let equivalence = analysis
                            .equivalences
                            .iter()
                            .find(|declaration| declaration.local_id == Some(local_id))
                            .map(|declaration| Equivalence {
                                start: declaration.start,
                                end: declaration.end,
                                reason: declaration.reason.clone(),
                            });
                        plan(
                            source_index,
                            local_id,
                            operator.offset,
                            operator.original,
                            replacement,
                            MutantKind::Operator {
                                operator: operator.kind,
                                equivalence,
                            },
                        );
                    }
                }
            }
        }
        MutationPlan {
            mutants,
            switching,
            operators: extreme_sources.is_none(),
        }
    }

    fn prepare_mutation(
        &mut self,
        context: &MutationContext<'_>,
        plan: &MutationPlan,
        ready: bool,
        workers: &mut Workers,
    ) -> MutationPreparation {
        let MutationContext {
            facts,
            evidence,
            progress,
            ..
        } = *context;
        let MutationPlan {
            mutants: plan,
            switching,
            operators,
        } = plan;
        let (switching, operators) = (*switching, *operators);
        // The operator phase reports the shared workers once, in the stable
        // mutation section, and closes them after the last phase.
        let mut run_error = if operators {
            workers.error.take()
        } else {
            None
        };
        let switch_preparation_started =
            (switching && ready && !plan.is_empty()).then(Instant::now);
        let prepared_sources = if switching && ready && !plan.is_empty() {
            let mut offset = 0;
            let prepared = facts
                .iter()
                .enumerate()
                .map(|(source_index, fact)| {
                    let analysis = fact.as_ref().map_err(Clone::clone)?;
                    let source = &self.sources[source_index].1;
                    let transformed = analysis.switched_with_offset(source, offset)?;
                    offset += analysis.count();
                    Ok::<_, String>(transformed)
                })
                .collect::<Result<Vec<_>, _>>();
            match prepared {
                Ok(sources) => Some(sources),
                Err(error) => {
                    run_error.get_or_insert(error);
                    None
                }
            }
        } else {
            None
        };
        let worker_limit = self.config.workers.min(plan.len());
        let preparation_started = Instant::now();
        let mut worker_baselines = if operators {
            std::mem::take(&mut workers.baselines)
        } else {
            Vec::new()
        };
        let mut prepared_baselines = Vec::new();
        let mut prepared_baseline_ms = None;
        let mut worker_ready =
            ready && (!switching || plan.is_empty() || prepared_sources.is_some());
        if switching
            && worker_ready
            && !plan.is_empty()
            && let Some(sources) = &prepared_sources
        {
            for (worker_id, (worker, receipts)) in (1..worker_limit).zip(&mut workers.copies) {
                if let Err(error) = worker.install_prepared_sources(sources) {
                    run_error.get_or_insert(error);
                    worker_ready = false;
                    break;
                }
                let (rows, ready) = worker.run_prepared_baselines(
                    &receipts.0,
                    &format!("worker-{worker_id}-prepared"),
                    Some(worker_id),
                    progress,
                );
                worker_ready &= ready;
                worker_baselines.extend(rows);
                if !worker_ready {
                    break;
                }
            }
        }
        if switching
            && worker_ready
            && !plan.is_empty()
            && let Some(sources) = &prepared_sources
        {
            if let Err(error) = self.install_prepared_sources(sources) {
                run_error.get_or_insert(error);
                worker_ready = false;
            } else {
                let prepared_baseline_started = Instant::now();
                let (rows, ready) =
                    self.run_prepared_baselines(evidence, "primary", None, progress);
                worker_ready &= ready;
                prepared_baselines = rows;
                prepared_baseline_ms =
                    Some(prepared_baseline_started.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let switch_preparation_ms =
            switch_preparation_started.map(|started| started.elapsed().as_secs_f64() * 1000.0);
        let mut preparation_ms = preparation_started.elapsed().as_secs_f64() * 1000.0;
        if operators {
            preparation_ms += workers.preparation_ms;
        }
        MutationPreparation {
            worker_baselines,
            prepared_baselines,
            prepared_baseline_ms,
            switch_preparation_ms,
            preparation_ms,
            worker_ready,
            worker_limit,
            run_error,
        }
    }

    fn schedule_mutation(
        &mut self,
        context: &MutationContext<'_>,
        plan: &mut MutationPlan,
        preparation: &mut MutationPreparation,
        workers: &mut Workers,
    ) -> MutationSchedule {
        let MutationContext {
            facts,
            evidence,
            progress,
            mutant_timeouts,
            ..
        } = *context;
        let label = plan.label();
        let switching = plan.switching;
        let mutants = &plan.mutants;
        let mut executions = vec![Vec::new(); mutants.len()];
        let mut jobs_attempted = 0;
        let worker_ready = preparation.worker_ready;
        let worker_limit = preparation.worker_limit;
        let mut run_error = preparation.run_error.take();
        let next = AtomicUsize::new(0);
        let stopped = AtomicBool::new(!worker_ready);
        let setup_count = self.config.setups.len();
        let workers_used = if worker_ready && cancellation_signal() == 0 {
            worker_limit
        } else {
            0
        };
        let scheduling_started = Instant::now();
        progress.phase(format_args!(
            "{label}: {} worker(s) used, {} planned",
            workers_used,
            mutants.len()
        ));
        let live = Mutex::new(MutationProgress::default());
        if workers_used > 0 {
            let run_worker = |project: &mut CapturedProject, receipts: &Path| {
                let mut finished = Vec::new();
                while !stopped.load(Ordering::Relaxed) && cancellation_signal() == 0 {
                    let id = next.fetch_add(1, Ordering::Relaxed);
                    let Some(mutant) = mutants.get(id) else {
                        break;
                    };
                    if stopped.load(Ordering::Relaxed) || cancellation_signal() != 0 {
                        break;
                    }
                    if progress.enabled {
                        live.lock().unwrap_or_else(|e| e.into_inner()).update(
                            progress,
                            mutants.len(),
                            false,
                            &[],
                            setup_count,
                            label,
                        );
                    }
                    let result = project.run_mutant(
                        facts[mutant.source_index].as_ref().unwrap(),
                        mutant,
                        &MutantJob {
                            evidence: receipts,
                            switching,
                            mutant_timeouts,
                            stopped: &stopped,
                        },
                    );
                    if progress.enabled {
                        live.lock().unwrap_or_else(|e| e.into_inner()).update(
                            progress,
                            mutants.len(),
                            true,
                            &result.states,
                            setup_count,
                            label,
                        );
                    }
                    if result.restoration_error.is_some() || !result.can_continue {
                        stopped.store(true, Ordering::Relaxed);
                    }
                    finished.push((id, result));
                }
                finished
            };
            let finished = thread::scope(|scope| {
                let mut handles = Vec::new();
                for (worker, receipts) in workers.copies.iter_mut().take(workers_used - 1) {
                    let run_worker = &run_worker;
                    match thread::Builder::new()
                        .spawn_scoped(scope, move || run_worker(worker, &receipts.0))
                    {
                        Ok(handle) => handles.push(handle),
                        Err(error) => {
                            stopped.store(true, Ordering::Relaxed);
                            run_error.get_or_insert(format!("start worker: {error}"));
                            break;
                        }
                    }
                }
                let mut finished = run_worker(self, evidence);
                for handle in handles {
                    match handle.join() {
                        Ok(results) => finished.extend(results),
                        Err(_) => {
                            run_error.get_or_insert("mutation worker panicked".into());
                        }
                    }
                }
                finished
            });
            for (id, mut result) in finished {
                executions[id] = std::mem::take(&mut result.states);
                jobs_attempted += result.jobs;
                if let Some(error) = &result.restoration_error {
                    run_error.get_or_insert_with(|| error.clone());
                }
                plan.mutants[id].record(result);
            }
        }
        let scheduling_ms = scheduling_started.elapsed().as_secs_f64() * 1000.0;
        MutationSchedule {
            executions,
            jobs_attempted,
            workers_used,
            scheduling_ms,
            stopped: stopped.load(Ordering::Relaxed),
            run_error,
        }
    }

    fn summarize_mutation(
        &self,
        context: &MutationContext<'_>,
        plan: MutationPlan,
        preparation: MutationPreparation,
        schedule: MutationSchedule,
        workers: &mut Workers,
        started: Instant,
    ) -> (MutationReport, bool) {
        let MutationContext {
            facts,
            baselines,
            progress,
            ..
        } = *context;
        let label = plan.label();
        let MutationPlan {
            mutants,
            switching,
            operators,
        } = plan;
        let MutationPreparation {
            worker_baselines,
            prepared_baselines,
            prepared_baseline_ms,
            switch_preparation_ms,
            preparation_ms,
            worker_ready,
            ..
        } = preparation;
        let MutationSchedule {
            executions,
            jobs_attempted,
            workers_used,
            scheduling_ms,
            stopped,
            mut run_error,
        } = schedule;
        let cleanup_started = Instant::now();
        if operators {
            for (worker, receipts) in workers.copies.drain(..) {
                for directory in [receipts, worker.directory] {
                    if let Err(error) = directory.close() {
                        run_error.get_or_insert(error);
                    }
                }
            }
        }
        let cleanup_ms = cleanup_started.elapsed().as_secs_f64() * 1000.0;
        let planned = mutants.len();
        let declared: Vec<_> = mutants.iter().map(Mutant::declared).collect();
        let assessed = assessment::mutation(baselines, planned, &executions, &declared);
        let outcomes: Vec<_> = mutants
            .into_iter()
            .zip(assessed.outcomes)
            .map(|(mutant, verdict)| MutantOutcome { mutant, verdict })
            .collect();
        let operators = operators.then(|| OperatorSummary {
            enabled: self.config.mutation_operators.clone(),
            counts: operator_counts(facts, &outcomes),
        });
        let can_continue =
            worker_ready && !stopped && run_error.is_none() && cancellation_signal() == 0;
        let report = MutationReport {
            switching,
            complete: worker_ready
                && assessed.complete
                && run_error.is_none()
                && cancellation_signal() == 0,
            killed: assessed.killed,
            survived: assessed.survived,
            counted_timeouts: assessed.counted_timeouts,
            equivalent: assessed.equivalent,
            compile_errors: assessed.compile_errors,
            score: assessed.score,
            outcomes,
            jobs_attempted,
            execution_ms: started.elapsed().as_secs_f64() * 1000.0,
            workers_requested: self.config.workers,
            workers_used,
            worker_baselines,
            worker_preparation_ms: preparation_ms,
            mutation_wall_ms: scheduling_ms,
            worker_cleanup_ms: cleanup_ms,
            error: run_error,
            prepared_baselines,
            switch_preparation_ms,
            prepared_baseline_ms,
            operators,
        };
        let completed = report.completed();
        let unresolved = report.unresolved();
        let breakdown = UnresolvedBreakdown::of(&report.outcomes);
        progress.phase(format_args!(
            "{label} finished: completed {}/{}, running 0, not run {}, resolved {}, unresolved {} (timed-out {}, execution-error {}, cancelled {}, not-run {}, unassessed {})",
            completed,
            planned,
            report.not_run(),
            planned - unresolved,
            unresolved,
            breakdown.timed_out - assessed.counted_timeouts,
            breakdown.execution_errors,
            breakdown.cancelled,
            breakdown.not_run,
            breakdown.unassessed
        ));
        if assessed.counted_timeouts > 0 {
            progress.phase(format_args!(
                "{label}: {} timeouts counted as killed",
                assessed.counted_timeouts
            ));
        }
        (report, can_continue)
    }

    fn mutate(
        &mut self,
        context: &MutationContext<'_>,
        ready: bool,
        kind: MutationKind<'_>,
        workers: &mut Workers,
    ) -> (MutationReport, bool) {
        let started = Instant::now();
        let mut plan = self.plan_mutation(context.facts, kind);
        let mut preparation = self.prepare_mutation(context, &plan, ready, workers);
        let schedule = self.schedule_mutation(context, &mut plan, &mut preparation, workers);
        self.summarize_mutation(context, plan, preparation, schedule, workers, started)
    }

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
mod tests {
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
    fn zero_coverage_setup_resolves_before_a_stop() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        let mut second = captured.config.setups[0].clone();
        second.name = "second".into();
        captured.config.setups.push(second);
        captured.test_selection = vec![
            Ok(selection::SetupEvidence::unexecuted(1)),
            Err("disabled".into()),
        ];
        let facts = first_source_facts(&captured);
        let mutant = first_operator_mutant(&captured, &facts);
        // A stop before the second setup's job must keep the first setup's verified skip.
        let result = captured.run_mutant(
            facts[0].as_ref().unwrap(),
            &mutant,
            &MutantJob {
                evidence: Path::new("receipts"),
                switching: false,
                mutant_timeouts: &[],
                stopped: &AtomicBool::new(true),
            },
        );
        assert_eq!(result.states, [TestState::Passed]);
        assert_eq!(result.jobs, 0);
        assert!(result.restoration_error.is_none());
        let rows: Vec<_> = result.setups.into_iter().map(MutantSetup::json).collect();
        assert_eq!(rows[0]["state"], "no-coverage");
        assert_eq!(rows[0]["jobsAttempted"], 0);
        assert_eq!(rows[1]["state"], "not-run");
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn declared_zero_coverage_mutants_still_run_their_tests() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured
            .sources
            .retain(|(path, _)| path == Path::new("src/calc.ts"));
        captured.config.setups[0].test = vec![
            "node".into(),
            "-e".into(),
            r#"
            require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node,
                complete:true, passed:1, failed:0, errors:0}));
        "#
            .into(),
        ];
        captured.test_selection = vec![Ok(selection::SetupEvidence::unexecuted(1))];
        let facts = first_source_facts(&captured);
        let evidence = captured.prepare_evidence().unwrap();
        for (declared, jobs, selection) in [
            (
                false,
                0,
                json!({"mode":"no-coverage","reason":"verified-zero-coverage"}),
            ),
            (
                true,
                1,
                json!({"mode":"full","reason":"declared-equivalent"}),
            ),
        ] {
            let mut mutant = first_operator_mutant(&captured, &facts);
            if let MutantKind::Operator { equivalence, .. } = &mut mutant.kind {
                *equivalence = declared.then(|| Equivalence {
                    start: 0,
                    end: 1,
                    reason: "r".into(),
                });
            }
            let mut result = captured.run_mutant(
                facts[0].as_ref().unwrap(),
                &mutant,
                &MutantJob {
                    evidence: &evidence.0,
                    switching: false,
                    mutant_timeouts: &[30_000],
                    stopped: &AtomicBool::new(false),
                },
            );
            assert_eq!(result.states, [TestState::Passed]);
            assert!(result.restoration_error.is_none());
            let row = result.setups.remove(0).json();
            assert_eq!(result.jobs, jobs, "{row}");
            assert_eq!(row["selection"], selection);
        }
        evidence.close().unwrap();
        drop(captured);
        fixture.assert_clean();
    }

    fn first_source_facts(captured: &CapturedProject) -> Vec<Result<Analysis, String>> {
        let (path, source) = &captured.sources[0];
        vec![Analysis::inspect(&stable_path(path), source)]
    }

    // The planner's first operator mutant, as the scheduler would run it.
    fn first_operator_mutant(
        captured: &CapturedProject,
        facts: &[Result<Analysis, String>],
    ) -> Mutant {
        captured
            .plan_mutation(facts, MutationKind::Operators { switching: false })
            .mutants
            .remove(0)
    }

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
            (r#"{"state":"known","inferredAny":[1]}"#, ""),
        ] {
            let fixture = super::super::tests::Fixture::new();
            let typecheck = stub_typescript(&fixture.project, receipt);
            let mut captured = fixture.capture().unwrap();
            captured.config.setups[0].typecheck = Some(typecheck);
            let result = captured.assess(AssessmentMode::Crap, false).unwrap();
            let setup = &result["setups"][0];
            assert_eq!(setup["inferredAny"]["state"], "unknown", "{result}");
            if !error.is_empty() {
                assert_eq!(setup["compilerStrictness"]["state"], "unknown");
                assert_eq!(setup["compilerStrictness"]["error"], error);
                // A rejected receipt still keeps the job that wrote it.
                assert_eq!(setup["compilerStrictness"]["job"]["exit"], 0);
            }
            fixture.assert_clean();
        }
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
    fn mutation_plan_preserves_analysis_ids_and_report_metadata() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        captured.sources = vec![
            (
                "src/first.ts".into(),
                "export const first = (a: number, b: number) => [(a < b), (a === b)];".into(),
            ),
            ("src/broken.ts".into(), "export const broken = ;".into()),
            (
                "src/second.ts".into(),
                "export function second(a: number) { return a > 0; } boot();".into(),
            ),
        ];
        let facts: Vec<_> = captured
            .sources
            .iter()
            .map(|(path, source)| Analysis::inspect(&stable_path(path), source))
            .collect();
        assert!(facts[1].is_err());
        let progress = Progress {
            enabled: false,
            started: Instant::now(),
        };
        let mut workers = captured.prepare_workers(0, &progress);
        let (result, _) = captured.mutate(
            &MutationContext {
                facts: &facts,
                baselines: &[TestState::Passed],
                evidence: Path::new("unused"),
                progress: &progress,
                mutant_timeouts: &[],
            },
            false,
            MutationKind::Operators { switching: false },
            &mut workers,
        );
        let result = result.json();
        assert_eq!(result["planned"], 5);
        assert_eq!(result["jobsAttempted"], 0);
        assert_eq!(
            result["enabledOperators"],
            json!(default_mutation_operators())
        );
        assert_eq!(
            result["perOperator"],
            json!([
                {"operator":"<","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":2,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
                {"operator":"===","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":1,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
                {"operator":">","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":2,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
                {"operator":"expression-statement","kind":"statement","eligibleSites":0,"excludedSites":1,"planned":0,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0}
            ])
        );
        let outcomes = result["outcomes"].as_array().unwrap();
        for (id, (source_index, local_id)) in [(0, 0), (0, 1), (0, 2), (2, 0), (2, 1)]
            .into_iter()
            .enumerate()
        {
            let row = &outcomes[id];
            let definition = &facts[source_index].as_ref().unwrap().json()["mutants"][local_id];
            assert_eq!(row["id"], id);
            assert_eq!(row["localId"], local_id);
            assert_eq!(row["path"], stable_path(&captured.sources[source_index].0));
            for key in ["kind", "offset", "original", "replacement"] {
                assert_eq!(row[key], definition[key], "mutant {id}: {key}");
            }
            assert_eq!(row["setups"], json!([{"name":"unit","state":"not-run"}]));
            assert_eq!(row["verdict"], "not-run");
        }
        drop(captured);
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
    fn mutation_restoration_rejects_concurrent_path_swaps() {
        for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
            let fixture = super::super::tests::Fixture::new();
            let mut captured = fixture.capture().unwrap();
            let index = captured
                .sources
                .iter()
                .position(|(path, _)| path == Path::new("src/calc.ts"))
                .unwrap();
            captured
                .replace_source(index, Some("mutated".into()))
                .unwrap();
            let outside = fixture._directory.0.join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("calc.ts"), "outside original").unwrap();
            let path = captured.directory.0.join("src/calc.ts");
            super::super::tests::swap_during_io(
                &path,
                &if parent {
                    outside.clone()
                } else {
                    outside.join("calc.ts")
                },
                parent,
                opened,
            );
            let _ = captured.replace_source(index, None);
            assert_eq!(
                fs::read_to_string(outside.join("calc.ts")).unwrap(),
                "outside original",
                "restoration overwrote outside file"
            );
            assert!(
                FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
                "swap hook did not run"
            );
            drop(captured);
            fixture.assert_clean();
        }
    }

    #[test]
    fn restoration_checks_link_count_on_the_opened_file() {
        let fixture = super::super::tests::Fixture::new();
        let mut captured = fixture.capture().unwrap();
        let path = captured.directory.0.join(&captured.sources[0].0);
        let outside = fixture._directory.0.join("outside.ts");
        fs::write(&outside, "outside original").unwrap();
        let swapped_path = path.clone();
        let target = outside.clone();
        FILE_IO_HOOK.with(|slot| {
            *slot.borrow_mut() = Some((
                fs::canonicalize(&path).unwrap(),
                false,
                Box::new(move || {
                    fs::remove_file(&swapped_path).unwrap();
                    fs::hard_link(target, swapped_path).unwrap();
                }),
            ));
        });
        assert!(captured.replace_source(0, None).is_err());
        assert_eq!(fs::read_to_string(outside).unwrap(), "outside original");
        assert!(FILE_IO_HOOK.with(|slot| slot.borrow().is_none()));
        drop(captured);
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

    #[cfg(unix)]
    #[test]
    fn report_paths_reject_non_utf8_before_reading() {
        use std::os::unix::ffi::OsStringExt;
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let path = directory
            .0
            .join(std::ffi::OsString::from_vec(b"report-\xff.json".to_vec()));
        // Reject before lookup, including on filesystems that cannot create this name.
        assert!(
            validate_coverage_report(&directory.0, &path)
                .unwrap_err()
                .contains("not valid UTF-8")
        );
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_rejects_verbatim_only_file_identity() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = fs::canonicalize(&directory.0).unwrap();
        let source = root.join("NUL.ts");
        fs::write(&source, "export const value = 1;").unwrap();
        let raw = source.to_str().unwrap();
        let report = root.join("coverage.json");
        fs::write(
            &report,
            serde_json::to_vec(&json!({(raw): {"path": raw}})).unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(&root, &report)
                .unwrap_err()
                .contains("ordinary Windows path")
        );
        fs::remove_file(source).unwrap();
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_normalizes_validated_file_identities() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy().into_owned();
        let dotted = root
            .join("src/./subject 🎸.ts")
            .to_string_lossy()
            .into_owned();
        let mut aliases = vec![raw.clone(), dotted];
        if cfg!(windows) {
            aliases.push(raw.replace('\\', "/"));
            aliases.push(raw.to_ascii_uppercase());
            aliases.push(format!(r"\\?\{}", comparable_path(&source).display()));
        }
        let report_path = root.join("coverage.json");
        let identity = stable_path(&fs::canonicalize(&source).unwrap());
        for alias in aliases {
            fs::write(
                &report_path,
                serde_json::to_vec(&json!({(alias.clone()): {"path": alias}})).unwrap(),
            )
            .unwrap();
            let normalized = validate_coverage_report(root, &report_path).unwrap();
            assert_eq!(normalized.get(&identity).unwrap()["path"], identity);
        }
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_relative_escaping_and_linked_sources() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/subject.ts");
        fs::write(&source, "export const value = 1;\n").unwrap();
        create_link(Path::new("src/subject.ts"), root.join("linked.ts")).unwrap();
        create_link(Path::new("src"), root.join("linked-parent")).unwrap();
        fs::hard_link(&source, root.join("hard.ts")).unwrap();
        let report_path = root.join("coverage.json");
        for path in [
            PathBuf::from("src/subject.ts"),
            root.join("../outside.ts"),
            root.join("src/../src/subject.ts"),
            root.join("linked.ts"),
            root.join("linked-parent/subject.ts"),
            root.join("hard.ts"),
        ] {
            let name = path.to_string_lossy();
            fs::write(
                &report_path,
                serde_json::to_vec(&json!({
                    (name.as_ref()): {"path": name}
                }))
                .unwrap(),
            )
            .unwrap();
            assert!(
                validate_coverage_report(root, &report_path).is_err(),
                "{}",
                path.display()
            );
        }
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_dotted_alias_collisions() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/subject.ts");
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy();
        let alias = root.join("src/./subject.ts");
        let alias = alias.to_string_lossy();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({
                (raw.as_ref()): {"path": raw}, (alias.as_ref()): {"path": alias}
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(root, &report_path)
                .unwrap_err()
                .contains("duplicate normalized")
        );
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_mismatched_file_identity() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject.ts");
        let other = root.join("src").join("other.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        fs::write(&other, "export const value = 2;\n").unwrap();
        let source_path = source.to_string_lossy().into_owned();
        let other_path = other.to_string_lossy().into_owned();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({(source_path): {"path": other_path}})).unwrap(),
        )
        .unwrap();
        let error = validate_coverage_report(root, &report_path).unwrap_err();
        assert!(error.contains("mismatched file identity"));
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_report_accepts_runner_paths_without_verbatim_prefix() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let root_verbatim = PathBuf::from(format!(r"\\?\{}", root.display()));
        let raw = source.to_string_lossy().into_owned();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({(raw.clone()): {"path": raw.clone()}})).unwrap(),
        )
        .unwrap();
        let normalized = validate_coverage_report(&root_verbatim, &report_path).unwrap();
        let identity = stable_path(&fs::canonicalize(&source).unwrap());
        assert_eq!(normalized.get(&identity).unwrap()["path"], identity);
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_report_rejects_colliding_normalized_identities() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy().into_owned();
        let slash = raw.replace('\\', "/");
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({
                (raw.clone()): {"path": raw},
                (slash.clone()): {"path": slash},
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(root, &report_path)
                .unwrap_err()
                .contains("duplicate normalized")
        );
        directory.close().unwrap();
    }

    #[test]
    fn plain_jest_receipts_require_verified_environment_versions() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0",
            "runner":"jest","jest":"29.7.0","actual":{"jest":"29.7.0"},
            "environment":{"kind":"plain","name":"jest-environment-node","version":"29.7.0"}});
        for name in ["jest-environment-node", "jest-environment-jsdom"] {
            let mut receipt = base.clone();
            receipt["environment"]["name"] = json!(name);
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_ok());
        }
        for (field, value) in [
            ("kind", json!("custom")),
            ("name", json!("custom")),
            ("version", json!("30.0.0")),
            ("version", json!("29.7.0-rc.1")),
            ("version", Value::Null),
        ] {
            let mut receipt = base.clone();
            receipt["environment"][field] = value;
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_err());
        }
        for field in ["jest", "actual"] {
            let mut receipt = base.clone();
            receipt[field] = Value::Null;
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_err());
        }
    }

    #[test]
    fn jest_expo_receipts_accept_only_verified_versions() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0",
            "runner":"jest","jest":"29.7.0","expo":"57.0.5",
            "actual":{"jest":"29.7.0","jest-expo":"57.0.5"}});
        for version in ["57.0.5", "57.0.6"] {
            let mut receipt = base.clone();
            receipt["actual"]["jest-expo"] = json!(version);
            receipt["expo"] = json!(version);
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Jest, "current"),
                Ok(())
            );
        }
        for version in [
            "57.0.4",
            "57.0.7",
            "57.1.0",
            "58.0.0",
            "57.0.6-rc.1",
            "57.0.6+build",
            "057.0.6",
            "57.0",
            "",
        ] {
            for actual in [true, false] {
                let mut receipt = base.clone();
                let component = if actual {
                    receipt["actual"]["jest-expo"] = json!(version);
                    "jest-expo"
                } else {
                    receipt["expo"] = json!(version);
                    "cwd jest-expo"
                };
                assert_eq!(
                    validate_runner_receipt(&receipt, &Runner::Jest, "current").unwrap_err(),
                    format!(
                        "unsupported {component} version {version:?}; supported: 57.0.5, 57.0.6"
                    )
                );
            }
        }
        for actual in [true, false] {
            let mut receipt = base.clone();
            let component = if actual {
                receipt["actual"]["jest-expo"] = Value::Null;
                "jest-expo"
            } else {
                receipt["expo"] = Value::Null;
                "cwd jest-expo"
            };
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Jest, "current").unwrap_err(),
                format!("runner receipt has missing or invalid {component} version")
            );
        }
    }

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
    fn receipt_versions_preserve_identity_and_format_validation() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0"});
        for node in ["24.20.0", "24.20.1", "24.21.0", "24.22.0", "24.99.99"] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert!(validate_runner_receipt(&receipt, &Runner::Node, "current").is_ok());
            for (runner, fields) in [
                (
                    Runner::Jest,
                    json!({"runner":"jest","jest":"29.7.0","expo":"57.0.5",
                    "actual":{"jest":"29.7.0","jest-expo":"57.0.5"}}),
                ),
                (
                    Runner::Vitest,
                    json!({"runner":"vitest","vitest":"5.0.0","actual":{"vitest":"5.0.0"}}),
                ),
            ] {
                let mut observed = receipt.clone();
                observed
                    .as_object_mut()
                    .unwrap()
                    .extend(fields.as_object().unwrap().clone());
                assert!(validate_runner_receipt(&observed, &runner, "current").is_ok());
                let package = if matches!(runner, Runner::Jest) {
                    "jest"
                } else {
                    "vitest"
                };
                observed["actual"][package] = json!("99.0.0");
                let error = validate_runner_receipt(&observed, &runner, "current").unwrap_err();
                assert!(
                    error.contains("99.0.0") && error.contains("supported:"),
                    "{error}"
                );
                observed["actual"][package] = Value::Null;
                assert!(
                    validate_runner_receipt(&observed, &runner, "current")
                        .unwrap_err()
                        .contains("missing or invalid")
                );
            }
        }
        for node in ["23.99.0", "24.19.99", "25.0.0"] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Node, "current").unwrap_err(),
                format!("unsupported Node.js version {node:?}; supported: >=24.20.0 <25")
            );
        }
        let vitest = |actual: &str, reported: &str| {
            let mut receipt = base.clone();
            receipt["runner"] = json!("vitest");
            receipt["vitest"] = json!(reported);
            receipt["actual"] = json!({"vitest":actual});
            validate_runner_receipt(&receipt, &Runner::Vitest, "current")
        };
        for version in ["5.0.0", "5.0.3", "5.1.0", "5.99.99"] {
            assert!(vitest(version, version).is_ok(), "{version}");
        }
        for version in ["4.1.11", "6.0.0", "5.1.0-beta.1", "5.0", "05.0.0", ""] {
            assert_eq!(
                vitest(version, "5.0.0").unwrap_err(),
                format!("unsupported Vitest version {version:?}; supported: >=5.0.0 <6")
            );
            assert_eq!(
                vitest("5.0.0", version).unwrap_err(),
                format!("unsupported reported Vitest version {version:?}; supported: >=5.0.0 <6")
            );
        }
        let browser = |projects: Value| {
            let mut receipt = base.clone();
            receipt["runner"] = json!("vitest");
            receipt["vitest"] = json!("5.0.0");
            receipt["actual"] = json!({"vitest":"5.0.0"});
            receipt["browser"] = projects;
            validate_runner_receipt(&receipt, &Runner::Vitest, "current")
        };
        let chromium = json!({"provider":"playwright","name":"chromium",
            "version":"153.0.8010.12","isolate":true});
        assert!(browser(json!([chromium])).is_ok());
        // The version is recorded, not checked.
        let mut unknown = chromium.clone();
        unknown["version"] = Value::Null;
        assert!(browser(json!([unknown])).is_ok());
        for (projects, error) in [
            (
                json!([]),
                "unsupported Vitest browser setup: 0 browser instances; supported: 1",
            ),
            (
                json!([chromium, chromium]),
                "unsupported Vitest browser setup: 2 browser instances; supported: 1",
            ),
            (json!({}), "runner receipt has invalid browser projects"),
        ] {
            assert_eq!(browser(projects).unwrap_err(), error);
        }
        for isolate in [json!(false), Value::Null, json!("true")] {
            let mut project = chromium.clone();
            project["isolate"] = isolate.clone();
            assert_eq!(
                browser(json!([project])).unwrap_err(),
                format!("unsupported Vitest browser setup: isolate {isolate}; supported: true")
            );
        }
        for node in [
            "",
            "24.20",
            "24.20.0.1",
            "24.20.0-rc.1",
            "24.20.0+build",
            "024.20.0",
            "24.+20.0",
            "24.020.0",
            "24.20.-1",
            "24.20.4294967296",
        ] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert!(
                validate_runner_receipt(&receipt, &Runner::Node, "current")
                    .unwrap_err()
                    .contains("missing or invalid")
            );
        }
        for (field, value, expected) in [
            (
                "node",
                json!("25.0.0"),
                "unsupported Node.js version \"25.0.0\"; supported: >=24.20.0 <25",
            ),
            (
                "node",
                Value::Null,
                "runner receipt has missing or invalid Node.js version",
            ),
            (
                "node",
                json!(24),
                "runner receipt has missing or invalid Node.js version",
            ),
            (
                "version",
                json!(2),
                "runner receipt has invalid format version: expected 1",
            ),
            (
                "executionId",
                json!("old"),
                "runner receipt has wrong execution identity",
            ),
            (
                "runner",
                json!("jest"),
                "runner receipt does not match configured node runner",
            ),
        ] {
            let mut receipt = base.clone();
            receipt[field] = value;
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Node, "current"),
                Err(expected.into())
            );
        }
    }

    #[test]
    fn live_timeout_counts_require_every_setup_to_resolve() {
        let progress = Progress {
            enabled: false,
            started: Instant::now(),
        };
        for (states, timed_out, counted) in [
            (vec![TestState::CountedTimeout, TestState::Passed], 0, 1),
            (vec![TestState::CountedTimeout, TestState::NotRun], 1, 0),
            (vec![TestState::CountedTimeout], 1, 0),
        ] {
            let mut live = MutationProgress {
                started: 1,
                ..MutationProgress::default()
            };
            live.update(&progress, 1, true, &states, 2, "mutation");
            assert_eq!(
                (live.timed_out, live.counted_timeouts, live.not_run),
                (timed_out, counted, 0)
            );
        }
    }

    // A mutant outcome with only what the mutation diagnostics read.
    fn outcome(
        id: usize,
        verdict: Verdict,
        execution_ms: Option<f64>,
        tests: Vec<CommandEvidence>,
    ) -> MutantOutcome {
        let setups = tests
            .into_iter()
            .map(|evidence| MutantSetup {
                name: "unit".into(),
                tests: MutantTests::Ran {
                    evidence: Box::new(evidence),
                    selection: MutantSelection::Planned(selection::Selection::Full(String::new())),
                    jobs: 1,
                },
                typecheck: None,
            })
            .collect();
        let mutant = Mutant {
            id,
            source_index: 0,
            local_id: 0,
            path: "a.ts".into(),
            offset: 0,
            original: "<".into(),
            replacement: "<=",
            kind: MutantKind::Operator {
                operator: MutationOperator::Comparison,
                equivalence: None,
            },
            setups,
            execution_ms,
            preparation_error: None,
            restoration_error: None,
        };
        MutantOutcome { mutant, verdict }
    }

    #[test]
    fn timeout_diagnostics_retain_raw_and_counted_totals() {
        // The runner reported a test timeout; the job itself finished in time.
        let test_timeout = || {
            CommandEvidence::from_json(
                TestState::TimedOut,
                json!({"timedOut":false,"report":{"complete":true,"timeouts":1}}),
            )
        };
        let job_timeout = CommandEvidence::from_json(TestState::TimedOut, json!({"timedOut":true}));
        let outcomes = [
            outcome(0, Verdict::CountedTimeout, None, vec![test_timeout()]),
            outcome(1, Verdict::TimedOut, None, vec![test_timeout()]),
            outcome(2, Verdict::TimedOut, None, vec![job_timeout]),
            outcome(3, Verdict::ExecutionError, None, vec![test_timeout()]),
        ];
        let breakdown = UnresolvedBreakdown::of(&outcomes).json();
        assert_eq!(breakdown["timedOut"], 3);
        assert_eq!(breakdown["testTimedOut"], 2);
        assert_eq!(breakdown["countedTimeouts"], 1);
        assert_eq!(breakdown["executionError"], 1);
    }

    fn reported(report: Value) -> Check {
        Check::Ran(Box::new(CommandEvidence {
            state: TestState::Passed,
            job: None,
            browser_never_connected: false,
            browser_retry: None,
            source_error: None,
            evidence_error: None,
            receipt: Some(report),
            details: json!({}),
        }))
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
                baseline: reported(json!({"node":node})),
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
                        coverage: reported(json!({"node":"24.21.0"})),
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
    fn supported_versions_come_from_the_adapter_data_file() {
        let supported = &*SUPPORTED_VERSIONS;
        assert_eq!(supported.jest, "29.7.0");
        assert_eq!(supported.jest_expo, ["57.0.5", "57.0.6"]);
        assert_eq!(supported.node, ">=24.20.0 <25");
        for (version, expected) in [
            ([24, 20, 0], true),
            ([24, 20, 1], true),
            ([24, 99, 99], true),
            ([23, 99, 0], false),
            ([24, 19, 99], false),
            ([25, 0, 0], false),
        ] {
            assert_eq!(supported.supports_node(version), expected, "{version:?}");
        }
        // One parser decides exact pins too, so non-canonical numbers are
        // not compared.
        for declared in ["029.7.0", "29.7.4294967296"] {
            assert_eq!(
                version_comparison(Some("29.7.0"), Some(declared)),
                "not-comparable"
            );
        }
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
            outcome(0, Verdict::Cancelled, Some(20.0), Vec::new()),
            outcome(1, Verdict::NotRun, Some(5.0), Vec::new()),
            outcome(2, Verdict::Killed, Some(10.0), Vec::new()),
        ];
        let diagnostics = MutationDiagnostics::of(&outcomes, 4, 100.0).json();
        assert_eq!(diagnostics["unresolvedBreakdown"]["cancelled"], 1);
        assert_eq!(diagnostics["unresolvedBreakdown"]["notRun"], 1);
        assert_eq!(diagnostics["slowestExecutions"][0]["id"], 0);
        assert_eq!(diagnostics["throughput"]["completedMutantsPerSecond"], 30.0);
        assert_eq!(diagnostics["workerTimeMs"], 35.0);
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
}
