// Packaging and detailed live progress are separate from the CLI entry point.
use crate::{
    analysis::TypeSafety,
    assessment::Verdict,
    coverage::{CoverageStatus, FunctionCoverage},
    execution::{
        self, Assessment, AssessmentMode, CapturedProject, CompilerStrictness, Diagnostics,
        FindingState, InferredAnySummary, MutantOutcome, MutantSetup, MutationReport,
        PseudoTestingReport, Ranking, RunnerVersion, Scope, SetupCheck, SourceAttribution,
        Thresholds, UnresolvedBreakdown,
    },
};
mod type_safety;
use crate::write_output;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    fmt::Write as _,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    time::Instant,
};

const HELP: &str = "Seshat CLI

Usage: seshat <check|crap|mutate> [options]
       seshat <check|crap|mutate> <--help|-h>
       seshat <--help|-h|--version|-V>
  check           CRAP analysis and mutation testing
  crap            CRAP analysis with fresh coverage, no mutants
  mutate          Mutation testing with typechecks, baselines and fresh coverage

Options:
  --config PATH   Configuration file (default: ./seshat.json)
  --scratch PATH  Existing scratch parent outside the project (default: OS temp)
  --experimental-switching
                  Use helper-based switching for check/mutate (experimental)
  --json          One versioned JSON report on stdout, including failures
  --no-progress   Suppress phase messages on stderr

Help and version accept only the forms above, without other options.
Help does not read configuration; version prints the executable version.
Path options take a separate, non-empty argument. For names beginning with --,
use ./--name or an absolute path. --flag=value and the -- separator are unsupported.

Use the same explicit source, capture and setup configuration for all commands.
Optional config thresholds: maxCrap, maxCognitiveComplexity, minMutationScore,
maxInferredAny and maxTypeEscapes under thresholds.
Threshold failures exit 1; incomplete runs exit 2; cancellation uses the host's console/signal status.
";

struct Options {
    mode: AssessmentMode,
    config: PathBuf,
    scratch: PathBuf,
    experimental_switching: bool,
    json: bool,
    progress: bool,
}

enum Action {
    Help,
    Version,
    Run(Options),
}

fn parse(args: &[String]) -> Result<Action, String> {
    let first = args
        .first()
        .ok_or("expected check, crap or mutate; use --help")?;
    if args.len() == 1 {
        match first.as_str() {
            "--help" | "-h" => return Ok(Action::Help),
            "--version" | "-V" => return Ok(Action::Version),
            _ => {}
        }
    }
    let mode = match first.as_str() {
        "check" => AssessmentMode::Check,
        "crap" => AssessmentMode::Crap,
        "mutate" => AssessmentMode::Mutate,
        _ => return Err(format!("unknown command {first:?}; use --help")),
    };
    if args.len() == 2 && matches!(args[1].as_str(), "--help" | "-h") {
        return Ok(Action::Help);
    }
    let mut options = Options {
        mode,
        config: "seshat.json".into(),
        scratch: env::temp_dir(),
        experimental_switching: false,
        json: false,
        progress: true,
    };
    let mut seen = BTreeSet::new();
    let mut rest = args[1..].iter();
    while let Some(flag) = rest.next() {
        if !seen.insert(flag) {
            return Err(format!("duplicate option {flag:?}"));
        }
        match flag.as_str() {
            "--experimental-switching" => {
                if mode == AssessmentMode::Crap {
                    return Err(
                        "--experimental-switching is only available for check or mutate".into(),
                    );
                }
                options.experimental_switching = true;
            }
            "--json" => options.json = true,
            "--no-progress" => options.progress = false,
            "--config" | "--scratch" => {
                let value = rest
                    .next()
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                    .ok_or_else(|| format!("{flag} requires a path"))?;
                if flag == "--config" {
                    options.config = value.into();
                } else {
                    options.scratch = value.into();
                }
            }
            _ => return Err(format!("unknown option {flag:?}; use --help")),
        }
    }
    Ok(Action::Run(options))
}

fn command_name(mode: AssessmentMode) -> &'static str {
    match mode {
        AssessmentMode::Check => "check",
        AssessmentMode::Crap => "crap",
        AssessmentMode::Mutate => "mutate",
    }
}

fn progress(enabled: bool, message: &str) {
    if enabled {
        let _ = writeln!(io::stderr().lock(), "seshat: {message}");
    }
}

/// The CLI's report. `json` writes its only machine-readable form.
struct Report {
    mode: Option<AssessmentMode>,
    scope: Option<Scope>,
    wall_ms: f64,
    capture_ms: Option<f64>,
    quality: Option<Quality>,
    result: Result<Assessment, String>,
    /// Why requested thresholds could not be evaluated for a complete assessment.
    error: Option<String>,
    /// The cancelling signal, if any.
    signal: Option<usize>,
}

impl Report {
    fn complete(&self) -> bool {
        self.result.as_ref().is_ok_and(Assessment::complete) && self.error.is_none()
    }

    /// Why there is no assessment, or why its thresholds could not be evaluated.
    fn error(&self) -> Option<&str> {
        match &self.result {
            Ok(_) => self.error.as_deref(),
            Err(error) => Some(error),
        }
    }

    fn json(self) -> Value {
        let complete = self.complete();
        let execution_ms = self.result.as_ref().ok().map(Assessment::execution_ms);
        let error = self.error().map(str::to_owned);
        let mut result = self.result.map_or_else(|_| json!({}), Assessment::json);
        result["complete"] = json!(complete);
        if let Some(error) = error {
            result["error"] = json!(error);
        }
        if let Some(signal) = self.signal {
            result["cancelled"] = json!(true);
            result["signal"] = json!(signal);
        }
        json!({"schemaVersion":1,"toolVersion":env!("CARGO_PKG_VERSION"),
            "command":self.mode.map(command_name),"complete":complete,
            "cancelled":self.signal.is_some(),"signal":self.signal,
            "scope":self.scope.as_ref().map(Scope::json),
            "timings":{"wallMs":self.wall_ms,"captureMs":self.capture_ms,"executionMs":execution_ms},
            "quality":self.quality.as_ref().map(Quality::json),"result":result})
    }
}

fn report(
    mode: Option<AssessmentMode>,
    scope: Option<Scope>,
    mut result: Result<Assessment, String>,
    wall_ms: f64,
    capture_ms: Option<f64>,
    thresholds: Option<Thresholds>,
) -> (Report, u8) {
    let signal = execution::cancellation_signal();
    if signal != 0
        && let Ok(assessment) = &mut result
    {
        assessment.cancel();
    }
    let quality = thresholds.map(|limits| quality(mode, result.as_ref().ok(), limits));
    let error = quality
        .as_ref()
        .filter(|quality| {
            quality.state == State::Incomplete && result.as_ref().is_ok_and(Assessment::complete)
        })
        .map(|quality| {
            quality
                .checks
                .iter()
                .filter_map(|check| check.error.as_deref())
                .collect::<Vec<_>>()
                .join("; ")
        });
    let report = Report {
        mode,
        scope,
        wall_ms,
        capture_ms,
        quality,
        result,
        error,
        signal: (signal != 0).then_some(signal),
    };
    let failed = report
        .quality
        .as_ref()
        .is_some_and(|quality| quality.state == State::Failed);
    let status = match crate::exit_status(signal, report.complete()) {
        0 if failed => crate::EXIT_THRESHOLD_FAILED,
        status => status,
    };
    (report, status)
}

/// A quality check's state, or the state of all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Passed,
    Failed,
    Incomplete,
    NotApplicable,
    NotRequested,
    NotConfigured,
    NotEvaluated,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Incomplete => "incomplete",
            Self::NotApplicable => "not-applicable",
            Self::NotRequested => "not-requested",
            Self::NotConfigured => "not-configured",
            Self::NotEvaluated => "not-evaluated",
        }
    }
}

/// A limit or measured value. Scores and complexity are decimals; counts are integers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Amount {
    Decimal(f64),
    Count(u64),
}

impl Amount {
    fn json(self) -> Value {
        match self {
            Self::Decimal(value) => json!(value),
            Self::Count(value) => json!(value),
        }
    }
}

/// One row of the report's `quality.checks`.
struct QualityCheck {
    metric: &'static str,
    /// Set for per-setup checks.
    setup: Option<String>,
    limit: Amount,
    actual: Option<Amount>,
    state: State,
    /// Why the check is incomplete.
    error: Option<String>,
}

impl QualityCheck {
    fn json(&self) -> Value {
        let mut row = json!({"metric":self.metric,"limit":self.limit.json(),
            "actual":self.actual.map(Amount::json),"state":self.state.label()});
        if let Some(setup) = &self.setup {
            row["setup"] = json!(setup);
        }
        if let Some(error) = &self.error {
            row["error"] = json!(error);
        }
        row
    }
}

/// The report's `quality`.
struct Quality {
    state: State,
    checks: Vec<QualityCheck>,
}

impl Quality {
    fn json(&self) -> Value {
        json!({"state":self.state.label(),
            "checks":self.checks.iter().map(QualityCheck::json).collect::<Vec<_>>()})
    }
}

fn functions(result: Option<&Assessment>) -> impl Iterator<Item = &FunctionCoverage> {
    result
        .into_iter()
        .flat_map(Assessment::sources)
        .filter_map(|source| source.result.as_ref().ok())
        .flat_map(|measured| &measured.functions)
}

