# Bounded Rust architecture proofs

These experiments test coverage attribution and mutation execution. They include
a release CLI, not a production executor. The runner adapters the binary embeds
live in [`crates/seshat/adapters/`](../../crates/seshat/adapters/).
The earlier benchmark under `benchmarks/rust/` is unchanged.

## Run

`node benchmarks/proofs/typecheck-mutants.mjs --cli PATH` runs `mutate` on a
small Node fixture with `typecheckMutants` off and on, using the benchmark
dependencies' TypeScript. With it on, the four type-invalid cases from issue
217 are `compile-error` and leave the score; with it off they keep their
runtime verdicts. A type-valid control is killed either way. CI runs it on
Linux x64.

`node benchmarks/proofs/job-deadlines.mjs --cli PATH` verifies that real
`node:test` hangs under extreme mutants reach the job deadline, remain
unresolved and allow later extreme and operator mutants to finish. Its
`timeoutMs` of 3,000 caps the mutant limit. The same runs with
`countTimeoutsAsKilled`, `timeoutMs` 60,000 and `mutantTimeoutMinMs` 1,000 stop
each hang at the derived limit and count it, so the run completes with a score.
It checks serial and two-worker runs with replacement and experimental
switching, retaining source integrity and empty scratch directories. CI runs
this proof on Linux x64, Linux ARM64, both macOS CPUs and Windows x64.

The `job-deadline` case in `test-selection.mjs` verifies that a deadline in a
selected Vitest job stays unresolved in both mutation phases, even when the
full command would pass. It must not trigger a full-command retry. With
`countTimeoutsAsKilled` and a `timeoutMs` above the derived limit, the same
deadline counts and the run completes. Linux x64 and Windows runtime CI also
run this control.

Requirements: Linux x64 or Windows x64, Node 24, npm and the Rust toolchain
named in [`rust-toolchain.toml`](../../rust-toolchain.toml). Linux
requires a `kill` executable that supports process-group IDs; Windows runtime
proofs require the checked native symlink and junction capabilities on the
Windows Server 2022 runner. The recorded run used Node 24.20.0. Dependencies
are pinned in the two npm lockfiles and `crates/seshat/Cargo.lock`. See the
[Rust support and advisory guide](../../docs/rust-support.md) for the tested
compiler requirement, dependency updates and focused compiler lints.

From the repository root:

```sh
npm ci --prefix benchmarks --ignore-scripts --no-audit --no-fund
npm ci --prefix benchmarks/proofs --ignore-scripts --no-audit --no-fund
export CARGO_TARGET_DIR="$PWD/crates/seshat/target"
cargo test --locked --manifest-path crates/seshat/Cargo.toml
node benchmarks/proofs/compiler-strictness.mjs
node benchmarks/proofs/inferred-any-performance.mjs
cargo build --release --locked --manifest-path crates/seshat/Cargo.toml
node benchmarks/proofs/run.mjs
```

To reuse this checkout's project-local Rust installation, first set the three
toolchain variables shown in [the original benchmark instructions](../README.md).
The proof dependencies are development tools, not proposed Seshat runtime
dependencies. Do not run untrusted test suites with this experimental executor.

The compiler findings proof checks JSONC, relative and package inheritance,
multiple `extends`, command-line overrides, captured and nested response files,
rejection of external response files, omitted defaults, setup working directories
and unavailable configuration. Its inferred-`any` cases exercise the installed
checker, recovery types, `noCheck`, excluded source, JSX, shorthand reads,
runtime class bases and BOM/Unicode byte locations. Pass another installed
`typescript/bin/tsc` as its first argument to check that compiler's defaults,
supported options and expression findings. The separate synthetic cost probe
records metadata-only and checker runs, with one warmup and three measured
samples, in `work/issue134-validation/compiler-cost.json`. See the
[inferred-any evidence](../../docs/research/inferred-any.md).

The default is three samples per runner and strategy. For a shorter correctness
run, use `SESHAT_PROOF_SAMPLES=1 node benchmarks/proofs/run.mjs`. Use
`node benchmarks/proofs/run.mjs --coverage-only` to omit mutation execution.
Each successful invocation overwrites `outputs/bounded-proofs.json`, so a
coverage-only invocation does not retain earlier mutation results.

Generated fixtures and coverage artifacts remain under ignored
`work/assurance-proofs/run-*` directories. Mutation sessions use their own copies
and remove those copies on normal completion. The script checks source hashes
and checks that no session directories remain. It never changes either consuming
project or writes mutants into the source fixture.

`node benchmarks/proofs/test-selection.mjs` compares whole-file selection with
full mutant jobs using the built release CLI. It covers killed and equivalent
mutants, genuine zero coverage, module loading, file hooks, concurrent file
workers, missing attribution, expanded substring filters, runner timeouts,
parallel Seshat workers, query imports, mutant-induced cleanup failures and
experimental switching. Pass `--cli PATH` for a
different executable or `--cases normal,module` for a focused run. Portable
reports and matched timing fields remain in `work/assurance-proofs/test-selection-*`.
The `exclude` and `exclude-equals` cases retain both forms of Vitest's exclusion
option while preventing a failing, substring-matched database test from running.
The `unsupported` and `extra-coverage` cases check setup-level JSON fallback
reasons and the single human notice, including the rejected command option.
The `setups` case adds a second setup that never imports the mutated source. That
setup skips each function-body mutant's job, so one job runs per mutant.
Module-level mutants still run both setups. Removing the second setup's file
attribution restores its full command for extreme and operator mutants, while
the first setup still skips mutants in a source it never executes.

## CLI

The `seshat` and `seshat-proofs` binaries share the existing private Rust modules.
No CLI framework or new dependency was added. The release crate is `seshat`; its version is declared in
[`Cargo.toml`](../../crates/seshat/Cargo.toml). Running `cargo run` for `crates/seshat/Cargo.toml` defaults to
the legacy `seshat-proofs` entry point. Select the user CLI explicitly from the
repository root:

```sh
cargo run --locked --manifest-path crates/seshat/Cargo.toml --bin seshat -- --help
```

Arguments after `--` go to Seshat. The Windows console helper is built only for
proof checks.

After the installation above, build both binaries and run the regression:

```sh
cargo build --release --locked --manifest-path crates/seshat/Cargo.toml --bins
node benchmarks/proofs/cli.mjs
node benchmarks/proofs/process-environment-check.mjs
crates/seshat/target/release/seshat --help
crates/seshat/target/release/seshat check --config /absolute/path/to/seshat.json --json
```

The regression uses disposable Node tests, the real TypeScript compiler and the
existing statement-coverage collector. It checks all three commands, legacy
proof parity, config/scratch defaults, JSON/progress separation, invalid options,
missing typechecks, failed baselines, coverage failure and omission, zero mutants,
SIGINT/SIGTERM score withholding, child shutdown and copy cleanup. Threshold
controls verify inclusive boundaries, unchanged assessment results, exit 1,
invalid limits, command-specific checks and incomplete/cancellation precedence. It retains
results under `work/assurance-proofs/cli-*`, not the recorded benchmark outputs.
Rust tests additionally check human formatting of unknown and unscored functions.
Cognitive complexity checks cover flow nesting, logical sequences, conservative
direct/indirect recursion, separate nested-function ownership and static scores
when coverage is unknown. CLI controls exercise zero, equality, fractional
limits, disabled and invalid limits across all commands. See the
[definition and TypeScript choices](../../docs/cognitive-complexity.md).

Use the [configuration guide](../../docs/configuration.md).
The configuration directory is the project root; all commands use its source and
setup scope. Default config is `./seshat.json`; default scratch is the OS temporary
directory. `--scratch PATH` must name an existing parent outside the project.
Paths with spaces must be shell-quoted. Unknown, duplicate or missing options are
errors before capture. Help and version do not read configuration.

| Command | Original checks | Coverage | Mutants |
| --- | --- | --- | --- |
| `check` | Required typecheck and test baseline per setup | Fresh, required | All configured setups |
| `crap` | Configured typecheck, test baseline per setup | Fresh, required | None |
| `mutate` | Required typecheck and test baseline per setup | Fresh, required for extreme mutation | All configured setups |

All commands collect fresh coverage. `mutate` uses statement coverage to skip
zero-covered functions; its CRAP threshold remains not requested. `check` and
`mutate` run extreme mutation before comparison mutation. Extreme bodies always
use replacement, while the switching option applies to comparison mutants.
`workers` remains a config setting; no command-line worker override is provided.

Installed `check` and `mutate` accept `--experimental-switching`; `crap` rejects
the option. Replacement remains the default. Switching prepares all selected
sources after the original checks, runs an inactive prepared baseline on the
primary copy and every worker, and then executes each mutant in a fresh test
process. The mutation report includes `preparedBaselines`,
`preparedBaselineJobs`, `switchPreparationMs` and `preparedBaselineMs` so the
extra work stays visible. The experiment does not typecheck transformed helpers;
helper wrapping can affect TypeScript narrowing and runtime reflection.

`node benchmarks/proofs/pseudo-tested.mjs` checks per-function flags, separate
counts, empty and value-returning replacements, skipped functions, unknown
coverage, original baseline failure and extreme timeouts or execution errors.
The proof uses real Node tests and Istanbul collection in disposable copies.

Preparation preserves leading hashbangs and directive prologues, including
`"use strict"`. Both the CLI and proof `prepare` command restrict switching to
non-declaration TypeScript sources. Helpers require `globalThis.process.env`;
an environment without it fails explicitly. This does not add browser support.
The syntax proof below compares original and inactive prepared scripts, checks
active helpers in Node, Jest and Vitest, and typechecks numeric computed enum
examples before transforming them. Those enum comparisons remain supported;
boolean-valued members and comparisons in `const enum` initializers already
fail the original TypeScript check.

Default stdout is readable text. `--json` instead emits one JSON object, even for
argument/config errors. Phase notices and mutation snapshots go to stderr;
`--no-progress` suppresses them. Captured test output stays in JSON evidence, never interleaved
with stdout. Draft schema version 1 has these top-level fields:

| Field | Meaning |
| --- | --- |
| `schemaVersion`, `toolVersion` | Report contract and candidate version |
| `command` | Requested command, or null on argument errors |
| `complete`, `cancelled`, `signal` | Assessment completeness, cancellation flag and signal number or null |
| `scope` | Include/exclude patterns, resolved source paths and setup names/runners/directories; null when capture fails |
| `timings` | `wallMs`, `captureMs`, `executionMs`; unavailable phases are null |
| `result` | Existing assessment evidence plus runtime diagnostics |
| `quality` | Threshold state and configured checks, or null when config/capture did not succeed |

Timings are milliseconds. Wall time covers argument handling, capture, assessment
and cleanup, but excludes final threshold evaluation, formatting/output and
process-launch overhead.
Capture measures config validation and the first copy. Execution starts at source
analysis and includes runner jobs, attribution and mutation work, but excludes
final cleanup of the primary copy and receipts. Mutation evidence separately
reports `workerPreparationMs`, `mutationWallMs` and `workerCleanupMs`. These are
nested intervals, not additive costs; parallel job durations must not be summed
as wall time. Per-job details remain in `result`.

`result.phaseTimings` contains `analysisMs`, `preparationMs` for runner evidence,
`typecheckMs`, `baselineMs`, `coverageMs`, `attributionMs` and primary `cleanupMs`.
Original typecheck/baseline/coverage totals sum the sequential measured setup
phases. Each setup also retains these three fields under `timings`. They include
validation and receipt handling; coverage includes report reading and validation.
Attribution includes producing the source-assessment rows. No attempted phase
means null. Failed or cancelled phases retain elapsed time, not a fabricated
zero. Errors before runner-evidence
preparation succeeds can still lack these phase measurements.

Each attempted mutant gets `executionMs`, covering replacement, its setup jobs
and restoration. Mutation `completed` counts returned attempts, including failed
ones; it does not mean killed or successfully assessed. `notRun` counts planned
mutants without a returned attempt. `unresolved` is planned minus killed minus
survived, including unattempted mutants. These counters do not override the
run's `complete` flag, which can also fail for cleanup or worker errors.

`result.diagnostics.runnerVersions` records the Node version from a validated
runner receipt and the runner package versions observed by the private
reporters. It also reports captured `package.json` runner and Node-engine
declarations and `package-lock.json` versions when present. Exact declarations
are compared with
the observed version; ranges are `not-comparable`, and missing receipts or
manifests are `unavailable`. It never treats a declared range as a mismatch.
Each setup row also includes `importFailureObserver` with `state` and `reason`.
The Node adapter's runtime gate is `active` with a `null` reason for observed
stable Node `>=24.20.0 <25`, or `inactive` with `node-version` for an unsupported
or unavailable version. Jest and Vitest report `inactive` with `runner`.
Readable output explains inactive entries. An active gate does not guarantee
usable load evidence. The CLI proof checks actual import-crash verdicts and
verifies that missing observation records stay unresolved.
`result.diagnostics.concurrency.seshat` reports the configured mutation worker
limit and its effective use. Each runner entry is labelled `test` or
`coverage` and reports an effective worker limit only when the direct runner
invocation or resolved receipt establishes one. Node and Jest use supported
runner flags (`--test-concurrency`, `--runInBand`/`-i`, or `--maxWorkers`);
Vitest uses the resolved limit for the selected project(s), including a
`fileParallelism: false` override. Wrappers, unresolved config values and
selected projects with conflicting limits remain `unavailable`.

`result.mutation.diagnostics` contains `unresolvedBreakdown` by verdict,
`throughput` measured against mutation wall time, cumulative returned-mutant
`workerTimeMs`, and at most five `slowestExecutions` rows. Mutation wall time is
the scheduler interval and worker time is the sum of returned mutant attempt
durations; parallel durations must not be added to wall time. Missing job
durations are omitted from the slow list and do not become zero.

