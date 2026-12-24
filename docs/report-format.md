# JSON report format

`seshat <check|crap|mutate> --json` writes one JSON object followed by a
newline to stdout. Progress stays on stderr. This document defines the public
wire contract for `schemaVersion: 1`.

`schemaVersion` identifies this document. `toolVersion` identifies the
executable, such as `0.5.0`. They are separate values. Valid standalone
help and version commands print text. They do not produce this JSON report.

## Arguments and readable output

`--config PATH` and `--scratch PATH` take a separate, non-empty path argument.
Values beginning with `--` are rejected. Use `./--name` or an absolute path for
such names, and quote paths containing spaces in your shell. `--flag=value`
and the `--` option separator are unsupported. A literal `--json` argument
requests JSON even when another argument is invalid; `./--json` is a path.
The npm launcher uses the same rule for failures before the native CLI starts.

Without `--json`, argument errors print one diagnostic line to stderr and exit
`2`, with no assessment report on stdout. Readable assessment reports omit null
errors and label cleanup failures `Cleanup error:` separately from `Error:`.

Help and version exit `0` when stdout's reader closes the pipe. Other writes
that fail still exit `2`, including any assessment or argument-error JSON report.

## Top-level report

Every JSON report has these fields. A valid run can still have `complete: false`.

| Field | Type and presence | Meaning |
| --- | --- | --- |
| `schemaVersion` | integer, required | Always `1` for this contract. |
| `toolVersion` | string, required | Seshat executable version. |
| `command` | `"check"`, `"crap"`, `"mutate"`, or `null` | The requested command. It is `null` when argument parsing fails before a command is accepted. |
| `complete` | boolean, required | Whether all required assessment work, evidence and cleanup completed. A failed threshold with complete evidence does not make it false. |
| `cancelled` | boolean, required | Whether Seshat handled cancellation during this run. |
| `signal` | integer or `null`, required | The handled cancellation marker, or `null`. Unix uses the signal number. Windows uses `2` for either `CTRL_C_EVENT` or `CTRL_BREAK_EVENT`; this is not a POSIX signal claim. |
| `scope` | object or `null`, required | Captured source and setup scope. It is `null` until capture succeeds. |
| `timings` | object, required | Wall, capture and assessment durations in milliseconds. |
| `quality` | object or `null`, required | Threshold results, or `null` when configuration or capture did not succeed. |
| `result` | object, required | Assessment evidence. A failure before the structured assessment starts can contain only `complete: false` and `error`. |

`null` means that a field belongs to the applicable shape but its value is
unavailable or not applicable. A numeric zero is a measured count or value of
zero. An omitted section means that the command did not request it, or that
execution stopped before the producer created it. Consumers must handle all
three cases.

## Scope and paths

After capture, `scope` has this shape:

| Field | Meaning |
| --- | --- |
| `include` | Source include patterns from configuration. |
| `exclude` | Source exclude patterns from configuration, usually an empty array. |
| `files` | Resolved source files, in project-relative form. |
| `setups` | Configured setup entries, in configuration order. Each has `name`, `runner` and `cwd`. |

The `runner` value is `node`, `jest` or `vitest`. Paths in report fields are
relative to the captured project and use `/` separators, including on Windows.
Function `start` and mutation `offset` values are zero-based UTF-8 byte offsets
into the captured source. Function rows do not contain line or end coordinates.

If a valid command starts capture and capture fails, `scope` remains `null` but
`timings.captureMs` is still recorded. Argument errors happen before capture,
so they have `scope: null` and `captureMs: null`. Do not add a phase name to a
`result` that contains only `complete: false` and `error`.

## Timings

All timing values are JSON numbers in milliseconds unless they are `null`.

| Field | Meaning |
| --- | --- |
| `timings.wallMs` | Seshat process time from CLI entry through capture, assessment and cleanup. It excludes process launch, Node wrapper startup, final threshold evaluation, final formatting and stdout output. |
| `timings.captureMs` | Configuration validation, the initial captured-project copy and optional Git history lookup. It is `null` when capture was not attempted. |
| `timings.executionMs` | Assessment time from source analysis through the requested runner and mutation work. It excludes final primary-copy and evidence cleanup. It is `null` when structured assessment did not start. |

`result.phaseTimings` contains `analysisMs`, `preparationMs`,
`typecheckMs`, `baselineMs`, `coverageMs`, `attributionMs` and `cleanupMs`.
Each is a number when that phase was attempted and `null` when it was not.
Failed or cancelled attempted phases keep their elapsed time. The per-setup
`timings` object has `typecheckMs`, `baselineMs` and `coverageMs` with the same
rule. The aggregate original-check values sum the measured setup phases.

`mutation.executionMs` includes switching preparation, scheduling and cleanup of
additional worker copies. Those copies and their baselines are prepared once,
before the extreme phase, so that preparation is outside both phases'
`executionMs`. `mutation.mutationWallMs` covers the scheduler and
worker join interval. `workerPreparationMs`, `workerCleanupMs` and per-job
durations are nested or parallel intervals. They are measurements, not parts
that can be blindly summed into wall time.

## Assessment result

Once the structured assessment starts, `result` contains:

