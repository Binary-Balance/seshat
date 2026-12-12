# Seshat

> Seshat was the ancient Egyptian goddess of writing, wisdom, and knowledge. Seen as a scribe and record keeper, she became identified as the goddess of measurement, accounting, architecture, science, astronomy, mathematics, geometry, history and surveying.

A native code-assurance tool for TypeScript and TSX, written in Rust. Seshat
combines function-level [CRAP](https://testing.googleblog.com/2011/02/this-code-is-crap.html)
analysis with [mutation testing](https://en.wikipedia.org/wiki/Mutation_testing) to find complex and/or
insufficiently tested code.

## What Seshat does

- Calculates function complexity and CRAP scores from branch coverage.
- Changes comparison, logical, arithmetic, boolean, optional and nullish
  expressions one at a time and checks whether tests detect them.
- Removes expression statements and bare returns from eligible functions.
- Replaces function bodies to find covered functions whose removal tests miss.
- Runs tests in isolated copies of the captured project.
- Produces readable terminal output and versioned JSON, with optional CI thresholds.
- Supports explicit source selection, multiple test setups and parallel mutation workers.
- Selects whole test files for verified Vitest, Jest/Expo and Node setups, with full-run fallbacks and an opt-out.
- Honours Istanbul coverage hints and lets projects declare equivalent
  mutants with a reason, keeping each exclusion visible in reports.
- Counts explicit `any`, type assertions and TypeScript suppression comments,
  and reports expressions the compiler infers as `any`.

## Install

```sh
npm install --save-dev @binary-balance/seshat
```

Seshat needs Node `>=24.20.0 <25`. npm selects a prebuilt native binary for
Linux x64/ARM64 with glibc or musl, macOS x64/ARM64 and Windows x64, so
consuming projects do not need Rust.

Alpine support is verified on Alpine 3.24.2 x64/ARM64 with experimental Node
musl builds. See the [platform support matrix](docs/platform-support.md) for
the verified limits, and the [release notes](docs/releases) for each version.

The project being assessed must already have its own dependencies installed,
including TypeScript, its test runner and a coverage tool.

## Supported test runners

| Runner | Supported versions |
| --- | --- |
| Node's built-in test runner | Node `>=24.20.0 <25` |
| Vitest | `>=5.0.0 <6` |
| Jest | Jest, babel-jest and node or jsdom environment `29.7.0` |
| Jest with Expo | Jest `29.7.0` with jest-expo `57.0.5` or `57.0.6` |

Seshat checks the runner version on every run and stops if it is not
supported. See the [runner compatibility guide](docs/runner-compatibility.md).

Vitest browser mode is supported with Playwright and headless Chromium or
Firefox on every host above except Alpine, where it is unverified. See the
[browser setup and limits](docs/configuration.md#vitest-browser-mode).

## Configure

Add a `seshat.json` to the project root. This one is for Node's built-in test
runner:

```json
{
  "source": {
    "include": ["src/**/*.ts"]
  },
  "capture": [
    "package.json", "package-lock.json", "tsconfig.json", "collect-node.mjs",
    "src", "tests", "node_modules"
  ],
  "setups": [{
    "name": "node",
    "runner": "node",
    "cwd": ".",
    "typecheck": ["node", "node_modules/typescript/bin/tsc", "--project", "tsconfig.json"],
    "test": [
      "node", "--test", "--test-concurrency=1",
      "--test-reporter={seshatReporter}", "tests/rules.test.mjs"
    ],
    "coverage": {
      "command": ["node", "collect-node.mjs", "tests/rules.test.mjs"],
      "report": "coverage/coverage-final.json"
    }
  }]
}
```

- `source` selects the files to assess, using glob patterns.
- `capture` lists the files and directories copied into each isolated run. It
  must include the selected source and everything the commands need.
- `setups` gives the typecheck, test and coverage commands. The coverage
  command must write an Istanbul JSON report; `collect-node.mjs` is a small
  adapter from the [Node example](examples/node).

The [examples](examples/README.md) include complete Node, npm workspace, Vitest,
plain Jest and Jest/Expo projects. The [configuration guide](docs/configuration.md) covers
every field, including `workers` for parallel mutation runs.

Comparison, logical, arithmetic, boolean, statement and optional mutants are
enabled by default. Set `mutationOperators` to run fewer families, for
example `["comparison", "logical"]`. More families mean more test runs and can
change the mutation score. See the
[mutation operators](docs/configuration.md#mutation-operators) for the exact
changes each family makes.

## Use

```sh
npx @binary-balance/seshat check    # CRAP and mutation testing
npx @binary-balance/seshat crap     # coverage and CRAP only
npx @binary-balance/seshat mutate   # mutation testing only
```

Use the full package name with `npx`. A bare `npx seshat` can fetch an
unrelated package of that name.

Each command reads `./seshat.json`; use `--config PATH` for another file. Add
`--json` to write a report to stdout, as described in the
[report format](docs/report-format.md). `--help` lists all options.

Run only trusted test commands. Seshat's copies protect the project checkout,
but tests can still access external files, services, databases and credentials.

## Parallel execution and scratch space

Set `workers` in `seshat.json` to run mutants in parallel. Each effective worker
needs a copy of everything in `capture`, including `node_modules`, plus space
for files generated by tests. Control the test runner's own concurrency and
isolate shared ports, files and databases. See [parallel execution](docs/configuration.md#parallel-execution).

`--scratch PATH` chooses an existing directory outside the project. It defaults
to the operating system's temporary directory. On Linux, `/tmp` may be a
memory-backed filesystem, so large captures can consume RAM. Prefer a disk-backed
directory on the same filesystem as the project; the configuration guide explains
copy costs and possible filesystem savings.

## Understand the results

CRAP uses complexity and branch coverage, a fraction from 0 to 1. Functions
with no recorded branches use statement coverage instead:

```text
complexity^2 * (1 - coverage)^3 + complexity
```

For complexity 10, zero coverage gives `110`, 50% coverage gives `22.5` and
full coverage gives `10`.

Statement coverage counts code that ran; branch coverage counts the recorded
outcomes of decisions. For example, testing only the member price in
`if (member) total *= 0.9; return total;` can run every statement while
leaving the non-member outcome untested. Its statement coverage is 100%,
but its branch coverage is 50%. Both measurements appear in the report.

The mutation score is the percentage of mutants that made a test fail. A mutant
makes one deliberate code change, such as `>` to `>=` or `true` to `false`.
If tests catch two of three mutants, the score is `66.67%`. Timeouts remain
unresolved by default. Opt in with `"countTimeoutsAsKilled": true` to count clean
runner-reported test timeouts, and clean job deadlines at the mutant time limit,
as detected, with separate timeout counts. Other timeouts and execution errors
remain unresolved and withhold the score. Prefer tests that fail explicitly when
awaited work never settles. See the
[timeout policy](docs/configuration.md#count-timeouts-as-detected).
Neither score proves correctness.

Seshat assumes deterministic tests. It does not repeat baselines to detect flaky
tests or rerun killed mutants to confirm their failures. An intermittent failure
can kill a mutant by chance and make scores vary between identical runs.

Some mutants cannot be killed because the change behaves like the original for
every value that can reach it. Declare one with a block comment before its
token, such as `/* seshat-equivalent ?? -> ||: value is 1-5 or null */ ??`.
If the tests still pass, it is reported `equivalent` and left out of the score;
if they kill it, the declaration is reported stale. See
[equivalent mutant declarations](docs/configuration.md#equivalent-mutant-declarations).

By default only the original source is typechecked, so a mutant TypeScript
would reject can still count as killed or survived. Set
[`typecheckMutants`](docs/configuration.md#typecheck-mutants) on a setup to
typecheck each operator mutant first. Rejected mutants get a separate
`compile-error` verdict and are left out of the score, at the cost of one
typecheck per mutant.

`check` and `mutate` also replace eligible function bodies to detect pseudo-tested
functions, those whose body replacement tests miss despite positive coverage.
These flags and counts are separate from the operator mutation score. `mutate`
collects fresh coverage to skip unexecuted functions; it does not apply CRAP
thresholds. Extreme mutation uses replacement even with experimental switching.

## Use in CI

Add optional thresholds to `seshat.json`:

```json
"thresholds": {
  "maxCrap": 30,
  "minMutationScore": 80,
  "maxInferredAny": 10,
  "maxTypeEscapes": 0
}
```

| Exit status | Meaning |
| ---: | --- |
| `0` | Complete run, thresholds met. |
| `1` | Complete run, a threshold was not met. |
| `2` | Invalid input, failed baseline or incomplete run. |
| `130` / `143` / `129` | Cancelled by `SIGINT` / `SIGTERM` / `SIGHUP` on Unix. |

`maxInferredAny` limits any-typed runtime expression sites separately in each
setup. `maxTypeEscapes` limits explicit `any` and TypeScript suppression
comments across selected source. Both apply in all three commands.

See [quality thresholds](docs/configuration.md#quality-thresholds) for the full
rules.

## Development

Run every local check from the repository root. It needs Node 24, npm and the
Rust toolchain named in [`rust-toolchain.toml`](rust-toolchain.toml):

```sh
rustup component add rustfmt clippy
npm ci --prefix benchmarks --ignore-scripts --no-audit --no-fund
npm ci --prefix benchmarks/proofs --ignore-scripts --no-audit --no-fund
npm ci --prefix benchmarks/proofs/fixtures/jest-expo --ignore-scripts --no-audit --no-fund
npm ci --prefix tools/lint --ignore-scripts --no-audit --no-fund
node check.mjs
```

`node check.mjs` runs Rust formatting, Clippy, the Rust tests, every
`*.test.mjs` and `*.test.cjs` file in `benchmarks/proofs/` and `packaging/`,
then ESLint and a Prettier format check over the JavaScript files.
`node check.mjs rust`, `node check.mjs js` and `node check.mjs lint` run each
part. The Linux x64 package workflow runs the same command.

ESLint runs its recommended rules, allowing unused properties beside a rest
element, and Prettier runs with no options. Both are pinned in
[`tools/lint`](tools/lint/package.json) and skip the proof inputs, evidence and
vendored files listed in [`.prettierignore`](.prettierignore). To format
JavaScript:

```sh
node tools/lint/node_modules/prettier/bin/prettier.cjs --write "**/*.{mjs,cjs,js}"
```

To make `git blame` skip bulk formatting commits, run once:

```sh
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

See the [architecture](docs/architecture.md), the
[build and regression guide](benchmarks/proofs/README.md) and the
[packaging guide](packaging/README.md). The
[Rust self-assessment baseline](docs/research/rust-self-assessment.md) records
Seshat's own coverage, line-based CRAP measurements and mutation pilot.

## License

[MIT](LICENSE).