Progress reports elapsed time since assessment began, after initial capture.
Mutation snapshots show completed attempts, currently running attempts,
remaining unstarted work and the unresolved timeout/error/cancellation/not-run
counts observed so far. Their work counts sum to the plan size. Updates occur
at attempt starts/finishes, at most four per second, plus phase/final notices.
There is no polling thread, ETA or periodic update while a test is still running.
The final mutation notice adds resolved/unresolved and not-run counts. Final
counts and phase timings remain available with progress disabled. Output errors
on stderr are ignored; a blocked stderr consumer can still slow the command.

`cli.mjs` alternates three progress-enabled and three quiet mutation runs, checks
identical work and outcomes, and records external whole-command wall times. This
small-fixture comparison measures the marginal progress-output cost, not all
timing instrumentation or a production-workload guarantee. Run it without other
proofs concurrently. To check snapshots across worker overlap, failures and
cancellation using the existing parallel controls:

```sh
SESHAT_PARALLEL_CLI=1 node benchmarks/proofs/parallel.mjs
```

The recorded Linux verification passed 42 CLI scenarios and all 11 parallel
controls. Two three-pair timing batches measured progress-on/off medians of
1234/1300 ms and 1368/1319 ms respectively, with identical work and results.
The direction changed between batches; these samples do not establish a reliable
overhead bound. Evidence remains in `work/assurance-proofs/cli-ybny6Y`,
`cli-yq1i0W` and `parallel-JttVJe` under that same parent directory.

Snapshots are diagnostic text, not a stable parsing interface. Use the versioned
JSON for automation. Version observations come only from the supported private
receipts; an opaque command or unsupported runner cannot be made precise by
guessing from its executable name.

For tuning, first run the complete command with fixed source, configuration,
coverage and runner inputs, retaining the JSON report and outcome rows. Change
one setting, such as Seshat `workers` or an explicit runner worker limit, and
repeat the same command at least three times after a warmup. Compare wall and
phase timings, throughput, unresolved breakdowns and slowest rows, then verify
identical source scope, scores, mutant definitions and verdicts. Keep runner
workers bounded when Seshat workers overlap, and isolate ports, files and
databases per worker. Do not reduce tests or source scope, hide failures or
weaken coverage to improve timing.

### Diagnostics overhead matrix

The bounded overhead proof uses the baseline tarball from commit
`fbe06e9280cedb8daea41edc07b90f39e369bbe6` and a candidate built from the
diagnostics commit. Build the candidate with the local toolchain and the pinned
Debian inputs:

The recorded candidate was built from runtime commit
`62bcddd2a2008cdcca23b8baf93448b2d147f8d8`.

```sh
REPO_ROOT="$PWD"
export RUSTUP_HOME="$REPO_ROOT/work/toolchain/rustup"
export CARGO_HOME="$REPO_ROOT/work/toolchain/cargo"
export PATH="$REPO_ROOT/work/toolchain/cargo/bin:$PATH"
node packaging/pack.mjs work/debian11-inputs
```

For a fresh baseline, archive the pinned commit into a separate source root and
run the same pack command there; the recorded run reused its captured tarball:

```sh
BASELINE_ROOT="$REPO_ROOT/work/diagnostics-baseline/source"
mkdir -p "$BASELINE_ROOT"
git archive fbe06e9280cedb8daea41edc07b90f39e369bbe6 | tar -x -C "$BASELINE_ROOT"
(cd "$BASELINE_ROOT" && \
  RUSTUP_HOME="$REPO_ROOT/work/toolchain/rustup" \
  CARGO_HOME="$REPO_ROOT/work/toolchain/cargo" \
  PATH="$REPO_ROOT/work/toolchain/cargo/bin:$PATH" \
  node packaging/pack.mjs "$REPO_ROOT/work/debian11-inputs")
```

