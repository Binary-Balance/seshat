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
