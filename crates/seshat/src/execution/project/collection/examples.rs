// Typed results for report tests, so tests build what collection builds
// rather than report JSON.
use super::mutation_report::{
    Equivalence, Mutant, MutantKind, MutantSelection, MutantTests, OperatorSummary,
};
use super::*;
use crate::analysis::MutationOperator;
use crate::assessment::Verdict;
use crate::execution::job;

impl Assessment {
    /// A complete assessment of these sources and setups, without mutation.
    pub fn example(
        mode: AssessmentMode,
        sources: Vec<SourceAttribution>,
        setups: Vec<SetupCheck>,
    ) -> Self {
        Self {
            mode,
            complete: true,
            jobs_attempted: 0,
            sources,
            setups,
            timings: PhaseTimings {
                analysis_ms: 0.0,
                preparation_ms: 0.0,
                compiler_strictness_ms: None,
                typecheck_ms: None,
                baseline_ms: None,
                coverage_ms: None,
                attribution_ms: 0.0,
                cleanup_ms: 0.0,
            },
            diagnostics: Diagnostics {
                runner_versions: Vec::new(),
                configured_workers: 1,
                workers_used: None,
                runners: Vec::new(),
            },
            execution_ms: 0.0,
            cleanup_error: None,
            phases: None,
            ranking: None,
        }
    }

    pub fn incomplete(mut self) -> Self {
        self.complete = false;
        self
    }

    pub fn with_cleanup_error(mut self, error: &str) -> Self {
        self.cleanup_error = Some(error.into());
        self
    }

    pub fn with_phases(
        mut self,
        pseudo_testing: PseudoTestingReport,
        mutation: MutationReport,
    ) -> Self {
        self.phases = Some(MutationAssessment {
            complete: pseudo_testing.extreme.complete && mutation.complete,
            jobs: 0,
            pseudo_testing,
            mutation,
        });
        self
    }

    pub fn with_runner_versions(mut self, versions: Vec<RunnerVersion>) -> Self {
        self.diagnostics.runner_versions = versions;
        self
    }
}

impl MutationReport {
    /// A phase with these outcomes and no counts. `score` is reported only
    /// when the phase is complete.
    pub fn example(outcomes: Vec<MutantOutcome>, complete: bool, score: Option<f64>) -> Self {
        Self {
            switching: false,
            complete,
            killed: 0,
            survived: 0,
            counted_timeouts: 0,
            equivalent: 0,
            compile_errors: 0,
            score,
            outcomes,
            jobs_attempted: 0,
            execution_ms: 0.0,
            workers_requested: 1,
            workers_used: 1,
            worker_baselines: Vec::new(),
            worker_preparation_ms: 0.0,
            mutation_wall_ms: 0.0,
            worker_cleanup_ms: 0.0,
            error: None,
            prepared_baselines: Vec::new(),
            switch_preparation_ms: None,
            prepared_baseline_ms: None,
            operators: None,
        }
    }

    pub fn with_operator_counts(mut self, counts: Vec<OperatorCount>) -> Self {
        self.operators = Some(OperatorSummary {
            enabled: Vec::new(),
            counts,
        });
        self
    }
}

impl PseudoTestingReport {
    pub fn example(extreme: MutationReport) -> Self {
        Self {
            extreme,
            pseudo_tested: 0,
            checked: 0,
            unknown: 0,
        }
    }
}

impl OperatorCount {
    /// No sites and no mutants.
    pub fn example(operator: &'static str) -> Self {
        Self {
            operator,
            kind: MutationOperator::Comparison,
            eligible_sites: 0,
            excluded_sites: 0,
            planned: 0,
            equivalent: 0,
            compile_errors: 0,
            completed: 0,
            jobs_attempted: 0,
            execution_ms: 0.0,
        }
    }
}

impl MutantOutcome {
    /// An operator mutant at byte 0 of `a.ts`. It has an execution time
    /// unless the verdict is `not-run`.
    pub fn example(id: usize, verdict: Verdict, setups: Vec<MutantSetup>) -> Self {
        Self {
            mutant: Mutant {
                id,
                source_index: 0,
                local_id: id,
                path: "a.ts".into(),
                offset: 0,
                original: ">".into(),
                replacement: ">=",
                kind: MutantKind::Operator {
                    operator: MutationOperator::Comparison,
                    equivalence: None,
                },
                setups,
                execution_ms: (verdict != Verdict::NotRun).then_some(1.0),
                preparation_error: None,
                restoration_error: None,
            },
            verdict,
        }
    }

    /// The same mutant, declared equivalent.
    pub fn declared(mut self) -> Self {
        if let MutantKind::Operator { equivalence, .. } = &mut self.mutant.kind {
            *equivalence = Some(Equivalence {
                start: 0,
                end: 0,
                reason: "declared".into(),
            });
        }
        self
    }

    /// The same mutant, which took `ms` to execute.
    pub fn with_execution_ms(mut self, ms: f64) -> Self {
        self.mutant.execution_ms = Some(ms);
        self
    }

    /// The same mutant as an extreme mutant of function `name`.
    pub fn extreme(mut self, name: &str) -> Self {
        self.mutant.kind = MutantKind::Extreme {
            name: name.into(),
            start: 0,
            coverage: Some(1.0),
        };
        self
    }
}

impl MutantSetup {
    /// A setup whose tests ran and ended in `state`. A runner-reported test
    /// timeout needs `TimedOut` and no job deadline.
    pub fn example(state: TestState, job_timed_out: bool, test_timed_out: bool) -> Self {
        let report = if test_timed_out {
            json!({"complete":true,"timeouts":1})
        } else {
            json!({})
        };
        let evidence = CommandEvidence {
            state,
            job: Some(job::JobOutcome::example(
                (!job_timed_out).then_some(1),
                job_timed_out,
            )),
            browser_never_connected: false,
            browser_retry: None,
            source_error: None,
            evidence_error: None,
            receipt: Some(report),
            test_evidence: None,
            details: json!({}),
        };
        assert_eq!(evidence.test_timed_out(), test_timed_out);
        Self {
            name: "setup".into(),
            tests: MutantTests::Ran {
                evidence: Box::new(evidence),
                selection: MutantSelection::Planned(selection::Selection::Full("example".into())),
                jobs: 1,
            },
            typecheck: None,
        }
    }
}

impl SetupCheck {
    pub fn example(name: &str) -> Self {
        Self::not_run(name, true)
    }
}

impl Check {
    /// A job that ended in `state` with this runner receipt.
    pub fn example(state: TestState, report: Value) -> Self {
        Self::Ran(Box::new(CommandEvidence {
            state,
            job: None,
            browser_never_connected: false,
            browser_retry: None,
            source_error: None,
            evidence_error: None,
            receipt: Some(report),
            test_evidence: None,
            details: json!({}),
        }))
    }
}

impl SetupSelection {
    pub fn unavailable_example(reason: &str, option: Option<&str>) -> Self {
        Self::Unavailable(selection::Unavailable {
            reason: reason.into(),
            option: option.map(str::to_owned),
        })
    }
}

impl RunnerVersion {
    /// A Node setup whose runner reported no versions.
    pub fn example(setup: &str) -> Self {
        Self {
            setup: setup.into(),
            runner: "node",
            node: None,
            node_declared: None,
            packages: Vec::new(),
            observer_inactive: None,
            browser: None,
        }
    }
}