The Jest/Expo dependency directory is prepared as shown in the
[Jest/Expo combined workflow](#jestexpo-combined-workflow). The current pack
completes with the pinned Debian inputs and records the resulting artifact
hashes in the retained JSON evidence. Set these paths to the resulting files:

```sh
BASELINE_TARBALL=/absolute/path/to/baseline/native-seshat-package.tgz
CANDIDATE_TARBALL=/absolute/path/to/candidate/binary-balance-seshat-linux-x64-0.2.0.tgz
JEST_DEPS=/absolute/path/to/jest-expo-fixture
```

Then run the fixed matrix:

```sh
node benchmarks/proofs/diagnostics-overhead.mjs \
  --repo "$PWD" \
  --baseline "$BASELINE_TARBALL" \
  --candidate "$CANDIDATE_TARBALL" \
  --jest-deps "$JEST_DEPS" \
  --baseline-commit fbe06e9280cedb8daea41edc07b90f39e369bbe6 \
  --candidate-commit 62bcddd2a2008cdcca23b8baf93448b2d147f8d8 \
  --samples 3 \
  --output outputs/diagnostics-overhead.json
```

The driver installs both tarballs offline into separate consumers with isolated
npm caches and configs. It runs the Node workspace, Vitest React/Fastify TSX and
Jest/Expo fixtures at Seshat workers 1 and 2, with progress enabled and disabled.
Each condition has one warmup and three paired measured samples. Binary order
alternates between pairs and progress order alternates within each pair; all
processes run sequentially. The wall boundary includes child exit and stdout /
stderr report serialization. Each run checks complete `check --json` output,
source and config hashes, expected CRAP values, mutant definitions and verdicts,
job counts and semantic parity before retaining its timing. Fresh captured copies
isolate each invocation, while host filesystem, npm, runner and OS caches remain
warm.

The refreshed run retained 24 candidate diagnostics snapshots, including runner
versions, declared and lockfile comparisons, concurrency states, mutation
throughput, worker time and unresolved breakdowns, under `runs[].diagnostics`.
Jest reported actual `29.7.0` and `jest-expo` `57.0.5`, with matching declared
and locked versions. Vitest reported actual `5.0.0`, but its fixture did not
provide declared or lockfile versions. Node reported `24.20.0`; engine
declarations were unavailable in all three fixtures. Node test concurrency was
known from `--test-concurrency`, while its coverage collector remained
explicitly `unavailable`. Vitest test and coverage both reported the resolved
worker limit from project configuration, and Jest/Expo test and coverage both
reported the explicit `--runInBand` limit. The report has no separate
version-acquisition phase, so these values do not support a separate
acquisition-cost claim.

Median candidate-versus-baseline wall-time deltas were:

| Fixture | Workers | Progress on | Progress off |
| --- | ---: | ---: | ---: |
| Node workspace | 1 | +0.12% | −7.51% |
| Node workspace | 2 | +3.41% | −0.67% |
| Vitest | 1 | +4.98% | +10.26% |
| Vitest | 2 | −2.25% | +2.39% |
| Jest/Expo | 1 | +4.85% | +1.84% |
| Jest/Expo | 2 | +8.97% | −0.44% |

Progress-on versus progress-off medians ranged from −3.09% to +7.01% for the
candidate and from −3.95% to +5.68% for the baseline. Raw samples, ranges,
fixture/config hashes, artifact hashes and full retained semantic snapshots are
in [`outputs/diagnostics-overhead.json`](../../outputs/diagnostics-overhead.json).
These small fixed-fixture samples are noisy and fixture-specific; they do not
establish a production overhead bound or a general claim about diagnostics cost.

The matched Stryker Node workspace comparison is recorded in the [measured
report](../../outputs/stryker-node-comparison.md), with its [protocol](stryker-node-comparison.md)
and [JSON evidence](../../outputs/stryker-node-comparison.json).

### Installed Linux x64 release benchmark

The candidate-only [release benchmark protocol](release-benchmark.md) ran the
installed `seshat check --json` command 24 times across the same three fixtures
at workers 1 and 2, with replacement, normal progress and serial runner
commands. On the two-logical-CPU host, median harness wall time was 1,874.602
ms / 1,960.178 ms for Node, 9,215.511 ms / 9,646.675 ms for Vitest, and
19,426.972 ms / 25,464.283 ms for Jest/Expo at workers 1 / 2. The result is
fixture-specific evidence, not a production overhead bound. Raw runs, phase
timings, semantic hashes, artifact sizes and provenance are in the
[release benchmark report](../../outputs/release-benchmark.md) and
[JSON evidence](../../outputs/release-benchmark.json).

The separate [installed switching comparison protocol](installed-switching-comparison.md)
now records the matched candidate-only Node workspace matrix for replacement
and `--experimental-switching`, with its [measured report](../../outputs/installed-switching-comparison.md)
and [JSON evidence](../../outputs/installed-switching-comparison.json). The
measured switching median was 6.42% higher at workers 1 and 8.07% higher at
workers 2 on this fixed host and fixture; these results remain descriptive and
do not establish a production performance bound. The release report above
predates this separate comparison, so its earlier pending wording is historical.

The separate [installed Vitest switching comparison protocol](installed-vitest-switching-comparison.md)
records the same installed candidate through the existing Vitest React/Fastify
TSX fixture. Its [measured report](../../outputs/installed-vitest-switching-comparison.md)
and [JSON evidence](../../outputs/installed-vitest-switching-comparison.json)
retain the 24-run replacement/switching matrix. Switching medians were 10.17%
higher at workers 1 and 24.75% higher at workers 2 on this fixed fixture and
host. The build timing is reused from an earlier candidate measurement, and
phase timings overlap or nest under worker parallelism, so they are not additive.
These results are descriptive and do not establish a production performance
bound or a general claim about Vitest projects.

The separate [installed Jest/Expo switching comparison protocol](installed-jest-expo-switching-comparison.md)
records the same installed candidate through the existing Jest/Expo React TSX
fixture. Its [measured report](../../outputs/installed-jest-expo-switching-comparison.md)
and [JSON evidence](../../outputs/installed-jest-expo-switching-comparison.json)
retain the 24-run replacement/switching matrix with three killed mutants, one
survived mutant and a 75% mutation score. Switching’s worker-1 median was 5.56%
lower, while its worker-2 median was 2.33% higher; wall ranges were
20,221.173–36,334.171 ms for switching at worker 1 and
30,117.430–39,700.116 ms at worker 2, with replacement ranges of
20,302.937–26,634.058 ms and 27,246.927–49,863.655 ms. The build timing is
reused from an earlier candidate measurement, and phase timings overlap or nest
under worker parallelism, so they are not additive. The direction change and
broad ranges provide no dependable speedup claim.

Exit 0 means complete execution with no failed applicable threshold. Without
configured thresholds, surviving mutants and high CRAP do not fail the command.
Exit 1 means a complete run failed a configured quality threshold; equality
passes and valid scores remain available. Type-safety limits apply in all three
commands. The CLI proof covers independent inferred-any totals for multiple
compiler programs, syntax-only limits with unavailable compiler findings,
unknown or unmeasured source, JSON states and readable setup names.
Thresholds never change which tests or sources are assessed.
Exit 2 means invalid input, execution failure, incomplete assurance or output
write failure. Handled cancellation exits 130 for SIGINT, 143 for SIGTERM or 129 for SIGHUP,
retains available evidence and withholds the mutation score. Zero planned mutants
means a complete run with a null, not-applicable score, not 100%. That threshold
is not evaluated and does not fail CI. `crap` and `mutate` do not evaluate limits
for the other assessment. See the configuration guide for [threshold configuration and
JSON states](../../docs/configuration.md#quality-thresholds) and
[score interpretation](../../README.md#understand-the-results).

The existing trusted-input, Linux and verified-runner restrictions still apply.
This is not a security sandbox. No cross-platform packaging, baseline reuse, cross-run caching,
automatic tuning or new runner compatibility claims are implied. The legacy
`seshat-proofs` commands still report measurements without enforcing thresholds.

## Local npm packaging proof

From the repository root, with the local Rust environment configured, build one
native payload and stage the entry package plus that payload as described in the
[package build instructions](../../packaging/README.md#build-a-native-payload)
and [release staging instructions](../../packaging/README.md#stage-the-package-set).
Then run the real installed proof with the two resulting archives:

```sh
node benchmarks/proofs/npm-package.mjs \
  /absolute/path/to/binary-balance-seshat-0.2.0.tgz \
  /absolute/path/to/binary-balance-seshat-linux-x64-0.2.0.tgz
```

The entry archive owns npm's `seshat` bin and pins all five native payloads as
optional dependencies. The native archive has no npm `bin` field, but retains
`bin/seshat` for direct standalone execution. Neither package adds runtime
dependencies, install hooks or downloads. Cargo applies the
`crates/seshat/Cargo.toml` `[profile.release]` with `lto = "off"` and
`strip = "symbols"`; Linux also uses `-Wl,--build-id=none`. The resulting
native binary is copied without post-build rewriting, and the installed hash
must match its recorded build hash. Cargo dependencies remain compiled into
the native executable; see `BUILD.json` and the bundled notices.

The regression installs the entry and matching native archives into a disposable
consumer with a fresh npm cache. Its PATH contains only Node, npm and a shell,
and it checks that `cargo` and `rustc` cannot be found. It checks the entry bin
link, archive contents, binary hash, launcher package-script/`npm exec`
invocation, JSON bootstrap/spawn failures, signal forwarding, exit status and
offline `npm ci`. Unix cancellation covers SIGINT/SIGTERM sent to the launcher
and its process group. Forwarding guards cover repeated signals and signals
after child exit. Windows covers real Ctrl+C
through the installed Node launcher in an isolated console and Ctrl+Break
through the npm command shim. Both require a cancellation report, stopped owned
descendants, removed scratch files and an unrelated process that survives.
Fatal Unix signals retain their platform exit codes. The loopback registry supplies metadata for the four omitted optional
payloads so npm's normal platform selection can be observed without publishing.

The standalone proof consumes the same npm `.tgz` bytes. It requires npm's
`package/` archive prefix, strips that prefix into a disposable consumer and
runs the binary without npm, preserving the same archive and `BUILD.json`
checks.

The selected native CLI and runner proofs separately rerun the broad 64-scenario
CLI fixture, parallel controls, lifecycle checks and Jest/Expo/Vitest cases
through the installed native executable. They reuse fixture compilers and
coverage collectors from the source checkout; the package does not install or
configure those consuming-project tools.

See [packaging instructions and remaining limits](../../packaging/README.md).

The Windows x64 package slice uses the native `windows-2022` workflow and is
documented in the [Windows package protocol](../../docs/windows-package.md).
Its current native install proof covers the packaged executable and the same
archive extracted with `tar.exe`; the entry launcher and Windows npm ownership
proof are staged separately for the release package set. The workflow also runs the
shared 64 CLI scenarios, 11 parallel controls and four installed Jest/Expo and
Vitest cases against that executable. The summary records missing or partial
integration evidence as a gap.

The initial host-linked verification passed 16 packaging checks, including all 42 installed CLI
scenarios, on Node 24.20.0/npm 11.19.0/Linux x64/glibc 2.41. Two packs from the
same checkout and toolchain produced identical tarball bytes. The archive is
919,369 bytes; installed payload is 2,817,788 bytes, including a 2,319,936-byte
native executable and notices for 65 locked Cargo dependencies. That historical
candidate predates the current link-time stripping settings; the packer copied
its executable without post-build rewriting.
There are zero npm runtime dependencies. This does not establish reproducible
builds across hosts or compatible execution on older glibc.

Evidence: `work/npm-pack-gU8xqX/result.json`, `work/npm-pack-lQj27K/result.json`
and `work/assurance-proofs/npm-package-1K0W7M/result.json`. The installed CLI proof
retains its assessment reports under `work/assurance-proofs/cli-MB7XhE`.

## Linux library compatibility experiment

The host-linked candidate cannot start with Debian's glibc 2.31: the loader
rejects its newer version requirements, including 2.39. Weak references to
optional newer functions do not remove that loader requirement.

`linux-glibc.mjs` checks whether linking against older libraries is sufficient,
without changing Seshat's Rust code, adding Rust/npm dependencies or bundling libc.
It uses three fixed Debian archives, verifies their SHA-256 hashes, and extracts
them into a fresh ignored directory. Nothing is installed on the host.

With the existing local Rust environment and proof dependencies ready, obtain
the archives once, then run the offline experiment from the repository root:

```sh
SESHAT_GLIBC_ARCHIVES=$(mktemp -d "$PWD/work/glibc-archives-XXXXXX")
curl --max-time 60 -fSL https://deb.debian.org/debian/pool/main/g/glibc/libc6_2.31-13+deb11u11_amd64.deb -o "$SESHAT_GLIBC_ARCHIVES/libc6.deb"
curl --max-time 60 -fSL https://deb.debian.org/debian/pool/main/g/glibc/libc6-dev_2.31-13+deb11u11_amd64.deb -o "$SESHAT_GLIBC_ARCHIVES/libc6-dev.deb"
curl --max-time 60 -fSL https://deb.debian.org/debian/pool/main/g/gcc-10/libgcc-s1_10.2.1-6_amd64.deb -o "$SESHAT_GLIBC_ARCHIVES/libgcc-s1.deb"
node benchmarks/proofs/linux-glibc.mjs "$SESHAT_GLIBC_ARCHIVES"
```

Requires Linux x64, GCC, `dpkg-deb`, `readelf`, the locked Rust dependencies and
the original host-linked candidate as a negative control. The explicit Cargo
target confines the old-library link arguments to target code. Absolute links
inside the extracted development package are rewritten to stay inside it;
otherwise they can silently select host libraries. Build products use a separate
target directory, leaving the normal candidate and npm packaging unchanged.

The checks reject any GLIBC requirement newer than 2.31 and verify that the
older loader resolves every linked library inside the extracted directory.
They run all 42 CLI scenarios with the rebuilt binary on both old and host
libraries, plus the eleven parallel-worker scenarios on old libraries. A
proof-only `exec` wrapper selects the old loader while preserving the process
ID and signals; it is not an npm launcher or part of Seshat. The parallel proof
accepts `SESHAT_CLI_BINARY` when `SESHAT_PARALLEL_CLI=1`, just like the CLI proof.

This tests Seshat against older libraries on the **current host kernel**. Node,
the typechecker and test runners still use host libraries. It does not establish
an older-distribution/kernel support floor, glibc 2.30 execution, other CPU/OS
support or a performance improvement. A complete older Linux environment and
installed-package regression remain necessary before claiming release support.
The downloaded libraries are test inputs, not redistributable package contents.

Recorded verification: all 42 CLI scenarios passed with extracted glibc 2.31
and again with host glibc 2.41; all eleven older-library parallel scenarios
passed, including cancellation, deadlines and source-integrity failures. The
rebuilt executable's highest GLIBC requirement is 2.30, but execution on 2.30
has not been tested. Its size is 2,321,040 bytes, 1,104 bytes larger than the
host-linked candidate. Two fresh builds produced identical bytes on this host:
SHA-256 `92e5173443e787726b6843c729754bc1e95f499ae736bb2e894e251b87dea6c0`.
No Rust implementation or Cargo dependency change was needed. This experiment
left the default package build unchanged; the complete userspace verification
below subsequently established the package baseline. These are compatibility
results, not performance measurements.

Final evidence: `work/glibc-proof-7xQqmK/result.json`; the CLI reports are in
`work/assurance-proofs/cli-qK7Ukt` and `work/assurance-proofs/cli-AWzrWD`.
An earlier run under `work/glibc-proof-VFrJJZ/checks.json` passed the assessments
but failed the wrapper's final assertion because it expected the wrong parallel
completion message. That harness check was corrected before the final full run.

## Debian 11 installed-package verification

`linux-debian.mjs` verifies the npm package in a complete Debian 11 userspace.
Unlike the extracted-library experiment, Node, npm, TypeScript, the coverage
collector, test processes and Seshat all run with Debian's libraries. The
consumer has no Rust toolchain and no network access.

Prepare the three build archives and locked dependencies using the
[package build instructions](../../packaging/README.md#build-a-native-payload).
Also install Bubblewrap on the Linux x64 test host. Obtain these two runtime
archives once; the proof verifies their pinned SHA-256 hashes before extraction:

```sh
curl --max-time 120 -fSL https://raw.githubusercontent.com/debuerreotype/docker-debian-artifacts/bae6d64d90b4068b09ff9d8b564c2773ef5d8d83/bullseye/oci/blobs/rootfs.tar.gz -o work/debian11-inputs/rootfs.tar.gz
node_version="$(cat .node-version)"
curl --max-time 120 -fSL "https://nodejs.org/dist/v$node_version/node-v$node_version-linux-x64.tar.xz" -o work/debian11-inputs/node.tar.xz
SESHAT_PACK_RESULT=work/debian11-inputs/package-result.json node packaging/pack.mjs work/debian11-inputs
cp "$(node --input-type=module -e 'import {readFileSync} from "node:fs"; console.log(JSON.parse(readFileSync("work/debian11-inputs/package-result.json")).standalone.path);')" \
  work/debian11-standalone.tar.gz
native_binary="$(node --input-type=module -e 'import {readFileSync} from "node:fs"; console.log(JSON.parse(readFileSync("work/debian11-inputs/package-result.json")).binaryPath);')"
native_stage="$(node --input-type=module -e 'import {readFileSync} from "node:fs"; console.log(JSON.parse(readFileSync("work/debian11-inputs/package-result.json")).packageStage);')"
node packaging/release.mjs \
  --output work/debian11-release \
  --binary "linux-x64=$native_binary" \
  --build-info "linux-x64=$native_stage/BUILD.json" \
  --notices "linux-x64=$native_stage/THIRD_PARTY_NOTICES.txt" \
  --manifest work/debian11-release.json
entry_archive="$(node --input-type=module -e 'import {readFileSync} from "node:fs"; console.log(JSON.parse(readFileSync("work/debian11-release.json")).entry.archive.file);')"
native_archive="$(node --input-type=module -e 'import {readFileSync} from "node:fs"; console.log(JSON.parse(readFileSync("work/debian11-release.json")).native.find(target => target.key === "linux-x64").archive.file);')"
cp "work/debian11-release/$entry_archive" work/seshat-entry.tgz
cp "work/debian11-release/$native_archive" work/seshat-linux-x64-release.tgz
node benchmarks/proofs/linux-debian.mjs \
  work/debian11-inputs work/debian11-inputs/package-result.json \
  work/debian11-standalone.tar.gz work/seshat-entry.tgz \
  work/seshat-linux-x64-release.tgz examples work/debian11-examples-npm-cache
```

The standalone input is the same deterministic npm `.tgz` under a distinct
filename. The proof strips its `package/` prefix during extraction and checks
that its bytes and hash equal the npm payload.

The filesystem is the pinned [official Debian image artifact](https://github.com/debuerreotype/docker-debian-artifacts/tree/bae6d64d90b4068b09ff9d8b564c2773ef5d8d83/bullseye).
Node's archive hash comes from its [release checksums](https://nodejs.org/dist/v24.20.0/SHASUMS256.txt).
Downloads are separate from the offline build and verification commands.

The proof creates a fresh ignored directory, extracts Debian and Node, then
starts Bubblewrap with separate user, process and network namespaces. Its root
filesystem is Debian's, with read-only mounts for Node, the package and fixture
tools. Writable mounts contain only disposable home, temporary and proof files.
No host `/usr`, `/lib`, Node executable or Rust toolchain is mounted. The
separate legacy proof executable is built against the same Debian libraries
and mounted only for the existing CLI parity comparison.

Before the proof, run locked `npm ci --ignore-scripts --no-audit --no-fund` for
each of `node`, `jest-expo`, `vitest` and `workspaces` with
`--cache work/debian11-examples-npm-cache`. The proof mounts the
checked-in `examples` and this cache read-only, then sets npm offline inside the
isolated namespace. The checks verify Debian 11, glibc 2.31, Node 24.20.0, npm,
linked libraries and the absence of `cargo` and `rustc`, then run:

- All 14 npm package controls, including offline install and `npm ci`, package
  metadata, launcher paths, failure handling, cancellation, versioning and the
  four public consumer examples.
- All 49 installed CLI scenarios plus legacy parity, including real typechecks,
  fresh coverage, mutation outcomes, thresholds, incomplete results, timeouts,
  SIGINT/SIGTERM, source preservation and cleanup.
- All 11 parallel-worker scenarios through that same installed executable,
  including one, two and four workers, worker capping, repeated outcomes,
  baseline/receipt/source failures, deadlines and cancellation. The controls
  check worker isolation, score withholding and termination of descendants.
- The generated standalone archive repeats the 49 CLI scenarios and all 11
  parallel-worker controls inside the same Debian 11 userspace.

The verified userspace baseline is **Linux x64 with glibc 2.31**, tested with
Debian's `libc6 2.31-13+deb11u14`, `libgcc-s1 10.2.1-6` and
`libstdc++6 10.2.1-6`. Build inputs use glibc `2.31-13+deb11u11` and GCC runtime
`10.2.1-6`. Both the compiler and coverage collector use TypeScript 6.0.3; the
test runner is Node 24.20.0's built-in runner. The proof records all these
versions, artifact hashes, raw CLI reports and parallel-worker evidence.

Only after this complete proof passed did the default packer adopt the pinned
older-library build. It rejects GLIBC symbol requirements above 2.31. The
executable's highest requirement is 2.30; that does not establish support for
glibc 2.30. There are no new Rust or npm runtime dependencies.

This is a userspace compatibility result on kernel
`6.12.107+deb13-cloud-amd64`. It does not verify Debian 11's original kernel or
establish a minimum kernel version. Other architectures and musl remain separate
release work. The bounded Jest/Expo and Vitest integrations are verified only
through the version-pinned fixtures described below. Timings are diagnostic
evidence, not performance claims.

Portable recorded evidence: [`outputs/linux-debian11.json`](../../outputs/linux-debian11.json).
Each run also retains its raw reports under the printed `work/debian11-*`
directory. Paths beginning `/seshat` belong to the isolated fixture environment.

The recorded archive is 920,507 bytes; its installed payload is 2,820,795 bytes,
including the 2,321,040-byte executable. Two packs of the same staged binary and
documentation produced identical tarballs. Two fresh native builds during this
historical work produced different executable hashes, although both passed the
Debian controls. That observation prompted the current link-time controls and
the bounded x64 reproducibility evidence in [the Linux x64 package protocol](../../docs/linux-x64-package.md).

## Coverage experiment

`coverage-subject.tsx` has hand-checked complexity and statement counts, including
nested functions, same-line arrows, default parameters, optional chaining, class
initialisers, an uncalled function and an empty function. TSX uses a local JSX
function, not React. Rust unit tests check UTF-16 columns against UTF-8 offsets.

Node/c8 and Jest execute TypeScript-transpiled CommonJS with inline source maps.
Jest uses Babel coverage instrumentation. Vitest loads the TSX source through its
normal loader and uses its V8 coverage provider. Each produces full Istanbul JSON
mapped to the original source. Collection includes a real passing test run.

Rust validates locations and statement ownership before computing the
statement-based CRAP variant. The script checks the expected Jest counts and
scores, compatible-report merging without double counting, and rejection of
missing, invalid or conflicting coverage. It deliberately records c8 and Vitest
as unsupported by this proof's attribution rules. These negative expectations
are assertions, so a changed provider needs review rather than silent acceptance.

## Mutation experiment

### Logical, arithmetic, boolean, statement and optional mutations

After building the release binaries, run:

```sh
node benchmarks/proofs/operators.mjs
```

This checks AST-generated logical, arithmetic, boolean, statement and optional mutants, inactive and
active switching, operand values and side effects, logical-chain grouping,
BigInt, coercion, `await`, `yield` and direct `eval`. Node, Jest and Vitest also
execute active switching mutations from these families in `switching-syntax.mjs`,
including nullish defaults, optional member/call segments and receiver binding.

Real CLI assessments check the default families, individual families, parallel
replacement and switching, a comparison-only scope and no operator mutants.
Nine covered functions still receive extreme mutations when operator selection
is empty. Source bytes and scratch cleanup are checked after every assessment.


The script also runs `optional-operators.mjs`, which can run independently. It checks static/computed
members, optional calls, continuous and nested chains, receiver binding,
short-circuit effects, evaluation order, generic calls, TypeScript wrappers,
TSX, async/generator expressions and nullish values against hand-written
expected results. Reference-sensitive call/tag/delete chains explicitly reject
switching. Its CLI fixture compares replacement and switching, family selection,
parallel workers, identities, source restoration, cleanup, unresolved outcomes
and matched on/off test-job cost through the native binary and an installed npm
launcher layout. Run with the release binaries:

```sh
SESHAT_OPERATOR_SAMPLES=3 node benchmarks/proofs/optional-operators.mjs
```

It accepts `SESHAT_CLI_BINARY`, `SESHAT_PROOF_BINARY` and `SESHAT_PROOF_OUTPUT`.
The [contract and retained measurements](../../docs/research/optional-mutations.md)
state fixture limits. This proof uses a fixed Node fixture and does not claim
runner-wide performance or population-wide equivalence rates.

The script also runs `boolean-operators.mjs`, which can run independently. Its
33 fixed semantic cases check 38 boolean replacement/switching pairs, and six
reference-sensitive contexts explicitly reject switching. Its separate CLI
fixture checks four boolean mutants alongside two comparisons, parallel workers,
stable IDs, source restoration, cleanup, job timeout and withheld scores.
Semicolon-free statements, nested inline arms, directives and single-statement
control-flow bodies check that generated parentheses retain statement boundaries.
Disabling operator families leaves its five extreme candidates intact.

The script also runs `statement-operators.mjs`, which can run independently.
Its fixed semantic cases compare replacement, inactive switching and active
switching for expression statements and bare returns. They cover loops,
unbraced bodies, labels, switch fall-through, `finally`, automatic semicolon
insertion, directives, direct `eval`, nested functions and operators, TSX,
async scheduling and rejection, `yield`, `yield*`, generator resumption and
cleanup. Constructor and `super()` exclusions remain covered.
Its CLI fixture checks eleven statement mutants alongside two comparisons,
including async functions, generators, async generators and eligible/excluded
site counts. It also checks family selection, parallel workers, stable IDs,
source preservation, scratch cleanup, timeouts and score withholding.
The statement proof warms both
strategies before alternating matched cost samples.

Set `SESHAT_OPERATOR_SAMPLES=3` for repeated cost measurements. Samples alternate
replacement and switching order within each family. The default is one sample;
`SESHAT_PROOF_OUTPUT` chooses the retained JSON path. The report normalises local
paths and retains fixture/binary hashes, outcomes, per-operator counts and times.
The [historical logical/arithmetic measurements](../../docs/research/mutation-operators.md)
and [boolean measurements](../../docs/research/boolean-mutations.md) describe
the fixtures and hand-checked equivalent mutants. Boolean cost samples compare
the original three families with an explicit four-family selection on the same
source. The [statement measurements](../../docs/research/statement-mutations.md)
compare that selection with the five-family default from 0.8.0.
These rates and timings do not estimate performance or equivalence on other projects.

Unix standalone package proofs run this script against the installed binary;
the Windows package workflow runs it after the shared CLI proof.

### Original comparison experiment

Rust generates 20 comparison mutants from `mutation-subject.tsx`. For each of
Node, Jest and Vitest, it compares isolated operator replacement with one prepared
switching build. Every mutant gets a fresh test process with its ID set before
imports. Both strategies first build and test the original source. Switching
also builds and tests its prepared source with no active mutant.

Replacement builds 21 times per sample; switching builds twice. Both use the
same TypeScript `transpileModule` command and test inputs. This build command
does not type-check. A separate strict check records that the original passes
and switched code fails because wrapping a comparison in a helper loses
TypeScript narrowing. The experiment does not work around that incompatibility.

Expected outcomes are fixed, not learned from whichever strategy runs first.
Mutants 12 and 17 survive. The other 18 are killed. Checks exercise all eight
comparison operators, equality boundaries, nested comparisons, import-time
initialisation, operand evaluation count and NaN. Controlled Node setup failures
and timeouts must return incomplete results without a final mutation percentage.

Timings include native process startup, preparation, all builds, baselines and
fresh runner processes. Strategies alternate order between samples; runners run
sequentially with one worker. Dependencies and the Rust release binary are built
before sampling. OS caches are not flushed. This measures one tiny fixture, not
language performance in isolation or a real application's speedup. Direct
TypeScript-loading replacement is measured separately in the follow-up below.

## Direct TypeScript-loading follow-up

After building the same Rust proof binary, run:

```sh
node benchmarks/proofs/direct-load.mjs
```

Use `SESHAT_PROOF_SAMPLES=1` for a short check. The default is three sequential
samples per runner and strategy. Results go to `outputs/direct-load-proofs.json`,
leaving the earlier explicit-build measurements intact. The script rotates runner
order and alternates strategy order. It uses the same 20 mutants and assertions.

For regression checks, set `SESHAT_PROOF_OUTPUT` to a new JSON path in an existing
scratch directory. This redirects the final report without overwriting the
recorded benchmark. The coverage-route follow-up accepts the same variable.

Each execution strictly type-checks its original source before either strategy
starts. Invalid original types stop execution. Mutants are then executed through
the runner's loader without a separate build or a mutant type-check. Switching
still has both original and prepared-code baselines. This does not repair its
TypeScript narrowing problem; it verifies separating original-source checking
from mutation execution on this fixture.

Node imports a `.ts` ESM copy using its built-in loader. Vitest imports the
`.tsx` source through its normal loader. Jest uses a small transformer calling
the already-installed TypeScript compiler on cache misses, with its transform
cache inside the disposable session. The compiler is imported only when that
callback runs. There are no additional dependencies or fake no-op build commands.
Zero builds means zero separate build processes, not zero loader transformations.

The mutation fixture contains no JSX or non-erasable TypeScript syntax. Node's
route therefore does not establish TSX or tsconfig-path support, and the Jest
transformer is not an Expo/Babel integration proof.
Every process still gets a fresh test runtime. Jest may reuse transformed code
within a session; no session cache is seeded from an earlier sample, and no test
results are reused.

The script checks identical outcomes, passing baselines, zero separate builds,
type-check rejection, controlled Node setup failures and timeouts for both
strategies, source hashes and session cleanup. Timings include the strict check;
the earlier explicit-build timings did not include that check. Neither experiment
includes coverage collection in its mutation timings.

See [the direct-loading findings](../../outputs/direct-load-proofs.md).

## Coverage-route follow-up

After the dependency installation and Rust build above, run:

```sh
node benchmarks/proofs/coverage-routes.mjs
node benchmarks/proofs/coverage-line-separators.mjs
node benchmarks/proofs/coverage-statement-starts.mjs
node benchmarks/proofs/coverage-compatibility.mjs
```

The line-separator regression uses real Istanbul instrumentation and runtime
counters. It checks LF/CRLF and UTF-16 columns, and requires incomplete results
for lone CR, U+2028 and U+2029. Set `SESHAT_PROOF_BINARY` to use another freshly
built proof binary. Temporary files are removed after the check.

The statement-start regression regenerates Istanbul mappings for labelled loops
and debugger statements, with blocks, classes and export-default expressions as
controls. It checks the provider's initial zero counters and rejects coordinates
inside statement tokens. It also accepts `SESHAT_PROOF_BINARY` and removes its
temporary files.

The compatibility regression checks real trailing-comment mappings and retains
an example of distinct generated statements mapping to the same source span.
It preserves duplicate rejection and uncalled-arrow zero counters. See the
[findings](../../docs/research/coverage-compatibility.md). It accepts
`SESHAT_PROOF_BINARY` and removes its temporary files.

This checks Node statement instrumentation, Jest/Babel and both Vitest providers.
Node, Jest and Vitest/Istanbul must match the hand-checked counts. Vitest/V8 must
remain incomplete because one mapped same-line arrow extends into the next
`export` declaration. The importer accepts explicit null end columns as line-end
bounds, not missing start coordinates, and permits same-line trailing semicolons,
spaces, tabs and comments outside a function's range. It never trims over other
code or a line break.

The script reuses the coverage fixture and adds a same-line Unicode statement
and a completely unloaded file inside its disposable project. The Node route
uses TypeScript source maps with existing Istanbul instrumentation and remapping
libraries. Its initial zero records come from actually instrumented files, not
assumed coverage for absent reports. Test completion is checked before consuming
runtime counters. The Node collector is limited to this one test file/process.

Checks cover expected complexity, statements, CRAP, empty and implicit scopes,
unloaded code, invalid locations/counters, ambiguous ends and report merging.
Results are written to `outputs/coverage-routes.json`; earlier benchmark results
are untouched. Generated sources and reports remain under ignored
`work/assurance-proofs/coverage-*` directories for inspection.

See the [coverage findings](../../outputs/coverage-routes.md) and the root
[coverage setup guidance](../../docs/configuration.md#coverage).

### Branch coverage for CRAP

After the same build and dependencies, install the pinned Jest/Expo and plain
Jest fixture dependencies and run:

```sh
npm ci --prefix benchmarks/proofs/fixtures/jest-expo --ignore-scripts --no-audit --no-fund
npm ci --prefix examples/jest --ignore-scripts --no-audit --no-fund
node benchmarks/proofs/coverage-branches.mjs
```

This checks Node/Istanbul, Vitest/Istanbul and Jest/Expo against hand-counted
branch outcomes, including an `if` without an `else`, ternaries, logical and
nullish expressions, logical conditions inside an `if`, ternaries in object
properties, parameter defaults, nested arrows and a switch. It verifies
that fully executed statements can still produce a higher CRAP score when
branch outcomes are untested. Functions with no recorded branches retain
statement-based scoring. See the [measurements](../../docs/research/coverage-branches.md).

The same routes verify whole-function and whole-file Istanbul suppression
hints, including nested functions, arrows and methods. Suppressed functions
retain hint counts and null scores; `c8` and `v8` hints are counted without
changing Istanbul measurements.
Ignored declarations with nested functions report their enclosing function as
partially suppressed when its retained coverage is valid; its CRAP remains null.
Parenthesized arrows are suppressed on Node and Jest/Expo; the verified Vitest
transform still instruments that placement and the proof requires an incomplete result.
Getter/setter hints are verified on all three routes. Function-counter-only
fixtures include executable parameters, empty arrows and nested declarations;
retained invocation records must keep suppression incomplete without becoming
statement coverage.

### Partial coverage suppression

`coverage-branches.mjs` also checks partial Istanbul statement and expression
hints, ignored if/else arms, nested functions, and a function whose statements
are all ignored. Actual Node/Istanbul, Vitest/Istanbul, Jest/Expo and plain Jest
TypeScript coverage must produce `partially-suppressed` containing functions,
retained-code fractions and null CRAP. Deleted retained statement or branch
records and truncated or unrelated statement ends must fail. Exact and
adjusted-end duplicates of one retained statement also fail alone and in both
merge orders, without changing the valid uncovered-statement fraction. Concise conditional
and logical arrow hints retain their return counters on Node and Jest; Vitest
retains the hinted branches too and must remain incomplete for that placement.
Parenthesized retained initializers verify source-map extent normalization.
Function-valued conditional/logical outcomes and ignored logical groups mark
the containing function partial on Node and Jest; their before-parentheses
placement remains incomplete on Vitest. Separate unsupported call/array/unary
hint fixtures stay incomplete even when their branch records are deleted,
including both merge orders. Direct call outcomes keep their nested branch
records, and deleting those records must fail. Ignored expression statements
containing a function also leave their parent visibly partial.
Class expressions used as direct outcomes retain their measured methods.
Separate class-expression and private-method hints remain incomplete after
the target's descendant counters are deleted, alone and in both merge orders.
Initializer/default-value counter rewrites remain unsupported, while logical
tests and enclosing ternaries sharing a start offset keep distinct outcomes.
Adjacent hints verify last-directive precedence while retaining every syntax
count. Both directive orders across parentheses and erased type wrappers
verify runtime-node precedence; inactive hints cannot excuse deleted counters.
Vitest retains conditional/logical branch counters or incompatible typed
locations in these placements, which remain incomplete.
Direct JavaScript instrumentation verifies trailing block, line and mixed
comment groups, including retained-counter deletion in both merge orders.
Whole expression statements with nested child hints retain their own exclusion,
including duplicate `next`, invalid child `else`, logical and nested-function
cases, with and without semicolons. Direct JavaScript and all four TypeScript
routes verify their retained counters, including deletion in both merge orders.
A late file-level hint overrides invalid local hints. Function-valued
calls, member access and binary expressions cannot borrow the nested function's
visitor, even after its counters are deleted in either merge order. Erased
postfix TypeScript wrappers preserve valid targets on Node; Vitest and both
Jest transforms retain an ignored statement and remain incomplete there.
Consequent mappings may include an `else` delimiter without accepting executable alternate-arm code.
Existing whole-suppression and transform-conflict controls
remain in the same proof. A real Node check also verifies extreme and operator
mutation jobs, source preservation and scratch cleanup under partial suppression.

Install the plain Jest fixture dependencies before this proof:

```sh
npm ci --prefix examples/jest --ignore-scripts --no-audit --no-fund
SESHAT_PROOF_BINARY=crates/seshat/target/debug/seshat-proofs node benchmarks/proofs/coverage-branches.mjs
```

The existing proof prerequisites still apply. `SESHAT_JEST_DEPS` can name another
copy of `examples/jest` containing its pinned `node_modules`. Reports stay under
ignored `work/assurance-proofs/coverage-branches-*` unless `SESHAT_PROOF_OUTPUT`
is supplied.

Set `SESHAT_PROOF_BINARY` for an alternate fresh proof executable and
`SESHAT_JEST_EXPO_DEPS` for an existing copy of the pinned fixture dependencies.
`SESHAT_VITEST_DEPS` selects an alternate Vitest `node_modules` directory without
changing the pinned default. This also permits checking a provider patch version
against the same Node and Jest/Expo fixtures.
`SESHAT_PROOF_OUTPUT` selects the JSON evidence path; the default is inside the
proof's unique directory under ignored `work/assurance-proofs/coverage-branches-*`.
The Linux x64 package workflow runs this check and retains its evidence.

## Project capture and configuration

After building the native proof executable, run:

```sh
node benchmarks/proofs/capture.mjs
```

This creates a small workspace fixture, invokes the native `capture` command and
checks source scope, workspace links, unchanged original files, deterministic
analysis output, parse-error reporting and cleanup. It does not run configured
commands. Evidence stays under ignored `work/assurance-proofs/capture-check-*`;
earlier benchmark measurements are not overwritten.

The native command is:

```sh
crates/seshat/target/release/seshat-proofs capture /path/to/project/seshat.json /path/to/existing/scratch
```

The configuration file's directory is the project root. Scratch must exist outside
that project. The command creates its own private subdirectory and removes it
after inspection, including when a source file fails to parse. The JSON output
contains project-relative source paths, analysis facts, setup identities and
capture counts. `complete` here means capture/inspection completed, not that tests
passed or that assurance was established. Failed inspection exits with status 2.

This is the experimental capture/collection configuration for the installed CLI.
A single-package fixture uses:

```json
{
  "source": {
    "include": ["src/**/*.ts", "src/**/*.tsx"],
    "exclude": ["**/*.test.ts"]
  },
  "capture": ["package.json", "src", "tests"],
  "setups": [
    {
      "name": "unit",
      "runner": "node",
      "cwd": ".",
      "timeoutMs": 30000,
      "test": ["node", "--test", "--test-reporter={seshatReporter}", "tests/check.mjs"],
      "coverage": {
        "command": ["node", "coverage.mjs"],
        "report": "coverage/coverage-final.json"
      }
    }
  ]
}
```

The commands above illustrate argument arrays. Capture checks their shape but
does not check whether the executable, script or coverage provider is installed.
It neither runs them nor synthesizes a coverage collector. The existing coverage
proofs document the verified collection routes. The `collect` command
below runs these settings. `check` adds original type-checking and replacement
mutation testing by default. Pass `--experimental-switching` to `check` or
`mutate` for the helper-based experiment; original checks still run first.
Parallel mutation workers are opt-in below.

- `source.include` and `source.exclude` choose assessment source, not the files
  needed by tests. Patterns are case-sensitive and relative to the project root.
  `*` stays within a path component; `**` spans directories. `?` and character
  classes are also supported. Use separate entries instead of brace expansion or
  leading `!`. See the [glob pattern syntax](https://docs.rs/glob/0.3.3/glob/struct.Pattern.html).
  Hidden source files can match. `.git` and `node_modules` are never traversed for
  assessment source, and directory symlinks are not followed.
- Every include must match a file, and exclusions must leave at least one source.
  Selected files must be regular UTF-8 `.ts`, `.tsx`, `.mts` or `.cts` files. Exclude
  declaration files and tests explicitly. Selected file symlinks are rejected.
- `capture` contains literal files/directories, not glob patterns. Directories
  include all descendants except `.git`. List everything the configured tests
  need: source, tests, package/configuration files, generated data and installed
  dependencies. Tests excluded from assessment still belong in capture. Missing,
  duplicate and overlapping capture entries are errors. Selected source omitted
  from capture is an error rather than a smaller successful assessment.
- For a workspace, add its package directories to capture, add the relevant
  package source patterns, and capture both root and workspace-local dependencies
  where needed. The runnable fixture uses `packages` and `node_modules`, with an
  installed workspace link targeting `packages/rules`. Targets must also be
  captured. Internal links are rewritten into the copy; external, dangling or
  cyclic links are rejected. Hard-linked inputs become independent copied files.
- Setups have unique names and identify `node`, `jest` or `vitest`. `cwd` is
  project-relative and must exist as a directory in the copy. Coverage report
  paths are relative to that directory and must differ between setups. Commands
  are arrays, not shell strings; no shell interpolation is supplied.
- `timeoutMs` is a positive integer, default 30,000, that caps each typecheck,
  baseline, coverage and mutant job separately, not the entire assessment.
  Mutant jobs can stop sooner, at a limit set by the optional
  `mutantTimeoutFactor` (positive number, default 5) and `mutantTimeoutMinMs`
  (positive integer, default 30,000). See
  [mutant time limits](../../docs/configuration.md#mutant-time-limits).
- Top-level `workers` is a positive integer, default `1`. It limits simultaneous
  mutant executions in `check`; it does not parallelise `collect` or the original
  typecheck/coverage jobs. See the parallel-worker instructions below.
- `typecheck` is an optional argument array for `collect`, required in every setup
  for `check`. When present, it runs against original source before that setup's
  baseline and coverage. It is never run against mutants by Seshat.

Unknown fields, duplicate JSON fields, wrong value types, parent traversal and
absolute paths in path settings are rejected. Paths use `/` separators. No
inheritance or executable config is accepted.

This implementation uses trusted, quiescent input files. It is not an atomic
filesystem snapshot or protection against hostile concurrent edits. It does not
sandbox test access to external files, networks or databases. Copies retain
existing reports and caches as ordinary captured files; `collect` removes its
configured coverage output before collection. See the lifecycle proof below for
cancellation support and forced-termination limits. The fixture is self-contained;
other workspace layouts require their own integration checks.

Serde was already in the dependency tree and is now a direct dependency for typed
configuration. `glob` adds one package for pattern matching, without a custom
matcher or another Rust crate in this project.

### Capture and restoration path swaps

The deterministic Rust regressions for [issue #70](https://github.com/Binary-Balance/seshat/issues/70)
swap a regular file or its parent directory for a link to an outside fixture.
Thread-local hooks place the swap immediately before opening the leaf file and
after validating its opened handle. The hooks are compiled only for tests.

```sh
cargo test --locked --manifest-path crates/seshat/Cargo.toml concurrent_path_swaps --lib
cargo test --locked --manifest-path crates/seshat/Cargo.toml restoration_checks_link_count --lib
```

Before the fix, the pre-open controls reproduced all three failures for both
leaf-file and parent-directory swaps:

| Operation | Observed failure |
| --- | --- |
| Capture source | Copied the outside source marker into the execution copy |
| Read configuration | Parsed the outside configuration's `workers: 77` instead of `1` |
| Restore mutation | Replaced the outside sentinel with the original selected source |

The regressions assert those values directly. They also verify cleanup and that
all swap hooks ran. A separate late hard-link replacement must be rejected before
truncation, leaving the outside sentinel unchanged. Existing controls cover
workspace-link rewriting and independent worker copies.

Unix traverses directories with `openat` and rejects links at every component.
Windows opens directories without delete sharing, rejects existing reparse
points and retains the directory handles through file IO. The Windows control
accepts a sharing/access error when a pinned path cannot be renamed. Reads,
copies and writes use the checked file handle; writes check its link count before
truncation. Report reads retain their 32 MiB limit.

This protects the tested rename/replacement cases, not every concurrent edit.
Inputs must still be trusted and quiescent. In-place byte edits, moving opened
directories and adding hard links after validation are unsupported. Windows
sharing rules do not restrict all attribute access. Concurrent in-place reparse
metadata changes are therefore outside this protection. These controls do not
claim to reproduce an exploit for that case. See Microsoft's
[CreateFileW sharing rules](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).
Source isolation does not restrict what test commands can access, and the
[Unix supervision limits](../../docs/configuration.md#parallel-execution) remain
unchanged.

## Captured-project collection

After the existing dependency/build steps, run the synthetic integration check:

```sh
node benchmarks/proofs/collection.mjs
```

To use a trusted project's configuration and existing scratch outside that project:

```sh
crates/seshat/target/release/seshat-proofs collect /path/to/project/seshat.json /path/to/existing/scratch
```

This Linux proof supports **Node 24.20.0**, with its built-in runner,
**Jest 29.7.0 with babel-jest and node/jsdom 29.7.0, or jest-expo 57.0.5 or
57.0.6**, or **Vitest 5** with Istanbul coverage.
Unsupported versions in receipts prevent assessment. Each setup
runs its baseline, then coverage, sequentially in the
copy. A configured typecheck runs before the setup's baseline, unless a direct
`tsc` with `noEmit` was already checked by the compiler findings helper (see
[configuration](../../docs/configuration.md)). After a failed job,
later jobs remain `not-run`. Mutation execution and score thresholds are not part
of `collect`; use the experimental `check` below for combined assessment.

Use `{seshatReporter}` in baseline arguments as above. The coverage command must
run the same intended tests using the private reporter, preserve its environment,
then write full original-source-mapped Istanbul JSON. These variables are supplied:

| Variable | Meaning |
| --- | --- |
| `SESHAT_NODE_REPORTER` | Reporter path for the coverage subprocess's `--test-reporter` argument |
| `SESHAT_VITEST_RUNNER` | Private runner path for Vitest's `test.runner` configuration |
| `SESHAT_VITEST_BROWSER` | Private plugin file URL for a Vitest browser mode configuration (#293) |
| `SESHAT_RECEIPT` | Fresh receipt destination, written by the reporter |
| `SESHAT_EXECUTION_ID` | Current job identity, recorded by the reporter |
| `SESHAT_SOURCES` | JSON file listing absolute assessment-source paths in the copy |
| `SESHAT_COVERAGE_REPORT` | Absolute output destination; coverage jobs only |

Inherited `NODE_OPTIONS`, `NODE_PATH` and `SESHAT_MUTANT_ID` are cleared. Node test
and coverage jobs receive Seshat's own `NODE_OPTIONS` preload for load-failure
observation. Other environment variables are inherited. Test identities are not
compared between commands.
The supplied `collect-node.mjs` is a fixture collector using already-installed
Istanbul libraries, not a distributed adapter. It instruments all original
selected sources, including unloaded files, then merges actual test counters.
Node strips types through the `module-typescript` load hook. This requires Node
`>=24.20.0 <25` and erasable TypeScript ESM, with the same
[limits as the public adapter](../../examples/node/README.md).

The focused regression exercises all three Node collectors through actual
Seshat CRAP assessment:

```sh
node benchmarks/proofs/node-coverage-locations.mjs --cli /absolute/path/to/seshat
```

It reuses `examples/node/node_modules`, or an installed dependency directory
passed with `--dependencies DIR`. It checks exact multiline binary and
conditional operand positions, statement positions, nested function attribution,
unimported zero coverage, expected CRAP scores, unchanged sources and scratch
cleanup. Its disposable dependency copy is removed on completion.

The standalone `coverage-routes.mjs`, `coverage-branches.mjs` and
`coverage-compatibility.mjs` proofs intentionally retain transpilation and source
maps to check separate CommonJS, TSX and decorator routes. Their source-map
dependencies remain required.

The configured report is removed inside the copy before collection. A fresh
regular report and a current runner receipt are required; exit 0 alone is not
enough. Links, linked parent directories and hard-linked outputs are rejected.
Coverage paths must identify regular files in the copy. Selected source bytes
are checked before and after each job. These checks detect accidental rewrites,
not malicious commands or concurrent changes.

Compatible statement and branch maps merge across setups. A file missing from one setup may
be covered by another; missing from all reports means unknown. JSON includes
per-file scores, per-setup job states, `jobsAttempted` and per-job `ms`. Attempts
include preflight failures, not just spawned processes. `executionMs` covers
analysis, jobs and attribution, excluding capture and cleanup. Paths, job identities
and timing vary; source ordering and scoring are deterministic for the same evidence.

`complete: true` means required jobs passed and coverage attribution completed,
not that scores are good or code is defect-free. The fixture's complexity-2 function
scores 2 with full branch coverage, 2.5 with 1/2 branch coverage; its untested
complexity-1 function scores 2. See the root README for interpretation. Failed runs
can retain earlier measurements, but stay incomplete and exit 2.

Retained output is capped at 2 MiB per stream. Seshat keeps draining and
discarding excess bytes and reports `outputTruncated: true` without changing
the receipt-based verdict. Diagnostics retain at most 1,000 characters from
each stream, including partial output when a pipe stays open. Both pipes
share a 500 ms drain deadline after process cleanup. Process-exit polling shares
one five-second cleanup budget across retries and drop; expired waits report
uncertainty rather than successful cleanup. Rust controls cover held-open pipes,
deadline reuse, retained wait/cleanup errors and Windows query/termination errors.
Each receipt/report is limited to 32 MiB. Timeout stops the owned Linux process
group, not children that deliberately detach. Output truncation does not stop
the command. Normal and checked failure paths remove the copy and receipts;
cleanup errors make the run incomplete.
SIGINT/SIGTERM cancellation is covered by the lifecycle proof below; SIGKILL
cannot run cleanup.

The checks cover real coverage, merged setups, CRAP, missing/stale/malformed/unsafe
reports, replayed receipts, changed sources, failed tests, timeout, output
truncation and cleanup. A real Node test emits 5 MiB with a failing assertion;
both operator mutants remain killed and scheduling completes with a score of
100. Noisy passing baseline and coverage jobs also retain their receipts.
Evidence stays under ignored `work/assurance-proofs/collection-check-*`.
No consuming-project checkout is used and this step adds no dependencies.

## Captured-project check

The combined proof uses the same configuration and isolation rules as `collect`:

```sh
node benchmarks/proofs/check.mjs
node benchmarks/proofs/switching.mjs
node benchmarks/proofs/switching-syntax.mjs
crates/seshat/target/release/seshat-proofs check /path/to/project/seshat.json /path/to/existing/scratch
```

Add a `typecheck` command to **each** setup. For a package whose captured dependencies
include TypeScript and whose captured `tsconfig.json` selects its production source:

```json
"typecheck": ["node", "node_modules/typescript/bin/tsc", "--noEmit", "--project", "tsconfig.json"]
```

Paths in the command are relative to that setup's `cwd`. In a workspace, use the
correct relative path to its installed compiler. Capture the compiler, configuration
and referenced workspace inputs. Commands must finish rather than start a watcher;
configure the compiler to check all intended original source. The runnable fixture
uses the proof's installed TypeScript toolchain with explicit selected file arguments.
Seshat validates command shape and completion, not the contents of a compiler's scope.

All configured original checks, baselines and coverage collection must pass, and
CRAP attribution must be complete, before any mutant starts. The proof uses source
replacement by default, one worker by default, and fresh test processes. Every
setup runs for each mutant even when another setup has already detected it. A
setup job deadline leaves that mutant unresolved unless `countTimeoutsAsKilled`
counts it. Either way, it permits later mutants after confirmed process-tree
termination, cleanup and source integrity checks.
A safely cleaned-up runner crash or receipt error remains unresolved but allows
later mutants to run. A bounded runner-reported test timeout with otherwise
valid evidence does the same. See the
[configuration guide](../../docs/configuration.md#mutation-execution).
Already running mutants finish their required setups unless cancelled or cleanup
fails. A test failure is a kill only when all required setup executions resolve
without infrastructure errors.

Pass `--experimental-switching` to prepare every selected source after those
original checks. The primary copy and each additional worker run an inactive
prepared baseline before mutant scheduling. Each mutant then selects its global
ID through `SESHAT_MUTANT_ID` while all prepared sources remain in place. The
report records prepared baseline rows and job counts separately from mutant jobs.
The helper transformation is a bounded experiment: it can lose TypeScript
narrowing and change reflection or source-text observations, and transformed
helpers are not typechecked.

Tests must load the copied source directly or transpile/rebuild it in their test
command without type-checking mutants. Running tests against stale build outputs
cannot assess source replacements. There is no separate build command or automatic
build-cache invalidation here. The fixture verifies module-initialisation comparisons
and a mutation that breaks TypeScript narrowing after the original passes validation.

Original source stays immutable in memory. Replacement execution allows exactly
one intended file edit, checks all selected source before/after jobs, and restores
it before the next mutant. Switching keeps all selected sources in a prepared
state, checks them before/after jobs, and clears the active mutant before the next
one. A rewritten source link is rejected during restoration, never followed. This
is still trusted-command isolation, not a sandbox for tests or external services.

The `mutation` JSON section includes each mutant's project-relative `path`, operator
offset, original/replacement operators, `localId` within its file and a run-wide `id`.
IDs follow source-path and operator order; the same source scope yields the same
definitions. Changing scope can change run-wide IDs. Each row retains every setup's
state, evidence and timing. Unstarted work remains `not-run` or `unassessed` when
baselines failed. Parse errors retain definitions from successfully parsed files;
they do not imply that the full mutant set was discovered.

The fixture has five mutants: three killed and two surviving, a 60% mutation score.
Two setups run for every mutant. A complete zero-mutant run has `score: null`, meaning
not applicable, not 100%. Any incomplete run withholds the final mutation percentage,
including restoration or cleanup failures, and exits 2. Earlier valid CRAP results
and resolved mutant counts remain visible. This legacy proof command does not
enforce quality thresholds.

`jobsAttempted` includes original setup jobs, mutant jobs and any worker or
prepared-baseline jobs. The mutation section reports its mutant job count and
extra baseline counts separately. This is a verified synthetic Node workflow, not
a whole-application integration. The checks preserve original
fixture files and write evidence under ignored `work/assurance-proofs/check-*`.
The focused switching fixture writes evidence under the corresponding
`switching-*` directory.

## Node load-failure evidence

Run the fast regression with:

```sh
node benchmarks/proofs/node-load-failure.mjs
```

Set `SESHAT_PROOF_BINARY` to use another freshly built proof binary.

Node's process-isolated test report replaces a crashed test file's exception with
a generic failure containing its exit code. That loses the distinction between
an application guard throwing during import and a broken test environment.

The bounded Node `>=24.20.0 <25` adapter observes the child process's built-in
`module.import` diagnostic and `uncaughtExceptionMonitor` event. It requires the
same exception object from the failed test entry import and the fatal event.
The error's first structured V8 call site must fall within a parser-identified
`throw new ...` expression in the active mutated source file. A throw directly
inside a block guarded by `catch` is excluded, including nested blocks, but this
exclusion stops at function boundaries. A `catch` or `finally` body is not guarded
by its own catch, and `try/finally` without a catch does not catch a throw. An outer
guarded block can still exclude those throws. The thrown object must be an Error.
This also handles custom Error classes and application functions called while the
test file loads.

The observer delegates to Node's original stack formatter and does not catch the
application exception, suppress termination, reload modules or rewrite source.
It is present during original baselines, coverage and mutant tests. Native code
creates per-job observation files without overwriting existing paths. The reporter
matches each fresh record to the current job, source location and exact crashed
test file before counting a failure. Mixed files with any unresolved crash still
make the mutant an execution error. `moduleFailures` retains the matched records.

Controls cover guards in catch/finally bodies and functions declared inside try,
nested catches, static blocks, called guards/custom errors, Unicode/CRLF and paths
with spaces, alongside setup throws, direct exits, missing imports, reused or
caught errors, background failures, custom stacks, primitive throws and mixed
files. The original failure is locked down through the native executor, not just
a fabricated reporter event.

This is deliberately narrower than general exception attribution. Implicit
runtime errors during import, errors from other files, preformatted/custom stacks,
throws within guarded blocks in the same function, primitive throws, CommonJS
startup and unverified Node versions remain unresolved. The syntactic filter does
not trace calls or later reuse of errors across function boundaries. The runtime
checks establish fatal import failure and error identity, not a complete history
of where that error may have been caught. Bare-CR and Unicode line-separator
source positions are not accepted by this observation path. The verified route uses Node's default process
isolation; alternate runner isolation/loader configurations are not certified.
Do not replace missing evidence with stack-text matching or a generic exit-1 kill.

## Plain Jest workflow

`examples/jest` is the independent TypeScript/Babel fixture for Jest 29.7.0
without Expo. The bounded proof verifies the default node environment and
explicit jsdom environment, exact function coverage and replacement/switching
verdict parity. An npm-script case preserves wrapper execution. Eight negative
controls check configuration/version rejection, failed baselines and missing
evidence when a docblock bypasses the wrapper.

```sh
npm ci --prefix examples/jest --ignore-scripts --no-audit --no-fund
SESHAT_PROOF_OUTPUT=work/plain-jest.json node benchmarks/proofs/jest-check.mjs \
  --cli /absolute/path/to/seshat --deps examples/jest
```

Without `--deps`, the driver installs the locked example into its disposable
project. It checks the executable hash after every invocation, preserves
portable reports, and keeps scratch cleanup and source restoration assertions.
The [recorded proof](../../outputs/plain-jest.md) describes the verified scope
and configuration-discovery cost. Plain Jest selection falls back to the full
command. The public-example verifier checks one/two-worker parity, including
installed packages; the latest-supported-Node compatibility harness also runs
this proof.

## Jest/Expo combined workflow

The checked-in fixture at `fixtures/jest-expo` is a small Expo TSX project with
no application checkout or private input. Its lockfile pins Jest 29.7.0,
jest-expo 57.0.6, Expo 57.0.20, React Native 0.86.3,
`@react-native/jest-preset` 0.86.3, `babel-preset-expo` 57.0.10, React and
React Test Renderer 19.2.3, React Native Testing Library 13.3.3 and TypeScript
6.0.3. Jest runs with its `jest-expo` preset and `--runInBand`;
coverage uses Babel instrumentation and writes full Istanbul JSON.

Seshat accepts exactly jest-expo 57.0.5 and 57.0.6. Both versions passed the
24-case driver on Linux x64 with Node 24.22.0. See the
[version verification report](../../outputs/jest-expo-57.0.6.md). Reuse a
dependency directory with `--deps` to check either accepted version; all other
fixture dependencies remain pinned. Future patches and SDK versions need
separate verification.

Run the reusable installed-command driver from the repository root after building
a local Seshat candidate from this revision:

```sh
node benchmarks/proofs/jest-expo-check.mjs \
  --tarball /absolute/path/to/seshat-candidate.tgz
```

The driver installs the fixture's pinned lockfile into a fresh ignored proof
directory when `--deps` is omitted. To reuse a prepared dependency directory,
install the fixture once and pass it explicitly:

```sh
mkdir -p work/jest-expo-fixture
cp benchmarks/proofs/fixtures/jest-expo/package.json \
  benchmarks/proofs/fixtures/jest-expo/package-lock.json work/jest-expo-fixture/
npm ci --prefix work/jest-expo-fixture --ignore-scripts --no-audit --no-fund
node benchmarks/proofs/jest-expo-check.mjs \
  --tarball /absolute/path/to/seshat-candidate.tgz \
  --deps work/jest-expo-fixture
```

`--cli /absolute/path/to/node_modules/@binary-balance/seshat-linux-x64/bin/seshat`
runs the same checks against an installed executable. The driver records the
candidate version and SHA-256
hashes, checks each expected exit status and verdict, compares a repeated run,
and checks both one and two Seshat workers. A focused invocation accepts a comma
separated `--cases` list; `normal-repeat` and `normal-2` automatically include
their `normal-1` prerequisite.

The normal fixture has three tests and three fully covered functions. Its hand
count is `classify` CRAP 2, `isPositive` CRAP 1 and `statusCard` CRAP 1. Four
comparison mutants produce three kills and one intentional boundary survivor,
for a 75% score, with the same result for one and two workers and on repeat.
The assertion-kill and survivor controls produce 100% and 0% respectively.
`expect-assertions` is also killed: its early assertion failure gains Jest's
assertion-count error, which joins that test's own failure.
Per-test `beforeEach` and `afterEach` failures, including mixed assertion and
cleanup failures, count as kills when all errors are attributable to the failed
tests. Suite hooks, import failures, mixed test-hook and suite/load failures,
missing event observations, missing receipts and retry controls remain
execution errors. Test and hook timeouts remain unresolved. These incomplete
runs exit 2 and withhold the mutation score. The eventually-passing retry is
retained as an execution error because its receipt does not prove the complete
retry sequence.

The `automatic-cleanup` case renders a component through
`@testing-library/react-native`. Its effect calls `start()` and returns a cleanup
callback that calls `session.stop()`. Replacing `start()` with an empty function makes
the assertion fail and Testing Library's automatic `afterEach` unmount throw.
There is no explicit unmount or cleanup call in the test. The proof requires
the complete exit-1 receipt to retain one failed test, one error and one
`testHookErrors`, classify the extreme mutant as killed, and execute the later
extreme and operator mutants. `mixed-load-hook` adds a file-load error alongside
a failed test and its cleanup error. Its aggregate errors exceed the attributed
hook errors, so that mutant stays unresolved while the next mutant runs and
survives. The score remains withheld.

The private environment sidecar uses version 2. It counts passed and failed
`test_done` events, and each test's test-function and `beforeEach`/`afterEach`
failure events. Errors Jest adds without an event join a failure their test
already owns; otherwise they, errors outside any test and retries remain
separate evidence. Jest copies a `beforeAll` error onto each test below it;
the sidecar counts it once, as a hook failure or timeout, so
`before-all-timeout` stays `timed-out` and the next mutant still runs. The
reporter checks each file's counts against Jest, then the run totals. The main version-1 receipt adds `testHookErrors` without
subtracting anything from aggregate `errors`. Rust requires equality of those
counts before it permits a failed Jest job with errors. Other runner receipts
cannot opt into this exception.

Run the adapter's malformed-evidence controls without installing Jest:

```sh
node benchmarks/proofs/jest-hook-errors.mjs
```

The installed-command controls can be focused with
`--cases automatic-cleanup,mixed-load-hook,before-each,after-each,mixed-assertion-hook,mixed-suite-hook`.

The [hook-error evidence](../../outputs/jest-hook-errors.json) retains portable
before/after receipts and the full case summaries from Linux x64 with Node
24.22.0, including binary and source hashes. Native package and platform checks
remain separate.

Every case snapshots the checked-in fixture and generated control inputs before
execution, verifies their bytes afterward and requires an empty Seshat scratch
directory. Full JSON evidence remains under ignored
`work/assurance-proofs/jest-expo-check-*`; paths in the recorded result are
portable relative paths. Dependency copies may be removed after preserving the
result and generated config/source evidence.

This verifies one Jest project using Jest Circus, the default `jest-expo`
environment, `{seshatReporter}`, `{seshatEnvironment}` and `--runInBand`.
Custom Jest runners, environments, projects and Jest-internal concurrency are
outside this claim. Seshat worker isolation is covered at limits one and two;
other worker counts, browser mode and other Jest/Expo versions require separate
evidence. The [configuration guide](../../docs/configuration.md#jestexpo-example)
contains the matching setup.

The compatibility evidence is summarized here; each linked JSON is portable and
contains the exact runner reports and configuration scope used for that route.

| Route | Tested versions | Configuration exercised | Evidence |
| --- | --- | --- | --- |
| Node | Node 24.20.0 or 24.21.0 | Built-in test runner with the verified Istanbul statement collector | [`linux-debian11.json`](../../outputs/linux-debian11.json) (installed candidate); [`bounded-proofs.json`](../../outputs/bounded-proofs.json) (fixture) |
| Jest/Expo | Node 24.20.0 or 24.21.0, Jest 29.7.0, jest-expo 57.0.5, Expo 57.0.20 | Jest Circus, `jest-expo` preset, Babel coverage, `--runInBand`, Seshat workers 1 and 2 | [`jest-expo-check.json`](../../outputs/jest-expo-check.json) |
| Jest/Expo | Node 24.22.0 on Linux x64, Jest 29.7.0, jest-expo 57.0.5 and 57.0.6, Expo 57.0.20 | The same 24 cases, including Seshat workers 1 and 2 | [version verification](../../outputs/jest-expo-57.0.6.md) |
| Vitest | Node 24.20.0 or 24.21.0, Vitest 5.0.0, `@vitest/coverage-istanbul` 5.0.0 | Private `TestRunner` and reporter, Node environment, fork pool, Istanbul coverage and sequential runner tests | [`vitest-check.json`](../../outputs/vitest-check.json) (worker 1); [`vitest-installed-check.json`](../../outputs/vitest-installed-check.json) (installed CLI, worker 2) |

The original linked reports retain their recorded 24.20.0 environment.
The [compatibility matrix](../../docs/runner-compatibility.md) records the
Node `>=24.20.0 <25` support range. Native package builds remain pinned to
24.20.0; each target then checks a payload on the latest Node 24 release with
`runner-compatibility.mjs`, recording its resolved version and payload hashes.
Most targets run it in a parallel `latest-node` job that builds the same commit;
macOS ARM64 runs it at the end of its package job. The
observer uses the supported Node range. Each compatibility pass requires an
active observer and a killed application import mutant, records those results
in its summary and fails if that proof breaks. Ambiguous import crashes remain
unresolved. Synthetic version controls exercise the disabled-observer guard;
they do not establish support for another runtime.

## Vitest combined workflow

Build the native executable and run the checked-in fixture through `check`:

```sh
node benchmarks/proofs/vitest-check.mjs
```

The driver reads `fixtures/vitest`, copies its installed proof dependencies and
compares results with hand-counted expectations. It needs no external application
checkout or retained output from an earlier run. Rust captures its own execution
copy; the driver checks unchanged fixture bytes and empty scratch directories.

To exercise an installed native candidate, supply its package or executable and
reuse a prepared dependency directory. The package path is installed offline;
the dependency directory is never resolved or downloaded during the proof:

```sh
node benchmarks/proofs/vitest-check.mjs \
  --tarball /absolute/path/to/binary-balance-seshat-linux-x64-0.2.0.tgz \
  --deps /absolute/path/to/vitest-dependencies
```

Use `--cli /absolute/path/to/node_modules/@binary-balance/seshat-linux-x64/bin/seshat`
for an already installed candidate. Both installed and legacy modes accept
`--cases` (or
`SESHAT_VITEST_CHECK_CASES`) for a focused run. The installed result records the
candidate version and hashes, each report/check count, source preservation and
the empty scratch-directory check.

CRAP and mutation testing select `tempo.ts`, `view.tsx` and `server.ts` and run the
same three tests. This covers strict TypeScript, ESM, React server rendering,
Fastify request injection and TypeBox validation. All ten measured function
statements run, the four function scores match their expected values, and all
four comparison mutants are killed. No browser, database or cloud service is used.

Use `runner: "vitest"` in `seshat.json`. Merge this setting into the project's
existing Vitest `test` configuration:

```js
runner: process.env.SESHAT_VITEST_RUNNER,
```

Without Seshat's environment variable, ordinary Vitest runs use the default runner.
This integration extends Vitest 5's `TestRunner`; it does not compose with another
custom runner. Use both private runner and reporter for baseline, coverage and
mutation execution. The fixture's `test` argument array is:

```json
["node", "node_modules/vitest/vitest.mjs", "run", "--config", "vitest.config.mjs",
 "--maxWorkers=1", "--no-file-parallelism", "--maxConcurrency=1",
 "--reporter=default", "--reporter={seshatReporter}"]
```

Use the actual captured executable location. Add `--coverage` for
`coverage.command`. The verified pair is `vitest@5.0.0` and
`@vitest/coverage-istanbul@5.0.0`, with these coverage settings merged into `test`:

```js
coverage: {
  provider: 'istanbul',
  include: ['tempo.ts', 'view.tsx', 'server.ts'],
  reporter: ['json'],
  reportsDirectory: 'coverage',
},
```

Set `coverage.report` to `coverage/coverage-final.json`, provide original
TypeScript validation, and capture configuration, tests, source, workspace inputs
and required dependencies. Do not change to V8 coverage to improve timings; its
known mapping limitations still apply.

The runner invokes Vitest's existing wrapped callback, preserving fixture and
timeout handling, and records error identity fields before cleanup. The reporter
compares that evidence with the final result. Hook failures before the callback,
additional cleanup failures, import failures and unhandled errors cannot become
kills. Tests of returned cleanup callbacks, around-hook cleanup, mixed failures
and assertion-count checks cover this distinction. Internal test/hook timeouts
use the verified version's diagnostic and remain unresolved timeouts.

This proof verifies the default Node environment and fork pool with sequential
tests. Retries, repeats, expected-failure tests and concurrent test declarations
are rejected through observation rather than used to produce a preferred result.
Skipped or unfinished tests leave incomplete evidence. Other pools, custom runners
and broader versions still need verification. Browser mode ignores the runner;
see [Vitest browser mode feasibility](#vitest-browser-mode-feasibility).

For hosts with short command limits, run the same cases in batches:

```sh
SESHAT_VITEST_CHECK_CASES=stack,assertion,survived node benchmarks/proofs/vitest-check.mjs
SESHAT_VITEST_CHECK_CASES=before-all,before-each,after-each,cleanup,mixed,clean-hooks,assertion-count node benchmarks/proofs/vitest-check.mjs
SESHAT_VITEST_CHECK_CASES=timeout,hook-timeout,import-error,unhandled,around-each,missing-runner node benchmarks/proofs/vitest-check.mjs
SESHAT_VITEST_CHECK_CASES=retry,repeat,expected-failure,concurrent node benchmarks/proofs/vitest-check.mjs
```

The opt-in timeout-scoring proof uses real Vitest and Jest/Expo fixtures whose
awaited work never settles. It checks omitted, false and true policies,
replacement and switching, ordinary and extreme mutants, raw timeout evidence,
score thresholds, multiple setups and receipt errors. A Vitest job deadline
that `timeoutMs` cuts short stays unresolved; with a `timeoutMs` above the
derived mutant limit, the same deadline counts.
It also verifies baseline timeouts never count, source restoration, scratch
cleanup and one attempt per mutant/setup. With the existing proof dependencies
and Jest/Expo fixture dependencies available, run:

```sh
SESHAT_CLI_BINARY=/path/to/seshat node benchmarks/proofs/timeout-scoring.mjs
# Add --runner vitest or --runner jest to run one runner.
```

The proof links installed dependencies above its disposable input and scratch
roots instead of copying them into every capture. Reports and phase timings stay
in `work/assurance-proofs/timeout-scoring-*/result.json` with portable paths.
It does not test the separately implemented job-deadline continuation policy.

The `timeout-continues` case verifies that a runner-reported timeout in extreme
mutation leaves later extreme and operator mutants runnable while withholding
the final score. `operator-timeout-continues` checks the same queue behaviour
with two setups and three operator mutants. Run these with one worker and with
`SESHAT_CHECK_WORKERS=2` to cover serial and parallel scheduling:

```sh
SESHAT_VITEST_CHECK_CASES=timeout-continues,operator-timeout-continues node benchmarks/proofs/vitest-check.mjs
SESHAT_CHECK_WORKERS=2 SESHAT_VITEST_CHECK_CASES=timeout-continues,operator-timeout-continues node benchmarks/proofs/vitest-check.mjs
```

The `crash-continues` case uses an implicit `TypeError` during module loading
to verify that an unresolved extreme mutant does not prevent later extreme or
operator jobs. `operator-crash-continues` verifies an unresolved operator crash
with two setups and later killed mutants. Against `--cli` or `--tarball`, it
checks both replacement and experimental operator switching. Both cases retain
exit `2`, incomplete results, withheld scores and cleaned scratch directories.

```sh
node benchmarks/proofs/vitest-check.mjs --cli crates/seshat/target/debug/seshat --cases crash-continues,operator-crash-continues
SESHAT_CHECK_WORKERS=2 node benchmarks/proofs/vitest-check.mjs --cli crates/seshat/target/debug/seshat --cases crash-continues,operator-crash-continues
```

Results remain under ignored `work/assurance-proofs/vitest-check-*`. Wall times
include native capture, validation, baseline, coverage, mutations and cleanup,
but exclude preliminary fixture staging. These correctness runs are not repeated
performance benchmarks.

## Vitest browser mode feasibility

`vitest-browser-check.mjs` is the #159 feasibility proof, now run against the
adapter being built in #293; browser mode is not yet supported. It runs `check`
on the self-contained [`fixtures/vitest-browser`](fixtures/vitest-browser)
project in headless Chromium or Firefox. The project's config loads the embedded
[`vitest-browser-plugin.mjs`](../../crates/seshat/adapters/vitest-browser-plugin.mjs), which adds
[`vitest-browser-setup.mjs`](../../crates/seshat/adapters/vitest-browser-setup.mjs) to the page. The
[browser proof workflow](../../.github/workflows/vitest-browser.yml) runs it on
each supported host.

```sh
npm ci --prefix benchmarks/proofs/fixtures/vitest-browser
npx --prefix benchmarks/proofs/fixtures/vitest-browser playwright install chromium-headless-shell firefox
node benchmarks/proofs/vitest-browser-check.mjs --cli crates/seshat/target/release/seshat
```

`--browser firefox` runs it with Firefox (default `chromium`). `--cases` runs a
subset, `--skip` leaves cases out and `--deps DIR` uses another installed
dependency set.
`SESHAT_PROOF_OUTPUT` receives the portable summary. See the
[findings](../../docs/research/vitest-browser.md).

### Browser job cost

On an otherwise idle host, with the fixture and browsers installed above:

```sh
SESHAT_COST_REVISION=$(git rev-parse HEAD) node benchmarks/proofs/vitest-browser-cost.mjs \
  --cli crates/seshat/target/release/seshat
```

This runs three samples of Chromium and Firefox, rotating browser and variant
order. Each sample compares the existing fixture with its normal Vite cache,
with `.vite` removed before every job, and with failure screenshots disabled.
Normal-cache samples also compare one and two workers and the same one-test
control in Node and browser mode. Cold-cache runs deliberately prevent reuse;
they do not describe the default. The runner asserts identical source
assessments, operator verdicts and extreme verdicts across the fixture runs.
It does not reduce the source or test scope to improve timing.

`--samples N` changes repetitions; `--deps DIR` selects installed dependencies.
The proof's `--cost default|cold|no-screenshots` option enables the benchmark-only
reporter, which records cache metadata, new screenshot files and temporary-file
counts after each test run. Tracing adds overhead, so these are comparative
measurements of the traced runs. Job times include process startup, test work,
reporting and shutdown; complete-command wall times also include capture,
original checks, coverage and extreme mutation.

The runner writes `work/assurance-proofs/vitest-browser-cost-*/result.json`,
retains raw proof reports and cache traces beside it, and removes disposable
input/dependency copies after each successful proof. A failed proof retains its
inputs for diagnosis. Record the CLI source revision, binary hash, tool/browser
versions and host load with any published results. These fixture measurements
do not establish production-project performance.

## Parallel mutation workers

Set a top-level limit in the experimental `seshat.json`:

```json
"workers": 2
```

The default remains one. The effective limit cannot exceed the planned mutant
count; a no-mutant run creates no mutation workers. Additional copies are made
once, before the extreme phase, for the larger of the extreme and operator
plans, and both phases reuse them. Each worker runs one mutant at a time and
all of its setups sequentially, with fresh test processes. A free
worker takes the next planned mutant without waiting for slower workers. Results
are returned in planned order, not completion order. Error/cancellation timing
can change which later mutants started, but every planned row remains visible.

Each additional worker gets an independent copy of the checked original-source
execution directory, including generated files, with internal links rewritten
into that copy. No source or writable dependency/cache file is hard-linked across
workers. Analysis facts are shared in memory. Copying reuses the existing capture
validation; links escaping the copy are rejected. Seshat does not reread the
developer's checkout to create workers.

Before any mutants start, every additional copy must pass all configured test
baselines. Their receipts are independent and included in the result. Original
typechecking and coverage still run once per setup. Failed worker preparation or
baselines prevent mutation execution; failed restoration or cleanup withholds the
score. SIGINT/SIGTERM stop active owned job groups across workers and retain
partial results. Unsafe execution, restoration or cleanup failures
stop later mutant scheduling. Safely cleaned-up runner and receipt errors stay
unresolved while later mutants run, as do safely terminated job deadlines;
an assertion failure alone does not stop
scheduling.

With `--experimental-switching`, each additional copy the operator phase uses
receives every prepared source after the extreme phase and runs an inactive
prepared baseline. The
primary copy runs the same prepared baseline, and all of these rows remain
separate from the original baselines and mutant jobs. A failed or incomplete
prepared baseline prevents mutant execution and withholds the score.

Parallelism is safe only when the tests isolate their external resources. Use
temporary paths within each copy, dynamically allocated ports, and separate test
databases where needed. Copies do not isolate fixed ports, absolute filenames,
services or credentials. Keep runner concurrency explicit: Node tests can use
`--test-concurrency=1`, Jest `--runInBand`, and the verified Vitest configuration
above uses one worker and disables file parallelism. Seshat does not rewrite
runner commands or silently choose concurrency settings for a project.

The mutation JSON adds `workersRequested`, `workersUsed`, `workerBaselines`,
`workerBaselineJobs`, `workerPreparationMs` and `mutationWallMs`. Switching adds
`preparedBaselines`, `preparedBaselineJobs`, `switchPreparationMs` and
`preparedBaselineMs`. Preparation covers additional copies, receipts and
baseline jobs, made once before the extreme phase and reported only in the
mutation JSON, plus any switching prepared baselines, which run after the
extreme phase; mutation wall time covers the scheduler through joining workers,
not that preparation or final cleanup. `mutation.executionMs` includes the
scheduler, switching preparation and additional-worker cleanup, but not the
shared preparation before the extreme phase. Per-job `ms` values overlap under
parallelism and must not be added to estimate wall time.
Top-level `jobsAttempted` includes additional baselines; mutation `jobsAttempted`
continues to count only mutant test jobs. Copy/baseline overhead can outweigh the
saving on a small workload. Benchmark the complete command, not just its mutants.

The implementation uses scoped standard-library threads and a bounded work
index, without a thread-pool dependency or persistent JavaScript test workers.
Additional copies/baselines are prepared sequentially before mutation scheduling;
parallelising that preparation needs its own measured benefit.

Run the correctness cases after the existing build/dependency steps:

```sh
SESHAT_PARALLEL_CASES=serial,parallel,repeat,four,capped node benchmarks/proofs/parallel.mjs
SESHAT_PARALLEL_CASES=worker-baseline-error,receipt-error,source-error,timeout,SIGINT,SIGTERM node benchmarks/proofs/parallel.mjs
```

Eleven scenarios check identical CRAP/verdicts at one, two and four workers,
repeatability, clamping a limit of twenty to four mutants, overlapping execution,
independent writable files/receipts, failed baselines, missing receipts, changed
source, timeouts and cancellation of two active job groups with descendants.
On Windows, each cancellation scenario runs ten times, alternating Ctrl+Break
and Ctrl+C, to catch console-event ordering races.
`SESHAT_PARALLEL_CANCEL_REPEATS` sets a positive repeat count on any platform.
Each attempt retains its console event, host exit and mutant verdicts in
`cancellation.runs`, while the report keeps the same eleven scenario keys.
The overlap fixture deliberately waits 400 ms in each mutant job; its timings
are not a consuming-project performance claim. Rust tests also check independent
worker files and rewritten workspace links.

For a parallel Vitest regression, run the checked-in fixture with two workers:

```sh
SESHAT_CHECK_WORKERS=2 SESHAT_VITEST_CHECK_CASES=stack,assertion,before-all node benchmarks/proofs/vitest-check.mjs
```

Each run checks the same hand-counted function results and mutant verdicts.
The Jest/Expo fixture above uses the same installed-command and source-preservation
proof pattern with its runner-specific environment and coverage configuration.

## Cancellation and process cleanup

The proof-only Windows console helper removes stale readiness before launch and
owns the command tree in a kill-on-close Job Object. A gated intermediate child
preserves standard command argument handling and cannot launch the command until
job assignment succeeds. Readiness and post-signal waits each allow 30 seconds;
cleanup has a separate five-second limit and reports unverified termination.
Both retained output streams are forwarded even after supervision fails.

The Windows runtime workflow runs its focused native checks before the shared
fixtures, retaining `work/windows/console-helper.log` in the shared fixture
artifact. To run them on Windows after building the helper:

```powershell
$env:SESHAT_CONSOLE_HELPER_BINARY = (Resolve-Path crates/seshat/target/release/windows-console-helper.exe).Path
cargo test --locked --manifest-path crates/seshat/Cargo.toml --bin windows-console-helper -- --ignored --skip windows::tests::fixture --nocapture --test-threads=1
```

These checks cover both console events, stale/missing/invalid readiness, early
exit, the full cancellation deadline, gate EOF and injected poll, signal, kill
and job termination/query failures. Wait-only process handles verify descendant exit
and unrelated-process survival. Ordinary Rust tests also check readiness errors
and independent stdout/stderr forwarding.

After building the native proof and installing its existing Node dependencies:

```sh
node benchmarks/proofs/lifecycle.mjs
# Also demonstrate the limits of an uncatchable kill:
SESHAT_LIFECYCLE_SIGNALS=SIGKILL node benchmarks/proofs/lifecycle.mjs
# Run the four signal phases for a terminal hangup:
SESHAT_LIFECYCLE_SIGNALS=SIGHUP node benchmarks/proofs/lifecycle.mjs
```

The Linux regression sends SIGINT and SIGTERM during original typechecking,
baseline tests, coverage collection and mutation execution. Each hanging job has
a descendant, both deliberately ignoring those signals. Seshat stops their owned
process group with SIGKILL, waits for its direct child, and removes the captured
copy and receipts. An unrelated process and the original source remain unchanged.
Three further controls exercise deadline expiry, continuous output truncated
until deadline expiry and a leader that exits while its descendant still holds
the output pipe open. The `overflow` evidence key retains its historical name;
it now checks `outputTruncated: true` with a `timed-out` state. The Windows
`overflow` control completes successfully with truncated output and cleans up
its descendant.

On Unix, exit polling uses `waitid` with `WNOWAIT` to retain the leader's PID
until process-group signalling finishes. If failed-stop settlement reaps the
leader, later cleanup cannot signal that numeric PID or group again. A
read-only check may establish that the group is gone; otherwise cleanup remains
an error. Rust regressions cover normal exit, retries before and after reaping,
unexpected loss of child ownership, and dropping an active child.

Cancellation returns JSON with `complete: false`, `cancelled: true` and the signal
number, then exits 130 for SIGINT, 143 for SIGTERM or 129 for SIGHUP. The interrupted job is
`cancelled`; unstarted setups and mutants remain `not-run`. Earlier measurements
remain visible, but no complete mutation score is returned. The regression
cancels the second setup of the second mutant: the earlier survivor remains,
the first setup's assertion failure stays visible, cancellation prevents a kill
verdict, and the third setup and later mutants never run. Before all baselines
pass, mutant verdicts remain `unassessed` as before.

A child can receive a Windows console event before the host's handler records
it. A completed job is attributed to cancellation only for
`STATUS_CONTROL_C_EXIT` on Windows or a matching native SIGINT, SIGTERM or
SIGHUP exit on Unix, with the same signal observed by the host within 100 ms. Normal exits,
other failures and interrupt exits without matching host cancellation keep
their results. Rust job regressions force this ordering with real exited
children and a delayed cancellation observation, independently of signal timing.

The original failure was default signal termination bypassing Rust cleanup.
`signal-hook` now records the signal in an atomic flag; the existing executor
checks it and handles scheduling, cleanup and reporting outside the signal
handler. This adds `signal-hook` and an explicit `libc` dependency for checked
process-group signalling, not a separate supervisor or a cancellation framework.

The lifecycle fixture covers the captured `capture`/`collect`/`check` path.
The separate `execute-cancellation.mjs` fixture covers proof `execute` on native
Linux, macOS and Windows package CI. It cancels original typecheck, build and
baseline jobs, switched build and baseline jobs, replacement mutant builds, and
mutant tests under both strategies. Unix uses SIGINT/SIGTERM; Windows uses real
Ctrl+C/Ctrl+Break events through the isolated console helper. It checks child and
descendant cleanup, empty scratch, an unchanged source and a surviving unrelated
process. Cancelling mutant 1 preserves mutant 0 and leaves later mutants `not-run`.
Both execution paths use the same bounded, cancellable process runner, while
their command builders set up runner-specific environments. Both remove inherited
`NODE_OPTIONS` and `NODE_PATH` before adding Seshat's own load observer. Proof commands
share its 2 MiB per-stream retention cap, continued draining after truncation
and 2,000-character diagnostic limit.

Capture checks cancellation between filesystem entries; an in-progress file
copy, source analysis or filesystem cleanup can delay its response. The process
regressions exercise running jobs, not worst-case copy latency. Children that
deliberately leave their process group are outside those lifecycle controls;
the Linux-only boundary proof below covers that case. These checks do not
sandbox hostile tests. Run them where ordinary Node child processes are
permitted.

SIGKILL, host failure and power loss cannot execute a signal handler or cleanup.
The explicit SIGKILL control confirms that the owned test processes and temporary
copy can remain. The harness then kills only its recorded fixture group; the
abandoned copy and results stay in its unique, ignored
`work/assurance-proofs/lifecycle-*` directory for inspection. No automatic sweep
of a shared scratch directory is attempted. The original checkout never needs
restoration. Recorded stop times include a 100 ms observation pause and are
correctness evidence, not performance benchmarks.

### Unix supervision boundary

Run the Linux-only detached-descendant check with Python 3 and the matching
native proof binary. It is also part of the Linux x64 and ARM64 package workflows:

```sh
SESHAT_PROOF_BINARY="$PWD/crates/seshat/target/release/seshat-proofs" \
SESHAT_PROOF_OUTPUT=work/unix-supervision.json \
python3 benchmarks/proofs/unix-supervision.py
```

The driver uses a disposable Linux subreaper to adopt escaped fixture children.
This is test-only: without adoption, a double-forked child belongs to PID 1 and
cannot be reaped by the driver, which can leave zombies on container hosts.
Cleanup enumerates only the driver's immediate, unreaped children through
`/proc`, signals them while it still owns their PIDs, and reaps them within a
five-second budget. It never signals stale PIDs read from readiness files.
An injected failure before PID publication checks that this cleanup also works
without a recorded descendant PID. Every case requires zero remaining children;
the proof must run as its own process, not inside another Python test runner.
Seshat itself does not use subreapers, cgroups or a sandbox.

The retained [Linux x64 evidence](../../outputs/unix-supervision.json) covers:

| Control | Required result |
| --- | --- |
| New session, inherited pipes, leader exits | Descendant survives; bounded pipe error; partial stdout/stderr retained |
| Double fork, inherited pipes, leader exits | Same result; driver reaps the intermediate child and daemon |
| Double fork, closed pipes | Job passes while daemon survives; successful cleanup cannot prove absence of detached children |
| New session, leader times out | Timeout stays `timed-out`, with a pipe error; driver removes the escaped child |
| Cooperative and ignored TERM, mutant timeout | Current SIGKILL path leaves no receipt; both verdicts remain `timed-out` |
| Isolated 100 ms TERM-then-KILL experiment | Cooperative fixture writes a receipt; ignored TERM requires the forced kill |
| Driver failure before PID publication | Both unrecorded descendants are reaped; no fixture children remain |

The isolated grace experiment measures the signal mechanism, not a modified
Seshat runtime or a supported runner's cleanup contract. A receipt can help a
cooperative process explain its exit, but does not make an expired job deadline
a successful test or a killed mutant. A grace stage would add up to its budget
to uncooperative timeouts and still miss detached descendants. The existing
same-group controls pass, so this issue makes no runtime termination change.
Reconsider graceful shutdown when a supported workload demonstrates useful
cleanup that fits the existing deadline and preserves timeout verdicts.

These detached measurements are Linux-only. The existing native macOS lifecycle
proof establishes same-group cleanup. Node documents that Unix
[`detached: true`](https://nodejs.org/api/child_process.html#optionsdetached)
creates a new process group and session, but this check does not claim a new
macOS measurement. Windows Job-object behavior and its native descendant
controls are described in the [configuration guide](../../docs/configuration.md#parallel-execution).

## Proof input and output checks

The `execute` manifest validates its runner, all command arrays, timeout, limit
and scenario before starting commands. Unix session directories are created with
owner-only permissions. Receipts must be regular JSON files no larger than
32 MiB, using the same reader as captured-project reports. Invalid receipts stay
unresolved and include an evidence error.

Proof arguments must be UTF-8. Invalid arguments and clock errors return controlled
errors; report write failures return exit code 2 without a panic. Successful
`inspect`, `prepare` and `replace` responses still omit `complete` and exit zero.
The Rust integration tests cover these boundaries, ambient Node settings, scratch
cleanup and retained observer evidence on the native CI hosts.

## Deliberate limits

The original mutation proof uses one fixture file and one setup. The captured
project checks cover multiple Node setups, and the checked-in Vitest fixture adds
React TSX, Fastify and TypeBox. The Jest/Expo fixture covers an Expo TSX route
with the pinned versions above. These checks do not establish Windows/macOS
supervision, isolation of external resources or general JavaScript transformation
equivalence.

The original `execute` proof and the captured-project CLI have different execution
contracts. Only the latter supplies the configured multi-setup workflow and bounded
parallel workers. Both support cancellation. Keep results tied to
the command, fixture and runner versions that produced them.

The [release scope](../../docs/release-scope.md) and
[GitHub Issues](https://github.com/Binary-Balance/seshat/issues) track remaining work.