fn quality(
    mode: Option<AssessmentMode>,
    result: Option<&Assessment>,
    limits: Thresholds,
) -> Quality {
    let complete = result.is_some_and(Assessment::complete);
    // Only measured functions have a CRAP score.
    let crap_maximum = functions(result)
        .filter_map(FunctionCoverage::crap)
        .reduce(f64::max);
    let cognitive_maximum = functions(result)
        .filter(|function| function.status() != CoverageStatus::ComplexityOnly)
        .map(|function| function.cognitive_complexity)
        .max()
        .map(f64::from);
    let mut checks = Vec::new();
    for (metric, limit, requested, actual) in [
        (
            "maxCrap",
            limits.max_crap,
            matches!(mode, Some(AssessmentMode::Check | AssessmentMode::Crap)),
            crap_maximum,
        ),
        (
            "maxCognitiveComplexity",
            limits.max_cognitive_complexity,
            mode.is_some(),
            cognitive_maximum,
        ),
        (
            "minMutationScore",
            limits.min_mutation_score,
            matches!(mode, Some(AssessmentMode::Check | AssessmentMode::Mutate)),
            result.and_then(Assessment::mutation_score),
        ),
    ] {
        let Some(limit) = limit else { continue };
        let state = if !requested {
            State::NotRequested
        } else if !complete {
            State::Incomplete
        } else if let Some(actual) = actual {
            if (matches!(metric, "maxCrap" | "maxCognitiveComplexity") && actual > limit)
                || (metric == "minMutationScore" && actual < limit)
            {
                State::Failed
            } else {
                State::Passed
            }
        } else {
            State::NotApplicable
        };
        // Partial scores remain in assessment evidence, never as a complete quality check.
        let actual = actual.filter(|_| matches!(state, State::Passed | State::Failed));
        checks.push(QualityCheck {
            metric,
            setup: None,
            limit: Amount::Decimal(limit),
            actual: actual.map(Amount::Decimal),
            state,
            error: None,
        });
    }
    if mode.is_some() {
        checks.extend(type_safety::checks(result, limits));
    }
    let incomplete = !complete || checks.iter().any(|check| check.state == State::Incomplete);
    if incomplete {
        for check in &mut checks {
            if check.state != State::NotRequested {
                check.state = State::Incomplete;
                check.actual = None;
            }
        }
    }
    let state = if incomplete {
        State::Incomplete
    } else if checks.is_empty() {
        State::NotConfigured
    } else if checks.iter().any(|check| check.state == State::Failed) {
        State::Failed
    } else if checks.iter().any(|check| check.state == State::Passed) {
        State::Passed
    } else {
        State::NotEvaluated
    };
    Quality { state, checks }
}

// A receipt's text, or "unknown" when it has none.
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("unknown")
}

// Runner-reported timeouts end before the job deadline, so only a job
// deadline shows that a mutant reached its setup's limit. This says plain
// "limit" because, when timeoutMs caps it, the setup line uses "mutant limit"
// for the higher derived value.
fn mutant_deadlines(outcome: &MutantOutcome, setups: &[SetupCheck]) -> String {
    outcome
        .mutant
        .setups
        .iter()
        .zip(setups)
        .filter(|(row, _)| row.job_timed_out())
        .map(|(_, setup)| {
            format!(
                ", setup {:?} reached its {} ms limit",
                setup.name,
                json!(setup.mutant_timeout_ms)
            )
        })
        .collect()
}

// `testTimedOut` excludes mutants with a job deadline, so counted deadlines
// must not be subtracted from it.
fn counted_runner_timeouts(phase: &MutationReport) -> usize {
    phase
        .outcomes
        .iter()
        .filter(|outcome| {
            outcome.verdict == Verdict::CountedTimeout
                && !outcome.mutant.setups.iter().any(MutantSetup::job_timed_out)
        })
        .count()
}

// JSON text, or "unavailable" when the value is missing.
fn or_unavailable(value: Option<f64>) -> String {
    value.map_or("unavailable".into(), |value| json!(value).to_string())
}

// Timeouts counted as killed are resolved, so they leave the unresolved counts.
fn write_unresolved(
    output: &mut String,
    label: &str,
    phase: &MutationReport,
    breakdown: &UnresolvedBreakdown,
) {
    let _ = writeln!(
        output,
        "{label}: timed-out {} (runner-reported {}), execution-error {}, cancelled {}, \
         not-run {}, unassessed {}",
        breakdown.timed_out.saturating_sub(phase.counted_timeouts),
        breakdown
            .test_timed_out
            .saturating_sub(counted_runner_timeouts(phase)),
        breakdown.execution_errors,
        breakdown.cancelled,
        breakdown.not_run,
        breakdown.unassessed
    );
}

fn write_quality(output: &mut String, quality: &Quality) {
    let _ = writeln!(output, "Quality thresholds: {}", quality.state.label());
    for check in &quality.checks {
        let setup = check
            .setup
            .as_ref()
            .map_or(String::new(), |setup| format!(", setup {}", json!(setup)));
        let _ = writeln!(
            output,
            "  {}{}: {}, limit {}, actual {}",
            check.metric,
            setup,
            check.state.label(),
            check.limit.json(),
            check
                .actual
                .map_or("not evaluated".into(), |actual| actual.json().to_string())
        );
        if let Some(error) = &check.error {
            let _ = writeln!(output, "    {}", json!(error));
        }
    }
}

fn write_function(output: &mut String, function: &FunctionCoverage) {
    let status = function.status();
    let unmeasured = match status {
        CoverageStatus::Suppressed => "suppressed",
        CoverageStatus::PartiallySuppressed => "partially suppressed",
        CoverageStatus::NotApplicable => "not applicable",
        CoverageStatus::ComplexityOnly => "not applicable (complexity only)",
        CoverageStatus::Measured | CoverageStatus::Unknown => "unknown",
    };
    let statements = if status == CoverageStatus::Measured || function.coverage.is_some() {
        format!("{}/{}", function.covered, function.total)
    } else {
        unmeasured.into()
    };
    let crap = function
        .crap()
        .map(|v| format!("{v:.3}"))
        .unwrap_or_else(|| unmeasured.into());
    let branches = if function.coverage_basis() == Some("branch")
        || status == CoverageStatus::PartiallySuppressed && function.branch_coverage.is_some()
    {
        format!(
            ", branches {}/{}",
            function.branch_covered, function.branch_total
        )
    } else {
        String::new()
    };
    let pseudo = function.pseudo_test.map_or(String::new(), |status| {
        format!(", pseudo-testing {}", status.label())
    });
    let _ = writeln!(
        output,
        "  {:?}: complexity {}, cognitive complexity {}, \
         statements {statements}{branches}, CRAP {crap}{pseudo}",
        function.name, function.complexity, function.cognitive_complexity
    );
    let escapes = &function.type_safety;
    let _ = writeln!(
        output,
        "    Type safety: any {}, assertions {} (double {}), non-null {}, ts-ignore {}, \
         ts-expect-error {}, ts-nocheck {}",
        escapes.explicit_any,
        escapes.type_assertions,
        escapes.double_assertions,
        escapes.non_null_assertions,
        escapes.ts_ignore,
        escapes.ts_expect_error,
        escapes.ts_nocheck
    );
    for inferred in function.inferred_any.iter().flatten() {
        let count = inferred
            .count()
            .map_or_else(|| inferred.state().to_owned(), |count| count.to_string());
        let _ = writeln!(
            output,
            "    Inferred any, setup {:?}: {count}",
            inferred.setup
        );
    }
    if function.coverage_suppressions > 0 {
        let _ = writeln!(
            output,
            "    Coverage suppression hints: {}",
            function.coverage_suppressions
        );
    }
}

fn write_source(output: &mut String, source: &SourceAttribution, ranking: Option<&Ranking>) {
    let _ = write!(output, "Source {:?}", source.path);
    if let Some(count) = ranking
        .and_then(Ranking::changes)
        .and_then(|changes| changes.get(&source.path))
    {
        let _ = write!(output, " ({count} changing commit(s))");
    }
    output.push('\n');
    let measured = match &source.result {
        Ok(measured) => measured,
        Err(error) => {
            let _ = writeln!(output, "  Error: {}", json!(error));
            return;
        }
    };
    for function in &measured.functions {
        write_function(output, function);
    }
    if !measured.coverage_suppressions.is_empty() {
        let _ = writeln!(
            output,
            "  Coverage suppression hints in file: {}",
            measured.coverage_suppressions.len()
        );
    }
    for row in &measured.equivalent_declarations {
        let declaration = &row.declaration;
        let _ = writeln!(
            output,
            "  Declared equivalent, bytes {}-{}: {:?} -> {:?}, {}; reason {:?}",
            declaration.start,
            declaration.end,
            declaration.original,
            declaration.replacement,
            row.status(),
            declaration.reason
        );
    }
    let type_safety = &measured.type_safety;
    if type_safety.unowned != TypeSafety::default() {
        let _ = writeln!(
            output,
            "  Type safety outside function rows: {}",
            json!(type_safety.unowned)
        );
    }
    for inferred in type_safety.inferred_any.iter().flatten() {
        if let Some(count) = inferred.count().filter(|count| *count > 0) {
            let _ = writeln!(
                output,
                "  Inferred any outside function rows, setup {:?}: {count}",
                inferred.setup
            );
        }
    }
    for problem in &measured.problems {
        // Debug formatting also escapes controls that JSON leaves raw.
        let _ = writeln!(output, "  Coverage problem: {problem:?}");
    }
}

