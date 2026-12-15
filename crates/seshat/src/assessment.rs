// Pure assessment policy. Runner formats and report serialization belong to callers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestState {
    Passed,
    Failed,
    TimedOut,
    // Opted-in, clean runner timeout. The caller retains the raw timeout evidence.
    CountedTimeout,
    ExecutionError,
    // The mutant failed its opted-in typecheck, so its tests did not run.
    CompileError,
    Cancelled,
    NotRun,
}

impl TestState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::TimedOut | Self::CountedTimeout => "timed-out",
            Self::ExecutionError => "execution-error",
            Self::CompileError => "compile-error",
            Self::Cancelled => "cancelled",
            Self::NotRun => "not-run",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Killed,
    Survived,
    // A survivor the project declared equivalent: resolved but not scored.
    Equivalent,
    // Type-invalid, so it could never ship: resolved but not scored.
    CompileError,
    TimedOut,
    CountedTimeout,
    ExecutionError,
    Cancelled,
    NotRun,
    Unassessed,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Killed => "killed",
            Self::Survived => "survived",
            Self::Equivalent => "equivalent",
            Self::CompileError => "compile-error",
            Self::TimedOut | Self::CountedTimeout => "timed-out",
            Self::ExecutionError => "execution-error",
            Self::Cancelled => "cancelled",
            Self::NotRun => "not-run",
            Self::Unassessed => "unassessed",
        }
    }

    // Only a clean survivor or kill says anything about the declaration.
    pub fn declaration_status(self) -> DeclarationStatus {
        match self {
            Self::Equivalent => DeclarationStatus::Equivalent,
            Self::Killed => DeclarationStatus::Stale,
            _ => DeclarationStatus::Unresolved,
        }
    }
}

// What a declared mutant's verdict says about the project's declaration
// that it cannot change behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationStatus {
    Unresolved,
    Equivalent,
    Stale,
}

impl DeclarationStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unresolved => "unresolved",
            Self::Equivalent => "equivalent",
            Self::Stale => "stale",
        }
    }
}

pub struct MutationAssessment {
    pub complete: bool,
    pub killed: usize,
    pub counted_timeouts: usize,
    pub survived: usize,
    pub equivalent: usize,
    pub compile_errors: usize,
    pub score: Option<f64>,
    pub outcomes: Vec<Verdict>,
}

// Extreme mutation's finding for one function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoTest {
    // Not planned for extreme mutation, for the given reason.
    NotApplicable(&'static str),
    Unknown,
    PseudoTested,
    Checked,
}

impl PseudoTest {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotApplicable(_) => "not-applicable",
            Self::Unknown => "unknown",
            Self::PseudoTested => "pseudo-tested",
            Self::Checked => "checked",
        }
    }
}

pub fn pseudo_tested(coverage: Option<f64>, verdict: Verdict) -> Option<bool> {
    let coverage = coverage?;
    if !(0.0 < coverage && coverage <= 1.0) {
        return None;
    }
    match verdict {
        Verdict::Survived => Some(true),
        Verdict::Killed | Verdict::CountedTimeout => Some(false),
        _ => None,
    }
}

pub fn score(complexity: u32, covered: usize, total: usize) -> Option<f64> {
    if complexity == 0 || total == 0 || covered > total {
        return None;
    }
    let coverage = covered as f64 / total as f64;
    let complexity = complexity as f64;
    Some(complexity * complexity * (1.0 - coverage).powi(3) + complexity)
}

