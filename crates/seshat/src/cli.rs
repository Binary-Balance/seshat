// Packaging and detailed live progress are separate from the CLI entry point.
use crate::execution::{self, AssessmentMode, CapturedProject, Thresholds};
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

fn report(
    mode: Option<AssessmentMode>,
    scope: Value,
    mut result: Value,
    wall_ms: f64,
    capture_ms: Option<f64>,
    thresholds: Option<Thresholds>,
) -> (Value, u8) {
    let maxima = match thresholds {
        Some(limits) if result["complete"] == true => threshold_maxima(mode, &result, limits),
        _ => Ok((None, None)),
    };
    if let Err(error) = maxima {
        result["complete"] = json!(false);
        result["error"] = json!(error);
    }
    let (mut result, mut status) = crate::finish(result);
    let (crap_maximum, cognitive_maximum) = maxima.unwrap_or_default();
    let quality =
        thresholds.map(|limits| quality(mode, &result, limits, crap_maximum, cognitive_maximum));
    if result["complete"] == true
        && let Some(quality) = &quality
        && quality["state"] == "incomplete"
    {
        result["complete"] = json!(false);
        result["error"] = json!(
            array(&quality["checks"])
                .iter()
                .filter_map(|check| check["error"].as_str())
                .collect::<Vec<_>>()
                .join("; ")
        );
        status = 2;
    }
    if status == 0 && quality.as_ref().is_some_and(|q| q["state"] == "failed") {
        status = 1;
    }
    let value = json!({"schemaVersion":1,"toolVersion":env!("CARGO_PKG_VERSION"),
        "command":mode.map(command_name),"complete":result["complete"]==true,
        "cancelled":result["cancelled"]==true,"signal":result.get("signal"),
        "scope":scope,
        "timings":{"wallMs":wall_ms,"captureMs":capture_ms,"executionMs":result.get("executionMs")},
        "quality":quality,"result":result});
    (value, status)
}

fn function_rows(result: &Value) -> impl Iterator<Item = &Value> {
    array(&result["sources"])
        .iter()
        .flat_map(|source| array(&source["result"]["functions"]))
}

// Each maximum is validated as it is computed, because a partial maximum must
// never hide a malformed measured row. CRAP is checked first, so its error wins.
fn threshold_maxima(
    mode: Option<AssessmentMode>,
    result: &Value,
    limits: Thresholds,
) -> Result<(Option<f64>, Option<f64>), &'static str> {
    let mut crap_maximum = None;
    if limits.max_crap.is_some()
        && matches!(mode, Some(AssessmentMode::Check | AssessmentMode::Crap))
    {
        for function in function_rows(result).filter(|function| function["status"] == "measured") {
            let crap = function["crap"]
                .as_f64()
                .ok_or("measured function has a missing or invalid CRAP value")?;
            crap_maximum = Some(crap_maximum.map_or(crap, |maximum: f64| maximum.max(crap)));
        }
    }
    let mut cognitive_maximum = None;
    if limits.max_cognitive_complexity.is_some() && mode.is_some() {
        for function in
            function_rows(result).filter(|function| function["status"] != "complexity-only")
        {
            let complexity = function["cognitiveComplexity"]
                .as_u64()
                .ok_or("function has a missing or invalid cognitive complexity value")?;
            cognitive_maximum = cognitive_maximum.max(Some(complexity));
        }
    }
    Ok((
        crap_maximum,
        cognitive_maximum.map(|maximum| maximum as f64),
    ))
}

fn quality(
    mode: Option<AssessmentMode>,
    result: &Value,
    limits: Thresholds,
    crap_maximum: Option<f64>,
    cognitive_maximum: Option<f64>,
) -> Value {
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
            result["mutation"]["score"].as_f64(),
        ),
    ] {
        let Some(limit) = limit else { continue };
        let state = if !requested {
            "not-requested"
        } else if result["complete"] != true {
            "incomplete"
        } else if let Some(actual) = actual {
            if (matches!(metric, "maxCrap" | "maxCognitiveComplexity") && actual > limit)
                || (metric == "minMutationScore" && actual < limit)
            {
                "failed"
            } else {
                "passed"
            }
        } else {
            "not-applicable"
        };
        // Partial scores remain in assessment evidence, never as a complete quality check.
        let actual = if matches!(state, "passed" | "failed") {
            actual
        } else {
            None
        };
        checks.push(json!({"metric":metric,"limit":limit,"actual":actual,"state":state}));
    }
    if mode.is_some() {
        checks.extend(type_safety::checks(result, limits));
    }
    let incomplete =
        result["complete"] != true || checks.iter().any(|check| check["state"] == "incomplete");
    if incomplete {
        for check in &mut checks {
            if check["state"] != "not-requested" {
                check["state"] = json!("incomplete");
                check["actual"] = Value::Null;
            }
        }
    }
    let state = if incomplete {
        "incomplete"
    } else if checks.is_empty() {
        "not-configured"
    } else if checks.iter().any(|check| check["state"] == "failed") {
        "failed"
    } else if checks.iter().any(|check| check["state"] == "passed") {
        "passed"
    } else {
        "not-evaluated"
    };
    json!({"state":state,"checks":checks})
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("unknown")
}

// Runner-reported timeouts end before the job deadline, so only `timedOut`
// shows that a mutant reached its setup's limit. This says plain "limit"
// because, when timeoutMs caps it, the setup line uses "mutant limit" for the
// higher derived value.
fn mutant_deadlines(outcome: &Value, setups: &Value) -> String {
    array(&outcome["setups"])
        .iter()
        .zip(array(setups))
        .filter(|(row, _)| row["timedOut"] == true)
        .map(|(_, setup)| {
            format!(
                ", setup {:?} reached its {} ms limit",
                text(&setup["name"]),
                setup["mutantTimeoutMs"]
            )
        })
        .collect()
}

// `testTimedOut` excludes mutants with a job deadline, so counted deadlines
// must not be subtracted from it.
fn counted_runner_timeouts(phase: &Value) -> u64 {
    array(&phase["outcomes"])
        .iter()
        .filter(|outcome| {
            outcome["countedAsKilled"] == true
                && !array(&outcome["setups"])
                    .iter()
                    .any(|setup| setup["timedOut"] == true)
        })
        .count() as u64
}

