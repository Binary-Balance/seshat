# Seshat release scope

This records the agreed first-release design. Concrete configuration fields,
supported version ranges and execution details must be verified during
implementation; changes to these design choices require renewed discussion.

The published [0.19.0 release](releases/0.19.0.md) adds Alpine x64/ARM64
support after the original five-host release. The
published [0.20.0 release](releases/0.20.0.md) adds optional Git history ranking.
The published [0.20.1 release](releases/0.20.1.md) fixes defects found by a code
review.
The published [0.20.2 release](releases/0.20.2.md) keeps test-file selection
working on large suites.
The published [0.20.3 release](releases/0.20.3.md) fixes two Windows failures in
Vitest browser runs.
The published [0.20.4 release](releases/0.20.4.md) fixes test selection,
Node subtest results and mutation scores at exact thresholds.
The published [0.20.5 release](releases/0.20.5.md) fixes results that
disagreed with the project's own `tsc`, Jest and Node runs.
The published [0.20.6 release](releases/0.20.6.md) fixes coverage reporting,
recursion scoring and name conflicts in experimental switching.
The published [0.20.7 release](releases/0.20.7.md) treats Node suite
registration failures as execution errors.

## First release

- Deliver both CRAP analysis with real coverage attribution and comparison-operator
  mutation testing in the same tool.
- Prioritise small, readable maintained code, then installed size. Track dependency
  count and build costs without treating fewer dependencies or lines as ends in
  themselves.
- Provide npm installation with native Rust execution and a standalone native
  installation option. Consuming projects must not need a Rust toolchain.
- Support Node's built-in test runner, Jest/Expo and Vitest, developed and verified
  one at a time.
- Ship native binaries for Linux and macOS on x64 and ARM64, and Windows on x64.
  Windows ARM64 and Alpine Linux are outside this release. The [native platform
  support matrix](platform-support.md) records the tested source, host, runtime,
  package identity and installed proofs for each target. All five final proofs
  passed from source `0edd0a3a546d2a94f8ddac59aa52123a22c821c8`, whose tree
  matches merged `main` `b1a35c594854cbb0f9958be90ec254902b56a9c9`. The declared
  compatibility floors are
  Debian 11/glibc 2.31 for Linux x64, Ubuntu 22.04/glibc 2.35 for Linux ARM64,
  macOS deployment target 15.0 for both macOS targets, and native Windows Server
  2022 build 20348 for Windows x64. Linux 6.8 is the oldest tested kernel series
  in the hosted Linux proofs; this does not claim incompatibility below 6.8.
- Accept full, source-mapped Istanbul JSON coverage, using existing runner
  reporters or conversion tools rather than a custom V8 coverage converter.
- Provide terminal output and versioned machine-readable JSON reports.
- Preserve assurance when optimising, as recorded in
  `adr/0001-preserve-assurance-when-optimising.md`.

## After the first release

Consider broader mutation operators, such as arithmetic changes, boolean-literal
changes and statement removal. These are candidates for later evaluation, not
committed features; do not build extension machinery for them upfront.

Playwright-driven mutation testing is outside the first release. Reconsider it
when there is a demonstrated need.

HTML reports, dashboards and editor integrations are also outside the first
release. Reconsider them when terminal output and JSON do not meet a concrete
need.

## Comparison changes

Generate boundary shifts and paired opposite operators for relational
comparisons, and equality/inequality inversions for equality comparisons. Each
mutant contains one change and is assessed separately. The pairs are:

| Original | Replacements |
| --- | --- |
| `<` | `<=`, `>=` |
| `<=` | `<`, `>` |
| `>` | `>=`, `<=` |
| `>=` | `>`, `<` |
| `==` | `!=` |
| `!=` | `==` |
| `===` | `!==` |
| `!==` | `===` |

Changes between loose and strict equality are deferred until after the first
release. Benchmark the agreed set of mutants, not just the smaller set in the
original experiment.

## Source scope and safety

Use explicit source include/exclude patterns in a small configuration file.
CRAP analysis and mutation testing use the same resolved source scope, which
must be visible in the report.

Mutation testing must not overwrite the developer's source files. Use an isolated
execution copy, with the mutation-preparation strategy verified as described
below. This protects the source checkout but does not sandbox tests or their
access to external systems.

## CRAP calculation

Use `complexity^2 * (1 - coverage)^3 + complexity`, where coverage is the fraction
of recorded branch outcomes executed, from 0 to 1. Attribute branches separately
to their owning functions, including parameter defaults. Functions with no
recorded branches use statement coverage. Keep statement coverage in the report.
Missing or unreliable branch data stays unknown. Do not imply numerical
interchangeability with implementations using other coverage measures.

Use one fixed, documented and versioned complexity rule set based on ESLint's
classic calculation, not the benchmark's simplified rules or selectable variants.
Include optional-chain and default-value decisions, keep nested function counts
separate, and handle class initialisers and static blocks explicitly without
inflating the enclosing function.