fn write_pseudo_testing(output: &mut String, pseudo: &PseudoTestingReport, setups: &[SetupCheck]) {
    let extreme = &pseudo.extreme;
    let _ = writeln!(
        output,
        "Pseudo-testing: {} pseudo-tested, {} checked, {} unknown, {} planned ({})",
        pseudo.pseudo_tested,
        pseudo.checked,
        pseudo.unknown,
        extreme.planned(),
        if extreme.complete() {
            "complete"
        } else {
            "incomplete"
        }
    );
    output.push_str(
        "Extreme mutations use source replacement; operator mutation scores are separate.\n",
    );
    let counted_timeouts = extreme.counted_timeouts;
    if counted_timeouts > 0 {
        let _ = writeln!(
            output,
            "Extreme timeouts counted as killed: {counted_timeouts}."
        );
    }
    for (key, error) in [
        ("error", extreme.error.as_deref()),
        ("restorationError", extreme.restoration_error()),
    ] {
        if let Some(error) = error {
            let _ = writeln!(output, "Extreme mutation {key}: {}", json!(error));
        }
    }
    if extreme.unresolved() > 0 {
        let breakdown = extreme.diagnostics().unresolved;
        write_unresolved(output, "Unresolved extreme mutations", extreme, &breakdown);
        if breakdown.timed_out > counted_timeouts {
            output.push_str(
                "Extreme mutation timeouts remain unresolved, \
                 so the overall mutation score is withheld.\n",
            );
        }
    }
    for outcome in &extreme.outcomes {
        // The extreme phase plans only extreme mutants.
        let Some(name) = outcome.mutant.extreme_name() else {
            continue;
        };
        let deadlines = mutant_deadlines(outcome, setups);
        if !deadlines.is_empty() {
            let _ = writeln!(
                output,
                "  Extreme #{} {:?} {:?}: {}{deadlines}",
                outcome.mutant.id,
                outcome.mutant.path,
                name,
                outcome.verdict.label()
            );
        }
    }
}

fn write_setup(output: &mut String, setup: &SetupCheck) {
    let _ = writeln!(
        output,
        "Setup {:?}: typecheck {}, baseline {}, coverage {}",
        setup.name,
        setup.typecheck.state().label(),
        setup.baseline.state().label(),
        setup.coverage.state().label()
    );
    if let Some((reason, option)) = setup.selection.unavailable() {
        let option = option
            .map(|option| format!(", option {option:?}"))
            .unwrap_or_default();
        let _ = writeln!(
            output,
            "  Test selection unavailable: {reason}{option}; using the full test command."
        );
    }
    // Set only after a deadline, so the line never appears in advance.
    if let Some(limit) = setup.uncapped_mutant_timeout_ms {
        let _ = writeln!(
            output,
            "  Job deadlines not counted: timeoutMs {} is below the mutant limit {limit}; \
             set timeoutMs to at least {limit}.",
            json!(setup.mutant_timeout_ms)
        );
    }
    // The compiler findings helper's settings and summary. A row without
    // them shows as unknown.
    let absent = (CompilerStrictness::default(), InferredAnySummary::default());
    let strictness = setup.compiler_strictness.as_ref().unwrap_or(&absent.0);
    let _ = writeln!(
        output,
        "  Compiler strictness: {}, TypeScript {}, config {}",
        strictness.state.label(),
        json!(strictness.compiler_version),
        json!(strictness.config)
    );
    if strictness.state == FindingState::Known {
        let _ = writeln!(
            output,
            "  Disabled settings: {}; enabled bypasses: {}; unsupported settings: {}",
            json!(strictness.disabled),
            json!(strictness.enabled_bypass_options),
            json!(strictness.unsupported)
        );
    }
    if let Some(error) = &strictness.error {
        let _ = writeln!(output, "  Compiler strictness error: {error:?}");
    }
    let inferred = setup.inferred_any.as_ref().unwrap_or(&absent.1);
    let timing = inferred
        .ms
        .as_ref()
        .and_then(serde_json::Number::as_f64)
        .map(|ms| format!(", checker time {ms:.1}ms"))
        .unwrap_or_default();
    let _ = writeln!(output, "  Inferred any: {}{timing}", inferred.state.label());
    if let Some(error) = &inferred.error {
        let _ = writeln!(output, "  Inferred any error: {error:?}");
    }
    for (phase, check) in [("baseline", &setup.baseline), ("coverage", &setup.coverage)] {
        // adapterError is an adapter's own failure: the Vitest browser setup
        // file's, or Node's refused worker-thread coverage. Command diagnostics
        // are cut before the runner prints it.
        for error in [check.evidence_error(), check.adapter_error()]
            .into_iter()
            .flatten()
        {
            let _ = writeln!(output, "  {phase}: {error:?}");
        }
    }
    let timings = &setup.timings;
    for (key, ms) in [
        ("compilerStrictnessMs", timings.compiler_strictness_ms),
        ("typecheckMs", timings.typecheck_ms),
        ("baselineMs", timings.baseline_ms),
        ("coverageMs", timings.coverage_ms),
    ] {
        if let Some(ms) = ms {
            let _ = writeln!(output, "  {key}: {ms:.1} ms");
        }
    }
}

fn write_runner_version(output: &mut String, version: &RunnerVersion) {
    let node = version.node.as_deref().unwrap_or("unavailable");
    let _ = write!(output, "Runner {:?}: Node {node:?}", version.setup);
    for package in &version.packages {
        let _ = write!(
            output,
            ", {:?} {:?} (declared {:?}, {}, locked {:?}, {})",
            package.name,
            package.actual.as_deref().unwrap_or("unavailable"),
            package.declared.as_deref().unwrap_or("unavailable"),
            package.declared_comparison(),
            package.locked.as_deref().unwrap_or("unavailable"),
            package.locked_comparison()
        );
    }
    output.push('\n');
    if let Some(reason) = version.observer_inactive {
        let explanation = match reason {
            "runner" => "this observer is only used by the Node test runner".into(),
            _ => format!(
                "the observed Node version is unavailable or outside {}; \
                 ambiguous import crashes remain execution errors",
                execution::SUPPORTED_VERSIONS.node
            ),
        };
        let _ = writeln!(
            output,
            "Import-failure observer inactive for setup {:?} ({reason}): {explanation}.",
            version.setup
        );
    }
    // The receipt's browser entry, as received.
    if let Some((browser, false)) = &version.browser {
        let mut notes = Vec::new();
        // Vitest runs headed by default outside CI, so the same config
        // can pass in CI and warn locally.
        if browser["headless"] != true {
            notes.push("headed; set browser.headless to true");
        }
        if browser["defaultLaunch"] != true {
            notes.push("custom Playwright launch");
        }
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join(", "))
        };
        let _ = writeln!(
            output,
            "Warning: setup {:?} uses Vitest browser mode with {:?} {:?}{notes}, \
             which Seshat has not verified. \
             Results and cleanup after killed jobs may be unreliable.",
            version.setup,
            text(&browser["provider"]),
            text(&browser["name"]),
        );
    }
}

fn write_diagnostics(output: &mut String, diagnostics: &Diagnostics) {
    let workers =
        |count: Option<usize>| count.map_or("unavailable".into(), |count| count.to_string());
    let _ = writeln!(
        output,
        "Seshat workers: configured {}, effective {} ({})",
        diagnostics.configured_workers,
        workers(diagnostics.workers_used),
        diagnostics.seshat_state()
    );
    for version in &diagnostics.runner_versions {
        write_runner_version(output, version);
    }
    for runner in &diagnostics.runners {
        let _ = writeln!(
            output,
            "Runner {:?} {} workers: {} ({})",
            runner.setup,
            runner.command,
            workers(runner.effective),
            runner.state()
        );
    }
}

fn write_timeouts(output: &mut String, mutation: &MutationReport) {
    let unresolved = || {
        mutation
            .outcomes
            .iter()
            .filter(|outcome| outcome.verdict != Verdict::CountedTimeout)
    };
    // Another failure can take verdict precedence over a timed-out setup.
    let timed_out = unresolved()
        .filter(|outcome| {
            outcome
                .mutant
                .setups
                .iter()
                .any(|setup| setup.timed_out() || setup.job_timed_out())
        })
        .count();
    if timed_out == 0 {
        return;
    }
    let noun = if timed_out == 1 { "mutant" } else { "mutants" };
    let job_timed_out = unresolved().any(|outcome| {
        outcome
            .mutant
            .setups
            .iter()
            .any(|setup| setup.job_timed_out() || setup.timed_out() && !setup.test_timed_out())
    });
    if job_timed_out {
        let _ = writeln!(output, "Timeouts affected {timed_out} {noun}.");
    } else {
        let _ = writeln!(
            output,
            "Runner-reported test timeouts affected {timed_out} {noun}."
        );
    }
    output.push_str(
        "Timeouts remain unresolved, so the overall mutation score is withheld. \
         Completed results are retained.\n",
    );
    match mutation.not_run() {
        0 => output.push_str("No mutants were left unrun.\n"),
        1 => output.push_str("1 mutant was not run.\n"),
        count => {
            let _ = writeln!(output, "{count} mutants were not run.");
        }
    }
}

