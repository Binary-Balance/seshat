// The report's `setups` and `sources` rows: each setup's checks of the
// unchanged sources, and each source's coverage.
use super::jobs::{CompilerStrictness, InferredAnySummary};
use crate::assessment::TestState;
use crate::coverage;
use crate::execution::{CommandEvidence, project::selection};
use serde_json::{Value, json};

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
    pub(super) fn not_run(name: &str, mutate: bool) -> Self {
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

    pub(super) fn json(self) -> Value {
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
    pub(super) fn evidence(&self) -> Option<&CommandEvidence> {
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

// A source's coverage, or why it could not be analyzed.
pub struct SourceAttribution {
    pub path: String,
    pub result: Result<coverage::CoverageResult, String>,
}

impl SourceAttribution {
    pub(super) fn json(&self) -> Value {
        match &self.result {
            Ok(result) => json!({"path":self.path,"result":result.json()}),
            Err(error) => json!({"path":self.path,"error":error}),
        }
    }
}

#[cfg(test)]
mod tests;