| Field | Meaning |
| --- | --- |
| `phase` | `check`, `crap` or `mutate`. Absent on a pre-assessment error. |
| `complete` | Structured assessment completeness. It becomes false for missing or unreliable required evidence, unresolved mutation work, cancellation or cleanup failure. |
| `jobsAttempted` | Original setup jobs, mutant jobs and worker or prepared-baseline jobs returned by the executor. |
| `sources` | Source rows described below. |
| `historyRanking` | Optional commit window metadata or a skip notice. See [History ranking](#history-ranking). |
| `setups` | Setup rows and job evidence described below. |
| `phaseTimings` | Phase durations described above. |
| `diagnostics` | Runtime and worker diagnostics described below. |
| `executionMs` | The assessment duration also exposed as top-level `timings.executionMs`. |
| `mutation` | Present for `check` and `mutate`; omitted for `crap`. |
| `pseudoTesting` | Extreme-mutation evidence and function counts for `check` and `mutate`; omitted for `crap`. |
| `error` | A string for an error that prevents the structured result from being built. The exact text is diagnostic. |
| `cleanupError` | An optional string when closing captured or evidence directories fails. Its presence makes the result incomplete. |

`check` runs source coverage and CRAP plus mutation testing. `crap` runs
coverage and CRAP and has no `result.mutation`. `mutate` requires the original
typecheck, test baselines and fresh coverage to skip zero-covered functions in
extreme mutation. It retains function measurement rows but does not evaluate
`maxCrap` thresholds. Both mutation commands run extreme mutation before
operator mutation. A missing
typecheck in a `check` or `mutate` setup is rejected before this structured
result exists. In `crap`, the typecheck command is optional; when it is omitted,
the setup keeps `typecheck.state: "not-run"` and `timings.typecheckMs: null`.

### History ranking

With [history ranking](configuration.md#history-ranking) enabled,
`result.historyRanking` has `state: "ranked"`, the `commit` object ID at `HEAD`,
the requested `commitWindow` and `commitsExamined`. Each `result.sources` row
adds an integer `changedCommits`. Zero means no changes to that path were found
in the window. Rows sort by decreasing count, then by project-relative path.
Function and mutant rows retain their original order and identities.

When Git history is unavailable, `result.historyRanking` has `state: "skipped"`,
the requested `commitWindow` and a diagnostic `reason`. Source rows keep their
usual shape and order. Reports omit `historyRanking` when the feature is off
or execution stops before a structured assessment result is built.

### Source rows and function measurements

Each `result.sources` row has a project-relative `path`. When analysis and
coverage attribution ran, it also has `result`:

| Field | Meaning |
| --- | --- |
| `complete` | Whether this source's coverage mapping was usable for all normal function scopes. |
| `functions` | Function and implicit-scope measurements. |
| `problems` | Coverage mapping problems, including each function left `unknown` because the reports hold no statement coverage for it. The list is diagnostic evidence; its exact wording is not stable. Terminal output prints each one under its source. |
| `coverageSuppressions` | Static hint findings: `count` and `hints`, described below. Available even when coverage is incomplete. |
| `equivalentDeclarations` | Equivalent mutant declarations in this source. See [Equivalent mutant declarations](#equivalent-mutant-declarations). |

A source row can instead have an `error` string when source analysis failed,
including an invalid equivalent mutant declaration.
The string is diagnostic evidence. A source `result.complete: false` does not
make a partial score complete, and report `complete` remains false when an
in-scope source cannot be measured.

Function rows produced by coverage attribution have these fields:

| Field | Meaning |
| --- | --- |
| `name` | Function identity. Named declarations use their name. Anonymous functions and implicit scopes use generated names such as `function@<start>`, `arrow@<start>`, `field@<start>` and `static@<start>`. Use `path` and `start` when a name is not unique. |
| `start` | Zero-based source byte offset of the analyzed scope. |
| `complexity` | Integer cyclomatic complexity used by the CRAP calculation. |
| `cognitiveComplexity` | Nonnegative integer [cognitive complexity](cognitive-complexity.md), independent of coverage and CRAP. |
| `covered` | Number of mapped statements with at least one hit. |
| `total` | Number of mapped statements. |
| `coverage` | `covered / total` as a fraction from `0` to `1` when statement evidence is reliable for a non-empty ordinary function. It is not a percentage. |
| `branchCovered` | Number of mapped branch outcomes with at least one hit. |
| `branchTotal` | Number of mapped branch outcomes. An `if` usually has two outcomes; a default argument usually has one. |
| `branchCoverage` | `branchCovered / branchTotal` as a fraction from `0` to `1`, for `measured` and `partially-suppressed` rows with reliable recorded branches. Otherwise `null`. |
| `coverageBasis` | `"branch"` when CRAP uses `branchCoverage`, `"statement"` when the function has no recorded branches and CRAP uses `coverage`, or `null` when unscored. |
| `crap` | `complexity² × (1 − input)³ + complexity`, using the coverage selected by `coverageBasis`, only for `measured` rows. |
| `status` | `measured`, `unknown`, `suppressed`, `partially-suppressed`, `not-applicable` or `complexity-only`. |
| `pseudoTested` | Additive boolean or `null` for `check`/`mutate`. True when an extreme replacement survives with reliable positive statement coverage; false when it is killed or its timeout counts as killed with that coverage; otherwise null. |
| `pseudoTestStatus` | `pseudo-tested`, `checked`, `unknown` or `not-applicable`, for `check`/`mutate`. |
| `pseudoTestReason` | Skip reason `empty`, `constructor`, `accessor`, `generator`, `implicit-scope`, `coverage-suppressed` or `zero-coverage`; otherwise `null`, for `check`/`mutate`. |
| `typeSafety` | Syntax escape counts described under [type-safety findings](#type-safety-findings). |
| `coverageSuppressions` | Number of hint comments attributed to this function, including hints inherited from an ignored enclosing function, declaration, class or file. |

`measured` means valid coverage supports CRAP for a non-empty ordinary function.
`unknown` means required coverage is missing or unreliable. When only branch
evidence is unreliable, independently valid statement counts and `coverage`
remain available, while `branchCoverage`, `coverageBasis` and `crap` are `null`.
Unreliable statement evidence also leaves `coverage` null. Decoded counts can
remain available even when their corresponding fraction is unknown.
`not-applicable` identifies an empty function. `complexity-only` identifies an
implicit scope such as a class field initializer or static block. Those rows
retain complexity but have `null` coverage and CRAP, regardless of any counters
retained from decoded evidence. A `null` measurement is therefore different
from a measured zero.

`suppressed` identifies a scope wholly excluded by an Istanbul `ignore next`
or `ignore file` hint. Its `coverage`, `branchCoverage`, `coverageBasis` and
`crap` are `null`. Suppression alone does not make the assessment incomplete.
The scope retains complexity and type-safety findings. Its pseudo-testing is
not applicable because positive statement coverage is unavailable; operator
mutations still run. Suppression is not a passing coverage or CRAP value.

Each source's `coverageSuppressions.hints` item has `provider`, `kind`, `start`,
`end`, `functions` and `wholeFunction`. Providers are `istanbul`, `c8` or `v8`;
kinds are `next`, `if`, `else` or `file`. Offsets are zero-based source bytes.
`functions` lists the attributed scope starts. `wholeFunction` is true when an
Istanbul hint targets whole scopes or a file. It records the directive's
recognised scope, not proof that instrumentation was omitted; the validated
function status determines whether suppression is accepted.
An ignored declaration can also partially suppress its enclosing function;
that function appears in `functions` with `status: "partially-suppressed"` when
its retained coverage is valid.
The source count counts each comment once; function counts can include the
same inherited comment, so their sum need not equal the source count.

`partially-suppressed` identifies an ordinary function with a validated partial
Istanbul statement, expression or branch-arm exclusion. Its statement and branch
counts and fractions describe retained instrumented code only; fractions with
zero denominators are null. `coverageBasis` and `crap` remain null. Complexity,
other static findings and hint counts remain. The CRAP threshold excludes these
rows and becomes not applicable if no measured functions remain. Pseudo-testing
still requires reliable positive statement coverage; operator mutations remain.
When the exclusion leaves a function otherwise eligible for pseudo-testing no
statements and the source's coverage is complete, pseudo-testing is not
applicable with reason `coverage-suppressed`. With incomplete coverage it stays
unknown. A static skip, such as `generator`, keeps its own reason.
Ignored arms also exclude their nested statements, branches and functions.
An ignored nested function expression used as a conditional/logical outcome
gives its containing function partial status and the nested function whole
suppression. A direct
outcome hint on a call, array or unary expression excludes that outcome's
counter, while its descendant work retains its own instrumentation. A hint on
such an expression outside a direct outcome cannot excuse missing descendants;
whole-subtree exclusion requires a supported Istanbul visitor target.
Class declarations and public methods have such visitors; class expressions
and private methods do not. A direct class-expression outcome retains its
method instrumentation. Unsupported method/expression targets remain incomplete
even when their descendant records are missing.

Subtree visitor identity uses the complete runtime span, allowing erased
postfix TypeScript wrappers but rejecting enclosing calls, member access and
binary operations. Statements retain a separate identity from child expressions,
including without a semicolon. Precedence groups comments across erased wrappers
and
parser-confirmed leading comment groups. Only the last recognized Istanbul hint
on a runtime target controls exclusion; overridden hints still appear in syntax
counts. File-level hints override local hint validation regardless of source
position.

Function initializers with hoisted counters and concise returns keep their
enclosing counters when only their child expression is ignored. Ancestor
statement/declaration hints still omit those counters. Initializer/default-value
placements whose hints are moved by counter insertion remain unsupported.
Module-level counters such as transformed CommonJS export assignments do not
establish function coverage.
Each setup must match the expected retained shape before reports merge; a hint
cannot excuse unrelated missing evidence or conflicting retained counters.
Each retained AST counter can appear only once per setup, including when
source-map adjustments give duplicate records different starts or ends.
Retained statement locations must match full AST extents, with the supported
source-map parenthesis and trivia adjustments. A mapped if-consequent may
include the `else` delimiter, but cannot extend into the alternate arm. An ignored concise-arrow body
expression can retain its enclosing return counter. That counter describes
retained execution; it does not restore the ignored branch evidence. Transforms
that keep the supposedly ignored branches remain incomplete.

Other hint forms are counted without claiming provider support. `c8` and `v8`
hints do not suppress Istanbul instrumentation, so they leave its measurements
unchanged. Invalid partial targets and missing, malformed or contradictory
evidence remain incomplete. An Istanbul `ignore file` hint allows the source
entry to be absent from an otherwise successful coverage report; it does not excuse a failed
coverage job or the absence of all reports.
Statement, branch or function records remaining inside a supposedly wholly
suppressed ordinary function also leave it unknown and incomplete, including
function records with zero invocation counts. Function records never establish
statement coverage. Optional `fnMap`/`f` pairs must have usable function start
locations, matching IDs and nonnegative integer counters when Seshat checks
whole suppression; malformed or unpaired metadata keeps the run incomplete.
Implicit scopes keep their
`complexity-only` status under suppression hints.

Cognitive complexity remains available in function rows when coverage fails.

The existing `covered`, `total` and `coverage` fields retain their statement
semantics. The branch fields and `coverageBasis` are additive under schema
version 1. A valid empty branch map allows statement fallback; missing or
unreliable branch data makes CRAP unknown for the affected function. If Seshat
cannot establish the affected owner, CRAP is unknown throughout the file.
Reports from multiple setups merge compatible statement hits independently
of branch compatibility. Missing or incompatible branch sites leave their
owners' CRAP unknown; compatible functions retain their measurements.

Coverage attribution problems keep the assessment incomplete and its exit
status at `2`. After all original typechecks, test baselines and coverage jobs
pass, mutations can still run and produce their own complete result. A failed
original job, invalid coverage file or other execution failure still stops
mutations. A complete mutation result does not make incomplete CRAP complete.

### Setup jobs and evidence

Each `result.setups` row has `name`, `typecheck`, `baseline`, `coverage`,
`timings`, `mutantTimeoutMs` and `uncappedMutantTimeoutMs`. Setup order follows
configuration order.

`mutantTimeoutMs` is the time limit, in milliseconds, that the setup's mutant
jobs used in both mutation phases: `timeoutMs` or the lower limit derived from
the slowest original or worker baseline. See
[mutant time limits](configuration.md#mutant-time-limits). It is `null` when
no mutant job ran for the setup. A mutant job that reaches it has
`timedOut: true`, and the human report prints the limit next to that mutant.

`uncappedMutantTimeoutMs` is the derived limit before the `timeoutMs` cap. It
is set only with `countTimeoutsAsKilled: true`, when `timeoutMs` was below it
and a mutant job for the setup reached its deadline, so that deadline did not
count. The human report then prints a `Job deadlines not counted` line once
for the setup; see the
[timeout policy](configuration.md#count-timeouts-as-detected). Otherwise it is
`null`.

`typecheck.reusedFrom: "compilerStrictness"` with `state: "passed"` means the
compiler findings program had no diagnostics and stood in for `tsc`, which did
not run. That needs a `tsc` command with no argument other than `--noEmit` and
a project argument; see [test setups](configuration.md#test-setups) for the
full rule.
That typecheck adds nothing to `jobsAttempted`, and its `timings.typecheckMs`
stays `null`.

Setup-level `selection` records whether test-file selection is available after
the original checks. Its `state` is `available`, `unavailable`, `not-run` when
those checks did not reach the selection decision, or `not-requested` for
`crap`. `unavailable` adds a `reason`, using the same fallback reasons as mutant
rows, and an `option` when a rejected or malformed command option was identified.
For example, `{"state":"unavailable","reason":"unsupported-test-command","option":"--changed"}`.
The human report prints each unavailable setup's reason and option once.
An `available` setup can still use the full command for individual sources or
mutants, such as module-load coverage or unconfirmed file filtering.

Job `state` values are:

| State | Meaning |
| --- | --- |
| `passed` | The command produced valid passing evidence. |
| `failed` | The test runner produced a test failure. A test failure can kill a mutant only when every required setup resolves without infrastructure errors. |
| `timed-out` | The job deadline stopped the command, or the runner reported a test timeout. The deadline is `timeoutMs`, or `mutantTimeoutMs` for mutant jobs. |
| `execution-error` | The command, receipt, coverage file, output pipe or other execution evidence was invalid or failed. |
| `cancelled` | Cancellation stopped the command. |
| `not-run` | The requested job was not reached. `crap` also uses this state for an intentionally omitted optional typecheck; a complete run keeps `typecheck.state: "not-run"` and `timings.typecheckMs: null` in that setup. |
| `not-requested` | The command does not request this job. Retained for compatibility; all current public commands request coverage. |
| `compile-error` | Mutant setup only. The opted-in typecheck exited non-zero without an execution error, so the setup's tests did not run. |
| `no-coverage` | Mutant setup only. That setup's complete coverage proved the mutant's source was unexecuted, so it needed no test command. |

An attempted job can include `exit`, `ms`, `timedOut`, `cancelled`,
`outputTruncated`, `pipeError` and a runner `report`. Jobs stopped before they
start can contain only their state. `ms` is the child-process duration in
milliseconds. Runner receipts, command diagnostics and stack traces are
evidence with runner-specific shape and text. Do not parse them as a stable
protocol. The job state, setup name and timing fields above are the contract.

Seshat retains at most 2 MiB from each output stream. It keeps draining and
discarding excess bytes and sets `outputTruncated: true` when either stream
exceeds that limit. Truncation does not change the job state or stop mutation
scheduling. The receipt determines the test verdict. Diagnostics still contain
at most 1,000 characters from each stream, 2,000 in total. Job deadlines,
cancellation, pipe errors and unsafe cleanup still stop jobs.

In Node, `describe()` can throw before any test runs, even when application
code supplies the test cases. A suite registration failure or a hook failure
reported by Node makes the job an `execution-error`, even if another test
failed. Seshat counts a failed subtest and its failed parent tests, skipping
the suite's summary. A fatal import error can kill a mutant when the
[import observer](runner-compatibility.md#import-failure-observer) attributes
it to the mutated application.

A complete, valid Jest receipt with exit `1` and failed tests can produce
`state: "failed"` even when it reports errors. Every error must be proven to
come from a failed test's `beforeEach` or `afterEach` hook. This includes
Testing Library's automatic unmount cleanup. The adapter counts the failure
events Jest reports for each test and reconciles the observed passed and
failed test counts with Jest's results. Errors that Jest adds to a test
without a failure event, such as an `expect.assertions` count or an uncaught
error during the test, join a failure that test already has; on their own they
remain execution errors. Suite hooks such as `beforeAll` and
`afterAll`, file-load failures, errors outside any test, retries and missing or
inconsistent observations remain execution errors.

The private Jest receipt retains aggregate `errors` and adds `testHookErrors`,
a non-negative integer counting only those hook errors. Rust accepts
errors with failed tests only when `testHookErrors` equals the entire `errors`
count. Missing, malformed or contradictory attribution cannot excuse an error.
Other runners cannot use this exception. The receipt must still be complete,
its counts valid, the exit exactly `1`, and `timeouts` zero. Command, output-pipe,
coverage and Seshat cleanup failures still prevent a kill. With all required
setups resolved, the mutant is killed and scheduling continues.

A runner-reported timeout retains `state: "timed-out"` and adds
`testTimedOut: true`; `timedOut: false` means Seshat's job deadline was not
reached. This timeout allows further mutation scheduling only when the command
exited `1`, the complete receipt has valid counts and no execution errors, and
cleanup succeeded. Additional receipt errors, including attributed hook errors
alongside a timeout, still stop scheduling. By default neither kind counts as
a detected mutant. With `countTimeoutsAsKilled: true`, a clean runner-reported
timeout can count, and so can a mutant job deadline at the setup's derived
mutant limit when the process tree ended without cancellation, pipe,
supervision or source errors and cleanup succeeded. A deadline that a lower
`timeoutMs` cut short does not count. Baseline and coverage deadlines, baseline
failures, cancellation and infrastructure errors never become detected mutants.

A mutant's `execution-error` or job deadline does not stop later setups or mutants
when the managed process tree has ended without cancellation or a pipe/supervision
error, cleanup succeeded and captured inputs are unchanged. This includes runner
crashes and missing or invalid receipts. The error or timeout stays unresolved,
keeps the run incomplete and withholds the score. A selected run's execution error
or job deadline is retained without a full-command retry. Command-start,
preparation, restoration and cleanup failures still stop later mutants.
Other setups for the current mutant can still run, except after failed cleanup
or cancellation.

### Runtime diagnostics

Structured assessment results include `diagnostics` with runtime identity and
concurrency sections. Unavailable values use `null` or the states below:

* `runnerVersions` contains one entry per setup with `setup`, `runner`, a
  `runtime` object and a `packages` array. `runtime` always has `node`,
  `declared` and `declaredComparison`; the first two are strings or `null` and
  the comparison is `match`, `mismatch`, `not-comparable` or `unavailable`.
  Each `packages` row always has `name`, `actual`, `declared`, `locked`,
  `declaredComparison` and `lockedComparison`; the three version values are
  strings or `null`, and each comparison uses the same four states. A version
  range, or an exact value that is not a canonical `major.minor.patch` such as
  `029.7.0`, is `not-comparable`, not a mismatch. Node setups have an empty
  `packages` array. Each entry also has `importFailureObserver` with `state`
  and `reason`. It is `active` with a `null` reason for Node setups whose
  observed runtime is stable Node `>=24.20.0 <25`. Unsupported or unavailable Node
  versions produce `inactive` with reason `node-version`; Jest and Vitest
  produce `inactive` with reason `runner`. This uses the same validated receipt
  as `runtime.node`, preferring the baseline and falling back to coverage.
  It describes the Node adapter's runtime gate, not proof that a particular
  crash can be attributed. The observer requires the verified default process
  isolation and loader configuration described in
  [runner compatibility](runner-compatibility.md#import-failure-observer).
  Readable output includes an explanation for every inactive entry.
* Each `runnerVersions` entry also has `browser`, `null` outside Vitest
  browser mode. In browser mode it has the receipt's `provider`, `name`,
  `version`, `isolate`, `headless` and `defaultLaunch`, plus `supported`.
  `supported` is `true` only for Playwright running headless Chromium or
  Firefox with its default launch: Playwright's own browser build and a fresh
  profile, without `launchOptions.channel` or `executablePath`,
  `persistentContext` or `connectOptions`. Other setups still run; the
  readable output prints a warning naming the setup. Vitest runs headed by
  default outside CI, so set `browser.headless: true` to get the same result
  locally and in CI.
* `concurrency.seshat` always has numeric `configuredWorkers`,
  `effectiveWorkers` as a number or `null`, and `state` as `known` or
  `not-requested`. For mutation, `effectiveWorkers` reports the same scheduler
  capacity as `mutation.workersUsed`. If an assessment aborts before mutation
  workers start, the state is `known` with zero effective workers; `crap` uses
  `not-requested` with `null`. `concurrency.runners` contains `test` and
  `coverage` entries per setup. Each entry always has `setup`, `runner`,
  `command`, `effectiveWorkers` as a number or `null`, `state` as `known` or
  `unavailable`, and `source` as a string or `null`.

These numeric and identity measurements are useful diagnostics. Any receipt,
command text or free-form diagnostic nested under them remains evidence.

## Mutation assessment

`result.mutation` appears for `check` and `mutate` and has these core fields:

| Field | Meaning |
| --- | --- |
| `strategy` | `replace` by default, or `switch` when the experimental switching option was used. |
| `complete` | Whether every planned mutant received a resolved verdict and mutation preparation, execution and cleanup succeeded. An incomplete extreme-mutation execution also keeps this false, even when all operator mutants resolve. |
| `planned` | Number of generated replacements across all selected operator families. |
| `enabledOperators` | Configured operator families, defaulting to `["comparison", "logical", "arithmetic", "boolean", "statement", "optional"]`. An empty array disables operator mutants. |
| `perOperator` | Rows sorted by original operator text. Each has `operator`, `kind`, `eligibleSites`, `excludedSites`, `planned`, `equivalent`, `compileErrors`, `completed`, `jobsAttempted` and `executionMs`. `equivalent` and `compileErrors` count that operator's `equivalent` and `compile-error` outcomes. Site counts describe discovered AST sites before replacement expansion. Planned counts include unstarted work; completed counts include returned attempts. Times sum those attempts and can overlap under parallelism. Rows include operators whose discovered sites are all excluded. Disabled families and operators with no discovered sites have no row. |
| `killed`, `survived`, `equivalent` | Counts of outcomes with those resolved verdicts. |
| `compileErrors` | Outcomes with the `compile-error` verdict. Always zero unless a setup sets [`typecheckMutants`](configuration.md#typecheck-mutants). |
| `staleDeclarations` | Declared equivalent mutants that were killed. They stay in `killed`. |
| `countedTimeouts` | Number of `timed-out` outcomes counted as detected by the opt-in policy. They are excluded from `killed`. Defaults to zero. |
| `score` | `(killed + countedTimeouts) × 100 / (killed + countedTimeouts + survived)` for a complete plan with at least one scored mutant; otherwise `null`. Equivalent and `compile-error` mutants are not scored. The value is a percentage from `0` to `100`. |
| `outcomes` | One row per planned mutant, in source and operator order. |
| `completed` | Planned mutants with a returned attempt or a proved zero-coverage decision. Attempts include failed, timed-out and cancelled jobs. It does not mean successfully assessed. |
| `notRun` | Planned mutants with no returned attempt. It is not the count of `not-run` verdicts. |
| `unresolved` | `planned - killed - countedTimeouts - survived - equivalent - compileErrors`, including incomplete attempts and unstarted work. |
| `jobsAttempted` | Mutant test and mutant typecheck jobs only. Top-level `result.jobsAttempted` also includes original and worker baseline jobs. |
| `workersRequested`, `workersUsed` | `workersRequested` is the configured Seshat worker limit. `workersUsed` is `min(workersRequested, planned)` when preparation succeeds and no cancellation was observed before scheduling, otherwise `0`. It is scheduler capacity, not observed worker activity, and is not reduced after scheduling starts for worker-start failure, cancellation or early stopping. |
| `workerBaselineJobs`, `workerBaselines` | Additional worker baseline jobs and their evidence. With `typecheckMutants`, each worker first typechecks its unchanged copy; those rows have `phase: "typecheck"`. Both mutation phases share the additional workers, so each worker's baseline runs once, before the extreme phase, and is reported only here. Workers are copied for the phase that needs more, so the count can exceed `(workersUsed - 1) × setups`, and can be non-zero when `workersUsed` is `0`. With switching, each worker the operator phase uses also runs a prepared baseline, marked `phase: "prepared-baseline"`. |
| `workerPreparationMs`, `mutationWallMs`, `workerCleanupMs` | Mutation preparation, scheduling and additional-worker cleanup timings. Preparation includes the shared worker copies and baselines. |
| `diagnostics` | Unresolved counts, throughput, cumulative worker time and up to five slow executions. |
| `error`, `restorationError` | Nullable diagnostic strings for mutation or source-restoration failures. Either failure makes mutation incomplete and withholds its score. |

Every outcome has `id` (run-wide), `localId` (within its source), `path`,
`offset`, `kind`, `original`, `replacement`, `equivalence`, `setups` and
`verdict`. `equivalence` is `null` unless the mutant is declared equivalent. `kind` is
`comparison`, `logical`, `arithmetic`, `boolean`, `statement` or `optional`.
Boolean outcomes use `true`, `false` or `!` as `original`. Literal replacements are `false` or `true`;
removing `!` uses an empty `replacement` string and parenthesises the operand.
Statement outcomes use `expression-statement` or `return` as `original`, and
`;` as `replacement`. Their offset points to the start of the complete AST
statement being removed. The same labels group `perOperator` counts and timings.
Async and generator bodies qualify, including complete `await`, `yield` and
`yield*` expression statements and bare returns. Value-bearing returns remain
excluded, including `return await work()`.
Optional outcomes use `?.` as `original` and `.` or the empty string as
`replacement`, or `??` and `||`. Token offsets are UTF-8 byte offsets in the
original source. Whitespace used to separate tokens is not part of these labels.
Each optional chain segment has its own ID; per-operator rows group all `?.`
segments together and all `??` defaults together.

`eligibleSites` and `excludedSites` count each discovered site once across the
successfully analysed source files, using that operator's eligibility filters.
They are independent of coverage, execution and worker count. A comparison site
can produce two planned mutants; a statement site produces one. Statement site
counts cover expression statements and bare returns, including excluded module,
static-block and constructor sites or statements containing `super()`. Other
statement forms, such as declarations and value-bearing returns, are not
discovered statement sites and do not contribute to either count. Disabled
families contribute no counts. An operator with only excluded sites has zero
planned mutants and zero execution counters.

IDs follow resolved source order, then AST site order by start offset, with enclosing sites before nested sites
at the same start, then replacement order. Optional segments sharing a complete
chain range follow their token order. Each outcome setup
retains its job state and evidence. An unstarted setup remains `not-run`.

Each outcome also has `countedAsKilled`, a boolean. It is true only for a
`timed-out` verdict counted under `countTimeoutsAsKilled: true`. All setups must
have passed, failed or had a qualifying timeout, and at least one must have had
that timeout. A timeout alongside an execution error, cancellation, ineligible
timeout or missing setup never counts. The original
setup states and timeout evidence are preserved. A qualifying timeout takes
precedence over an ordinary test failure for the raw verdict.

Attempted or zero-covered mutant setup rows also retain `selection`:

| Field | Meaning |
| --- | --- |
| `mode` | `selected`, `full` or `no-coverage`. |
| `basis`, `files` | Selected mode uses `source-file` attribution and lists project-relative test files. All tests in each file run. |
| `reason` | Why the full command was used, or `verified-zero-coverage` when no job was needed. `declared-equivalent` means proved zero coverage would have skipped the job, but the mutant is declared equivalent. |
| `requestedFiles`, `selectedAttempt` | When a selected run's executed test identities did not match the baseline, retain the requested files and first attempt before rerunning the full command. |

With selection enabled, each setup's `baseline` and `coverage` rows have
`testEvidence` when the runner recorded which tests ran. Its `files` lists each
test file with the names of its executed `tests`. The baseline and coverage
workloads must match before selection is available. The coverage row's
`testEvidence` also has versioned `fileCoverage`: for each test file, the
assessed sources it ran, with `hit` for code run by tests and `static` for
functions run while the module loaded. A source the file loaded but never ran is
not listed. Mutant rows do not repeat this evidence, except a `selectedAttempt`,
which keeps the tests that failed to match, or `testEvidenceError` with one of
the reason codes below when it has none. The runner `report` holds none of it.
Like `report`, the shape of `testEvidence` is evidence for diagnosis, not a
stable contract.

When test evidence cannot be used, `result.setups[].selection.reason` says why:
`missing-test-files` when the runner recorded none, `test-evidence-too-large`
when it is over the [size limit](configuration.md#mutation-execution), and
`invalid-test-evidence` when the file is unreadable or belongs to another job.
Unsupported or ambiguous setups use full commands.
Raw coverage IDs outside the assessed source identities, including query-suffixed
imports, also force full commands because their remapping is unverified.
The selected set covers any executed code in the source file, rather than only
the exact mutant. Module-level and module-load coverage use full commands.
A mutant inside a wholly ignored function uses the full command with reason
`coverage-suppressed` when selection is otherwise available. If a Node test
descendant resolves an assessed source or starts a worker thread, the setup
reports `attribution-unavailable` and uses full commands. If a Node test file
starts a worker thread while selection is on, the setup's coverage job is an
`execution-error` and no mutant runs. Its `report.adapterError` starts with
`Seshat worker-coverage-unsupported`, and terminal output prints that error
under the setup; see [mutation execution](configuration.md#mutation-execution).

Setup `jobsAttempted` counts actual mutant job attempts, including a full rerun
after an unconfirmed selection and any mutant typecheck. A setup with proved
zero source coverage has `state: "no-coverage"`, selection mode `no-coverage`
and `jobsAttempted: 0`, or `1` after a passing mutant typecheck.
Each setup decides from its own reliable zero-coverage evidence. A skipped setup
counts as passed, and other setups still run their jobs. A mutant skipped by
every setup is survived without running a test job, unless a mutant typecheck
rejects it first. A survivor remains in the score denominator. Declared equivalent mutants are never skipped this way. Existing extreme-mutation zero-coverage skips remain
separate. Missing evidence never counts as zero coverage.

Original baselines must all be `passed` before any mutant can be assessed. If
they are missing or fail, every mutant is `unassessed`. With passing baselines,
the verdict rules are applied in this order:

| Verdict | Meaning |
| --- | --- |
| `execution-error` | A setup has an execution error, or the returned setup vector is longer than the baseline vector. |
| `cancelled` | No higher-priority execution error exists and a setup was cancelled. |
| `compile-error` | A setup's [mutant typecheck](configuration.md#typecheck-mutants) rejected the mutant. Later setups and tests do not run. |
| `timed-out` | A setup timed out. It counts only when opted in, every timeout qualifies and every configured setup resolved. |
| `not-run` | A setup result is missing or explicitly not run. |
| `killed` | All configured setups returned only passed or failed states, and at least one returned failed. |
| `equivalent` | Every configured setup returned passed, and the mutant is declared equivalent. |
| `survived` | Every configured setup returned passed. |

The precedence means an infrastructure error, cancellation, ineligible timeout
or missing setup never becomes detected merely because another setup failed.
A complete mutation result contains `killed`, `survived`, `equivalent`,
`compile-error` and, when opted in, `timed-out` outcomes with `countedAsKilled: true`. A timeout
alongside a missing setup retains the `timed-out` verdict but does not count.
A complete result with no scored mutants, because there are none or all are
`equivalent` or `compile-error`, has `score: null`, meaning not applicable, not `100`.

By default only original source is typechecked, so an operator mutant
TypeScript would reject still receives a runtime verdict and stays in the score
denominator. With [`typecheckMutants`](configuration.md#typecheck-mutants), a
setup's typecheck runs against each operator mutant before any tests. A clean
non-zero exit gives the `compile-error` verdict, which is resolved but not
scored. That setup row then has `state: "compile-error"`, `jobsAttempted: 1`
and the typecheck job under `typecheck`; other setups stay `not-run`. A passing
mutant typecheck appears under the setup row's `typecheck` and adds one to its
`jobsAttempted`. A timed-out, cancelled or failed-to-run typecheck keeps the
matching unresolved verdict. Extreme mutants are never typechecked.
A declared equivalent mutant with a `compile-error` verdict has the
`unresolved` declaration status.

### Equivalent mutant declarations

Each source's `result.equivalentDeclarations` lists its
[declarations](configuration.md#equivalent-mutant-declarations) in source order:

| Field | Meaning |
| --- | --- |
| `start`, `end` | UTF-8 byte offsets of the comment, including its delimiters, in the original source. |
| `offset` | Byte offset of the declared mutant's token, matching the outcome's `offset`. |
| `original`, `replacement` | The declared labels. An empty replacement is the empty string. |
| `reason` | The declared reason, without surrounding whitespace. |
| `localId` | The declared mutant's `localId`, or `null` when its family is disabled. |
| `status` | `equivalent`, `stale`, `inactive` or `unresolved`. |

`equivalent` means the declared mutant survived and was left out of the score.
`stale` means it was killed; it keeps its `killed` verdict and score
contribution. `inactive` means its operator family is disabled, so no mutant
was planned. `unresolved` covers every other outcome, including counted
timeouts, and runs without mutation, such as `crap`.

A declared outcome's `equivalence` has the declaration's `start`, `end`,
`reason` and `status`. Equivalence is declared by the project, not proved by
Seshat. The readable report lists each declaration's byte range, labels,
status and reason, and the equivalent and stale totals.

`mutation.diagnostics.unresolvedBreakdown` counts `timedOut`, `executionError`,
`cancelled`, `notRun` and `unassessed` verdicts. Its `throughput` values are
computed against `mutationWallMs`; `workerTimeMs` sums returned mutant attempt
durations; `slowestExecutions` contains at most five `{id,path,executionMs,verdict}`
rows. These measurements can overlap under parallel workers.

`unresolvedBreakdown.testTimedOut` is the subset of `timedOut` verdicts with a
runner-reported test timeout and no job deadline timeout. It counts mutants,
not individual tests or setups, and is not added to `timedOut`. The same field
appears in extreme-mutation diagnostics.

These two timeout counters retain all raw `timed-out` verdicts, including counted
timeouts. The additive `unresolvedBreakdown.countedTimeouts` is the counted
subset of `timedOut` and equals the phase's `countedTimeouts`. Subtract it from
`timedOut` to obtain unresolved timeouts. A counted job deadline is not in
`testTimedOut`, so `testTimedOut - countedTimeouts` does not give the
unresolved runner-reported timeouts. Subtract only counted outcomes without a
`timedOut: true` setup from `testTimedOut`. The readable report makes these
subtractions and displays counted timeouts separately. Other breakdown counters
keep their existing meaning.

## Type-safety findings

These fields are additive under schema version 1. Syntax counts assess only the
selected source, including test files only when explicitly selected. Counts are
available wherever source parsing succeeded, even if coverage or an original
job failed. All commands retain counts in their function measurement rows,
including rows with unknown coverage.

Each function row has a `typeSafety` object with these non-negative syntax counts:

| Field | Meaning |
| --- | --- |
| `explicitAny` | `any` type keywords, including signatures and generic arguments. |
| `typeAssertions` | Individual `as T` and `<T>x` assertions, excluding const assertions. |
| `doubleAssertions` | Consecutive assertion pairs, such as `x as unknown as T`. These also contribute two individual assertions. A chain of three contributes two pairs. |
| `nonNullAssertions` | Expression assertions such as `x!`, excluding definite assignment declarations. |
| `tsIgnore` | Directive comments starting with `@ts-ignore`. |
| `tsExpectError` | Directive comments starting with `@ts-expect-error`. |
| `tsNocheck` | Directive comments starting with `@ts-nocheck`. |

Escapes belong to the smallest enclosing function or implicit scope. Nested
functions do not inflate their parent's counts. Functions assigned directly to
variables or properties, methods and default-exported functions also own their
leading suppressions, including parenthesized function expressions.
Strings, templates, ordinary comments mentioning directives and `satisfies`
expressions are not escapes.
Counts describe syntax, including a suppression's existence; they do not prove
that a directive suppressed an error or that a double assertion changed a type.

Each `sources[].result.typeSafety` has `unowned`, the same count object for
syntax outside function rows, and `suppressions`, an array of comment locations.
Each suppression has `kind`, byte offsets `start` and `end`, `owner`, the owning
function row's start offset or `null`, and `fileLevel`. A leading `@ts-nocheck`
before the first code token has `fileLevel: true` and stays unowned. It is never
hidden in only the first function's counts. Counts do not resolve a later
`@ts-check` override. Directive prefixes use JavaScript whitespace. `@ts-nocheck`
accepts an empty suffix, whitespace or a colon separator, as TypeScript does.
Block comments do not count as `@ts-nocheck` pragmas.

Each setup has `compilerStrictness`:

| Field | Meaning |
| --- | --- |
| `state` | `known` or `unknown`. Unknown findings do not change run completeness, except when the helper itself could not be cleaned up: then no further job starts and the run is incomplete. |
| `compilerVersion` | Loaded TypeScript version, or `null` before it is available. |
| `config` | Captured project-relative config path, or `null` for direct source arguments or unavailable configuration. |
| `configSource` | `project`, `search`, `command-line`, or `null` when unavailable. |
| `options` | Effective boolean options, or `null` when unknown. An unsupported option has a `null` value. |
| `disabled` | Supported checking options that are false, or `null` when unknown. |
| `unsupported` | Named options absent in this compiler, kept separate from disabled options. |
| `enabledBypassOptions` | Enabled `noCheck` and `skipLibCheck` options, or `null` when unknown. |
| `error` | Diagnostic text for unknown findings, otherwise `null`. |
| `job` | Bounded execution evidence, present whenever the metadata helper ran. |

`options` includes `strict`, every strict-mode member declared by the compiler,
`alwaysStrict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`,
`noImplicitOverride`, `noPropertyAccessFromIndexSignature`, `noCheck` and
`skipLibCheck`. Defaults come from the installed compiler, including differences
between TypeScript versions. The helper parses configuration without creating a
type checker. The same helper then collects the inferred-`any` findings below.

Attempted helper jobs contribute to `jobsAttempted`. Their elapsed time appears
as `compilerStrictnessMs` in setup `timings` and aggregate `phaseTimings`; an
unattempted helper has `null` timing. This timing includes checker work. See the
[configuration guide](configuration.md#type-safety-findings) for supported commands.

Each setup also has `inferredAny`, containing `state`, `error` and `ms`. `state`
is `known` when its compiler program was inspected, otherwise `unknown` with a
diagnostic. `ms` measures checker construction, diagnostics and expression
inspection inside the helper, or is `null` if that work did not start. It is
included in `compilerStrictnessMs`, so the two timings must not be added.

Each function's `typeSafety.inferredAny` is an array with one entry per setup.
Each entry contains `setup`, `state`, `count` and `locations`. `state` is `known`,
`unknown` or `not-in-program`. A known entry has a non-negative count and
`locations`, an array of `{start, end}` UTF-8 byte offsets into the original
selected source. Other states have `null` counts and locations. A selected
declaration file or source outside that setup's compiler program is
`not-in-program`, never a measured zero. Setup counts stay separate because
compiler versions and configurations can give different types to the same code.
`sources[].result.typeSafety.inferredAny` has the same entries for expressions
outside function rows. Nested functions own their findings separately.

Counts describe runtime expression sites whose top-level type is `any`,
including calls such as `JSON.parse(text)`, property/element accesses and reads
of any-typed values. Uses of explicitly annotated `any` also count; these are
not unique origins or TypeScript `noImplicitAny` diagnostics. A property chain
can contribute several expression sites. The count excludes declaration names,
type syntax, ambient declaration subtrees, noncomputed property-name tokens,
intrinsic/closing JSX tags and transparent wrappers or assertions. Expressions
inside wrappers and instantiation expressions still count. `any[]` and object
types containing `any` are not themselves `any`, but their element/property
reads may be. Evolving variables use their type at each expression site,
including assignment targets. Internal namespace import aliases
count when TypeScript would emit their value read; type-only and elided aliases
do not count.

Compiler errors, suppressed recovery types, `noCheck`, unsupported compilers
and failed helper jobs produce unknown findings. Some untyped JavaScript
imports use the compiler's recovery types even without diagnostics and are
therefore unknown. Without `maxInferredAny`, unknown findings do not change
assessment completeness, thresholds or mutation scores, except when the helper
itself could not be cleaned up: then no further job starts and the run is
incomplete. When that limit is
configured, missing required inferred evidence makes the report incomplete while retaining
collected assessment evidence. Static syntax counts remain available. See the
[compatibility and cost evidence](research/inferred-any.md).

## Quality thresholds

When capture succeeds, `quality` is an object even when no thresholds are
configured. Its `checks` array contains entries for configured thresholds in
this order:
`maxCrap`, `maxCognitiveComplexity`, `minMutationScore`, `maxInferredAny`,
`maxTypeEscapes`. `maxInferredAny` has one entry per setup in configuration order;
each other metric has one entry.

Each check has `metric`, `limit`, `actual` and `state`. Inferred-any checks also
have `setup`, the setup name. Type-safety checks can have an `error` diagnostic
when required evidence is missing or invalid:

| Metric | Requested by | Actual and pass rule |
| --- | --- | --- |
| `maxCrap` | `check` and `crap` | The maximum CRAP among measured functions. It passes when the unrounded value is less than or equal to `limit`. |
| `maxCognitiveComplexity` | `check`, `crap` and `mutate` | The maximum cognitive complexity among ordinary functions, including empty functions and regardless of coverage status. Implicit class scopes are excluded. It passes when the value is less than or equal to `limit`. |
| `minMutationScore` | `check` and `mutate` | The complete mutation percentage. It passes when the unrounded value is greater than or equal to `limit`. |
| `maxInferredAny` | `check`, `crap` and `mutate` | Total inferred-any sites in the named setup's selected source, including function, implicit-scope and unowned findings. It passes when the count is less than or equal to `limit`. |
| `maxTypeEscapes` | `check`, `crap` and `mutate` | Total explicit `any` and `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck` counts across selected source, counted once. It passes when the count is less than or equal to `limit`. |

Per-check states are `not-requested`, `incomplete`, `failed`, `passed` and
`not-applicable`. `actual` is non-null only for `passed` and `failed`; it is
`null` for every other state, even when partial assessment evidence contains a
number. If a requested metric has no applicable score, it is
`not-applicable`, not an invented pass. A requested `maxCrap` check with a
measured function whose CRAP value is missing or non-numeric makes the report
incomplete, preserves the source rows and returns exit status `2`.
A requested cognitive check similarly rejects missing or invalid nonnegative
integer scores in ordinary-function rows.

An inferred check skips `not-in-program` files for that setup. Every selected
source must have known findings in at least one setup; a file outside every
program makes the requested inferred check incomplete. A setup with no
applicable selected source is not applicable. Unknown or missing required
inferred counts, or missing syntax counts for an escape check, mark the report
incomplete and return exit 2. Incomplete execution or required evidence takes
precedence over threshold failures: all requested checks then have state
`incomplete` and null `actual`. Source rows and valid CRAP/mutation evidence
remain available. Unknown compiler findings alone do not block syntax-only
escape checks, and disabled type-safety limits do not change completeness.

The aggregate `quality.state` is one of:

* `incomplete` when the report is incomplete;
* `not-configured` when no checks were configured on a complete run;
* `failed` when any check failed;
* `passed` when at least one check passed and none failed; or
* `not-evaluated` when all configured checks are not requested or not applicable.

`complete: true` can therefore appear with `quality.state: "failed"`. A
quality failure changes the exit status but does not rewrite the assessment
evidence or the completeness flag.

## Completion, cancellation and exit status

The effective exit status has this precedence:

1. A report stdout write failure returns `2`. No report can be relied on because the
   output may be incomplete.
2. A handled Unix `SIGINT` returns `130`, `SIGTERM` returns `143` and `SIGHUP`
   returns `129`. The report has `complete: false`, `cancelled: true`, the signal
   number, retained earlier evidence and no complete mutation score.
3. On Windows, a handled `CTRL_C_EVENT` or `CTRL_BREAK_EVENT` records
   `signal: 2` and returns `2`. The field is a Windows cancellation marker, not
   the original control-event number.
4. Otherwise an incomplete result returns `2`.
5. A complete result with a failed applicable threshold returns `1`.
6. A complete result with no failed applicable threshold returns `0`.

Cleanup failures set `complete: false`; mutation cleanup or restoration also
sets its score to `null`. A failed baseline, missing coverage, unresolved
timeout, execution error or cancelled phase likewise prevents a complete
assurance result, while retaining evidence that was already collected.

Seshat cannot promise a JSON report when the operating system forcibly kills
the process, the executable or its interpreter cannot start, or stdout cannot
be written. A valid `--json` command can still report a child-command start
failure when Seshat itself remains alive.

`seshat --help`, `seshat -h`, `seshat --version`, `seshat -V` and
`seshat <command> --help` or `seshat <command> -h` are text commands. Version
options are standalone only; `seshat check --version` is invalid. Adding flags
to those forms is parsed according to the ordinary argument rules. An invalid combination that
includes `--json` emits the argument-error JSON envelope with `command: null`.

## Compatibility and evidence

### Pseudo-testing

`result.pseudoTesting` reuses the mutation scheduler's execution fields,
including `strategy`, `complete`, `planned`, `killed`, `countedTimeouts`,
`survived`, `outcomes`, worker/baseline counts, timing and diagnostics. It has no
`score`. Its additional workers are those of `result.mutation`, so their
baselines, preparation and cleanup are reported there: here
`workerBaselineJobs` is `0`, `workerBaselines` is empty and
`workerPreparationMs` and `workerCleanupMs` cover no worker copies. A failed
worker copy or baseline stops both phases.
`pseudoTested` and `checked` count functions with true and false flags;
`unknown` counts eligible functions whose flags remain null. Counts retain
resolved evidence in incomplete runs. `complete` requires all extreme executions
and coverage needed for those flags to resolve. `unresolved` remains an execution
counter; `unknown` also includes functions whose coverage is unavailable.

Each extreme outcome has `kind: "extreme"`, the owning function's `name` and
`start`, and its `localId` index in that source's function rows. Its `offset`
points to the replaced body; `original` and `replacement` contain body text.
IDs are local to this separate section. Functions without a return expression
or explicitly returning `void` get an empty body; other functions get
the undefined value with `return void 0`, avoiding a shadowed `undefined`.
A `void` expression also returns nothing. Nested returns do
not change their enclosing function's replacement. Mutant bodies are not
typechecked. Skipped functions create no extreme outcome.
Each extreme outcome also retains the statement `coverage` fraction and the
same nullable `pseudoTested` flag as its function row.

Extreme mutations always use `strategy: "replace"`, including with
`--experimental-switching`. Operator mutants still use the requested strategy.
The stable `result.mutation` counters, score, timings and diagnostics cover
operator mutants only, apart from the shared worker fields described above. The
aggregate `result.jobsAttempted` and execution
time include both phases. `diagnostics.concurrency.seshat.effectiveWorkers`
continues to describe the operator scheduler; each phase reports its own
`workersUsed`. Safely cleaned-up extreme execution errors, job deadlines and eligible
runner-reported timeouts allow operator scheduling. Unresolved extreme execution
outcomes still withhold the final score. Counted extreme timeouts resolve as
checked when coverage is reliable and positive. Cancellation and unsafe execution
or cleanup failures prevent operator scheduling. Unknown coverage can
retain resolved extreme execution evidence while leaving function flags and
overall completeness unknown.

Pseudo-tested counts have no threshold and do not alter `minMutationScore`.
They are evidence that tests failed to detect this particular body replacement,
not proof that a function has no useful tests.

Within schema version 1, Seshat preserves the documented field names, JSON
types, nullability, score units, comparison rules and verdict meanings.
Consumers must ignore unknown optional fields. Removing a stable field or
changing its meaning requires a new `schemaVersion`.

The `error`, `cleanupError`, `restorationError`, `problems`, `diagnostic`,
`pipeError` and runner `report` values carry evidence. Their presence and
role are useful for diagnosis, but their free-form text and runner-specific
receipt shape are not a stable text protocol. The stable contract is the core
envelope, source rows, setup states, mutation counters and verdicts described
above.

The `switch` mutation strategy and its additional fields are experimental.
When present, `preparedBaselines`, `preparedBaselineJobs`,
`switchPreparationMs` and `preparedBaselineMs` describe the extra prepared
source work. The transformed helpers are not typechecked and can affect
TypeScript narrowing or runtime reflection. Replacement remains the default;
consumers should accept strategy-specific fields without treating them as
required.

For configuration and command setup, see the [configuration guide](configuration.md).
The release boundaries and assessment limits are in the [release scope](release-scope.md).