fn write_mutation(output: &mut String, mutation: &MutationReport, setups: &[SetupCheck]) {
    let _ = writeln!(output, "Mutation strategy: {}", mutation.strategy());
    let score = mutation
        .score()
        .map(|v| format!("{v:.2}%"))
        .unwrap_or_else(|| {
            // Complete with no score: no mutants, or every one equivalent or a compile error.
            if mutation.complete() {
                "not applicable"
            } else {
                "withheld (incomplete)"
            }
            .into()
        });
    let _ = writeln!(
        output,
        "Mutation: {} planned, {} killed, {} survived; score {score}",
        mutation.planned(),
        mutation.killed,
        mutation.survived
    );
    let counted_timeouts = mutation.counted_timeouts;
    if counted_timeouts > 0 {
        let _ = writeln!(output, "Timeouts counted as killed: {counted_timeouts}.");
    }
    let compile_errors = mutation.compile_errors;
    if compile_errors > 0 {
        let _ = writeln!(
            output,
            "Compile errors: {compile_errors} rejected by typecheck, excluded from the score."
        );
    }
    let equivalent = mutation.equivalent;
    let stale = mutation.stale_declarations();
    if equivalent + stale > 0 {
        let _ = writeln!(
            output,
            "Declared equivalent: {equivalent} excluded from the score, {stale} stale (killed). \
             Equivalence is declared, not proved."
        );
    }
    for row in mutation
        .operators
        .iter()
        .flat_map(|operators| &operators.counts)
    {
        let equivalent = if row.equivalent > 0 {
            format!(", {} declared equivalent", row.equivalent)
        } else {
            String::new()
        };
        let compile_errors = if row.compile_errors > 0 {
            format!(", {} compile-error", row.compile_errors)
        } else {
            String::new()
        };
        let _ = writeln!(
            output,
            "Operator {}: {} eligible site(s), {} excluded; \
             {} planned, {} completed{equivalent}{compile_errors}, {} job(s)",
            row.operator,
            row.eligible_sites,
            row.excluded_sites,
            row.planned,
            row.completed,
            row.jobs_attempted
        );
    }
    let _ = writeln!(
        output,
        "Workers: {} requested, {} used; {} additional baseline job(s)",
        mutation.workers_requested,
        mutation.workers_used,
        mutation.worker_baseline_jobs()
    );
    if mutation.switching {
        let _ = writeln!(
            output,
            "Prepared baseline: {} job(s)",
            mutation.prepared_baseline_jobs()
        );
    }
    let _ = writeln!(
        output,
        "Mutation work: {} completed, {} not run, {} unresolved",
        mutation.completed(),
        mutation.not_run(),
        mutation.unresolved()
    );
    let diagnostics = mutation.diagnostics();
    write_unresolved(
        output,
        "Unresolved breakdown",
        mutation,
        &diagnostics.unresolved,
    );
    write_timeouts(output, mutation);
    let _ = writeln!(
        output,
        "Mutation throughput: {} mutant/s, {} job/s; mutant worker time {} ms",
        or_unavailable(diagnostics.mutants_per_second),
        or_unavailable(diagnostics.jobs_per_second),
        json!(diagnostics.worker_time_ms)
    );
    if !diagnostics.slowest.is_empty() {
        let _ = writeln!(output, "Slowest mutant executions:");
        for (ms, outcome) in &diagnostics.slowest {
            let _ = writeln!(
                output,
                "  #{} {:?}: {} ms ({})",
                outcome.mutant.id,
                outcome.mutant.path,
                json!(ms),
                outcome.verdict.label()
            );
        }
    }
    for outcome in &mutation.outcomes {
        let mutant = &outcome.mutant;
        let _ = writeln!(
            output,
            "  #{} {:?} byte {} {:?} -> {:?}: {}{}",
            mutant.id,
            mutant.path,
            mutant.offset,
            mutant.original,
            mutant.replacement,
            outcome.verdict.label(),
            mutant_deadlines(outcome, setups)
        );
    }
    if let Some(error) = &mutation.error {
        let _ = writeln!(output, "Mutation error: {}", json!(error));
    }
}

fn write_timings(output: &mut String, report: &Report) {
    let result = report.result.as_ref().ok();
    let _ = writeln!(
        output,
        "Wall time: {:.1} ms; jobs attempted: {}",
        report.wall_ms,
        result.map_or("unknown".into(), |result| result
            .jobs_attempted()
            .to_string())
    );
    let phases = result.map(Assessment::timings);
    let mutation = result.and_then(Assessment::mutation);
    // Switch timings are reported only for the switching strategy.
    let switching = mutation.filter(|mutation| mutation.switching);
    for (label, value) in [
        ("Capture", report.capture_ms),
        ("Execution", result.map(Assessment::execution_ms)),
        ("Analysis", phases.map(|timings| timings.analysis_ms)),
        (
            "Runner preparation",
            phases.map(|timings| timings.preparation_ms),
        ),
        (
            "Original typechecks",
            phases.and_then(|timings| timings.typecheck_ms),
        ),
        (
            "Original baselines",
            phases.and_then(|timings| timings.baseline_ms),
        ),
        (
            "Coverage collection",
            phases.and_then(|timings| timings.coverage_ms),
        ),
        (
            "Coverage attribution",
            phases.map(|timings| timings.attribution_ms),
        ),
        ("Primary cleanup", phases.map(|timings| timings.cleanup_ms)),
        (
            "Worker preparation",
            mutation.map(|mutation| mutation.worker_preparation_ms),
        ),
        (
            "Switch preparation",
            switching.and_then(|mutation| mutation.switch_preparation_ms),
        ),
        (
            "Prepared baseline",
            switching.and_then(|mutation| mutation.prepared_baseline_ms),
        ),
        (
            "Mutation scheduling",
            mutation.map(|mutation| mutation.mutation_wall_ms),
        ),
        (
            "Worker cleanup",
            mutation.map(|mutation| mutation.worker_cleanup_ms),
        ),
    ] {
        if let Some(ms) = value {
            let _ = writeln!(output, "{label}: {ms:.1} ms");
        }
    }
}

fn readable(report: &Report) -> String {
    let state = if report.signal.is_some() {
        "cancelled"
    } else if report.complete() {
        "complete"
    } else {
        "incomplete"
    };
    let mut output = format!(
        "Seshat {}: {state}\n",
        report.mode.map_or("unknown", command_name)
    );
    if let Some(quality) = &report.quality {
        write_quality(&mut output, quality);
    }
    if let Some(scope) = &report.scope {
        let _ = writeln!(
            output,
            "Scope: {} source file(s), {} setup(s)",
            scope.files.len(),
            scope.setups.len()
        );
    }
    let result = report.result.as_ref().ok();
    if let Some(ranking) = result.and_then(Assessment::ranking) {
        match ranking.examined() {
            Ok(examined) => {
                let _ = writeln!(output, "History ranking: {examined} commit(s) examined");
            }
            Err(reason) => {
                let _ = writeln!(output, "History ranking skipped: {reason}");
            }
        }
    }
    if let Some(result) = result {
        for source in result.sources() {
            write_source(&mut output, source, result.ranking());
        }
        if let Some(pseudo) = result.pseudo_testing() {
            write_pseudo_testing(&mut output, pseudo, result.setups());
        }
        for setup in result.setups() {
            write_setup(&mut output, setup);
        }
        write_diagnostics(&mut output, result.diagnostics());
        if let Some(mutation) = result.mutation() {
            write_mutation(&mut output, mutation, result.setups());
        }
    }
    if let Some(error) = report.error() {
        let _ = writeln!(output, "Error: {}", json!(error));
    }
    if let Some(error) = result.and_then(Assessment::cleanup_error) {
        let _ = writeln!(output, "Cleanup error: {}", json!(error));
    }
    write_timings(&mut output, report);
    if !report.complete() {
        output
            .push_str("No complete assurance result. Use --json for retained execution details.\n");
    }
    output
}

fn write_information(output: &str) -> ExitCode {
    match io::stdout().lock().write_all(output.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "seshat: write information: {error}");
            crate::EXIT_INCOMPLETE.into()
        }
    }
}

pub fn main() -> ExitCode {
    let started = Instant::now();
    let raw: Vec<_> = env::args_os().skip(1).collect();
    let json_requested = raw.iter().any(|arg| arg == "--json");
    let action = raw
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "arguments must be UTF-8".to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|args| parse(&args));
    let (report, status, as_json) = match action {
        Ok(Action::Help) => return write_information(HELP),
        Ok(Action::Version) => {
            return write_information(&format!("seshat {}\n", env!("CARGO_PKG_VERSION")));
        }
        Err(error) => {
            if !json_requested {
                let _ = writeln!(io::stderr().lock(), "seshat: {error}");
                return crate::EXIT_INCOMPLETE.into();
            }
            let (report, status) = report(
                None,
                None,
                Err(error),
                started.elapsed().as_secs_f64() * 1000.0,
                None,
                None,
            );
            (report, status, json_requested)
        }
        Ok(Action::Run(options)) => {
            let mut scope = None;
            let mut capture_ms = None;
            let mut thresholds = None;
            let mut history_ranking = None;
            let result = (|| {
                execution::install_cancellation()?;
                progress(options.progress, "capturing configured inputs");
                let capture_started = Instant::now();
                let captured =
                    CapturedProject::capture(&options.config, &options.scratch, Some(options.mode));
                capture_ms = Some(capture_started.elapsed().as_secs_f64() * 1000.0);
                let mut project = captured?;
                thresholds = Some(project.thresholds());
                let files = scope.insert(project.scope()).files.len();
                history_ranking = project.take_history_ranking();
                progress(
                    options.progress,
                    &format!(
                        "running {} for {files} source file(s)",
                        command_name(options.mode),
                    ),
                );
                project.assess_with_strategy(
                    options.mode,
                    options.progress,
                    options.experimental_switching,
                )
            })();
            let (mut report, status) = report(
                Some(options.mode),
                scope,
                result,
                started.elapsed().as_secs_f64() * 1000.0,
                capture_ms,
                thresholds,
            );
            // After quality, whose errors follow the original source order.
            if let (Some(ranking), Ok(assessment)) = (history_ranking, &mut report.result) {
                assessment.rank(ranking);
            }
            (report, status, options.json)
        }
    };
    let output = if as_json {
        format!("{}\n", report.json())
    } else {
        readable(&report)
    };
    write_output(&output, status)
}