Score explicit functions, including arrows, methods, constructors and accessors.
Report complexity separately for class-field initialisers and static blocks,
identifying them as outside first-release CRAP scoring. Their comparison operators
remain eligible for mutation testing.

For an in-scope function without reliable matching coverage, report the affected
measurement and CRAP as unknown, mark the run incomplete, and return a non-zero
exit status. Retain independent valid measurements, including statement coverage
when branch attribution fails. Valid coverage counters showing no
executions mean 0% coverage; missing evidence does not.

For a function verified from source to contain no executable statements to
measure, report coverage and CRAP as not applicable and retain its complexity.
This case does not make the run incomplete. Do not apply the exception merely
because a report is empty or omits a non-empty function.

## Mutation verdicts

- Killed: following a passing baseline, the runner reports a test failure under
  the mutant, including an assertion failure or an error in the tested code.
- Survived: the selected tests complete successfully under the mutant.
- Timed out: execution exceeds its limit. Do not count this automatically as a
  kill.
- Execution error: building, starting or operating the test environment fails.
  Do not count this as a kill.

Unresolved timeouts and execution errors make the run incomplete. A generic
non-zero process exit is insufficient evidence of a kill.

The default score is `killed * 100 / (killed + survived)`. Multiply before
dividing so an exact percentage such as 29 out of 50 reaches its threshold.
The [report format](report-format.md#mutation-assessment) also covers opt-in
timeout scoring. Report the raw counts alongside the score. With no scored
mutants, the score is inapplicable. For an incomplete run, report the counts
and unresolved executions without a final percentage.

## Mutation execution

Use isolated source replacement as the default, with fresh test processes.
Retain mutation switching as an explicit experimental option: Rust prepares the
comparison alternatives in an isolated execution copy, and each execution
activates exactly one mutant before application code loads. The experiments
show a benefit in some build-heavy configurations, but no dependable advantage
in the selected real Jest/Expo workload. Keep checking identical outcomes and
measuring matched workloads before promoting switching. Do not select a strategy
automatically. Persistent test-worker reuse is deferred.

Run all configured tests for each mutant in the first release. Automatic per-test
selection is deferred; aggregate Istanbul coverage and static import relationships
are not sufficient evidence for selecting tests reliably.

Support an explicit mutant-worker limit, defaulting to one. Document how to enable
and benchmark parallel execution when tests isolate their external resources.
Avoid multiplying the Seshat worker count by unrestricted test-runner
parallelism. See `adr/0004-reuse-prepared-code-not-test-process-state.md`.

## Configuration

Use one declarative `seshat.json` file with explicit source patterns and runner
settings, validated with useful errors. Do not support executable JavaScript
configuration, configuration inheritance or a plugin registry in the first
release.

Support multiple named test setups in that file. Each identifies its runner,
working directory, test and coverage commands, and coverage-report location. A
single-package project can use one entry; a mixed-runner project can declare
several. Assess every mutant across all configured setups. Verified whole-file
selection may reduce each mutant's test workload; unsupported or ambiguous
setups retain the full command. A setup with proved zero coverage of a
mutant's source may skip that mutant's job, but module-level mutants still run
in every setup; see [mutation execution](configuration.md#mutation-execution).
Baselines remain full runs.

Combine statement hits when source and statement mappings agree. Combine branch
hits for matching source outcomes independently of statement merging. Conflicting
branch reports leave affected CRAP scores unknown while retaining valid statement
coverage and unaffected scores. Combine execution evidence, not independently
calculated percentages. Conflicting reports make the result incomplete with an
explanation; do not guess a combined score. Verify exact
configuration fields against working
runner integrations before publishing setup examples.

## Commands and CI

- `seshat check` runs both CRAP analysis and mutation testing.
- `seshat crap` runs CRAP analysis only.
- `seshat mutate` runs mutation testing only.

Mutation-only execution still requires original typechecks and passing test
baselines and fresh coverage. Coverage identifies zero-covered functions to skip
in extreme mutation. The command does not evaluate CRAP thresholds. Both `check`
and `mutate` report pseudo-tested functions separately from operator scores.

All commands use the same configuration. Quality thresholds are opt-in:
projects may configure maximum CRAP and minimum mutation scores. With no quality
thresholds configured, a complete successful execution reports its results
without enforcing an arbitrary score threshold. Configuration errors, failed
baselines and incomplete runs always return non-zero independently of thresholds.

The candidate implements optional `thresholds.maxCrap` per measured function and
`thresholds.minMutationScore` for the complete mutation run. Equality passes,
using unrounded values. Exit 1 means unmet thresholds with complete evidence;
exit 2 means invalid input or incomplete execution, and handled SIGINT/SIGTERM
exit 130/143 on Unix. The native Windows proof uses `CTRL_BREAK_EVENT` through
its console helper; it does not claim POSIX signal semantics. Incomplete
execution takes precedence over threshold failure.
Commands do not request the other assessment to evaluate its threshold. A
genuinely unscored assessment is not applicable, not an invented passing score.
See the README for exact fields, JSON states and CI invocation.

## Coverage collection

A `check` or `crap` run executes the configured coverage command and consumes its freshly
generated full Istanbul JSON report. Do not accept a leftover report as fresh
output. Where the runner integration verifies compatibility, reuse that successful
execution as the mutation baseline instead of running a duplicate baseline.

Importing old coverage reports is deferred until their relationship to the
relevant source and test setup can be established.

Reuse preparation and builds within a run where correctness is verified. Defer
persistent cross-run mutation-verdict caching until after the first release;
invalidation must account for tests, dependencies, configuration and other
relevant inputs, not just mutated source.

## Reproducibility

Identical source, configuration and coverage produce identical analysis and
mutant definitions within the same Seshat version and supported environment.
Identical test outcomes produce identical verdicts, with stable mutant identities
and report ordering. Timings are outside this guarantee.

Seshat currently assumes deterministic tests. It does not repeat baselines or
recheck killed mutants to detect test instability. A flaky failure can therefore
change a verdict and score. Do not retry until a preferred outcome appears, or
imply that Seshat can make arbitrary tests deterministic.

<a id="runtime-diagnostics-to-develop"></a>
## Runtime diagnostics

The CLI candidate provides runtime information so a human or
consuming-project agent can see what Seshat is doing, identify expensive phases
and tune the project's configuration using measurements. It exposes phase-start
notices, event-driven completed/running/remaining mutation counts, resolved source
scope, phase/per-setup timings, job counts and mutation-worker measurements.
Final reports retain completed/not-run/unresolved counts. Runner
version/concurrency summaries, live unresolved breakdowns, throughput and bounded
slow-execution summaries are included. A small-fixture proof compares
progress-on/off runs. A [bounded three-sample matrix](../benchmarks/proofs/README.md#diagnostics-overhead-matrix)
across the three checked-in fixtures recorded fixture-specific
candidate-versus-baseline medians from −7.51% to +10.26%; broader
production-workload overhead measurement remains.

- Show the current phase, elapsed time, completed/total work where known, and
  running, queued and unresolved mutation counts. Label estimates as estimates.
- Report total wall time and separate capture/preparation, analysis, coverage,
  baseline/build and mutation-execution times, with per-test-setup breakdowns.
- Include the resolved source/test scope, actual resolved runner versions and
  discrepancies with declared/locked versions, effective Seshat and
  runner worker limits, test-process/build counts, mutation throughput, slow
  executions and timeout/error counts. Distinguish wall time from accumulated
  worker time; parallel task durations cannot simply be added into wall time.
- Expose the same useful measurements in the versioned final JSON report for
  agents and CI. Keep progress separate from machine-readable stdout, retain
  available diagnostics on incomplete runs, and avoid logging secrets or full
  environment variables. Missing measurements must not look like zero cost.
- Document a repeatable tuning procedure: establish a baseline, change one
  setting, repeat the same work, compare timings and verify unchanged outcomes.
  Explain worker-limit interactions and isolation of ports, files and databases.
  Do not recommend reducing tests/source scope, hiding failures or weakening
  coverage to improve timing. Do not change project configuration automatically.

The implementation starts with timings and counters already available during
execution and measures the diagnostics' own overhead. Detailed CPU/memory
profiling, dashboards and automatic tuning are outside this scope. The exact
fields, progress frequency and tuning procedure are documented in the
[CLI proof](../benchmarks/proofs/README.md#cli).

## README requirements

Before release, the README must provide verified installation, configuration and
execution instructions. Include source include/exclude examples for a
single-package project and npm workspaces, explain how to inspect the resolved
scope, and document every required runner or coverage setup step and optional CI
threshold. Include parallel-execution setup and its resource-isolation
requirements. Explain both scores with worked examples, their limitations, the
meaning of unknown and not-applicable results, and how execution failures differ
from unmet quality thresholds. Do not present proposed configuration syntax or
commands as implemented functionality.

## Release evidence

The accumulated performance and size records are audited in the [issue 5 release performance and size evidence](release-performance-evidence.md).

- Correctness: hand-checked scoring and mutation outcomes covering nested
  functions, TSX, initialisation code, missing coverage, timeouts and execution
  failures.
- Integration: working Node, Jest/Expo and Vitest examples and installation
  checks for every supported platform, without a Rust toolchain on the consuming
  machine.
- Performance: complete-command measurements including coverage collection and
  test execution, alongside analysis-only timings. Compare mutation switching
  with isolated source replacement and, where workloads can be matched, Stryker.
- Size: publish maintained code size, installed binary size and dependency counts
  alongside timings. Added optimisation complexity needs a measured benefit.
- Documentation: verify README configuration, execution, result interpretation
  and threshold examples against working installations.

Use self-contained Node, Jest/Expo and Vitest workloads, including TypeScript,
TSX and workspace layouts. Keep any external-project measurements anonymous and
report their scope. Do not claim fastest performance merely because Seshat beats
the original basic benchmark.