// Rows follow planned mutant order; columns follow configured setup order.
// Baselines contain one slot for every configured setup, even if it did not run.
// Missing executions stay NotRun. The caller retains the underlying evidence,
// including mixed failures that cannot all be expressed by one verdict.
// `declared` marks mutants declared equivalent; missing entries are undeclared.
pub fn mutation(
    baselines: &[TestState],
    expected_mutants: usize,
    executions: &[Vec<TestState>],
    declared: &[bool],
) -> MutationAssessment {
    let baseline_passed =
        !baselines.is_empty() && baselines.iter().all(|state| *state == TestState::Passed);
    let outcomes: Vec<_> = (0..expected_mutants)
        .map(|id| {
            if !baseline_passed {
                // Evidence without passing baselines cannot support a verdict,
                // even if a caller mistakenly ran tests anyway.
                return Verdict::Unassessed;
            }
            let Some(states) = executions.get(id) else {
                return Verdict::NotRun;
            };
            if states.len() > baselines.len() || states.contains(&TestState::ExecutionError) {
                Verdict::ExecutionError
            } else if states.contains(&TestState::Cancelled) {
                Verdict::Cancelled
            } else if states.contains(&TestState::CompileError) {
                // Later setups do not run once a typecheck rejects the mutant.
                Verdict::CompileError
            } else if states.contains(&TestState::TimedOut)
                || states.contains(&TestState::CountedTimeout)
            {
                if !states.contains(&TestState::TimedOut)
                    && states.len() == baselines.len()
                    && !states.contains(&TestState::NotRun)
                {
                    Verdict::CountedTimeout
                } else {
                    Verdict::TimedOut
                }
            } else if states.len() < baselines.len() || states.contains(&TestState::NotRun) {
                Verdict::NotRun
            } else if states.contains(&TestState::Failed) {
                Verdict::Killed
            } else if declared.get(id) == Some(&true) {
                Verdict::Equivalent
            } else {
                Verdict::Survived
            }
        })
        .collect();
    let killed = outcomes.iter().filter(|v| **v == Verdict::Killed).count();
    let survived = outcomes.iter().filter(|v| **v == Verdict::Survived).count();
    let equivalent = outcomes
        .iter()
        .filter(|v| **v == Verdict::Equivalent)
        .count();
    let counted_timeouts = outcomes
        .iter()
        .filter(|v| **v == Verdict::CountedTimeout)
        .count();
    let compile_errors = outcomes
        .iter()
        .filter(|v| **v == Verdict::CompileError)
        .count();
    let complete = baseline_passed
        && executions.len() == expected_mutants
        && killed + survived + counted_timeouts + equivalent + compile_errors == expected_mutants;
    let scored = killed + counted_timeouts + survived;
    let score = if complete && scored > 0 {
        Some((killed + counted_timeouts) as f64 * 100.0 / scored as f64)
    } else {
        None
    };
    MutationAssessment {
        complete,
        killed,
        counted_timeouts,
        survived,
        equivalent,
        compile_errors,
        score,
        outcomes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TestState::*;

    #[test]
    fn pseudo_testing_requires_execution_and_resolved_mutants() {
        for coverage in [None, Some(0.0), Some(-1.0), Some(2.0), Some(f64::NAN)] {
            assert_eq!(pseudo_tested(coverage, Verdict::Survived), None);
            assert_eq!(pseudo_tested(coverage, Verdict::Killed), None);
        }
        assert_eq!(pseudo_tested(Some(0.5), Verdict::Survived), Some(true));
        assert_eq!(pseudo_tested(Some(1.0), Verdict::Killed), Some(false));
        for verdict in [
            Verdict::TimedOut,
            Verdict::ExecutionError,
            Verdict::Cancelled,
            Verdict::NotRun,
            Verdict::Unassessed,
        ] {
            assert_eq!(pseudo_tested(Some(1.0), verdict), None);
        }
    }

    #[test]
    fn crap_requires_valid_coverage_counts() {
        assert_eq!(score(10, 0, 2), Some(110.0));
        assert_eq!(score(10, 1, 2), Some(22.5));
        assert_eq!(score(10, 2, 2), Some(10.0));
        assert_eq!(score(10, 0, 0), None);
        assert_eq!(score(10, 3, 2), None);
        assert_eq!(score(0, 0, 2), None);
    }

    #[test]
    fn exact_percentages_reach_their_mutation_threshold() {
        let mut states = vec![vec![Failed]; 50];
        states[29..].fill(vec![Passed]);
        assert_eq!(mutation(&[Passed], 50, &states, &[]).score, Some(58.0));
        states[0] = vec![CountedTimeout];
        assert_eq!(mutation(&[Passed], 50, &states, &[]).score, Some(58.0));
    }

    #[test]
    fn declared_equivalents_resolve_without_entering_the_score() {
        let states = [
            vec![Failed],
            vec![Passed],
            vec![Passed],
            vec![CountedTimeout],
            vec![TimedOut],
            vec![ExecutionError],
            vec![Cancelled],
            vec![NotRun],
        ];
        let declared = [true, true, false, true, true, true, true, true];
        let partial = mutation(&[Passed], 8, &states, &declared);
        assert_eq!(
            partial.outcomes,
            [
                Verdict::Killed,
                Verdict::Equivalent,
                Verdict::Survived,
                Verdict::CountedTimeout,
                Verdict::TimedOut,
                Verdict::ExecutionError,
                Verdict::Cancelled,
                Verdict::NotRun,
            ]
        );
        assert_eq!(
            (partial.killed, partial.survived, partial.equivalent),
            (1, 1, 1)
        );
        assert_eq!(partial.counted_timeouts, 1);
        assert!(!partial.complete);
        assert_eq!(partial.score, None);
        let mixed = mutation(&[Passed], 4, &states[..4], &declared);
        assert!(mixed.complete);
        assert_eq!(mixed.score, Some(200.0 / 3.0));
        let all = mutation(&[Passed], 2, &[vec![Passed], vec![Passed]], &[true, true]);
        assert!(all.complete);
        assert_eq!((all.equivalent, all.survived), (2, 0));
        assert_eq!(all.score, None);
        let unassessed = mutation(&[Failed], 1, &[vec![Passed]], &[true]);
        assert_eq!(unassessed.outcomes, [Verdict::Unassessed]);
        assert_eq!(Verdict::Equivalent.label(), "equivalent");
    }

    #[test]
    fn compile_errors_resolve_without_entering_the_score() {
        let cases = [
            (vec![CompileError, NotRun], Verdict::CompileError),
            (vec![Passed, CompileError], Verdict::CompileError),
            (vec![CompileError, ExecutionError], Verdict::ExecutionError),
            (vec![CompileError, Cancelled], Verdict::Cancelled),
        ];
        for (states, verdict) in cases {
            let result = mutation(&[Passed, Passed], 1, &[states], &[true]);
            assert_eq!(result.outcomes, [verdict]);
            assert_eq!(result.complete, verdict == Verdict::CompileError);
        }
        let result = mutation(
            &[Passed],
            3,
            &[vec![Failed], vec![CompileError], vec![Passed]],
            &[],
        );
        assert!(result.complete);
        assert_eq!(
            (result.killed, result.survived, result.compile_errors),
            (1, 1, 1)
        );
        assert_eq!(result.score, Some(50.0));
        let only = mutation(&[Passed], 1, &[vec![CompileError]], &[]);
        assert!(only.complete);
        assert_eq!(only.score, None);
        assert_eq!(pseudo_tested(Some(1.0), Verdict::CompileError), None);
        assert_eq!(Verdict::CompileError.label(), "compile-error");
    }

    #[test]
    fn all_setups_must_resolve_before_a_kill_counts() {
        let cases = [
            (vec![Passed, Passed], Verdict::Survived),
            (vec![Failed, Passed], Verdict::Killed),
            (vec![Passed, Failed], Verdict::Killed),
            (vec![Failed, Failed], Verdict::Killed),
            (vec![Failed, ExecutionError], Verdict::ExecutionError),
            (vec![Failed, TimedOut], Verdict::TimedOut),
            (vec![Failed, Cancelled], Verdict::Cancelled),
            (vec![Failed, NotRun], Verdict::NotRun),
            (vec![Failed], Verdict::NotRun),
            (vec![], Verdict::NotRun),
            (vec![Passed, Passed, Failed], Verdict::ExecutionError),
        ];
        for (states, verdict) in cases {
            let result = mutation(&[Passed, Passed], 1, std::slice::from_ref(&states), &[]);
            assert_eq!(result.outcomes, [verdict], "{states:?}");
            let resolved = matches!(verdict, Verdict::Killed | Verdict::Survived);
            assert_eq!(result.complete, resolved);
            assert_eq!(result.score.is_some(), resolved);
            let mut reversed = states;
            reversed.reverse();
            assert_eq!(
                mutation(&[Passed, Passed], 1, &[reversed], &[]).outcomes,
                [verdict]
            );
        }
    }

    #[test]
    fn counted_timeouts_require_every_setup_to_resolve() {
        let cases = [
            (vec![CountedTimeout, Passed], Verdict::CountedTimeout),
            (vec![CountedTimeout, Failed], Verdict::CountedTimeout),
            (
                vec![CountedTimeout, CountedTimeout],
                Verdict::CountedTimeout,
            ),
            (vec![CountedTimeout, TimedOut], Verdict::TimedOut),
            (
                vec![CountedTimeout, ExecutionError],
                Verdict::ExecutionError,
            ),
            (vec![CountedTimeout, Cancelled], Verdict::Cancelled),
            (vec![CountedTimeout, NotRun], Verdict::TimedOut),
            (vec![CountedTimeout], Verdict::TimedOut),
            (
                vec![CountedTimeout, Passed, Passed],
                Verdict::ExecutionError,
            ),
        ];
        for (states, verdict) in cases {
            for states in [states.clone(), states.into_iter().rev().collect()] {
                let result = mutation(&[Passed, Passed], 1, &[states], &[]);
                assert_eq!(result.outcomes, [verdict]);
                let counted = verdict == Verdict::CountedTimeout;
                assert_eq!(result.complete, counted);
                assert_eq!(result.counted_timeouts, usize::from(counted));
                assert_eq!(result.killed, 0);
                assert_eq!(result.score, counted.then_some(100.0));
                assert_eq!(pseudo_tested(Some(1.0), verdict), counted.then_some(false));
            }
        }
        let result = mutation(
            &[Passed],
            3,
            &[vec![Failed], vec![CountedTimeout], vec![Passed]],
            &[],
        );
        assert!(result.complete);
        assert_eq!(
            (result.killed, result.counted_timeouts, result.survived),
            (1, 1, 1)
        );
        assert_eq!(result.score, Some(200.0 / 3.0));
        assert_eq!(Verdict::CountedTimeout.label(), "timed-out");
        let partial = mutation(&[Passed], 2, &[vec![CountedTimeout]], &[]);
        assert_eq!(partial.outcomes, [Verdict::CountedTimeout, Verdict::NotRun]);
        assert_eq!(partial.counted_timeouts, 1);
        assert!(!partial.complete);
        assert_eq!(partial.score, None);
    }

    #[test]
    fn failed_or_missing_baselines_never_produce_a_mutation_score() {
        for baselines in [
            vec![],
            vec![Failed],
            vec![TimedOut],
            vec![CountedTimeout],
            vec![ExecutionError],
            vec![Cancelled],
            vec![NotRun],
            vec![Passed, Failed],
        ] {
            let result = mutation(&baselines, 1, &[vec![Failed; baselines.len()]], &[]);
            assert!(!result.complete);
            assert_eq!(result.score, None);
            assert_eq!(result.killed, 0);
            assert_eq!(result.outcomes, [Verdict::Unassessed]);
            assert!(!mutation(&baselines, 0, &[], &[]).complete);
            let result = mutation(&baselines, 1, &[vec![CountedTimeout; baselines.len()]], &[]);
            assert!(!result.complete);
            assert_eq!(result.counted_timeouts, 0);
            assert_eq!(result.outcomes, [Verdict::Unassessed]);
        }
    }

    #[test]
    fn incomplete_runs_retain_resolved_results_in_planned_order() {
        let result = mutation(
            &[Passed],
            4,
            &[vec![Failed], vec![Passed], vec![TimedOut]],
            &[],
        );
        assert_eq!(
            result.outcomes,
            [
                Verdict::Killed,
                Verdict::Survived,
                Verdict::TimedOut,
                Verdict::NotRun
            ]
        );
        assert_eq!((result.killed, result.survived), (1, 1));
        assert!(!result.complete);
        assert_eq!(result.score, None);
        let extra = mutation(&[Passed], 1, &[vec![Failed], vec![Passed]], &[]);
        assert!(!extra.complete);
        assert_eq!(extra.score, None);
    }

    #[test]
    fn complete_scores_and_no_mutants() {
        let result = mutation(&[Passed], 2, &[vec![Failed], vec![Passed]], &[]);
        assert!(result.complete);
        assert_eq!(result.score, Some(50.0));
        let empty = mutation(&[Passed], 0, &[], &[]);
        assert!(empty.complete);
        assert!(empty.outcomes.is_empty());
        assert_eq!(empty.score, None);
    }
}