fn readable(report: &Value) -> String {
    let result = &report["result"];
    let state = if report["cancelled"] == true {
        "cancelled"
    } else if report["complete"] == true {
        "complete"
    } else {
        "incomplete"
    };
    let mut output = format!("Seshat {}: {state}\n", text(&report["command"]));
    if !report["quality"].is_null() {
        let _ = writeln!(
            output,
            "Quality thresholds: {}",
            text(&report["quality"]["state"])
        );
        for check in array(&report["quality"]["checks"]) {
            let setup = check
                .get("setup")
                .map_or(String::new(), |setup| format!(", setup {setup}"));
            let _ = writeln!(
                output,
                "  {}{}: {}, limit {}, actual {}",
                text(&check["metric"]),
                setup,
                text(&check["state"]),
                check["limit"],
                check
                    .get("actual")
                    .filter(|v| !v.is_null())
                    .map_or("not evaluated".into(), Value::to_string)
            );
            if let Some(error) = check.get("error") {
                let _ = writeln!(output, "    {error}");
            }
        }
    }
    if !report["scope"].is_null() {
        let _ = writeln!(
            output,
            "Scope: {} source file(s), {} setup(s)",
            array(&report["scope"]["files"]).len(),
            array(&report["scope"]["setups"]).len()
        );
    }
    let ranking = &result["historyRanking"];
    if ranking["state"] == "ranked" {
        let _ = writeln!(
            output,
            "History ranking: {} commit(s) examined",
            ranking["commitsExamined"]
        );
    } else if let Some(reason) = ranking["reason"].as_str() {
        let _ = writeln!(output, "History ranking skipped: {reason}");
    }
    for source in array(&result["sources"]) {
        let _ = write!(output, "Source {:?}", text(&source["path"]));
        if let Some(count) = source["changedCommits"].as_u64() {
            let _ = write!(output, " ({count} changing commit(s))");
        }
        output.push('\n');
        for function in array(&source["result"]["functions"]) {
            let unmeasured = match text(&function["status"]) {
                "suppressed" => "suppressed",
                "partially-suppressed" => "partially suppressed",
                "not-applicable" => "not applicable",
                "complexity-only" => "not applicable (complexity only)",
                _ => "unknown",
            };
            let statements =
                if function["status"] == "measured" || function["coverage"].as_f64().is_some() {
                    format!("{}/{}", function["covered"], function["total"])
                } else {
                    unmeasured.into()
                };
            let crap = function["crap"]
                .as_f64()
                .map(|v| format!("{v:.3}"))
                .unwrap_or_else(|| unmeasured.into());
            let branches = if function["coverageBasis"] == "branch"
                || function["status"] == "partially-suppressed"
                    && function["branchCoverage"].as_f64().is_some()
            {
                format!(
                    ", branches {}/{}",
                    function["branchCovered"], function["branchTotal"]
                )
            } else {
                String::new()
            };
            let pseudo = function
                .get("pseudoTestStatus")
                .map_or(String::new(), |status| {
                    format!(", pseudo-testing {}", text(status))
                });
            let _ = writeln!(
                output,
                "  {:?}: complexity {}, cognitive complexity {}, statements {statements}{branches}, CRAP {crap}{pseudo}",
                text(&function["name"]),
                function["complexity"],
                function["cognitiveComplexity"]
            );
            if let Some(escapes) = function.get("typeSafety") {
                let _ = writeln!(
                    output,
                    "    Type safety: any {}, assertions {} (double {}), non-null {}, ts-ignore {}, ts-expect-error {}, ts-nocheck {}",
                    escapes["explicitAny"],
                    escapes["typeAssertions"],
                    escapes["doubleAssertions"],
                    escapes["nonNullAssertions"],
                    escapes["tsIgnore"],
                    escapes["tsExpectError"],
                    escapes["tsNocheck"]
                );
                for inferred in array(&escapes["inferredAny"]) {
                    let count = if inferred["state"] == "known" {
                        inferred["count"].to_string()
                    } else {
                        text(&inferred["state"]).to_owned()
                    };
                    let _ = writeln!(
                        output,
                        "    Inferred any, setup {:?}: {count}",
                        text(&inferred["setup"])
                    );
                }
            }
            if let Some(count) = function["coverageSuppressions"]
                .as_u64()
                .filter(|count| *count > 0)
            {
                let _ = writeln!(output, "    Coverage suppression hints: {count}");
            }
        }
        if let Some(count) = source["result"]["coverageSuppressions"]["count"]
            .as_u64()
            .filter(|count| *count > 0)
        {
            let _ = writeln!(output, "  Coverage suppression hints in file: {count}");
        }
        for declaration in array(&source["result"]["equivalentDeclarations"]) {
            let _ = writeln!(
                output,
                "  Declared equivalent, bytes {}-{}: {:?} -> {:?}, {}; reason {:?}",
                declaration["start"],
                declaration["end"],
                text(&declaration["original"]),
                text(&declaration["replacement"]),
                text(&declaration["status"]),
                text(&declaration["reason"])
            );
        }
        if let Some(unowned) = source["result"]["typeSafety"]["unowned"].as_object()
            && unowned
                .values()
                .any(|count| count.as_u64().is_some_and(|count| count > 0))
        {
            let _ = writeln!(
                output,
                "  Type safety outside function rows: {}",
                source["result"]["typeSafety"]["unowned"]
            );
        }
        for inferred in array(&source["result"]["typeSafety"]["inferredAny"]) {
            if inferred["count"].as_u64().is_some_and(|count| count > 0) {
                let _ = writeln!(
                    output,
                    "  Inferred any outside function rows, setup {:?}: {}",
                    text(&inferred["setup"]),
                    inferred["count"]
                );
            }
        }
        for problem in array(&source["result"]["problems"]) {
            // Debug formatting also escapes controls that JSON leaves raw.
            let _ = writeln!(output, "  Coverage problem: {:?}", text(problem));
        }
        if let Some(error) = source.get("error").filter(|v| !v.is_null()) {
            let _ = writeln!(output, "  Error: {error}");
        }
    }
    if let Some(pseudo) = result.get("pseudoTesting") {
        let _ = writeln!(
            output,
            "Pseudo-testing: {} pseudo-tested, {} checked, {} unknown, {} planned ({})",
            pseudo["pseudoTested"],
            pseudo["checked"],
            pseudo["unknown"],
            pseudo["planned"],
            if pseudo["complete"] == true {
                "complete"
            } else {
                "incomplete"
            }
        );
        output.push_str(
            "Extreme mutations use source replacement; operator mutation scores are separate.\n",
        );
        let counted_timeouts = pseudo["countedTimeouts"].as_u64().unwrap_or(0);
        if counted_timeouts > 0 {
            let _ = writeln!(
                output,
                "Extreme timeouts counted as killed: {counted_timeouts}."
            );
        }
        for key in ["error", "restorationError"] {
            if let Some(error) = pseudo.get(key).filter(|value| !value.is_null()) {
                let _ = writeln!(output, "Extreme mutation {key}: {error}");
            }
        }
        if pseudo["unresolved"].as_u64().is_some_and(|count| count > 0) {
            let breakdown = &pseudo["diagnostics"]["unresolvedBreakdown"];
            let _ = writeln!(
                output,
                "Unresolved extreme mutations: timed-out {} (runner-reported {}), execution-error {}, cancelled {}, not-run {}, unassessed {}",
                breakdown["timedOut"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(counted_timeouts),
                breakdown["testTimedOut"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(counted_runner_timeouts(pseudo)),
                breakdown["executionError"],
                breakdown["cancelled"],
                breakdown["notRun"],
                breakdown["unassessed"]
            );
            if breakdown["timedOut"]
                .as_u64()
                .is_some_and(|count| count > counted_timeouts)
            {
                output.push_str("Extreme mutation timeouts remain unresolved, so the overall mutation score is withheld.\n");
            }
        }
        for row in array(&pseudo["outcomes"]) {
            let deadlines = mutant_deadlines(row, &result["setups"]);
            if !deadlines.is_empty() {
                let _ = writeln!(
                    output,
                    "  Extreme #{} {:?} {:?}: {}{deadlines}",
                    row["id"],
                    text(&row["path"]),
                    text(&row["name"]),
                    text(&row["verdict"])
                );
            }
        }
    }
    for setup in array(&result["setups"]) {
        let _ = writeln!(
            output,
            "Setup {:?}: typecheck {}, baseline {}, coverage {}",
            text(&setup["name"]),
            text(&setup["typecheck"]["state"]),
            text(&setup["baseline"]["state"]),
            text(&setup["coverage"]["state"])
        );
        if setup["selection"]["state"] == "unavailable" {
            let option = setup["selection"]["option"]
                .as_str()
                .map(|option| format!(", option {option:?}"))
                .unwrap_or_default();
            let _ = writeln!(
                output,
                "  Test selection unavailable: {}{option}; using the full test command.",
                text(&setup["selection"]["reason"])
            );
        }
        // Set only after a deadline, so the line never appears in advance.
        if let Some(limit) = setup["uncappedMutantTimeoutMs"].as_u64() {
            let _ = writeln!(
                output,
                "  Job deadlines not counted: timeoutMs {} is below the mutant limit {limit}; set timeoutMs to at least {limit}.",
                setup["mutantTimeoutMs"]
            );
        }
        if let Some(strictness) = setup.get("compilerStrictness") {
            let _ = writeln!(
                output,
                "  Compiler strictness: {}, TypeScript {}, config {}",
                text(&strictness["state"]),
                strictness["compilerVersion"],
                strictness["config"]
            );
            if strictness["state"] == "known" {
                let _ = writeln!(
                    output,
                    "  Disabled settings: {}; enabled bypasses: {}; unsupported settings: {}",
                    strictness["disabled"],
                    strictness["enabledBypassOptions"],
                    strictness["unsupported"]
                );
            }
            if let Some(error) = strictness["error"].as_str() {
                let _ = writeln!(output, "  Compiler strictness error: {error:?}");
            }
        }
        if let Some(inferred) = setup.get("inferredAny") {
            let timing = inferred["ms"]
                .as_f64()
                .map(|ms| format!(", checker time {ms:.1}ms"))
                .unwrap_or_default();
            let _ = writeln!(
                output,
                "  Inferred any: {}{timing}",
                text(&inferred["state"]),
            );
            if let Some(error) = inferred["error"].as_str() {
                let _ = writeln!(output, "  Inferred any error: {error:?}");
            }
        }
        for phase in ["baseline", "coverage"] {
            // adapterError is the Vitest browser setup file's own failure. Command
            // diagnostics are cut before Vitest prints it.
            for error in [
                &setup[phase]["evidenceError"],
                &setup[phase]["report"]["adapterError"],
            ] {
                if let Some(error) = error.as_str() {
                    let _ = writeln!(output, "  {phase}: {error:?}");
                }
            }
        }
        for key in [
            "compilerStrictnessMs",
            "typecheckMs",
            "baselineMs",
            "coverageMs",
        ] {
            if let Some(ms) = setup["timings"][key].as_f64() {
                let _ = writeln!(output, "  {key}: {ms:.1} ms");
            }
        }
    }
    if let Some(diagnostics) = result.get("diagnostics") {
        let seshat = &diagnostics["concurrency"]["seshat"];
        let _ = writeln!(
            output,
            "Seshat workers: configured {}, effective {} ({})",
            seshat["configuredWorkers"],
            seshat
                .get("effectiveWorkers")
                .filter(|value| !value.is_null())
                .map_or("unavailable".into(), Value::to_string),
            text(&seshat["state"])
        );
        for version in array(&diagnostics["runnerVersions"]) {
            let _ = write!(
                output,
                "Runner {:?}: Node {:?}",
                text(&version["setup"]),
                version["runtime"]
                    .get("node")
                    .filter(|value| !value.is_null())
                    .map_or_else(
                        || "unavailable".to_string(),
                        |value| value.as_str().unwrap_or("unknown").to_string(),
                    )
            );
            for package in array(&version["packages"]) {
                let _ = write!(
                    output,
                    ", {:?} {:?} (declared {:?}, {}, locked {:?}, {})",
                    text(&package["name"]),
                    package
                        .get("actual")
                        .filter(|value| !value.is_null())
                        .and_then(Value::as_str)
                        .unwrap_or("unavailable"),
                    package
                        .get("declared")
                        .filter(|value| !value.is_null())
                        .and_then(Value::as_str)
                        .unwrap_or("unavailable"),
                    text(&package["declaredComparison"]),
                    package
                        .get("locked")
                        .filter(|value| !value.is_null())
                        .and_then(Value::as_str)
                        .unwrap_or("unavailable"),
                    text(&package["lockedComparison"])
                );
            }
            output.push('\n');
            let observer = &version["importFailureObserver"];
            if observer["state"] == "inactive" {
                let explanation = match observer["reason"].as_str() {
                    Some("runner") => "this observer is only used by the Node test runner".into(),
                    _ => format!(
                        "the observed Node version is unavailable or outside {}; ambiguous import crashes remain execution errors",
                        execution::SUPPORTED_VERSIONS.node
                    ),
                };
                let _ = writeln!(
                    output,
                    "Import-failure observer inactive for setup {:?} ({}): {explanation}.",
                    text(&version["setup"]),
                    text(&observer["reason"])
                );
            }
            let browser = &version["browser"];
            if browser["supported"] == false {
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
                    "Warning: setup {:?} uses Vitest browser mode with {:?} {:?}{notes}, which Seshat has not verified. Results and cleanup after killed jobs may be unreliable.",
                    text(&version["setup"]),
                    text(&browser["provider"]),
                    text(&browser["name"]),
                );
            }
        }
        for runner in array(&diagnostics["concurrency"]["runners"]) {
            let _ = writeln!(
                output,
                "Runner {:?} {} workers: {} ({})",
                text(&runner["setup"]),
                text(&runner["command"]),
                runner
                    .get("effectiveWorkers")
                    .filter(|value| !value.is_null())
                    .map_or("unavailable".into(), Value::to_string),
                text(&runner["state"])
            );
        }
    }
    if let Some(mutation) = result.get("mutation") {
        let _ = writeln!(output, "Mutation strategy: {}", text(&mutation["strategy"]));
        let score = mutation["score"]
            .as_f64()
            .map(|v| format!("{v:.2}%"))
            .unwrap_or_else(|| {
                // Complete with no score: no mutants, or every one equivalent or a compile error.
                if mutation["complete"] == true {
                    "not applicable"
                } else {
                    "withheld (incomplete)"
                }
                .into()
            });
        let _ = writeln!(
            output,
            "Mutation: {} planned, {} killed, {} survived; score {score}",
            mutation["planned"], mutation["killed"], mutation["survived"]
        );
        let counted_timeouts = mutation["countedTimeouts"].as_u64().unwrap_or(0);
        if counted_timeouts > 0 {
            let _ = writeln!(output, "Timeouts counted as killed: {counted_timeouts}.");
        }
        let compile_errors = mutation["compileErrors"].as_u64().unwrap_or(0);
        if compile_errors > 0 {
            let _ = writeln!(
                output,
                "Compile errors: {compile_errors} rejected by typecheck, excluded from the score."
            );
        }
        let equivalent = mutation["equivalent"].as_u64().unwrap_or(0);
        let stale = mutation["staleDeclarations"].as_u64().unwrap_or(0);
        if equivalent + stale > 0 {
            let _ = writeln!(
                output,
                "Declared equivalent: {equivalent} excluded from the score, {stale} stale (killed). Equivalence is declared, not proved."
            );
        }
        for row in array(&mutation["perOperator"]) {
            let equivalent = row["equivalent"]
                .as_u64()
                .filter(|count| *count > 0)
                .map_or(String::new(), |count| {
                    format!(", {count} declared equivalent")
                });
            let compile_errors = row["compileErrors"]
                .as_u64()
                .filter(|count| *count > 0)
                .map_or(String::new(), |count| format!(", {count} compile-error"));
            let _ = writeln!(
                output,
                "Operator {}: {} eligible site(s), {} excluded; {} planned, {} completed{equivalent}{compile_errors}, {} job(s)",
                text(&row["operator"]),
                row["eligibleSites"],
                row["excludedSites"],
                row["planned"],
                row["completed"],
                row["jobsAttempted"]
            );
        }
        let _ = writeln!(
            output,
            "Workers: {} requested, {} used; {} additional baseline job(s)",
            mutation["workersRequested"], mutation["workersUsed"], mutation["workerBaselineJobs"]
        );
        if mutation["strategy"] == "switch" {
            let _ = writeln!(
                output,
                "Prepared baseline: {} job(s)",
                mutation["preparedBaselineJobs"]
            );
        }
        if mutation.get("completed").is_some() {
            let _ = writeln!(
                output,
                "Mutation work: {} completed, {} not run, {} unresolved",
                mutation["completed"], mutation["notRun"], mutation["unresolved"]
            );
        }
        let breakdown = &mutation["diagnostics"]["unresolvedBreakdown"];
        if breakdown.is_object() {
            let _ = writeln!(
                output,
                "Unresolved breakdown: timed-out {} (runner-reported {}), execution-error {}, cancelled {}, not-run {}, unassessed {}",
                breakdown["timedOut"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(counted_timeouts),
                breakdown["testTimedOut"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(counted_runner_timeouts(mutation)),
                breakdown["executionError"],
                breakdown["cancelled"],
                breakdown["notRun"],
                breakdown["unassessed"]
            );
        }
        // Another failure can take verdict precedence over a timed-out setup.
        let timed_out = array(&mutation["outcomes"])
            .iter()
            .filter(|outcome| {
                outcome["countedAsKilled"] != true
                    && array(&outcome["setups"])
                        .iter()
                        .any(|setup| setup["state"] == "timed-out" || setup["timedOut"] == true)
            })
            .count();
        if timed_out > 0 {
            let noun = if timed_out == 1 { "mutant" } else { "mutants" };
            let job_timed_out = array(&mutation["outcomes"]).iter().any(|outcome| {
                outcome["countedAsKilled"] != true
                    && array(&outcome["setups"]).iter().any(|setup| {
                        setup["timedOut"] == true
                            || setup["state"] == "timed-out" && setup["testTimedOut"] != true
                    })
            });
            if job_timed_out {
                let _ = writeln!(output, "Timeouts affected {timed_out} {noun}.");
            } else {
                let _ = writeln!(
                    output,
                    "Runner-reported test timeouts affected {timed_out} {noun}."
                );
            }
            output.push_str("Timeouts remain unresolved, so the overall mutation score is withheld. Completed results are retained.\n");
            match mutation["notRun"].as_u64() {
                Some(0) => output.push_str("No mutants were left unrun.\n"),
                Some(1) => output.push_str("1 mutant was not run.\n"),
                Some(count) => {
                    let _ = writeln!(output, "{count} mutants were not run.");
                }
                None => {}
            }
        }
        if let Some(throughput) = mutation["diagnostics"]["throughput"].as_object() {
            let _ = writeln!(
                output,
                "Mutation throughput: {} mutant/s, {} job/s; mutant worker time {} ms",
                throughput
                    .get("completedMutantsPerSecond")
                    .filter(|value| !value.is_null())
                    .map_or("unavailable".into(), Value::to_string),
                throughput
                    .get("jobsPerSecond")
                    .filter(|value| !value.is_null())
                    .map_or("unavailable".into(), Value::to_string),
                mutation["diagnostics"]["workerTimeMs"]
            );
        }
        if let Some(slowest) = mutation["diagnostics"]["slowestExecutions"].as_array()
            && !slowest.is_empty()
        {
            let _ = writeln!(output, "Slowest mutant executions:");
            for row in slowest {
                let _ = writeln!(
                    output,
                    "  #{} {:?}: {} ms ({})",
                    row["id"],
                    text(&row["path"]),
                    row["executionMs"],
                    text(&row["verdict"])
                );
            }
        }
        for row in array(&mutation["outcomes"]) {
            let _ = writeln!(
                output,
                "  #{} {:?} byte {} {:?} -> {:?}: {}{}",
                row["id"],
                text(&row["path"]),
                row["offset"],
                text(&row["original"]),
                text(&row["replacement"]),
                text(&row["verdict"]),
                mutant_deadlines(row, &result["setups"])
            );
        }
        if let Some(error) = mutation.get("error").filter(|v| !v.is_null()) {
            let _ = writeln!(output, "Mutation error: {error}");
        }
    }
    for (key, label) in [("error", "Error"), ("cleanupError", "Cleanup error")] {
        if let Some(error) = result.get(key).filter(|v| !v.is_null()) {
            let _ = writeln!(output, "{label}: {error}");
        }
    }
    let _ = writeln!(
        output,
        "Wall time: {:.1} ms; jobs attempted: {}",
        report["timings"]["wallMs"].as_f64().unwrap(),
        result
            .get("jobsAttempted")
            .map_or("unknown".into(), Value::to_string)
    );
    for (label, value) in [
        ("Capture", &report["timings"]["captureMs"]),
        ("Execution", &report["timings"]["executionMs"]),
        ("Analysis", &result["phaseTimings"]["analysisMs"]),
        (
            "Runner preparation",
            &result["phaseTimings"]["preparationMs"],
        ),
        (
            "Original typechecks",
            &result["phaseTimings"]["typecheckMs"],
        ),
        ("Original baselines", &result["phaseTimings"]["baselineMs"]),
        ("Coverage collection", &result["phaseTimings"]["coverageMs"]),
        (
            "Coverage attribution",
            &result["phaseTimings"]["attributionMs"],
        ),
        ("Primary cleanup", &result["phaseTimings"]["cleanupMs"]),
        (
            "Worker preparation",
            &result["mutation"]["workerPreparationMs"],
        ),
        (
            "Switch preparation",
            &result["mutation"]["switchPreparationMs"],
        ),
        (
            "Prepared baseline",
            &result["mutation"]["preparedBaselineMs"],
        ),
        ("Mutation scheduling", &result["mutation"]["mutationWallMs"]),
        ("Worker cleanup", &result["mutation"]["workerCleanupMs"]),
    ] {
        if let Some(ms) = value.as_f64() {
            let _ = writeln!(output, "{label}: {ms:.1} ms");
        }
    }
    if report["complete"] != true {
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
            2.into()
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
    let (value, status, as_json) = match action {
        Ok(Action::Help) => return write_information(HELP),
        Ok(Action::Version) => {
            return write_information(&format!("seshat {}\n", env!("CARGO_PKG_VERSION")));
        }
        Err(error) => {
            if !json_requested {
                let _ = writeln!(io::stderr().lock(), "seshat: {error}");
                return 2.into();
            }
            let (value, status) = report(
                None,
                Value::Null,
                json!({"complete":false,"error":error}),
                started.elapsed().as_secs_f64() * 1000.0,
                None,
                None,
            );
            (value, status, json_requested)
        }
        Ok(Action::Run(options)) => {
            let mut scope = Value::Null;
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
                scope = project.scope();
                history_ranking = project.take_history_ranking();
                progress(
                    options.progress,
                    &format!(
                        "running {} for {} source file(s)",
                        command_name(options.mode),
                        array(&scope["files"]).len()
                    ),
                );
                project.assess_with_strategy(
                    options.mode,
                    options.progress,
                    options.experimental_switching,
                )
            })()
            .unwrap_or_else(|error: String| json!({"complete":false,"error":error}));
            let (mut value, status) = report(
                Some(options.mode),
                scope,
                result,
                started.elapsed().as_secs_f64() * 1000.0,
                capture_ms,
                thresholds,
            );
            if let Some(ranking) = history_ranking
                && value["result"]["sources"].is_array()
            {
                ranking.present(&mut value["result"]);
            }
            (value, status, options.json)
        }
    };
    let output = if as_json {
        format!("{value}\n")
    } else {
        readable(&value)
    };
    write_output(&output, status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_adapter_errors_are_readable() {
        let report = json!({"timings":{"wallMs":1},"result":{"setups":[{"name":"browser",
            "baseline":{"state":"execution-error","report":{"adapterError":"runner.runTask already exists"}}}]}});
        assert!(readable(&report).contains("  baseline: \"runner.runTask already exists\"\n"));
    }

    #[test]
    fn readable_names_coverage_problems_per_source() {
        let output = readable(&json!({"timings":{"wallMs":1},"result":{"sources":[
            {"path":"src/a.ts","result":{"functions":[],"problems":["missing source coverage: /a.ts","bad\u{1b}[31m\u{9b}\u{202e}"]}},
            {"path":"src/b.ts","result":{"functions":[],"problems":[]}}
        ]}}));
        assert!(output.contains(
            "Source \"src/a.ts\"\n  Coverage problem: \"missing source coverage: /a.ts\"\n  Coverage problem: \"bad\\u{1b}[31m\\u{9b}\\u{202e}\"\nSource \"src/b.ts\"\n"
        ), "{output}");
    }

    #[test]
    fn selection_fallback_is_reported_once_per_setup() {
        let report = json!({"timings":{"wallMs":1},"result":{"setups":[
            {"name":"unit","selection":{"state":"unavailable","reason":"unsupported-test-command","option":"--changed"}},
            {"name":"coverage","selection":{"state":"unavailable","reason":"attribution-unavailable"}},
            {"name":"selected","selection":{"state":"available"}},
            {"name":"unreached","selection":{"state":"not-run"}}
        ]}});
        let output = readable(&report);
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
        let output = readable(&json!({"timings":{"wallMs":1},"result":{"mutation":{
            "planned":0,"complete":true,"killed":0,"survived":0,"score":null,
            "perOperator":[{"operator":"expression-statement","eligibleSites":0,"excludedSites":2,
                "planned":0,"completed":0,"jobsAttempted":0}]
        }}}));
        assert!(output.contains("Operator expression-statement: 0 eligible site(s), 2 excluded; 0 planned, 0 completed, 0 job(s)"));
    }

    #[test]
    fn readable_warns_about_unverified_browser_setups() {
        let browser =
            |setup: &str, name: &str, headless: bool, default_launch: bool, supported: bool| {
                json!({"setup":setup,"browser":{"provider":"playwright","name":name,
                "headless":headless,"defaultLaunch":default_launch,"supported":supported}})
            };
        let output = readable(&json!({"timings":{"wallMs":1},"result":{"diagnostics":{
            "runnerVersions":[browser("verified", "chromium", true, true, true),
                browser("webkit", "webkit", true, true, false),
                browser("headed", "firefox", false, true, false),
                browser("both", "chromium", false, false, false), {"setup":"node"}]
        }}}));
        assert_eq!(output.matches("Warning:").count(), 3);
        assert!(output.contains("Warning: setup \"webkit\" uses Vitest browser mode with \"playwright\" \"webkit\", which Seshat has not verified."));
        assert!(output.contains("\"firefox\" (headed; set browser.headless to true), which"));
        assert!(output.contains(
            "\"chromium\" (headed; set browser.headless to true, custom Playwright launch), which"
        ));
    }

    #[test]
    fn readable_explains_inactive_observers_per_setup() {
        let output = readable(&json!({"timings":{"wallMs":1},"result":{"diagnostics":{
            "runnerVersions":[
                {"setup":"verified","runtime":{"node":"24.21.0"},"importFailureObserver":{"state":"active","reason":null}},
                {"setup":"unsupported","runtime":{"node":"24.19.0"},"importFailureObserver":{"state":"inactive","reason":"node-version"}},
                {"setup":"missing","runtime":{"node":null},"importFailureObserver":{"state":"inactive","reason":"node-version"}},
                {"setup":"jest\u{001b}","importFailureObserver":{"state":"inactive","reason":"runner"}}
            ]
        }}}));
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
        let output = readable(
            &json!({"command":"crap","complete":true,"timings":{"wallMs":1},"result":{
                "sources":[{"path":"source.ts","result":{
                    "coverageSuppressions":{"count":2,"hints":[]},
                    "functions":[{"name":"ignored","complexity":1,"cognitiveComplexity":0,
                        "status":"suppressed","coverageSuppressions":1,"crap":null,"coverage":null},
                        {"name":"partial","complexity":2,"cognitiveComplexity":1,
                        "status":"partially-suppressed","coverageSuppressions":1,"crap":null,"coverage":1,
                        "covered":1,"total":1,"branchCovered":1,"branchTotal":2,"branchCoverage":0.5}]
                }}]
            }}),
        );
        assert!(output.contains("statements suppressed, CRAP suppressed"));
        assert!(output.contains("statements 1/1, branches 1/2, CRAP partially suppressed"));
        assert!(output.contains("Coverage suppression hints: 1"));
        assert!(output.contains("Coverage suppression hints in file: 2"));
    }

    #[test]
    fn readable_type_safety_keeps_static_findings_and_unknown_config_visible() {
        let output = readable(
            &json!({"command":"crap","complete":false,"timings":{"wallMs":1},"result":{
                "sources":[{"path":"source.ts","result":{"functions":[{"name":"f","complexity":1,"cognitiveComplexity":3,
                    "status":"unknown","typeSafety":{"explicitAny":2,"typeAssertions":2,
                    "doubleAssertions":1,"nonNullAssertions":1,"tsIgnore":0,"tsExpectError":1,"tsNocheck":0,
                    "inferredAny":[{"setup":"unit","state":"known","count":3}]}}],
                    "typeSafety":{"unowned":{"tsNocheck":1}}}}],
                "setups":[{"name":"unit","compilerStrictness":{"state":"unknown",
                    "compilerVersion":null,"config":null,"error":"missing config\u{001b}[2J"},
                    "inferredAny":{"state":"unknown","error":"unresolved type\u{001b}[2J","ms":null}}]
            }}),
        );
        assert!(output.contains("cognitive complexity 3"));
        assert!(output.contains("any 2, assertions 2 (double 1), non-null 1"));
        assert!(output.contains("Type safety outside function rows: {\"tsNocheck\":1}"));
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
                let result = json!({"complete":true,"sources":[{"result":{"functions":[
                    {"status":"measured","cognitiveComplexity":0,"crap":22.5},
                    {"status":"unknown","cognitiveComplexity":maximum,"crap":null},
                    {"status":"not-applicable","cognitiveComplexity":0},
                    {"status":"complexity-only","cognitiveComplexity":99}
                ]}}]});
                let (value, code) = report(
                    Some(mode),
                    Value::Null,
                    result.clone(),
                    0.0,
                    None,
                    Some(limits(limit)),
                );
                assert_eq!(code, expected);
                assert_eq!(
                    value["quality"]["checks"][0]["metric"],
                    "maxCognitiveComplexity"
                );
                assert_eq!(
                    value["quality"]["checks"][0]["actual"].as_f64(),
                    Some(maximum as f64)
                );
                assert_eq!(value["result"]["sources"], result["sources"]);
                let mut incomplete = result;
                incomplete["complete"] = json!(false);
                let (value, code) = report(
                    Some(mode),
                    Value::Null,
                    incomplete,
                    0.0,
                    None,
                    Some(limits(limit)),
                );
                assert_eq!(code, 2);
                assert_eq!(value["quality"]["checks"][0]["state"], "incomplete");
                assert!(value["quality"]["checks"][0]["actual"].is_null());
            }
            let (value, code) = report(
                Some(mode),
                Value::Null,
                json!({"complete":true,"sources":[{"result":{"functions":[{"status":"complexity-only","cognitiveComplexity":99}]}}]}),
                0.0,
                None,
                Some(limits(0.0)),
            );
            assert_eq!(code, 0);
            assert_eq!(value["quality"]["checks"][0]["state"], "not-applicable");
            for malformed in [Value::Null, json!("3"), json!(true), json!(-1), json!(1.5)] {
                let (value, code) = report(
                    Some(mode),
                    Value::Null,
                    json!({"complete":true,"sources":[{"result":{"functions":[{"status":"unknown","cognitiveComplexity":malformed}]}}]}),
                    0.0,
                    None,
                    Some(limits(10.0)),
                );
                assert_eq!(code, 2);
                assert!(
                    value["result"]["error"]
                        .as_str()
                        .unwrap()
                        .contains("cognitive complexity")
                );
            }
        }
    }

    #[test]
    fn threshold_boundaries_and_incomplete_precedence() {
        let result = json!({"complete":true,"sources":[
            {"result":{"functions":[{"status":"measured","crap":1}]}},
            {"result":{"functions":[{"status":"measured","crap":22.5},{"status":"not-applicable","crap":null}]}}
        ],"mutation":{"score":50.0}});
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
            let (report, code) = report(
                Some(AssessmentMode::Check),
                Value::Null,
                result.clone(),
                1.0,
                None,
                Some(limits),
            );
            assert_eq!(code, status);
            assert_eq!(report["complete"], true);
            assert_eq!(report["quality"]["checks"][0]["actual"], 22.5);
            assert_eq!(
                report["quality"]["state"],
                if status == 0 { "passed" } else { "failed" }
            );
            assert!(readable(&report).contains(if status == 0 {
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
        let mut incomplete = result.clone();
        incomplete["complete"] = json!(false);
        let (report, code) = report(
            Some(AssessmentMode::Check),
            Value::Null,
            incomplete,
            1.0,
            None,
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
                &result,
                Thresholds::default(),
                None,
                None
            )["state"],
            "not-configured"
        );
    }

    #[test]
    fn malformed_measured_rows_cannot_pass_a_threshold() {
        let limits = Thresholds {
            max_crap: Some(10.0),
            min_mutation_score: Some(50.0),
            ..Thresholds::default()
        };
        for malformed in [
            json!({"status":"measured"}),
            json!({"status":"measured","crap":null}),
            json!({"status":"measured","crap":"1"}),
            json!({"status":"measured","crap":true}),
        ] {
            let result = json!({"complete":true,"sources":[{"result":{"functions":[
                {"status":"measured","crap":1}, malformed
            ]}}],"mutation":{"score":100.0}});
            for mode in [AssessmentMode::Check, AssessmentMode::Crap] {
                let (value, status) = report(
                    Some(mode),
                    Value::Null,
                    result.clone(),
                    1.0,
                    None,
                    Some(limits),
                );
                assert_eq!(status, 2);
                assert_eq!(value["complete"], false);
                assert_eq!(value["quality"]["state"], "incomplete");
                assert_eq!(value["quality"]["checks"][0]["state"], "incomplete");
                assert!(value["quality"]["checks"][0]["actual"].is_null());
                assert!(value["result"]["error"].as_str().unwrap().contains("CRAP"));
                assert_eq!(value["result"]["sources"], result["sources"]);
            }
            let (value, status) = report(
                Some(AssessmentMode::Mutate),
                Value::Null,
                result.clone(),
                1.0,
                None,
                Some(limits),
            );
            assert_eq!(status, 0);
            assert_eq!(value["quality"]["checks"][0]["state"], "not-requested");
            let mut incomplete = result;
            incomplete["complete"] = json!(false);
            incomplete["error"] = json!("earlier failure");
            let (value, status) = report(
                Some(AssessmentMode::Check),
                Value::Null,
                incomplete,
                1.0,
                None,
                Some(limits),
            );
            assert_eq!(status, 2);
            assert_eq!(value["result"]["error"], "earlier failure");
        }
    }

    #[test]
    fn thresholds_do_not_invent_scores_or_request_extra_assessments() {
        let limits = Thresholds {
            max_crap: Some(0.0),
            min_mutation_score: Some(100.0),
            ..Thresholds::default()
        };
        let empty = json!({"complete":true,"sources":[{"result":{"functions":[{"status":"complexity-only","crap":null}]}}],"mutation":{"planned":0,"score":null}});
        for mode in [
            AssessmentMode::Check,
            AssessmentMode::Crap,
            AssessmentMode::Mutate,
        ] {
            let (report, code) = report(
                Some(mode),
                Value::Null,
                empty.clone(),
                1.0,
                None,
                Some(limits),
            );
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
        for (measured, expected, actual) in [
            (false, "not-applicable", Value::Null),
            (true, "failed", json!(2.5)),
        ] {
            let mut functions = vec![
                json!({"status":"partially-suppressed","crap":null,"coverage":1,"cognitiveComplexity":3}),
            ];
            if measured {
                functions.push(json!({"status":"measured","crap":2.5,"cognitiveComplexity":0}));
            }
            let result = json!({"complete":true,"sources":[{"result":{"functions":functions}}]});
            let (value, code) = report(
                Some(AssessmentMode::Crap),
                Value::Null,
                result,
                1.0,
                None,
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
        for error in [Value::Null, json!("failed\u{001b}[2J\nnext")] {
            let (report, _) = report(
                Some(AssessmentMode::Check),
                Value::Null,
                json!({
                    "complete":false, "error":error, "cleanupError":error,
                    "sources":[{"path":"source.ts", "error":error}],
                    "mutation":{"error":error}
                }),
                1.0,
                None,
                None,
            );
            let rendered = readable(&report);
            assert!(!rendered.contains("error: null"));
            assert!(!rendered.contains("Error: null"));
            assert!(!rendered.contains('\u{001b}'));
            if !error.is_null() {
                assert!(rendered.contains(&format!("Error: {error}")));
                assert!(rendered.contains(&format!("Cleanup error: {error}")));
            } else {
                assert!(!rendered.contains("Cleanup error:"));
            }
        }
    }

    #[test]
    fn unknown_is_not_zero_and_terminal_controls_are_escaped() {
        let (report, code) = report(
            Some(AssessmentMode::Crap),
            Value::Null,
            json!({"complete":false,"sources":[{"path":"evil\u{001b}[2J.ts","result":{"functions":[{"name":"f","complexity":2,"crap":null,"status":"unknown"}]}}]}),
            1.0,
            None,
            None,
        );
        assert_eq!(code, 2);
        assert!(report["timings"]["captureMs"].is_null());
        let rendered = readable(&report);
        assert!(!rendered.contains('\u{001b}'));
        assert!(rendered.contains("CRAP unknown"));
        assert!(rendered.contains("statements unknown"));
        assert!(rendered.contains("jobs attempted: unknown"));
    }

    #[test]
    fn unknown_crap_retains_measured_statement_display() {
        let (report, code) = report(
            Some(AssessmentMode::Crap),
            Value::Null,
            json!({"complete":false,"sources":[{"path":"a.ts","result":{"functions":[{
                "name":"f","complexity":2,"crap":null,"status":"unknown",
                "covered":1,"total":2,"coverage":0.5,"branchCoverage":null,"coverageBasis":null
            }]}}]}),
            1.0,
            None,
            None,
        );
        assert_eq!(code, 2);
        assert!(readable(&report).contains("statements 1/2, CRAP unknown"));
    }

    #[test]
    fn unscored_functions_and_empty_mutation_scope_are_not_failures() {
        let (report, code) = report(
            Some(AssessmentMode::Check),
            Value::Null,
            json!({
                "complete":true,"sources":[{"path":"a.ts","result":{"functions":[
                    {"name":"empty","complexity":1,"status":"not-applicable"},
                    {"name":"field","complexity":2,"status":"complexity-only"},
                    {"name":"covered","complexity":1,"status":"measured","covered":1,"total":1,"crap":1},
                    {"name":"branched","complexity":2,"status":"measured","covered":1,"total":1,"branchCovered":1,"branchTotal":2,"coverageBasis":"branch","crap":2.5}
                ]}}],"mutation":{"complete":true,"planned":0,"score":null}
            }),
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
        let (declared, code) = report(
            Some(AssessmentMode::Mutate),
            Value::Null,
            json!({"complete":true,"sources":[{"path":"a.ts","result":{"functions":[],
                "equivalentDeclarations":[
                    {"start":10,"end":50,"offset":51,"original":"??","replacement":"||",
                        "reason":"value is 1-5 or null","localId":0,"status":"equivalent"},
                    {"start":60,"end":90,"offset":91,"original":"!","replacement":"",
                        "reason":"always boolean","localId":1,"status":"stale"},
                    {"start":100,"end":130,"offset":131,"original":"<","replacement":"<=",
                        "reason":"disabled","localId":null,"status":"inactive"}]}}],
                "mutation":{"complete":true,"planned":2,"killed":1,"survived":0,"equivalent":1,
                    "staleDeclarations":1,"countedTimeouts":0,"score":100.0,
                    "perOperator":[{"operator":"??","eligibleSites":1,"excludedSites":0,
                        "planned":1,"equivalent":1,"completed":1,"jobsAttempted":1}]}}),
            1.0,
            None,
            Some(Thresholds {
                min_mutation_score: Some(95.0),
                ..Thresholds::default()
            }),
        );
        assert_eq!(code, 0);
        let rendered = readable(&declared);
        assert!(rendered.contains("2 planned, 1 killed, 0 survived; score 100.00%"));
        assert!(rendered.contains(
            "Declared equivalent: 1 excluded from the score, 1 stale (killed). Equivalence is declared, not proved."
        ));
        assert!(rendered.contains("1 completed, 1 declared equivalent, 1 job(s)"));
        let mut typed = declared.clone();
        typed["result"]["mutation"]["compileErrors"] = json!(2);
        typed["result"]["mutation"]["perOperator"][0]["compileErrors"] = json!(2);
        let rendered = readable(&typed);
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
        let (all, code) = report(
            Some(AssessmentMode::Mutate),
            Value::Null,
            json!({"complete":true,"mutation":{"complete":true,"planned":2,"killed":0,
                "survived":0,"equivalent":2,"staleDeclarations":0,"score":null}}),
            1.0,
            None,
            Some(Thresholds {
                min_mutation_score: Some(95.0),
                ..Thresholds::default()
            }),
        );
        assert_eq!(code, 0);
        assert_eq!(all["quality"]["checks"][0]["state"], "not-applicable");
        assert!(readable(&all).contains("score not applicable"));
    }

    #[test]
    fn counted_timeouts_can_pass_thresholds_without_claiming_a_withheld_score() {
        for (score, limit, status) in [(100.0, 100.0, 0), (50.0, 80.0, 1)] {
            let (report, code) = report(
                Some(AssessmentMode::Mutate),
                Value::Null,
                json!({"complete":true,"pseudoTesting":{"complete":true,"countedTimeouts":1,"unresolved":0},
                    "mutation":{"complete":true,"planned":if score == 100.0 {1} else {2},"killed":0,"survived":if score == 100.0 {0} else {1},"score":score,
                    "countedTimeouts":1,"unresolved":0,"notRun":0,
                    "diagnostics":{"unresolvedBreakdown":{"timedOut":1,"testTimedOut":1,"countedTimeouts":1,
                        "executionError":0,"cancelled":0,"notRun":0,"unassessed":0}},
                    "outcomes":[{"verdict":"timed-out","countedAsKilled":true,
                        "setups":[{"state":"timed-out","testTimedOut":true,"timedOut":false}]}]}}),
                1.0,
                None,
                Some(Thresholds {
                    min_mutation_score: Some(limit),
                    ..Thresholds::default()
                }),
            );
            assert_eq!(code, status);
            assert_eq!(report["quality"]["checks"][0]["actual"], score);
            let rendered = readable(&report);
            assert!(rendered.contains("Timeouts counted as killed: 1."));
            assert!(rendered.contains("Extreme timeouts counted as killed: 1."));
            assert!(rendered.contains("Unresolved breakdown: timed-out 0 (runner-reported 0)"));
            assert!(!rendered.contains("score is withheld"));
            assert!(!rendered.contains("scheduling stopped"));
        }
    }

    #[test]
    fn mutation_timeouts_explain_withheld_scores_and_unrun_work() {
        for (states, not_run, expected_timeout, expected_unrun) in [
            (
                vec![vec!["failed", "timed-out"]],
                1,
                "Timeouts affected 1 mutant.",
                "1 mutant was not run.",
            ),
            (
                vec![vec!["timed-out"], vec!["timed-out"]],
                42,
                "Timeouts affected 2 mutants.",
                "42 mutants were not run.",
            ),
            (
                vec![vec!["timed-out"], vec!["passed"]],
                0,
                "Timeouts affected 1 mutant.",
                "No mutants were left unrun.",
            ),
            (
                vec![vec!["timed-out", "execution-error"], vec!["cancelled"]],
                1,
                "Timeouts affected 1 mutant.",
                "1 mutant was not run.",
            ),
            (vec![vec!["execution-error"]], 1, "", ""),
        ] {
            let outcomes: Vec<_> = states.iter().map(|setups| {
                json!({"setups":setups.iter().map(|state| json!({"state":state})).collect::<Vec<_>>()})
            }).collect();
            let (report, status) = report(
                Some(AssessmentMode::Mutate),
                Value::Null,
                json!({"complete":false,"mutation":{"complete":false,"score":null,
                    "notRun":not_run,"outcomes":outcomes}}),
                1.0,
                None,
                Some(Thresholds {
                    max_crap: None,
                    min_mutation_score: Some(0.0),
                    ..Thresholds::default()
                }),
            );
            assert_eq!(status, 2);
            assert_eq!(report["quality"]["state"], "incomplete");
            assert!(report["quality"]["checks"][0]["actual"].is_null());
            let rendered = readable(&report);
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
        let mixed = readable(&json!({"timings":{"wallMs":1.0},"result":{
            "mutation":{"score":null,"notRun":0,"outcomes":[{
                "verdict":"execution-error","setups":[{"state":"execution-error","timedOut":true}]
            }]}
        }}));
        assert!(mixed.contains("Timeouts affected 1 mutant."));
        assert!(mixed.contains("No mutants were left unrun."));
        let runner_timeout = readable(&json!({"timings":{"wallMs":1.0},"result":{
            "mutation":{"score":null,"notRun":0,"outcomes":[{
                "verdict":"timed-out","setups":[{"state":"timed-out","timedOut":false,"testTimedOut":true}]
            }]}
        }}));
        assert!(runner_timeout.contains("Runner-reported test timeouts affected 1 mutant."));
        assert!(!runner_timeout.contains("scheduling stopped"));
        assert!(runner_timeout.contains("No mutants were left unrun."));
        assert!(!runner_timeout.contains("ms limit"));
    }

    #[test]
    fn counted_deadlines_keep_runner_timeouts_unresolved_and_explain_the_cap() {
        let setups = readable(&json!({"timings":{"wallMs":1.0},"result":{"setups":[
            {"name":"unit","mutantTimeoutMs":30000,"uncappedMutantTimeoutMs":61000},
            {"name":"slow","mutantTimeoutMs":4000,"uncappedMutantTimeoutMs":null}]}}));
        assert_eq!(setups.matches("Job deadlines not counted").count(), 1);
        assert!(setups.contains(
            "Setup \"unit\": typecheck unknown, baseline unknown, coverage unknown\n  Job deadlines not counted: timeoutMs 30000 is below the mutant limit 61000; set timeoutMs to at least 61000.\n"
        ));
        // A counted deadline is in countedTimeouts but not in testTimedOut.
        let rendered = readable(&json!({"timings":{"wallMs":1.0},"result":{
            "mutation":{"score":null,"notRun":0,"countedTimeouts":1,
                "diagnostics":{"unresolvedBreakdown":{"timedOut":2,"testTimedOut":1,
                    "countedTimeouts":1,"executionError":0,"cancelled":0,"notRun":0,"unassessed":0}},
                "outcomes":[
                    {"verdict":"timed-out","countedAsKilled":true,
                        "setups":[{"state":"timed-out","timedOut":true}]},
                    {"verdict":"timed-out","countedAsKilled":false,
                        "setups":[{"state":"timed-out","timedOut":false,"testTimedOut":true}]}]}
        }}));
        assert!(rendered.contains("Timeouts counted as killed: 1."));
        assert!(rendered.contains("Unresolved breakdown: timed-out 1 (runner-reported 1)"));
        assert!(rendered.contains("Runner-reported test timeouts affected 1 mutant."));
    }

    #[test]
    fn readable_prints_the_limit_next_to_mutants_that_reach_it() {
        let rendered = readable(&json!({"timings":{"wallMs":1.0},"result":{
            "setups":[{"name":"unit","mutantTimeoutMs":4000},{"name":"slow","mutantTimeoutMs":9000}],
            "pseudoTesting":{"outcomes":[
                {"id":0,"path":"a.ts","name":"hang","verdict":"timed-out",
                    "setups":[{"timedOut":true},{"timedOut":false}]},
                {"id":1,"path":"a.ts","name":"quick","verdict":"killed",
                    "setups":[{"timedOut":false},{"timedOut":false}]}]},
            "mutation":{"outcomes":[{"id":0,"path":"a.ts","offset":3,"original":">",
                "replacement":">=","verdict":"timed-out","setups":[
                    {"state":"timed-out","timedOut":false,"testTimedOut":true},{"timedOut":true}]}]}
        }}));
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