#[cfg(test)]
fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The JSON report, the terminal report and the exit status for a result.
#[cfg(test)]
fn evaluate(
    mode: Option<AssessmentMode>,
    result: Result<Assessment, String>,
    thresholds: Option<Thresholds>,
) -> (Value, String, u8) {
    let (report, status) = report(mode, None, result, 1.0, None, thresholds);
    let rendered = readable(&report);
    (report.json(), rendered, status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        analysis::EquivalentDeclaration,
        assessment::{DeclarationStatus, TestState},
        coverage::{CoverageResult, InferredAny, InferredAnyFindings},
        execution::{Check, OperatorCount, SetupSelection},
    };

    fn source(path: &str, result: CoverageResult) -> SourceAttribution {
        SourceAttribution {
            path: path.into(),
            result: Ok(result),
        }
    }

    fn assessment(sources: Vec<SourceAttribution>) -> Assessment {
        Assessment::example(AssessmentMode::Check, sources, Vec::new())
    }

    fn with_setups(setups: Vec<SetupCheck>) -> Assessment {
        Assessment::example(AssessmentMode::Check, Vec::new(), setups)
    }

    fn with_mutation(result: Assessment, mutation: MutationReport) -> Assessment {
        let extreme = MutationReport::example(Vec::new(), true, None);
        result.with_phases(PseudoTestingReport::example(extreme), mutation)
    }

    fn rendered(result: Assessment) -> String {
        evaluate(None, Ok(result), None).1
    }

    fn row(name: &str, status: CoverageStatus, cognitive_complexity: u32) -> FunctionCoverage {
        let mut row = FunctionCoverage::example(name, status, None);
        row.cognitive_complexity = cognitive_complexity;
        row
    }

    fn measured(crap: f64, cognitive_complexity: u32) -> FunctionCoverage {
        let mut row = FunctionCoverage::example("f", CoverageStatus::Measured, Some(crap));
        row.cognitive_complexity = cognitive_complexity;
        row
    }

    fn timed_out(job_timed_out: bool, test_timed_out: bool) -> MutantSetup {
        MutantSetup::example(TestState::TimedOut, job_timed_out, test_timed_out)
    }

    #[test]
    fn browser_adapter_errors_are_readable() {
        let mut setup = SetupCheck::example("browser");
        setup.baseline = Check::example(
            TestState::ExecutionError,
            json!({"adapterError":"runner.runTask already exists"}),
        );
        assert!(
            rendered(with_setups(vec![setup]))
                .contains("  baseline: \"runner.runTask already exists\"\n")
        );
    }

    #[test]
    fn readable_names_coverage_problems_per_source() {
        let mut a = CoverageResult::example(Vec::new());
        a.problems = vec![
            "missing source coverage: /a.ts".into(),
            "bad\u{1b}[31m\u{9b}\u{202e}".into(),
        ];
        let output = rendered(assessment(vec![
            source("src/a.ts", a),
            source("src/b.ts", CoverageResult::example(Vec::new())),
        ]));
        assert!(output.contains(
            "Source \"src/a.ts\"\n  Coverage problem: \"missing source coverage: /a.ts\"\n  Coverage problem: \"bad\\u{1b}[31m\\u{9b}\\u{202e}\"\nSource \"src/b.ts\"\n"
        ), "{output}");
    }

    #[test]
    fn selection_fallback_is_reported_once_per_setup() {
        let setups = [
            (
                "unit",
                SetupSelection::unavailable_example("unsupported-test-command", Some("--changed")),
            ),
            (
                "coverage",
                SetupSelection::unavailable_example("attribution-unavailable", None),
            ),
            ("selected", SetupSelection::Available),
            ("unreached", SetupSelection::NotRun),
        ]
        .into_iter()
        .map(|(name, selection)| {
            let mut setup = SetupCheck::example(name);
            setup.selection = selection;
            setup
        })
        .collect();
        let output = rendered(with_setups(setups));
        assert_eq!(output.matches("Test selection unavailable:").count(), 2);
        assert_eq!(
            output
                .matches("unsupported-test-command, option \"--changed\"")
                .count(),
            1
        );
        assert_eq!(
            output
                .matches("attribution-unavailable; using the full test command.")
                .count(),
            1
        );
    }

    #[test]
    fn readable_keeps_excluded_operator_sites_visible() {
        let mut excluded = OperatorCount::example("expression-statement");
        excluded.excluded_sites = 2;
        let mutation =
            MutationReport::example(Vec::new(), true, None).with_operator_counts(vec![excluded]);
        let output = rendered(with_mutation(assessment(Vec::new()), mutation));
        assert!(output.contains("Operator expression-statement: 0 eligible site(s), 2 excluded; 0 planned, 0 completed, 0 job(s)"));
    }

    #[test]
    fn readable_warns_about_unverified_browser_setups() {
        let browser =
            |setup: &str, name: &str, headless: bool, default_launch: bool, supported: bool| {
                let mut version = RunnerVersion::example(setup);
                version.browser = Some((
                    json!({"provider":"playwright","name":name,
                        "headless":headless,"defaultLaunch":default_launch}),
                    supported,
                ));
                version
            };
        let output = rendered(assessment(Vec::new()).with_runner_versions(vec![
            browser("verified", "chromium", true, true, true),
            browser("webkit", "webkit", true, true, false),
            browser("headed", "firefox", false, true, false),
            browser("both", "chromium", false, false, false),
            RunnerVersion::example("node"),
        ]));
        assert_eq!(output.matches("Warning:").count(), 3);
        assert!(output.contains("Warning: setup \"webkit\" uses Vitest browser mode with \"playwright\" \"webkit\", which Seshat has not verified."));
        assert!(output.contains("\"firefox\" (headed; set browser.headless to true), which"));
        assert!(output.contains(
            "\"chromium\" (headed; set browser.headless to true, custom Playwright launch), which"
        ));
    }

    #[test]
    fn readable_explains_inactive_observers_per_setup() {
        let version = |setup: &str, node: Option<&str>, inactive: Option<&'static str>| {
            let mut version = RunnerVersion::example(setup);
            version.node = node.map(str::to_owned);
            version.observer_inactive = inactive;
            version
        };
        let output = rendered(assessment(Vec::new()).with_runner_versions(vec![
            version("verified", Some("24.21.0"), None),
            version("unsupported", Some("24.19.0"), Some("node-version")),
            version("missing", None, Some("node-version")),
            version("jest\u{001b}", None, Some("runner")),
        ]));
        assert_eq!(
            output.matches("Import-failure observer inactive").count(),
            3
        );
        assert!(!output.contains("inactive for setup \"verified\""));
        assert!(output.contains("inactive for setup \"unsupported\" (node-version)"));
        assert!(output.contains("Node \"24.19.0\""));
        assert!(output.contains(
            "unavailable or outside >=24.20.0 <25; ambiguous import crashes remain execution errors"
        ));
        assert!(output.contains("inactive for setup \"missing\" (node-version)"));
        assert!(output.contains("(runner): this observer is only used by the Node test runner"));
        assert!(!output.contains('\u{001b}'));
    }

    #[test]
    fn readable_coverage_suppressions_keep_counts_and_unscored_status_visible() {
        let mut ignored = row("ignored", CoverageStatus::Suppressed, 0);
        ignored.coverage_suppressions = 1;
        let mut partial = row("partial", CoverageStatus::PartiallySuppressed, 1);
        partial.complexity = 2;
        partial.coverage_suppressions = 1;
        partial.coverage = Some(1.0);
        (partial.covered, partial.total) = (1, 1);
        (partial.branch_covered, partial.branch_total) = (1, 2);
        partial.branch_coverage = Some(0.5);
        let mut result = CoverageResult::example(vec![ignored, partial]);
        result.coverage_suppressions = vec![json!({}), json!({})];
        let output = rendered(assessment(vec![source("source.ts", result)]));
        assert!(output.contains("statements suppressed, CRAP suppressed"));
        assert!(output.contains("statements 1/1, branches 1/2, CRAP partially suppressed"));
        assert!(output.contains("Coverage suppression hints: 1"));
        assert!(output.contains("Coverage suppression hints in file: 2"));
    }

    #[test]
    fn readable_type_safety_keeps_static_findings_and_unknown_config_visible() {
        let mut f = row("f", CoverageStatus::Unknown, 3);
        f.type_safety = TypeSafety {
            explicit_any: 2,
            type_assertions: 2,
            double_assertions: 1,
            non_null_assertions: 1,
            ts_ignore: 0,
            ts_expect_error: 1,
            ts_nocheck: 0,
        };
        f.inferred_any = Some(vec![InferredAny {
            setup: "unit".into(),
            findings: InferredAnyFindings::Known(vec![json!({}); 3]),
        }]);
        let mut result = CoverageResult::example(vec![f]);
        result.type_safety.unowned.ts_nocheck = 1;
        let mut setup = SetupCheck::example("unit");
        setup.compiler_strictness = Some(CompilerStrictness::unknown("missing config\u{001b}[2J"));
        setup.inferred_any = Some(InferredAnySummary {
            error: Some("unresolved type\u{001b}[2J".into()),
            ..InferredAnySummary::default()
        });
        let output = rendered(
            Assessment::example(
                AssessmentMode::Crap,
                vec![source("source.ts", result)],
                vec![setup],
            )
            .incomplete(),
        );
        assert!(output.contains("cognitive complexity 3"));
        assert!(output.contains("any 2, assertions 2 (double 1), non-null 1"));
        // Every count is shown, not only the non-zero ones.
        assert!(output.contains("Type safety outside function rows: {\"doubleAssertions\":0,\"explicitAny\":0,\"nonNullAssertions\":0,\"tsExpectError\":0,\"tsIgnore\":0,\"tsNocheck\":1,\"typeAssertions\":0}"));
        assert!(output.contains("Compiler strictness: unknown"));
        assert!(output.contains("Inferred any, setup \"unit\": 3"));
        assert!(output.contains("Inferred any: unknown"));
        assert!(output.contains("unresolved type\\u{1b}[2J"));
        assert!(output.contains("missing config\\u{1b}[2J"));
        assert!(!output.contains('\u{001b}'));
    }

    #[test]
    fn cognitive_thresholds_ignore_coverage_status_and_include_zero() {
        let limits = |value| Thresholds {
            max_cognitive_complexity: Some(value),
            ..Thresholds::default()
        };
        for mode in [
            AssessmentMode::Check,
            AssessmentMode::Crap,
            AssessmentMode::Mutate,
        ] {
            for (maximum, limit, expected) in [(0, 0.0, 0), (3, 3.0, 0), (3, 2.9999, 1)] {
                let result = || {
                    assessment(vec![source(
                        "a.ts",
                        CoverageResult::example(vec![
                            measured(22.5, 0),
                            row("unknown", CoverageStatus::Unknown, maximum),
                            row("empty", CoverageStatus::NotApplicable, 0),
                            row("field", CoverageStatus::ComplexityOnly, 99),
                        ]),
                    )])
                };
                let (value, _, code) = evaluate(Some(mode), Ok(result()), Some(limits(limit)));
                assert_eq!(code, expected);
                assert_eq!(
                    value["quality"]["checks"][0]["metric"],
                    "maxCognitiveComplexity"
                );
                assert_eq!(
                    value["quality"]["checks"][0]["actual"].as_f64(),
                    Some(maximum as f64)
                );
                assert_eq!(value["result"]["sources"], result().json()["sources"]);
                let (value, _, code) =
                    evaluate(Some(mode), Ok(result().incomplete()), Some(limits(limit)));
                assert_eq!(code, 2);
                assert_eq!(value["quality"]["checks"][0]["state"], "incomplete");
                assert!(value["quality"]["checks"][0]["actual"].is_null());
            }
            let (value, _, code) = evaluate(
                Some(mode),
                Ok(assessment(vec![source(
                    "a.ts",
                    CoverageResult::example(vec![row("field", CoverageStatus::ComplexityOnly, 99)]),
                )])),
                Some(limits(0.0)),
            );
            assert_eq!(code, 0);
            assert_eq!(value["quality"]["checks"][0]["state"], "not-applicable");
        }
    }

    #[test]
    fn threshold_boundaries_and_incomplete_precedence() {
        let result = || {
            with_mutation(
                assessment(vec![
                    source("a.ts", CoverageResult::example(vec![measured(1.0, 0)])),
                    source(
                        "b.ts",
                        CoverageResult::example(vec![
                            measured(22.5, 0),
                            row("empty", CoverageStatus::NotApplicable, 0),
                        ]),
                    ),
                ]),
                MutationReport::example(Vec::new(), true, Some(50.0)),
            )
        };
        for (max_crap, min_mutation_score, status) in [
            (22.5, 50.0, 0),
            (22.49999, 50.0, 1),
            (22.5, 50.00001, 1),
            (0.0, 100.0, 1),
        ] {
            let limits = Thresholds {
                max_crap: Some(max_crap),
                min_mutation_score: Some(min_mutation_score),
                ..Thresholds::default()
            };
            let (report, rendered, code) =
                evaluate(Some(AssessmentMode::Check), Ok(result()), Some(limits));
            assert_eq!(code, status);
            assert_eq!(report["complete"], true);
            assert_eq!(report["quality"]["checks"][0]["actual"], 22.5);
            assert_eq!(
                report["quality"]["state"],
                if status == 0 { "passed" } else { "failed" }
            );
            assert!(rendered.contains(if status == 0 {
                "Quality thresholds: passed"
            } else {
                "Quality thresholds: failed"
            }));
        }
        let limits = Thresholds {
            max_crap: Some(0.0),
            min_mutation_score: Some(100.0),
            ..Thresholds::default()
        };
        let (report, _, code) = evaluate(
            Some(AssessmentMode::Check),
            Ok(result().incomplete()),
            Some(limits),
        );
        assert_eq!(code, 2);
        assert_eq!(report["quality"]["state"], "incomplete");
        assert!(
            array(&report["quality"]["checks"])
                .iter()
                .all(|c| c["state"] == "incomplete" && c["actual"].is_null())
        );
        assert_eq!(
            quality(
                Some(AssessmentMode::Check),
                Some(&result()),
                Thresholds::default()
            )
            .state,
            State::NotConfigured
        );
    }

    // Measured rows always have a CRAP score now (#75), so what remains is
    // that a crap-only threshold is not requested by mutate, and that an
    // earlier failure keeps its error.
    #[test]
    fn crap_thresholds_skip_mutate_and_keep_earlier_failures() {
        let limits = Thresholds {
            max_crap: Some(10.0),
            min_mutation_score: Some(50.0),
            ..Thresholds::default()
        };
        let result = with_mutation(
            assessment(vec![source(
                "a.ts",
                CoverageResult::example(vec![measured(1.0, 0)]),
            )]),
            MutationReport::example(Vec::new(), true, Some(100.0)),
        );
        let (value, _, status) = evaluate(Some(AssessmentMode::Mutate), Ok(result), Some(limits));
        assert_eq!(status, 0);
        assert_eq!(value["quality"]["checks"][0]["state"], "not-requested");
        let (value, _, status) = evaluate(
            Some(AssessmentMode::Check),
            Err("earlier failure".into()),
            Some(limits),
        );
        assert_eq!(status, 2);
        assert_eq!(value["result"]["error"], "earlier failure");
    }

    #[test]
    fn thresholds_do_not_invent_scores_or_request_extra_assessments() {
        let limits = Thresholds {
            max_crap: Some(0.0),
            min_mutation_score: Some(100.0),
            ..Thresholds::default()
        };
        for mode in [
            AssessmentMode::Check,
            AssessmentMode::Crap,
            AssessmentMode::Mutate,
        ] {
            let empty = with_mutation(
                assessment(vec![source(
                    "a.ts",
                    CoverageResult::example(vec![row("field", CoverageStatus::ComplexityOnly, 0)]),
                )]),
                MutationReport::example(Vec::new(), true, None),
            );
            let (report, _, code) = evaluate(Some(mode), Ok(empty), Some(limits));
            assert_eq!(code, 0);
            assert_eq!(report["quality"]["state"], "not-evaluated");
            let checks = array(&report["quality"]["checks"]);
            assert_eq!(
                checks[0]["state"],
                if mode == AssessmentMode::Mutate {
                    "not-requested"
                } else {
                    "not-applicable"
                }
            );
            assert_eq!(
                checks[1]["state"],
                if mode == AssessmentMode::Crap {
                    "not-requested"
                } else {
                    "not-applicable"
                }
            );
            assert!(checks.iter().all(|c| c["actual"].is_null()));
        }
    }

    #[test]
    fn partial_suppression_is_excluded_only_from_crap_thresholds() {
        for (measured_too, expected, actual) in [
            (false, "not-applicable", Value::Null),
            (true, "failed", json!(2.5)),
        ] {
            let mut partial = row("partial", CoverageStatus::PartiallySuppressed, 3);
            partial.coverage = Some(1.0);
            let mut functions = vec![partial];
            if measured_too {
                functions.push(measured(2.5, 0));
            }
            let (value, _, code) = evaluate(
                Some(AssessmentMode::Crap),
                Ok(assessment(vec![source(
                    "a.ts",
                    CoverageResult::example(functions),
                )])),
                Some(Thresholds {
                    max_crap: Some(2.0),
                    max_cognitive_complexity: Some(2.0),
                    ..Thresholds::default()
                }),
            );
            assert_eq!(code, 1);
            assert_eq!(value["complete"], true);
            assert_eq!(value["quality"]["checks"][0]["state"], expected);
            assert_eq!(value["quality"]["checks"][0]["actual"], actual);
            assert_eq!(value["quality"]["checks"][1]["state"], "failed");
        }
    }

    #[test]
    fn arguments_reject_ambiguity_before_execution() {
        for args in [
            vec![],
            vec!["bogus"],
            vec!["check", "--config"],
            vec!["check", "--config", "--json"],
            vec!["check", "--config", ""],
            vec!["check", "--config=./seshat.json"],
            vec!["check", "--scratch=./scratch"],
            vec!["check", "--", "--json"],
            vec!["check", "--version"],
            vec!["check", "--json", "--json"],
            vec!["check", "extra"],
            vec!["check", "--wat"],
            vec!["check", "--help", "extra"],
        ] {
            assert!(parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).is_err());
        }
        for command in ["check", "crap", "mutate"] {
            let Action::Run(options) =
                parse(&[command.into(), "--json".into(), "--no-progress".into()]).unwrap()
            else {
                panic!()
            };
            assert!(options.json);
            assert!(!options.progress);
        }
        let Action::Run(options) =
            parse(&["check".into(), "--experimental-switching".into()]).unwrap()
        else {
            panic!()
        };
        assert!(options.experimental_switching);
        assert!(parse(&["crap".into(), "--experimental-switching".into()]).is_err());
    }
    #[test]
    fn path_arguments_accept_unambiguous_leading_dashes() {
        for path in [PathBuf::from("./--json"), env::temp_dir().join("--json")] {
            let Action::Run(options) = parse(&[
                "check".into(),
                "--config".into(),
                path.to_str().unwrap().into(),
                "--scratch".into(),
                path.to_str().unwrap().into(),
            ])
            .unwrap() else {
                panic!()
            };
            assert_eq!(options.config, path);
            assert_eq!(options.scratch, path);
            assert!(!options.json);
        }
    }

    #[test]
    fn readable_errors_omit_nulls_and_distinguish_cleanup() {
        for error in [None, Some("failed\u{001b}[2J\nnext")] {
            let source = SourceAttribution {
                path: "source.ts".into(),
                result: error.map_or_else(
                    || Ok(CoverageResult::example(Vec::new())),
                    |error| Err(error.into()),
                ),
            };
            let mut mutation = MutationReport::example(Vec::new(), false, None);
            mutation.error = error.map(str::to_owned);
            let mut result = with_mutation(assessment(vec![source]), mutation).incomplete();
            if let Some(error) = error {
                result = result.with_cleanup_error(error);
            }
            let (report, _) = report(
                Some(AssessmentMode::Check),
                None,
                Ok(result),
                1.0,
                None,
                None,
            );
            // A result's own error is the CLI's, set when thresholds cannot be evaluated.
            let report = Report {
                error: error.map(str::to_owned),
                ..report
            };
            let rendered = readable(&report);
            assert!(!rendered.contains("error: null"));
            assert!(!rendered.contains("Error: null"));
            assert!(!rendered.contains('\u{001b}'));
            if let Some(error) = error {
                assert!(rendered.contains(&format!("Error: {}", json!(error))));
                assert!(rendered.contains(&format!("Cleanup error: {}", json!(error))));
            } else {
                assert!(!rendered.contains("Cleanup error:"));
            }
        }
    }

    #[test]
    fn unknown_is_not_zero_and_terminal_controls_are_escaped() {
        let mut f = row("f", CoverageStatus::Unknown, 0);
        f.complexity = 2;
        let (report, rendered, code) = evaluate(
            Some(AssessmentMode::Crap),
            Ok(Assessment::example(
                AssessmentMode::Crap,
                vec![source(
                    "evil\u{001b}[2J.ts",
                    CoverageResult::example(vec![f]),
                )],
                Vec::new(),
            )
            .incomplete()),
            None,
        );
        assert_eq!(code, 2);
        assert!(report["timings"]["captureMs"].is_null());
        assert!(!rendered.contains('\u{001b}'));
        assert!(rendered.contains("CRAP unknown"));
        assert!(rendered.contains("statements unknown"));
        // Only a run without an assessment has no job count.
        let (_, rendered, _) = evaluate(Some(AssessmentMode::Crap), Err("failed".into()), None);
        assert!(rendered.contains("jobs attempted: unknown"));
    }

    #[test]
    fn unknown_crap_retains_measured_statement_display() {
        let mut f = row("f", CoverageStatus::Unknown, 0);
        f.complexity = 2;
        (f.covered, f.total) = (1, 2);
        f.coverage = Some(0.5);
        let (_, rendered, code) = evaluate(
            Some(AssessmentMode::Crap),
            Ok(assessment(vec![source("a.ts", CoverageResult::example(vec![f]))]).incomplete()),
            None,
        );
        assert_eq!(code, 2);
        assert!(rendered.contains("statements 1/2, CRAP unknown"));
    }

    #[test]
    fn unscored_functions_and_empty_mutation_scope_are_not_failures() {
        let mut covered = FunctionCoverage::example("covered", CoverageStatus::Measured, Some(1.0));
        (covered.covered, covered.total) = (1, 1);
        let mut branched =
            FunctionCoverage::example("branched", CoverageStatus::Measured, Some(2.5));
        branched.complexity = 2;
        (branched.covered, branched.total) = (1, 1);
        (branched.branch_covered, branched.branch_total) = (1, 2);
        let mut field = row("field", CoverageStatus::ComplexityOnly, 0);
        field.complexity = 2;
        let result = with_mutation(
            assessment(vec![source(
                "a.ts",
                CoverageResult::example(vec![
                    row("empty", CoverageStatus::NotApplicable, 0),
                    field,
                    covered,
                    branched,
                ]),
            )]),
            MutationReport::example(Vec::new(), true, None),
        );
        let (report, code) = report(
            Some(AssessmentMode::Check),
            None,
            Ok(result),
            1.0,
            Some(0.5),
            None,
        );
        assert_eq!(code, 0);
        let rendered = readable(&report);
        assert!(rendered.contains("CRAP not applicable (complexity only)"));
        assert!(rendered.contains("statements 1/1, CRAP 1.000"));
        assert!(rendered.contains("statements 1/1, branches 1/2, CRAP 2.500"));
        assert!(rendered.contains("score not applicable"));
        assert!(rendered.contains("Capture: 0.5 ms"));
        assert!(!rendered.contains("CRAP unknown"));
    }

    #[test]
    fn declared_equivalents_stay_visible_without_inventing_a_score() {
        let declared = |compile_errors: usize| {
            let declaration =
                |start: u32, original, replacement, reason: &str, local_id| EquivalentDeclaration {
                    start,
                    end: start + 30,
                    offset: start as usize + 31,
                    original,
                    replacement,
                    reason: reason.into(),
                    local_id,
                };
            let mut result = CoverageResult::example(Vec::new());
            let mut equivalent = declaration(10, "??", "||", "value is 1-5 or null", Some(0));
            equivalent.end = 50;
            result.declare(equivalent);
            result.declare(declaration(60, "!", "", "always boolean", Some(1)));
            result.declare(declaration(100, "<", "<=", "disabled", None));
            result.resolve_declaration(0, DeclarationStatus::Equivalent);
            result.resolve_declaration(1, DeclarationStatus::Stale);
            let ran = || vec![MutantSetup::example(TestState::Passed, false, false)];
            let mut outcomes = vec![
                MutantOutcome::example(0, Verdict::Equivalent, ran()).declared(),
                MutantOutcome::example(1, Verdict::Killed, ran()).declared(),
            ];
            for id in 0..compile_errors {
                let rejected = MutantSetup::example(TestState::CompileError, false, false);
                outcomes.push(MutantOutcome::example(
                    2 + id,
                    Verdict::CompileError,
                    vec![rejected],
                ));
            }
            let mut mutation = MutationReport::example(outcomes, true, Some(100.0));
            (mutation.killed, mutation.equivalent) = (1, 1);
            mutation.compile_errors = compile_errors;
            let mut count = OperatorCount::example("??");
            count.eligible_sites = 1;
            (count.planned, count.equivalent, count.completed) = (1, 1, 1);
            count.jobs_attempted = 1;
            count.compile_errors = compile_errors;
            with_mutation(
                assessment(vec![source("a.ts", result)]),
                mutation.with_operator_counts(vec![count]),
            )
        };
        let limits = Some(Thresholds {
            min_mutation_score: Some(95.0),
            ..Thresholds::default()
        });
        let (_, rendered, code) = evaluate(Some(AssessmentMode::Mutate), Ok(declared(0)), limits);
        assert_eq!(code, 0);
        assert!(rendered.contains("2 planned, 1 killed, 0 survived; score 100.00%"));
        assert!(rendered.contains(
            "Declared equivalent: 1 excluded from the score, 1 stale (killed). Equivalence is declared, not proved."
        ));
        assert!(rendered.contains("1 completed, 1 declared equivalent, 1 job(s)"));
        let (_, rendered, _) = evaluate(Some(AssessmentMode::Mutate), Ok(declared(2)), limits);
        assert!(
            rendered.contains("Compile errors: 2 rejected by typecheck, excluded from the score.")
        );
        assert!(rendered.contains("1 declared equivalent, 2 compile-error, 1 job(s)"));
        assert!(rendered.contains(
            "Declared equivalent, bytes 10-50: \"??\" -> \"||\", equivalent; reason \"value is 1-5 or null\""
        ));
        assert!(rendered.contains("\"!\" -> \"\", stale"));
        assert!(rendered.contains("\"<\" -> \"<=\", inactive"));
        // Every mutant declared equivalent: complete, but nothing to score.
        let ran = || vec![MutantSetup::example(TestState::Passed, false, false)];
        let mut mutation = MutationReport::example(
            vec![
                MutantOutcome::example(0, Verdict::Equivalent, ran()).declared(),
                MutantOutcome::example(1, Verdict::Equivalent, ran()).declared(),
            ],
            true,
            None,
        );
        mutation.equivalent = 2;
        let (all, rendered, code) = evaluate(
            Some(AssessmentMode::Mutate),
            Ok(with_mutation(assessment(Vec::new()), mutation)),
            limits,
        );
        assert_eq!(code, 0);
        assert_eq!(all["quality"]["checks"][0]["state"], "not-applicable");
        assert!(rendered.contains("score not applicable"));
    }

    #[test]
    fn counted_timeouts_can_pass_thresholds_without_claiming_a_withheld_score() {
        for (score, limit, status) in [(100.0, 100.0, 0), (50.0, 80.0, 1)] {
            let counted =
                || MutantOutcome::example(0, Verdict::CountedTimeout, vec![timed_out(false, true)]);
            let mut extreme = MutationReport::example(vec![counted().extreme("f")], true, None);
            extreme.counted_timeouts = 1;
            let mut outcomes = vec![counted()];
            if score != 100.0 {
                outcomes.push(MutantOutcome::example(
                    1,
                    Verdict::Survived,
                    vec![MutantSetup::example(TestState::Passed, false, false)],
                ));
            }
            let mut mutation = MutationReport::example(outcomes, true, Some(score));
            mutation.counted_timeouts = 1;
            mutation.survived = usize::from(score != 100.0);
            let result =
                assessment(Vec::new()).with_phases(PseudoTestingReport::example(extreme), mutation);
            let (report, rendered, code) = evaluate(
                Some(AssessmentMode::Mutate),
                Ok(result),
                Some(Thresholds {
                    min_mutation_score: Some(limit),
                    ..Thresholds::default()
                }),
            );
            assert_eq!(code, status);
            assert_eq!(report["quality"]["checks"][0]["actual"], score);
            assert!(rendered.contains("Timeouts counted as killed: 1."));
            assert!(rendered.contains("Extreme timeouts counted as killed: 1."));
            assert!(rendered.contains("Unresolved breakdown: timed-out 0 (runner-reported 0)"));
            assert!(!rendered.contains("score is withheld"));
            assert!(!rendered.contains("scheduling stopped"));
        }
    }

    #[test]
    fn mutation_timeouts_explain_withheld_scores_and_unrun_work() {
        let state = |name: &str| match name {
            "failed" => TestState::Failed,
            "timed-out" => TestState::TimedOut,
            "execution-error" => TestState::ExecutionError,
            "cancelled" => TestState::Cancelled,
            _ => TestState::Passed,
        };
        for (states, not_run, expected_timeout, expected_unrun) in [
            (
                vec![(Verdict::TimedOut, vec!["failed", "timed-out"])],
                1,
                "Timeouts affected 1 mutant.",
                "1 mutant was not run.",
            ),
            (
                vec![
                    (Verdict::TimedOut, vec!["timed-out"]),
                    (Verdict::TimedOut, vec!["timed-out"]),
                ],
                42,
                "Timeouts affected 2 mutants.",
                "42 mutants were not run.",
            ),
            (
                vec![
                    (Verdict::TimedOut, vec!["timed-out"]),
                    (Verdict::Survived, vec!["passed"]),
                ],
                0,
                "Timeouts affected 1 mutant.",
                "No mutants were left unrun.",
            ),
            (
                vec![
                    (Verdict::TimedOut, vec!["timed-out", "execution-error"]),
                    (Verdict::Cancelled, vec!["cancelled"]),
                ],
                1,
                "Timeouts affected 1 mutant.",
                "1 mutant was not run.",
            ),
            (
                vec![(Verdict::ExecutionError, vec!["execution-error"])],
                1,
                "",
                "",
            ),
        ] {
            let mut outcomes: Vec<_> = states
                .iter()
                .enumerate()
                .map(|(id, (verdict, setups))| {
                    let setups = setups
                        .iter()
                        .map(|name| MutantSetup::example(state(name), false, false))
                        .collect();
                    MutantOutcome::example(id, *verdict, setups)
                })
                .collect();
            for id in 0..not_run {
                outcomes.push(MutantOutcome::example(
                    outcomes.len() + id,
                    Verdict::NotRun,
                    vec![MutantSetup::not_run("setup")],
                ));
            }
            let result = with_mutation(
                assessment(Vec::new()),
                MutationReport::example(outcomes, false, None),
            )
            .incomplete();
            let (report, rendered, status) = evaluate(
                Some(AssessmentMode::Mutate),
                Ok(result),
                Some(Thresholds {
                    max_crap: None,
                    min_mutation_score: Some(0.0),
                    ..Thresholds::default()
                }),
            );
            assert_eq!(status, 2);
            assert_eq!(report["quality"]["state"], "incomplete");
            assert!(report["quality"]["checks"][0]["actual"].is_null());
            assert!(!rendered.contains("scheduling stopped"));
            assert!(rendered.contains("score withheld (incomplete)"));
            if expected_timeout.is_empty() {
                assert!(!rendered.contains("Timeouts affected"));
            } else {
                assert!(rendered.contains(expected_timeout));
                assert!(rendered.contains(
                    "Timeouts remain unresolved, so the overall mutation score is withheld."
                ));
                assert!(rendered.contains("Completed results are retained."));
                assert!(rendered.contains(expected_unrun));
            }
        }
        let only = |outcome| {
            rendered(with_mutation(
                assessment(Vec::new()),
                MutationReport::example(vec![outcome], false, None),
            ))
        };
        let mixed = only(MutantOutcome::example(
            0,
            Verdict::ExecutionError,
            vec![MutantSetup::example(TestState::ExecutionError, true, false)],
        ));
        assert!(mixed.contains("Timeouts affected 1 mutant."));
        assert!(mixed.contains("No mutants were left unrun."));
        let runner_timeout = only(MutantOutcome::example(
            0,
            Verdict::TimedOut,
            vec![timed_out(false, true)],
        ));
        assert!(runner_timeout.contains("Runner-reported test timeouts affected 1 mutant."));
        assert!(!runner_timeout.contains("scheduling stopped"));
        assert!(runner_timeout.contains("No mutants were left unrun."));
        assert!(!runner_timeout.contains("ms limit"));
    }

    #[test]
    fn counted_deadlines_keep_runner_timeouts_unresolved_and_explain_the_cap() {
        let mut unit = SetupCheck::example("unit");
        unit.mutant_timeout_ms = Some(30000);
        unit.uncapped_mutant_timeout_ms = Some(61000);
        let mut slow = SetupCheck::example("slow");
        slow.mutant_timeout_ms = Some(4000);
        let setups = rendered(with_setups(vec![unit, slow]));
        assert_eq!(setups.matches("Job deadlines not counted").count(), 1);
        // Setups that never ran report each check as not run.
        assert!(setups.contains(
            "Setup \"unit\": typecheck not-run, baseline not-run, coverage not-run\n  Job deadlines not counted: timeoutMs 30000 is below the mutant limit 61000; set timeoutMs to at least 61000.\n"
        ));
        // A counted deadline is in countedTimeouts but not in testTimedOut.
        let mut mutation = MutationReport::example(
            vec![
                MutantOutcome::example(0, Verdict::CountedTimeout, vec![timed_out(true, false)]),
                MutantOutcome::example(1, Verdict::TimedOut, vec![timed_out(false, true)]),
            ],
            false,
            None,
        );
        mutation.counted_timeouts = 1;
        let rendered = rendered(with_mutation(assessment(Vec::new()), mutation));
        assert!(rendered.contains("Timeouts counted as killed: 1."));
        assert!(rendered.contains("Unresolved breakdown: timed-out 1 (runner-reported 1)"));
        assert!(rendered.contains("Runner-reported test timeouts affected 1 mutant."));
    }

    #[test]
    fn readable_prints_the_limit_next_to_mutants_that_reach_it() {
        let mut unit = SetupCheck::example("unit");
        unit.mutant_timeout_ms = Some(4000);
        let mut slow = SetupCheck::example("slow");
        slow.mutant_timeout_ms = Some(9000);
        let passed = || MutantSetup::example(TestState::Passed, false, false);
        let extreme = MutationReport::example(
            vec![
                MutantOutcome::example(
                    0,
                    Verdict::TimedOut,
                    vec![timed_out(true, false), passed()],
                )
                .extreme("hang"),
                MutantOutcome::example(1, Verdict::Killed, vec![passed(), passed()])
                    .extreme("quick"),
            ],
            false,
            None,
        );
        let mut mutant = MutantOutcome::example(
            0,
            Verdict::TimedOut,
            vec![timed_out(false, true), timed_out(true, false)],
        );
        mutant.mutant.offset = 3;
        let rendered = rendered(with_setups(vec![unit, slow]).with_phases(
            PseudoTestingReport::example(extreme),
            MutationReport::example(vec![mutant], false, None),
        ));
        assert!(rendered.contains(
            "  Extreme #0 \"a.ts\" \"hang\": timed-out, setup \"unit\" reached its 4000 ms limit\n"
        ));
        assert!(!rendered.contains("quick"));
        // The runner-reported timeout in "unit" ended before that setup's limit.
        assert!(
            rendered
                .contains("\">\" -> \">=\": timed-out, setup \"slow\" reached its 9000 ms limit\n")
        );
    }
}
