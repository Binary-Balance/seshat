# Configuration

Seshat accepts stable Node versions `>=24.20.0 <25`. Version 0.1.0 accepts only
24.20.0. See the [runner compatibility matrix](runner-compatibility.md)
for the exact runner versions and retained checks.

This guide follows the current `main` source. See the [0.1.0 release notes](releases/0.1.0.md)
for version 0.1.0 behaviour.

Place a declarative `seshat.json` in the project to assess. Its directory is the
project root. `seshat check` reads `./seshat.json` by default; `--config PATH`
selects another file. Unknown fields, duplicate fields and invalid paths fail
before execution. Configuration is JSON, with no inheritance or executable code.

Install the project's dependencies before running Seshat. It copies the selected
inputs and installed dependencies into an execution copy; it does not install or
configure Node, TypeScript, a test runner or a coverage provider. Commands in a
setup are argument arrays; Seshat does not interpret shell expressions.

For a local archive, use the [local archive installation
recipe](../examples/README.md#install-and-run-a-local-archive) from the project root. For an
npm workspace, that is the workspace root containing its root `package.json`
and `package-lock.json`. For 0.19.0, keep the entry and all seven native
archives under the project-relative `vendor/seshat` directory; older releases
use five native archives. Use the exact versions and hashes in the
[release audit](research/release-notice-audit.md).
The two npm install commands write
the entry as a root dev dependency and the native payloads as root optional
dependencies, then `npm ci --ignore-scripts --offline` replays the complete
lockfile. The offline step needs the consuming project's registry metadata and
package bytes in npm's cache. Standalone extraction still uses one matching
native archive and does not use npm.

The [Node example](../examples/node/seshat.json) and
[npm workspace example](../examples/workspaces/seshat.json) are complete
single-package and workspace configurations. The [consumer examples guide](../examples/README.md)
has the matching install and report commands.

## History ranking

Add `"historyRanking": {}` at the top level to show frequently changed source
files first in `check`, `crap` and `mutate`. Omit the field to leave ranking off.
The default window is 100 commits. Set `"historyRanking": {"commitWindow": 50}`
to choose a window from 1 through 10,000.

Seshat uses Git on `PATH` and starts from `HEAD` in the repository containing
the configuration directory. It walks first parents, counting a merge's net
changes against its first parent and a root commit's additions. A file gets
one count per commit that changes its project-relative path. On a
case-insensitive checkout, an ASCII case alias uses the unique matching path
at `HEAD`. A rename counts as deletion and addition at the two paths. Bulk
edits count like any other commit. Uncommitted changes are excluded. Files
with equal counts sort by path.

A checkout can use fewer commits when the window reaches the root. If the
first-parent history is shallow, Git needs the full window plus one parent
commit for the oldest diff. If Git or usable history is unavailable, or the
lookup hits its five-second or 2 MiB per-stream limit, Seshat reports why
ranking was skipped and continues the assessment. Ranking affects only source
row presentation.
See the [report fields](report-format.md#history-ranking).

## Node built-in test runner

The Node setup uses the built-in test runner with a small Istanbul adapter. The
adapter is checked in with the [Node example](../examples/node/README.md) and
the [workspace example](../examples/workspaces/README.md). It supports the
listed UTF-8 TypeScript ESM files on Node `>=24.20.0 <25`. It is an example adapter,
not a general V8 or c8 coverage converter.

For a single-package project, the important shape is:

```json
{
  "source": {
    "include": ["src/**/*.ts"],
    "exclude": ["src/ignored.ts"]
  },
  "capture": [
    "package.json", "package-lock.json", "tsconfig.json", "collect-node.mjs",
    "src", "tests", "node_modules"
  ],
  "setups": [{
    "name": "node",
    "runner": "node",
    "cwd": ".",
    "timeoutMs": 30000,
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

The test command must include Node's `--test-reporter={seshatReporter}`
placeholder. The coverage command must write a fresh full Istanbul JSON file at
the configured `report` path. The collector includes selected but unimported
files with zero statement counters.

For an npm workspace, include both source roots and capture both the root and
workspace inputs:

```json
{
  "source": {"include": ["src/**/*.ts", "packages/**/*.ts"]},
  "capture": [
    "package.json", "package-lock.json", "tsconfig.json", "collect-node.mjs",
    "src", "packages", "tests", "node_modules"
  ]
}
```

Use the `setups` block from the [workspace configuration](../examples/workspaces/seshat.json);
both its test and coverage commands target `tests/check.mjs`.
After `npm ci`, npm workspace links must resolve inside the captured inputs.
Seshat rewrites those internal links in its execution copy.

## Plain Jest example

The [plain Jest example](../examples/jest/README.md) uses Jest 29.7.0,
babel-jest 29.7.0 and Babel coverage with TypeScript. Leave `testEnvironment`
unset for node, or set it to `jsdom` with jest-environment-jsdom 29.7.0.
Use the same reporter and environment placeholders shown below; the complete
configuration is [examples/jest/seshat.json](../examples/jest/seshat.json).
Plain Jest runs the full command for each mutant. See the
[supported combinations and limits](runner-compatibility.md#plain-jest).

## Jest/Expo example

This example follows the [public Jest/Expo example](../examples/jest-expo/README.md).
The verified route uses Node `>=24.20.0 <25`, Jest 29.7.0, jest-expo 57.0.5 or
57.0.6, Expo 57.0.20, React Native 0.86.3, `@react-native/jest-preset` 0.86.3,
`babel-preset-expo` 57.0.10, React 19.2.3 and TypeScript 6.0.3. The fixture
uses Jest Circus with Babel coverage and a fresh Istanbul JSON report.

Use the fixture's `jest.config.cjs` (`preset: 'jest-expo'`) and
`babel.config.cjs` (`babel-preset-expo`) with this `seshat.json` shape:

```json
{
  "source": {"include": ["src/status.tsx"]},
  "capture": [
    "package.json", "package-lock.json", "tsconfig.json",
    "babel.config.cjs", "jest.config.cjs", "src", "tests", "node_modules"
  ],
  "setups": [{
    "name": "jest-expo",
    "runner": "jest",
    "cwd": ".",
    "timeoutMs": 60000,
    "typecheck": ["node", "node_modules/typescript/bin/tsc", "--project", "tsconfig.json"],
    "test": [
      "node", "node_modules/jest/bin/jest.js", "--config", "jest.config.cjs",
      "--runInBand", "--runTestsByPath", "tests/status.test.tsx",
      "--reporters=default", "--reporters={seshatReporter}", "--env={seshatEnvironment}"
    ],
    "coverage": {
      "command": [
        "node", "node_modules/jest/bin/jest.js", "--config", "jest.config.cjs",
        "--runInBand", "--runTestsByPath", "tests/status.test.tsx",
        "--reporters=default", "--reporters={seshatReporter}", "--env={seshatEnvironment}",
        "--coverage", "--coverageProvider=babel", "--coverageReporters=json",
        "--coverageDirectory=coverage", "--collectCoverageFrom", "src/status.tsx"
      ],
      "report": "coverage/coverage-final.json"
    }
  }]
}
```

Install the fixture dependencies with `npm ci`, then run the fixture from its
directory with the local launcher or native executable. The checked configuration
is also in [examples/jest-expo/seshat.json](../examples/jest-expo/seshat.json).
For the maintainer proof from the repository root, `--tarball` accepts a prepared
native archive and `--cli` accepts an installed native executable:

```sh
node benchmarks/proofs/jest-expo-check.mjs \
  --tarball /absolute/path/to/binary-balance-seshat-linux-x64-0.5.0.tgz
# or:
node benchmarks/proofs/jest-expo-check.mjs \
  --cli /absolute/path/to/node_modules/@binary-balance/seshat-linux-x64/bin/seshat
```

The setup uses `{seshatReporter}` and `{seshatEnvironment}` with the default
`jest-expo` environment, Jest Circus and one Jest project. Its coverage command
uses Babel instrumentation, `--coverageReporters=json` and
`--collectCoverageFrom`, and writes `coverage/coverage-final.json`. Use
`--runInBand` and tune Seshat's top-level `workers` setting instead of enabling
Jest's own parallel execution. Custom Jest runners, environments and projects
are outside this tested setup. See the [Jest/Expo proof workflow](../benchmarks/proofs/README.md#jestexpo-combined-workflow)
for the retained failure controls. The stable field and nullability rules are
in the [report format](report-format.md).

## Vitest

This example follows the [public Vitest example](../examples/vitest/README.md),
which has TypeScript, React TSX, a Fastify route and three Vitest tests. Adjust
the source paths and capture list for your project. Seshat accepts Vitest
`>=5.0.0 <6` with the matching `@vitest/coverage-istanbul` and Node
`>=24.20.0 <25`. The example is locked to Vitest 5.0.0.

Merge these settings into `vitest.config.mjs`:

```js
export default {
  test: {
    runner: process.env.SESHAT_VITEST_RUNNER,
    include: ['tests/stack.test.tsx'],
    coverage: {
      provider: 'istanbul',
      include: ['src/tempo.ts', 'src/view.tsx', 'src/server.ts'],
      reporter: ['json'],
      reportsDirectory: 'coverage',
    },
  },
};
```

Ordinary Vitest runs use its default runner when the environment variable is
absent. Seshat's integration does not compose with another custom runner.

Use this `seshat.json` with the example's package and TypeScript configuration:

```json
{
  "source": {
    "include": ["src/**/*.ts", "src/**/*.tsx"],
    "exclude": ["src/ignored.ts"]
  },
  "capture": [
    "package.json", "package-lock.json", "tsconfig.json", "vitest.config.mjs",
    "src", "tests", "node_modules"
  ],
  "workers": 1,
  "setups": [
    {
      "name": "vitest",
      "runner": "vitest",
      "cwd": ".",
      "timeoutMs": 30000,
      "typecheck": ["node", "node_modules/typescript/bin/tsc", "--project", "tsconfig.json"],
      "test": [
        "node", "node_modules/vitest/vitest.mjs", "run", "--config", "vitest.config.mjs",
        "--maxWorkers=1", "--no-file-parallelism", "--maxConcurrency=1",
        "--reporter=default", "--reporter={seshatReporter}"
      ],
      "coverage": {
        "command": [
          "node", "node_modules/vitest/vitest.mjs", "run", "--config", "vitest.config.mjs",
          "--maxWorkers=1", "--no-file-parallelism", "--maxConcurrency=1",
          "--reporter=default", "--reporter={seshatReporter}", "--coverage"
        ],
        "report": "coverage/coverage-final.json"
      }
    }
  ]
}
```

Install your project's dependencies before running Seshat. The complete checked
configuration is in [examples/vitest/seshat.json](../examples/vitest/seshat.json).
The coverage command uses the Istanbul provider, writes JSON to
`coverage/coverage-final.json`, and passes `{seshatReporter}`. The [report format](report-format.md)
defines the stable result fields.

### Vitest browser mode

Browser mode is available from 0.18.0. Use the Vitest
`seshat.json` above, adjusting source and test paths to your browser project,
and merge this into `vitest.config.mjs`:

```js
import {playwright} from '@vitest/browser-playwright';

export default {
  plugins: [process.env.SESHAT_VITEST_BROWSER
    && import(process.env.SESHAT_VITEST_BROWSER).then(m => m.default)],
  test: {
    include: ['tests/**/*.test.ts', 'tests/**/*.test.tsx'],
    browser: {
      enabled: true,
      headless: true,
      provider: playwright(),
      instances: [{browser: 'chromium'}],
    },
    coverage: {
      provider: 'istanbul',
      include: ['src/**/*.ts', 'src/**/*.tsx'],
      reporter: ['json'],
      reportsDirectory: 'coverage',
    },
  },
};
```

Install matching Vitest 5 versions of `vitest`, `@vitest/browser-playwright`
and `@vitest/coverage-istanbul`, plus `playwright`, in the project. Install
the browser on the assessment host before running Seshat:

```sh
npx playwright install chromium-headless-shell
```

For Firefox, set the single instance to `{browser: 'firefox'}` and run
`npx playwright install firefox`. Linux hosts also need Playwright's system
dependencies; use `playwright install --with-deps` where appropriate.

Keep `{seshatReporter}` in both test and coverage commands. The plugin adds
the browser evidence setup file, execution identity and Vite file access;
it does nothing outside Seshat. Existing setup files still run. Browser mode
ignores `test.runner`, so setting only `SESHAT_VITEST_RUNNER` is insufficient.
Capture the config, sources, tests and installed dependencies as above.

The plugin also gives each job's Vitest browser server a free port that the
operating system picks, in place of Vitest's fixed default, 63315. Windows
reserves port ranges that differ between machines and refuses to open a port
inside one, which stops Vitest before any test runs. To use a port of your
own, set `test.api.port` in the Vitest config or pass `--api.port`; Seshat
keeps it. If the system refuses the port, the baseline fails and its output
names the port and says what to set.

Use one browser instance, default isolation and source replacement. Browser
mutants run the full test command. See the
[supported combinations and limits](runner-compatibility.md#vitest-browser-mode),
including warnings for unverified setups and the connection retry.

Keep the default one Seshat worker until you measure your project. Each job
starts fresh Vitest and browser processes. The
[cost measurements](research/vitest-browser-cost.md) support retaining the
existing cache layout and worker default; disabling failure screenshots or
adding a worker gave only modest gains on the measured fixture. You can set
`browser.screenshotFailures: false` if you do not need those images. Each job
attempt gets a private temporary directory, removed after shutdown; tools
that use temporary caches may therefore start cold.

## Source and capture

`source.include` and optional `source.exclude` select the files to assess. Both
CRAP and mutation testing use that scope, and reports list the resolved files.
Patterns use `/` separators and are relative to the project root. Matching is
case-sensitive on Unix and case-insensitive on Windows. `*` matches within a
directory and `**` spans directories. Brace expansion and leading `!` are not
supported; use separate patterns and the `exclude` array.

Each include must match a file. Selected files must be regular UTF-8 TypeScript
or TSX files, including `.mts` and `.cts`. Exclude declaration files and tests
explicitly. An exclusion cannot leave the source scope empty. Source discovery
skips `.git`, `node_modules` and directory symlinks. Source discovery and capture
exclude every ASCII case variant of `.git`, including `.GIT`, even when the
filesystem treats those as distinct directories. Traversal uses an explicit list
of pending paths, so directory depth does not grow the Rust call stack. The
filesystem's path limits still apply; unreadable paths fail the capture.

Filesystem paths used by capture and coverage reports must be valid Unicode.
Non-UTF-8 Unix names and unpaired Windows surrogates fail explicitly; Seshat does
not replace invalid characters in source identities. This includes the project
and scratch directory paths. On Windows, literal paths must also work without a
verbatim prefix. Reserved device names such as `NUL.ts`, trailing spaces or dots,
and alternate data streams are rejected, even if a verbatim path can create them.
See Microsoft's [Windows naming rules](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file).

`capture` lists literal files and directories needed to run tests. It is not a
list of globs. Include the selected source, tests, configuration, generated inputs
and installed dependencies. Missing, overlapping or duplicate entries are errors.
Selected source omitted from capture is also an error.

For npm workspaces, capture the relevant package directories and both root and
workspace-local dependencies. Workspace links must point to captured inputs;
external, dangling and cyclic links are rejected. Internal links are rewritten
into the execution copy, and hard-linked inputs become independent copies.

Captures use exclusive directory creation, so a name collision fails without
adopting or deleting the existing directory. Unix capture directories use mode
`0700`. Windows captures inherit the scratch parent's ACL; Seshat does not make
that ACL private. Choose a scratch directory accessible only to the intended
users. Denied directory creation fails the capture. See Microsoft's
[file access rules](https://learn.microsoft.com/en-us/windows/win32/fileio/file-security-and-access-rights).

Use trusted projects and keep their inputs unchanged while Seshat captures them.
Capture and configuration reads, source verification and mutation writes use
checked file handles. Unix opens each path component without following links;
Windows holds directory handles against rename or replacement. Mutation writes
check the opened file's link count before truncating it. A replacement can fail
an operation or leave it using the original opened file.

These checks do not create an atomic snapshot or a sandbox. Concurrent byte
edits, directory moves and new hard links after validation remain unsupported.
On Windows, concurrent changes to a directory's reparse metadata in place are
also unsupported. Seshat does not guard against that case. Test commands must
remain trusted and must not change selected source or its directory structure.
See the [controlled swap regressions](../benchmarks/proofs/README.md#capture-and-restoration-path-swaps)
for the checked cases and limits.

After a run, inspect the resolved scope before interpreting a score:

```sh
node -e "const r=JSON.parse(require('node:fs').readFileSync('seshat-report.json','utf8')); console.log(r.scope.files)"
```

In PowerShell:

```powershell
$report = Get-Content .\seshat-report.json -Raw | ConvertFrom-Json
$report.scope.files
```

The Node example resolves to `src/rules.ts` after excluding
`src/ignored.ts`. The workspace example resolves files under both `src` and
`packages/rules`; see [examples/node/seshat.json](../examples/node/seshat.json)
and [examples/workspaces/seshat.json](../examples/workspaces/seshat.json).

## Test setups

Each setup has a unique `name`, a `runner` of `node`, `jest` or `vitest`, and a
project-relative `cwd`. Commands are argument arrays, not shell expressions.
`timeoutMs` defaults to 30,000 and caps each job separately. Mutant jobs can
stop sooner, at the [mutant time limit](#mutant-time-limits).
On Windows, `.cmd` and `.bat` programs use `cmd.exe` with argument escaping.

Commands run trusted project code with the invoking process's environment.
Seshat removes inherited `NODE_OPTIONS` and `NODE_PATH`, resets its own
runner-evidence variables and sets the captured working directory. Other
variables, including credentials and service configuration, remain inherited.
Source copies and process cleanup do not restrict access to those credentials,
the host filesystem or external services. Use an environment appropriate for
the project's commands. See the [capture boundaries](#source-and-capture),
[process cleanup limits](../benchmarks/proofs/README.md#cancellation-and-process-cleanup)
and [Windows process ownership](windows-package.md#primary-thread-ownership).

`test` and `coverage.command` must contain the program followed by its argument
array. `coverage.report` resolves from the setup's `cwd`, where the coverage
command runs. For example, `"cwd": "packages/app"` with
`"report": "coverage/coverage-final.json"` reads
`packages/app/coverage/coverage-final.json` relative to the project root.
Report paths cannot contain `..`; configure the coverage command to write
inside its setup directory. Each setup must resolve to a different report
destination.

`typecheck` is an optional argument array for `crap` but is required in every
setup for `check` and `mutate`. These mode requirements are checked before
Seshat walks or copies the configured inputs.

`check` and `mutate` require a `typecheck` in every setup and passing original
test baselines. `crap` runs a configured typecheck when present, followed by its
baseline and fresh coverage. All three commands collect fresh coverage.
`mutate` needs statement coverage to skip unexecuted functions during extreme
mutation; it still does not evaluate `maxCrap` thresholds.

When `typecheck` runs `typescript/bin/tsc` or `typescript/lib/tsc.js` directly,
with TypeScript `>=5.0 <7.0` and without `noCheck`, the compiler findings helper
already builds and checks the same TypeScript program. `tsc` does not run again
when all of these hold:

- After the script, the command holds no argument other than `--noEmit` and a
  project argument, `--project <path>` or `-p <path>`, spelled exactly so. Any
  other argument runs `tsc`, however harmless: `tsc` validates, writes or
  exits under some options, and Seshat does not try to tell which.
- The effective options set `noEmit` and none of `incremental`, `composite`,
  `tsBuildInfoFile`, `generateTrace` or `watch`. `tsc` writes build
  information for an incremental or composite project even under `noEmit`,
  `tsBuildInfoFile` selects where that goes, and `generateTrace` writes trace
  files.
- The helper's program has no diagnostics.
- TypeScript did not look for an existing file outside the copy, such as a
  type package or a `paths` target. The helper reads only captured files and
  the TypeScript package, so `tsc` could read what the helper could not.
- `check` or `mutate` is not typechecking the setup's mutants; see
  [`typecheckMutants`](#typecheck-mutants).

Otherwise `tsc` always runs.

Tests must be deterministic. Each required baseline runs once; Seshat does not
repeat baselines to detect test instability or rerun killed mutants to confirm
their failures. A flaky test can kill a mutant by chance, changing the score
between otherwise identical runs. Fix intermittent failures before interpreting
mutation scores. A selected test run may fall back to the full command when its
test identities do not match, but that check does not detect flakiness.

`check` and `mutate` replace each eligible function body once before operator
mutation. Functions explicitly returning `void`, using a `void` expression or
without a return expression get an empty body; other functions get
the undefined value with `return void 0`, avoiding a shadowed `undefined`.
Nested functions' returns belong to their own
bodies. These replacements are not typechecked. Empty functions, constructors,
accessors, generators, implicit scopes and reliably zero-covered functions are
skipped. A surviving replacement with reliable positive statement coverage
marks the function `pseudoTested: true`. A killed replacement marks it false;
unresolved executions or unknown coverage leave the flag null. Counts and
execution evidence appear in `pseudoTesting`, separately from operator scores.

### Mutant time limits

Each mutant job, in both the extreme and operator phases, stops at its setup's
mutant limit:

```text
min(timeoutMs, max(slowest baseline × mutantTimeoutFactor, mutantTimeoutMinMs))
```

The slowest baseline is the longest of the setup's original baseline and its
worker baselines, measured once before the extreme phase. With
`--experimental-switching`, the prepared baselines run later and do not affect
it. Typecheck, baseline and coverage jobs keep `timeoutMs`.

Two optional per-setup settings adjust the limit. `mutantTimeoutFactor`
defaults to 5 and must be a positive number. `mutantTimeoutMinMs` defaults to
30,000 and must be a positive integer. With the default `timeoutMs`, every
mutant limit stays 30,000. A setup that raises `timeoutMs` waits less for each
hanging mutant: with `"timeoutMs": 60000` and a 4-second suite, a hanging
mutant stops at 30 s instead of 60 s. A slow mutant that would have finished
within `timeoutMs` stops there too. To keep the full wait, set
`mutantTimeoutMinMs` to the `timeoutMs` value.

Lower settings end hanging mutants sooner, but a slow mutant that would have
finished then stays unresolved as `timed-out`, or counts as detected under
`countTimeoutsAsKilled`. Reports record each setup's limit in
`result.setups[].mutantTimeoutMs`, and the terminal report shows it next to
each mutant that reached it; see the
[report format](report-format.md#setup-jobs-and-evidence).

With [`countTimeoutsAsKilled`](#count-timeouts-as-detected), a mutant job that
reaches this limit and stops cleanly counts as detected. That needs `timeoutMs`
at or above `max(slowest baseline × mutantTimeoutFactor, mutantTimeoutMinMs)`;
a deadline set by a lower `timeoutMs` does not count. In a setup that raised
`timeoutMs`, a slow test whose runner timeout used to fire first and count can
now reach the lower mutant limit first. That deadline still counts when it
stops cleanly.

### Typecheck mutants

By default, only the original source is typechecked. An operator mutant
TypeScript would reject, such as `user?.name` becoming `user .name` under
`strictNullChecks`, still runs and counts as killed or survived. A kill proves
little, because such a change could never ship. A survivor still shows an
untested path, here the `undefined` case.

Set `"typecheckMutants": true` in a setup to run its `typecheck` command
against each operator mutant before any tests.

A non-zero exit without an execution error gives the `compile-error` verdict.
The mutant's tests do not run, and it is left out of the score. Timeouts,
cancellation and commands that fail to run remain unresolved, as for test jobs.
The `typecheck` command itself always runs on the original first, and each
additional worker first typechecks its unchanged copy, so a rejection is
attributable to the mutant. The setting requires `typecheck`, applies only to
operator mutants and is
rejected with `--experimental-switching`, whose prepared source holds every
mutant at once. Extreme mutants are never typechecked: most body replacements
would not match the declared return type, so checking them would hide
pseudo-tested functions.

Each checked mutant adds one full typecheck job, limited by `timeoutMs`.
On the public examples with TypeScript 6.0.3, a typecheck took about 0.6 s
(Node), 1.1 s (Jest/Expo) and 1.8 s (Vitest), against median mutant test
times of 0.17 s, 1.7 s and 0.83 s. Type-valid mutants therefore take about
1.7 to 4.6 times as long; rejected mutants skip their tests. `tsc --incremental`
saved no measurable time. See the
[measurements](research/typecheck-mutants.md).

### Mutation operators

The optional top-level `mutationOperators` array selects operator families:

```json
"mutationOperators": ["comparison", "logical", "arithmetic", "boolean", "statement", "optional"]
```

Omitting it enables all six families. Use `["comparison"]` to retain the
comparison-only scope of 0.4.0, or `[]` to run extreme mutation without operator
mutants. Unknown names, duplicate names and non-array values fail before capture.
Selection does not change source coverage, complexity or extreme mutation.
Use `["comparison", "logical", "arithmetic"]` to retain the scope of 0.5.0
and 0.6.0.
Use `["comparison", "logical", "arithmetic", "boolean"]` to retain the scope
of 0.7.0. Use `["comparison", "logical", "arithmetic", "boolean", "statement"]`
to retain the scope of 0.8.x.

| Family | Replacements |
| --- | --- |
| `comparison` | `<` to `<=` or `>=`; `<=` to `<` or `>`; `>` to `>=` or `<=`; `>=` to `>` or `<`; `==`/`!=` and `===`/`!==` swaps. |
| `logical` | `&&`/`||` swaps. Operand grouping is preserved with parentheses. |
| `arithmetic` | Binary `+`/`-` and `*`/`/` swaps. |
| `boolean` | Runtime `true`/`false` swaps and prefix `!expression` to `(expression)`. |
| `statement` | Expression statements and bare `return` statements to `;` in eligible functions. |
| `optional` | Remove one runtime `?.` segment, or replace `left ?? right` with `(left) \|\| (right)`. |

Expression rewrites exclude unary signs, increments, assignments and
operators in comments, strings or type syntax. Every family excludes
declaration-only code, such as `declare` blocks and `.d.ts` files, because it
emits no JavaScript. Arithmetic preserves JavaScript's coercion and BigInt
rules; a mutation can therefore change string concatenation or throw.
As in Stryker, arithmetic sites with a string or template literal operand are
excluded: `'total: ' + n` would become `NaN`, which any check of the result
kills. The left operand's right side also counts, so `a + 'x' + b` is excluded,
but the outer `+` in `'a' + b + c` is still mutated.
Logical mutations preserve short-circuiting and return operand values.
Removing `!` also removes its boolean conversion, so `!7` becomes `(7)`.
Nested negations have one candidate per prefix. Type-level boolean literals,
non-runtime property keys and TypeScript postfix non-null assertions are excluded.
JSX expression values are eligible; bare JSX attributes have no literal to flip.
Generated parentheses preserve statement boundaries when semicolons are omitted.

Optional mutations remove one optional member or call segment at a time. Static
members replace `?.` with ` .`, separating numeric literals; computed members
and calls replace it with two spaces. Remaining chain segments keep their
short-circuit behavior and method calls retain their receiver. Nullish defaults
become logical OR, with operands and the whole expression grouped. This makes
`0`, `false`, `""`, `NaN` and `0n` select the default as well as nullish values.
Neither transformation repeats evaluation of a receiver, key, callee or operand.
Removing `eval?.()` makes the call direct, which can change its scope.
Nested chains, generic calls, defaults containing `??`, class fields and TSX
expressions qualify. Optional type members, optional private fields rejected by
TypeScript, declaration-only syntax, `??=` and defaults without `??` are excluded.
See the [optional/nullish evidence](research/optional-mutations.md) for the exact
forms, switching exclusions, hand-checked examples and added test-job cost.

Statement removal selects whole expression statements, including assignments,
updates, calls, `await` and `yield`, and bare returns in explicit functions.
Async functions, generators and async generators qualify, including async arrows
and async/generator methods. Removal skips the expression's evaluation or the
return's early exit.
Replacing the complete AST statement with `;` preserves unbraced control-flow
bodies, labels, adjacent statements and barriers before later string literals.
Directives, declarations, blocks, control-flow targets and `return value` are
excluded. This also excludes `return void work()`, preserving its operand.

Module-level and static-block statements and constructors are excluded.
Nested functions qualify independently.
Any candidate containing a `super()` call is excluded, including calls inside
nested arrows. Ordinary `super.method()` calls in eligible methods remain
eligible. Removing an ordinary call can still remove asynchronous work it starts.
Removing an awaited call skips its work and suspension; removing `yield` or
`yield*` skips the yielded value or delegated iteration. These changes can alter
execution order and generator cleanup, just as a removed bare return can expose
later code. Generator bodies remain excluded from the separate extreme phase.
See the [statement evidence](research/statement-mutations.md) for fixed examples,
exclusions and added test-job cost.

The mutation score includes all selected operator families. Adding families
can change the score and adds one test job per setup per new mutant.
JSON reports retain `enabledOperators`, each outcome's `kind`, and `perOperator`
eligible/excluded site counts, planned/completed mutant counts, job counts and
cumulative execution time. The terminal report prints each original operator's
counts, including operators whose discovered sites are all excluded. Surviving
mutants are not proof of equivalence. See the
[operator fixture evidence](research/mutation-operators.md).

### Equivalent mutant declarations

Some mutants cannot be killed: the change behaves like the original for every
value that can reach it. Declare such a mutant with a block comment directly
before its mutation token, so it does not lower the mutation score:

```ts
const confidence = row.confidence
  /* seshat-equivalent ?? -> ||: value is 1–5 or null */ ?? undefined;
```

The comment starts `seshat-equivalent`, then gives the original and replacement
labels exactly as mutant reports show them, `->`, a colon and a non-empty
reason. Only whitespace may separate the comment from the token. For statement
removal, place it before the whole statement and use `expression-statement -> ;`
or `return -> ;`. Write an empty replacement, such as `! -> ""`, as `""`.

A declaration covers one replacement at one site. Other replacements at that
site, and other sites on the same line, stay undeclared. To declare several
replacements at one site, put their declarations next to each other before the
token; adjacent declarations share it:

```ts
const later = start /* seshat-equivalent < -> <=: first reason */
  /* seshat-equivalent < -> >=: second reason */ < end;
```

Declarations apply to operator mutants only, never to extreme mutations.
Seshat checks every declaration before running any job, including in `crap`.
A malformed declaration, a line comment, a duplicate, or one with no eligible
mutant of that original and replacement after it makes the source an input
error, as a parse error does. Seshat then runs no compiler findings helper,
typecheck, baseline or coverage job, so no source gets CRAP results and the
run is incomplete.
A comment starting `/**` is not a declaration. Declarations are checked
whether or not their family is enabled; a valid declaration for a disabled
family is `inactive`.

A declared mutant runs like any other, in both mutation strategies, with the
same baselines, selection and evidence. A setup whose coverage shows it never
reaches the mutant's source still runs the full test command for it, because a
declaration is a claim to check, not a reason to skip.

- If the tests pass, the mutant is `equivalent`. It counts as resolved and is
  left out of the score.
- If the tests fail, the mutant stays `killed` and counts normally. The
  declaration is reported `stale`. A stale declaration does not fail the run.
- A timeout, including one counted by `countTimeoutsAsKilled`, an execution
  error, cancellation or a missing run keeps its usual verdict and scoring. The
  declaration stays `unresolved`.

Seshat does not prove equivalence; the reason is the project's. Reports show
each declaration's location, reason and status. See the
[report format](report-format.md#equivalent-mutant-declarations).

### Mutation execution

Every mutant is assessed across all configured setups. Each baseline and mutant
job starts a fresh test process. There is no persistent test-process reuse or
cross-run verdict caching.

Whole-test-file selection is enabled by default. Set top-level
`"testSelection": false` to restore the full test command for every mutant.
Original, worker and inactive switching baselines always run the full command.

Selection supports these verified routes:

- Direct Vitest 5 `run` commands with the Seshat runner, isolated Node workers
  and Istanbul coverage.
- Direct Jest 29.7.0 commands with jest-expo 57.0.5 or 57.0.6, the Seshat Expo
  environment, one project, Babel coverage and babel-jest 29.7.0 transforms.
  Serial files and process workers are supported. Concurrent test bodies,
  custom environments/transforms, global setup/teardown, V8 coverage and worker
  threads retain full commands. Plain Jest support remains separate.
- Direct Node 24 `--test` commands (>=24.20.0 <25) with process isolation and
  the [Istanbul collector recipe](../benchmarks/proofs/collect-node.mjs).
  The collector must preserve Seshat's managed `NODE_OPTIONS` imports and set
  `SESHAT_NODE_ISTANBUL=1` on its test processes, as the supplied recipe does. Concurrent
  files and test bodies are supported; skipped/todo workloads and changes to
  the observed process exit boundary retain full commands. If a test launches
  another Node process that resolves an assessed source or starts a worker
  thread, Seshat uses the full command because the subprocess has no test-file
  attribution. Keep the managed environment and preloads in those processes or
  disable test selection.
  Coverage of code that runs in a worker thread is not collected, with or
  without test selection: the recipe can lose a worker's counters, so code
  that only a worker runs can be reported as uncovered and is then not
  pseudo-tested. With selection on, a test file that starts a worker thread
  fails the coverage job with `worker-coverage-unsupported`, because lost
  counters could select the wrong tests. Seshat prints the error under the
  setup. Setting `"testSelection": false` removes the error, not the coverage
  limit. The thread Node starts for `module.register()` hooks is exempt.
  Seshat observes worker starts from the test's main thread, and from a
  forked process, only after its own preload has loaded there. A worker
  started inside a `module.register()` hook thread, or by a `--require`
  script that runs before Seshat's preload, is detected only if that worker
  itself gets as far as running Seshat's preload. One that ends first, runs
  without the managed environment or is a classic `eval` worker does not.
  A killing test can then be left out, so the score can read too low, never
  too high. Set `"testSelection": false` for a project that starts workers
  there.

It selects every test file that executes any code in the mutated source file,
including file hooks. This is a conservative superset of the files covering
the exact mutant. Each chosen file retains its tests, hooks and configured
test order. Command wrappers and unverified configurations retain full commands.
A direct command's program name (`node`, `nodejs`, `jest` or `vitest`) is
matched ignoring case and one `.exe` suffix, as for run diagnostics and
compiler findings.

Vitest selected commands accept `--config`, `--reporter`, `--exclude`, `--maxWorkers`,
`--maxConcurrency`, `--pool`, `--testTimeout` and `--hookTimeout`, with a separate
value or `=value`. They also accept the flags `--no-file-parallelism`,
`--no-color` and `--isolate`. Existing positional file filters are replaced by
the selected files; the accepted options and their values are preserved.
Other options use the full command. Seshat reports a setup-wide fallback once
in human output, with its reason and any rejected option. JSON records the same
status in `result.setups[].selection`.

Jest accepts `--config`, `--env`, `--testEnvironment`, `--reporters`,
`--maxWorkers`, `--maxConcurrency` and `--testTimeout`, plus `--runInBand`,
`--runTestsByPath`, `--no-cache`, `--no-colors` and `--ci`. Seshat uses
`--runTestsByPath` with absolute paths for exact file filtering. Node accepts
`--test-concurrency`, `--test-timeout`, `--test-reporter` and
`--test-reporter-destination`. Value options accept separate values or `=value`.
Name filters, sharding, watch modes and other unsupported options use full runs.

Raw coverage identities must match assessed sources exactly. Additional
instrumented sources, query imports and other unverified remapping use full runs.
The Node recipe instruments query/fragment URL variants under the original
source path, but revokes selection for that run. Such imports cannot masquerade
as unexecuted sources or justify zero-coverage skips.
If a setup reports `attribution-unavailable`, check that
Vitest's `coverage.include` instruments only the sources Seshat assesses.
For Jest, set `collectCoverageFrom` to those sources. Jest and Node observe
counter changes from before instrumented imports through cleanup; reset,
replacement, deletion and incomplete lifecycle evidence disable attribution.
See the [Jest/Node selection evidence](research/jest-node-selection.md).

The runner adapters record the tests each job ran in a file of their own,
beside the job's receipt, so a large suite cannot make a verdict unreadable.
Seshat reads up to 32 MiB of this test evidence per job, which holds roughly
200,000 tests at about 150 bytes each. Above that, or when one test file's own
evidence is over the limit, the setup's selection is `unavailable` with reason
`test-evidence-too-large` and every mutant runs the full command. Verdicts are
unaffected.

Selection requires matching baseline and coverage test identities, complete
file attribution and supported command arguments. Module-level mutants and
sources whose functions execute during module loading use full commands.
A mutant in a wholly ignored function also uses the full command
(`coverage-suppressed`). The missing entry counter cannot prove which tests
called it. Other functions in the same source remain eligible for selection.
Missing or ambiguous attribution also uses full commands. After a selected job,
Seshat verifies the executed test identities against the baseline. If a completed
test run executed a different workload, it reruns the full command and retains
the first attempt. Empty selected runs and infrastructure failures never become
passing evidence.

A setup skips a mutant's job only when it proves complete, reliable zero
coverage of the mutant's source. That setup counts as passed. A mutant skipped
by every setup is reported as survived without coverage. Declared equivalent
mutants are never skipped this way.
Unknown coverage cannot justify skipping. The existing zero-coverage skip rule
for extreme mutations remains in effect.

Tests must run independently across files. State or ordering dependencies between
files can change verdicts when other files are omitted. Disable selection for
such suites. Matched proof fixtures cannot establish independence for every
consumer project. Reports retain the selection, the baseline and coverage
jobs' executed-test evidence and the fallback reasons; see the
[report format](report-format.md#mutation-assessment).

A mutant job that reaches its mutant limit allows later setups and mutants to
run when its process tree was stopped, cleanup succeeded and captured inputs are
unchanged. The timeout stays unresolved unless
[`countTimeoutsAsKilled`](#count-timeouts-as-detected) counts it. Failed
termination, pipe errors or unsafe cleanup still stop later mutants. Original
and worker baselines must pass, so a deadline there prevents mutation work.
A selected test job that reaches its deadline is retained without a full-command
retry.

A runner-reported test timeout can allow scheduling to continue when the command
exits `1` within its mutant limit, its complete receipt has valid test counts
and no execution errors, and cleanup succeeds. Later extreme and operator
mutants still run. A timeout receipt with additional errors still stops
scheduling.

A complete Jest receipt with exit `1`, valid counts, failed tests and no test
timeouts can count as a kill when every reported error is attributed to a
failing test's `beforeEach` or `afterEach` hook. Testing Library's automatic
cleanup is covered. Suite-hook, file-load and infrastructure errors, and errors
outside any test, remain execution errors. See the
[receipt and verdict rules](report-format.md#setup-jobs-and-evidence).
Original and worker baselines must pass before any mutants run.

After a mutant's runner crash or missing, invalid or unattributed receipt,
Seshat continues through later setups and mutants when the managed command has
ended, cleanup succeeded and captured inputs are unchanged. The execution error
remains unresolved. It does not trigger a full-command retry of a selected run.
Command-start or supervision failures, pipe errors, cleanup failures and source
preparation or restoration failures still stop later mutants.
Other setups for the current mutant can still run. Failed cleanup and
cancellation stop its remaining setups immediately.

### Count timeouts as detected

The top-level `"countTimeoutsAsKilled": true` setting opts in to counting clean
mutant timeouts as detected. It defaults to `false`. Non-boolean values are
rejected. Scheduling is unchanged. Two kinds of timeout qualify:

* A runner-reported test timeout with `testTimedOut: true`, `timedOut: false`,
  exit `1`, a complete receipt with valid non-negative integer `passed` and
  `failed` counts, zero receipt `errors`, and successful cleanup. Additional
  errors, including attributed Jest test-hook errors, disqualify it.
* A job deadline (`timedOut: true`) at the setup's
  [mutant limit](#mutant-time-limits), when Seshat ended the whole process tree
  without cancellation, pipe, supervision or source errors and cleanup
  succeeded. The receipt conditions above do not apply to a deadline. If
  `timeoutMs` is below the derived limit, it stops the job first and the
  deadline does not count.

A synchronous endless loop can end only at a job deadline, because the
runner's own test timer cannot fire while the loop blocks it. A mutant that
reaches its limit ran at least `mutantTimeoutFactor` times as long as the
slowest baseline, and at least `mutantTimeoutMinMs`. Opting in accepts that a
slow mutant that would have survived can count as detected, more often if
these settings are lowered. To give slow mutants longer, raise
`mutantTimeoutMinMs` and `timeoutMs` together.

Every configured setup must pass, fail or have a qualifying timeout. An
execution error, cancellation, other timeout or missing setup keeps that mutant
unresolved. Original and worker baselines must still pass, and baseline and
coverage deadlines never count.

The same policy applies to extreme mutants. A qualifying extreme timeout marks
a covered function as checked rather than pseudo-tested. Counted timeouts do
not themselves make the run incomplete or return exit `2`, and a complete score
can pass `minMutationScore`. The operator score is
`(killed + countedTimeouts) × 100 / (killed + countedTimeouts + survived)`.

Reports retain `timed-out` verdicts, raw timeout counts and `testTimedOut`
evidence. `countedTimeouts` reports detected timeouts separately from `killed`,
and each outcome has `countedAsKilled`. The terminal report distinguishes
counted and unresolved timeouts. See the
[report fields](report-format.md#mutation-assessment). When `timeoutMs` stopped
a mutant job before the derived limit, the terminal report says so once for
that setup:

```text
  Job deadlines not counted: timeoutMs 30000 is below the mutant limit 61000; set timeoutMs to at least 61000.
```

It prints nothing in advance, because the limit follows each run's measured
baseline.

With the setting omitted or `false`, all timeouts remain unresolved, withhold
the affected final score, return exit `2` and prevent a mutation-score threshold
from passing. Prefer tests that fail explicitly when awaited work never
settles, so a timeout is a diagnostic rather than the only evidence that
behaviour changed.

### Mutation strategies

Vitest browser setups support source replacement only. Do not pass
`--experimental-switching`; the browser adapter cannot supply its active
mutant identity, so the run remains incomplete.

`check` and `mutate` use source replacement by default. Pass
`--experimental-switching` to use the bounded helper-based switching experiment.
The option is rejected by `crap`. Seshat completes the original typechecks and
baselines and coverage first. Extreme mutations use source replacement, including
when switching is requested. Seshat then prepares every selected source for
operator switching in the captured copy. It runs an inactive prepared baseline on the primary
copy and each mutation worker before scheduling mutants. Prepared baseline rows,
their job count and preparation timings are retained in the JSON mutation report.
Switching does not typecheck transformed helpers. Helper wrapping can lose
TypeScript narrowing and can change reflection or source-text observations; verify
the result against replacement for the project before relying on it.
The switching helper reads `globalThis.process.env` and uses `Error` for
diagnostics. Preparation rejects modules that bind either `globalThis` or
`Error` at module scope. This includes ordinary functions declared in blocks
when the file could run as non-strict CommonJS and hoist the binding.
If the module format is ambiguous after type stripping, Seshat assumes
the binding could be hoisted. Use source replacement for these modules.
Logical, boolean and nullish switching use inline conditional arms to retain lazy
evaluation and the surrounding `await`, `yield` and direct `eval` context. Nested arms duplicate
source text. If a rendered body exceeds 8 MiB, preparation fails explicitly
and no complete mutation score is reported; use source replacement instead.
Optional-chain switching selects complete chain alternatives so a conditional
wrapper does not end short-circuiting partway through a chain. Preparation
rejects a selected chain used directly as an outer call or tagged-template
target, or a `delete` operand, including through erased TypeScript wrappers.
Conditional arms cannot retain the reference those contexts require. Use
replacement for these forms. The whole run remains incomplete with no score;
candidates are never silently dropped.
Statement switching guards the original statement inside a block. The block
preserves dangling `else` binding and labels; nested candidates retain their
own IDs and execute in the existing function scope.
Removing `!` can expose an operand reference that an inline arm cannot preserve.
Switching rejects selected negations in call, optional-call or tagged-template
targets and `typeof`/`delete` operands when they expose references, including
through erased TypeScript wrappers. Use source replacement for these forms.
Preparation fails with an incomplete report and withheld score; it does not
silently omit mutants. Ordinary `!object.method()` and `!eval(...)` remain
supported because the call stays inside the operand.

`{seshatReporter}` is replaced with the private reporter for that runner.
`{seshatReporter}` and `{seshatEnvironment}` are supported only in command
arguments; the first array element names the program and rejects either
placeholder. Commands remain argument arrays. Node
commands use `--test-reporter={seshatReporter}`. The bounded Node coverage
collectors in [examples/node/collect-node.mjs](../examples/node/collect-node.mjs)
and [examples/workspaces/collect-node.mjs](../examples/workspaces/collect-node.mjs)
are checked-in example adapters, not general collectors shipped in the npm
package. They instrument original TypeScript ESM sources with Istanbul and let
Node's built-in test runner strip types, preserving multiline branch positions.
They require Node `>=24.20.0 <25` and erasable TypeScript syntax. See the
[Node example](../examples/node/README.md) for compatibility limits.

The Jest integration uses `{seshatReporter}` plus
`--env={seshatEnvironment}`. Its environment wraps the resolved node or jsdom
29.7.0 environment for plain Jest, or the default `jest-expo` preset environment.
It is limited to Jest Circus and one Jest project per setup.
Arbitrary Jest environments are not supported. The pinned Expo
public fixture and its installed-command controls are documented in the
[Jest/Expo proof workflow](../benchmarks/proofs/README.md#jestexpo-combined-workflow);
other runner versions and configurations remain unverified.

The checked Vitest configuration uses `SESHAT_VITEST_RUNNER` as its
`test.runner` value. Keep `--reporter={seshatReporter}` in both the test and
coverage commands, and keep `--maxWorkers`, `--no-file-parallelism` and
`--maxConcurrency` bounded as shown in the [Vitest example](../examples/vitest/seshat.json).

## Coverage

CRAP uses the fraction of recorded branch outcomes taken within each function.
When the provider records no branches for a function, it uses that function's
statement coverage. Statement coverage stays in the report for reference.
There is no configuration switch for the coverage input.

`check` and `crap` run the configured coverage command, remove its previous output
and consume the fresh full Istanbul JSON. A summary-only report is insufficient.
Locations must refer to original TypeScript source. Include unimported files so
that the provider supplies real zero counters rather than omitting them. The
report path must be a project-relative regular-file destination outside the
selected source files. Seshat removes a stale report in its execution copy and
requires the coverage command to create a fresh one.

The verified coverage routes are Node with the checked-in Istanbul statement
adapter, plain Jest or Jest/Expo with Babel coverage, and Vitest with its Istanbul provider.
Coverage tools remain project dependencies. c8's line counters do not provide
the required statement measurement. Vitest's V8 provider has a known ambiguous
same-line function mapping that Seshat rejects.

Source line positions support LF and CRLF endings and UTF-16 columns. Sources
containing lone CR, U+2028 or U+2029 separators produce incomplete coverage with
a diagnostic and no coverage or CRAP scores. The load-failure observer likewise
withholds location-based evidence for these sources.

Reports must include `statementMap` and `s`, plus `branchMap` and `b` for branch
locations and their outcome counters. An empty branch map is valid; missing
branch data is unknown. The recorded branch kinds depend on the provider and
its transforms, so even 100% branch coverage does not prove all paths were tested.

Reports from multiple setups merge statement hits when source and statement
mappings agree. Branch hits combine for compatible outcomes. Unreliable branch
data leaves affected CRAP unknown while retaining independent statement coverage
and unaffected function scores. A shared JSON format alone does not establish
compatibility. Coverage attribution problems keep the assessment incomplete,
but passing original checks still allow mutations to run. Failed original jobs
and invalid coverage files stop mutations.
Missing counters and ambiguous mappings make the run incomplete. Valid counters
showing zero execution are measured 0% coverage. Functions verified to have no
executable body or parameter work have not-applicable coverage and CRAP. Class
initialisers and static blocks retain complexity results but are outside CRAP
scoring. Unknown and not-applicable rows do not become passing numbers.

### Coverage suppression hints

Seshat recognises whole-function `/* istanbul ignore next */` hints and
`/* istanbul ignore file */`. A whole-function hint also applies to functions
inside an ignored declaration or class declaration, including methods and object
getters/setters. These functions report
`status: "suppressed"`, with null coverage and CRAP, and do not make the assessment
incomplete solely because their counters are absent. A file-level hint may
omit the source from the report entirely. Original coverage jobs must still
pass and supply valid reports. An unhinted function without mapped statements
stays unknown.

Suppressed functions retain complexity and type-safety findings. Their
pseudo-testing is not applicable because it needs positive statement coverage.
Operator mutations still run; coverage hints do not disable mutation testing.
The terminal report shows hint counts per function and file. JSON also records
each hint's provider, kind, source range and attributed functions under
`coverageSuppressions`. Counts are findings, not quality thresholds.

Keep hints in the code sent to the instrumenter. For Vitest's transformed
sources, use a preserved comment such as
`/* istanbul ignore next -- @preserve */`. A comment mentioning a hint in prose
or a string is not a directive.
If statement, branch or function records remain inside a supposedly wholly
suppressed function, Seshat reports it as unknown and incomplete instead of
discarding measured evidence.
Function records contradict whole suppression even when their invocation
count is zero; they do not establish statement coverage. When `fnMap` or `f`
is supplied for a file with whole-function hints, Seshat requires usable
function records and matching nonnegative counters to check for this conflict.
The verified Vitest transform still instruments a parenthesized arrow when
the hint is between `=` and the parentheses, as in
`const f = /* istanbul ignore next -- @preserve */ (() => 1);`.
That form remains incomplete. Put the hint before the whole declaration for
the supported Vitest suppression route. Vitest also retains branch counters
when `ignore next` is immediately before a concise arrow's conditional or
logical body. That placement remains incomplete; use a block body and a hint
on the statement or branch outcome instead. Hints before parentheses around
function-valued outcomes or logical groups share this Vitest transform limit:
retained counters or unreliable source locations keep the assessment incomplete. Node and Jest retain the enclosing
concise-return counter while omitting the hinted expression's branches; Seshat
accepts that counter only at its full normalized AST extent.

Partial `istanbul ignore next` hints on statements and branch expressions,
and `istanbul ignore if` / `istanbul ignore else` hints on branch arms, report
`status: "partially-suppressed"` for the containing function. Statement and
branch counts and fractions describe only retained, instrumented code. A zero
denominator gives a null fraction. `coverageBasis` and CRAP stay null because
partial coverage cannot establish whole-function CRAP. The CRAP threshold
checks only measured functions; it is not applicable when none remain. Static
findings and operator mutations remain, and pseudo-testing still requires
reliable positive statement coverage. A function left with no statements has
none to cover: with complete coverage for its source, pseudo-testing of a
function otherwise eligible for it is not applicable (`coverage-suppressed`).

A hint on a conditional or logical outcome also marks the containing function
partially suppressed when that outcome is a nested function. Hints on direct
call, array or unary outcomes omit that outcome's counter; their nested work
remains instrumented unless it has its own supported hint. Those same
expressions cannot be ignored merely because they contain a nested branch.
A whole subtree is omitted only for a node Istanbul's visitor actually skips.

Visitor targets must match the complete runtime expression. Erased postfix
TypeScript wrappers can preserve that target; a following call, member access
or binary operation cannot borrow a nested function's visitor. Statements and
their child expressions remain separate targets even when their starts match.

When Istanbul hints target the same runtime node, including across parentheses
and erased type wrappers, only the last recognized directive controls exclusion.
Leading comment groups may start after code on the preceding line. Every hint
still contributes to syntax counts.
An `ignore file` hint applies regardless of its position and overrides local
hint validation, while coverage jobs and reports must still succeed.

Istanbul has subtree visitors for class declarations and public methods, but
not class expressions or private methods. A class expression used directly as
a conditional/logical outcome excludes only that outcome counter; its methods
remain measured. A standalone hint on a class expression or private method
cannot justify omitting its descendants and remains incomplete.

Hints directly on non-hoisted variable initializers, class-field values and
default values can be moved by Istanbul's counter insertion. These placements
remain unsupported. Put the hint before the whole declaration, statement or
field, or on a supported branch outcome instead. Function initializers in
ordinary block/module declarations retain their supported hoisted counter;
for-loop initializers and unbraced switch cases do not share that route.

Seshat matches each hint to its AST target and checks the retained statements
and branch outcomes in each setup before merging coverage. Two records cannot
count the same retained AST statement, including adjusted source-map ranges. Ignored branch arms
also exclude their statements, nested branches and nested functions. A wholly
ignored nested function uses `suppressed`. Valid partial suppression alone does
not make the assessment incomplete. Unmatched or unsupported targets, retained
counters inside ignored regions, unrelated missing counters and incompatible
maps remain incomplete. Hints on expressions that Istanbul does not instrument
or omit cannot establish a valid exclusion.

`c8` and `v8` hint spellings are counted, but do not suppress Istanbul coverage
or establish support for those providers.

Branch entries must match source `if`, ternary, logical, default-value or switch
syntax.
A function with executable parameters but no mapped statements also remains
unknown, even when it has branch counters.

## Parallel execution

`workers` defaults to one. Increase it only when tests isolate ports, files,
databases and other external resources. Each worker has an independent source
copy and baseline. Seshat uses at most one worker per planned mutant, so a larger
configured count does not create unused copies. Allow scratch space for a full
capture per effective worker, plus files generated by tests. Copy or worker
startup failures leave the assessment incomplete; Seshat does not drop mutants
to fit available resources. There is no CPU-based worker cap.

The test runner's own concurrency must also be controlled.
The examples use Node `--test-concurrency=1`, Jest `--runInBand` and the Vitest
worker flags shown above. Seshat has no command-line worker override.

Compare repeated complete runs with fixed source, dependencies and test scope.
Keep a faster configuration only when scores, mutant definitions and verdicts
remain consistent. Copying and extra baselines can make more workers slower.

`--scratch PATH` chooses an existing temporary parent outside the project. The
default is the operating system's temporary directory. Handled Unix SIGINT,
SIGTERM and SIGHUP cancellation removes owned execution copies and stops owned
child processes. SIGHUP is what a closed terminal sends. When the native
executable is started directly, a SIGHUP that was already ignored, as under
`nohup`, stays ignored. The npm launcher does not pass that on: Node resets
signal handling at startup, so under `nohup` a hangup still cancels the run.
Through the launcher, a closed terminal signals the launcher and the native
process together. The launcher ends by signal at once; the native process
cleans up after it. SIGHUP sent to the launcher alone is not forwarded.
Windows console cancellation is handled separately and reports `signal: 2`. A
forced kill such as SIGKILL cannot perform cleanup.

Each job gets a fresh temporary directory inside its execution copy, exposed
through `TMPDIR`, `TEMP` and `TMP`. Seshat removes it after the job, including
after a deadline or handled cancellation. Commands that ignore these variables
must manage their own temporary files. Temporary files cannot be shared between
jobs through these directories.

Budget scratch space as the total size of the configured `capture` inputs,
including dependencies, multiplied by configured `workers`, which defaults to
one, plus generated files. Every run needs the initial capture, even when no
mutants run. For a completed run, actual copy counts can be estimated from the
larger of `result.pseudoTesting.workersUsed` and `result.mutation.workersUsed`,
with a minimum of one. The diagnostic `effectiveWorkers` field covers only the
operator phase. The CLI does not currently expose the captured byte count.
File sizes are a planning estimate, not a bound on physical storage or
test-generated output.

On Linux, `/tmp` may use tmpfs, which stores files in memory and may use swap.
Copying a large dependency tree there can exhaust memory or the filesystem's
size limit. Prefer a disk-backed scratch directory on the same filesystem as
the project. Seshat uses Rust's [`io::copy`](https://doc.rust-lang.org/std/io/fn.copy.html),
which can use Linux's [`copy_file_range`](https://man7.org/linux/man-pages/man2/copy_file_range.2.html).
Compatible filesystems can share copy-on-write blocks, reducing copy time and
physical space; do not assume that saving when budgeting space. On macOS,
Seshat's current copy path copies file contents rather than requesting cloned
files. The same-filesystem choice does not promise copy-on-write there.

Process-exit polling during cleanup has one five-second budget per job, shared
by retries and final cleanup. Further cancellation signals do not restart that
budget. An expired budget reports that exit is unconfirmed and processes may
remain; it does not count as successful cleanup. This bounds process waits,
not filesystem cleanup or the total assessment time.

After each job, Seshat retains its parsed receipt and diagnostics in the report
and removes its receipt, observer and event sidecars once process cleanup is
confirmed. Shared reporters and active worker copies remain until they are no
longer needed. An artifact removal error is reported and stops new jobs; it
cannot produce a passing score. Unconfirmed process cleanup leaves per-job
files for the existing final cleanup attempt. Temporary evidence therefore does
not accumulate with completed jobs. Final results still grow with the assessed
scope, and an active job can produce sidecars for each test file.

Output reads retain up to 2 MiB per stream, then keep draining and discard excess
bytes. Jobs report `outputTruncated: true` when either stream exceeds that limit.
Truncation does not change the receipt-based verdict or stop later mutants. Job
deadlines and cancellation still bound commands that keep writing. Reports
include up to 1,000 diagnostic characters from each stream, even if a writer
never closes the pipe. After process cleanup, Seshat allows 500 ms for both pipes
to close, then closes its read handles and records a pipe error. A timeout
remains `timed-out` even when its runner receipt is missing; a missing receipt
cannot turn it into a kill.

On Unix, Seshat sends SIGKILL to the owned process group, including ordinary
descendants that stay in it. A child can escape by starting another group or
session, for example Node's `detached: true` or a daemon that calls `setsid`
between forks.
The Linux [supervision proof](../benchmarks/proofs/README.md#unix-supervision-boundary)
confirms that escaped descendants survive. Held-open output pipes produce the
bounded error above. A daemon that closes its pipes can survive a successful
job without a cleanup error. Successful cleanup therefore does not prove that
no detached background process remains. Tests must stop any services they
start; keep children in the owned group when relying on Seshat to stop them.

Windows uses a Job object with kill-on-close and no breakaway permission.
Ordinary child processes inherit job membership; detaching from a console does
not itself escape the Job. The native Windows controls verify descendant
termination and pipe closure, including after leader exit. This is a different
boundary from a Unix process group, not a cross-platform sandbox. See Microsoft's
[Job objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)
and [process creation flags](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags).

Seshat does not send a preliminary SIGTERM to jobs. A short grace period can
let a cooperative fixture write cleanup evidence, but cannot reach descendants
outside the group and adds delay for uncooperative jobs. The checked workloads
do not establish a need for that change. Cleanup keeps the leader's PID owned
until signalling finishes. After ownership is released, no signal is sent to
that numeric PID or group again; EPERM remains uncertainty, not proof of exit.

Job evidence retains execution, pipe and cleanup errors separately. A signal
received after a job has completed still cancels the overall assessment without
relabelling that completed job as cancelled.

## Type-safety findings

Syntax findings count type-safety escapes in the selected source automatically.
No additional configuration or thresholds are required.

Compiler strictness and inferred-`any` reporting recognize direct commands in
these forms:

```json
["node", "node_modules/typescript/bin/tsc", "--project", "tsconfig.json"]
["node", "node_modules/typescript/lib/tsc.js", "-p", "packages/rules"]
```

The runtime may be `node`, `nodejs` or an explicit path with either name. Windows
`.exe` names are accepted. The compiler script may use another path to the
installed `typescript/bin/tsc` or `typescript/lib/tsc.js`. Bare `tsc`, package
manager scripts, wrappers, Node runtime options before the script, watch mode
and build mode report compiler findings as `unknown`, even when the original
typecheck passes. They remain valid original typecheck commands.

Seshat runs a bounded metadata helper in each setup's captured `cwd` with the
same Node executable and installed TypeScript package. TypeScript parses the
original compiler arguments, JSONC configuration, relative and package `extends`,
multiple inheritance and command-line overrides. Capture the configuration,
inherited configuration inputs and any response files, including nested ones.
Configuration or response files outside the captured project, or missing inputs,
report `unknown` with a diagnostic.

The same helper creates one compiler program per setup, using that installed
TypeScript and the parsed arguments. Inferred-`any` reporting supports
TypeScript `>=5.0 <7.0`; other versions retain strictness reporting where its
metadata API is available. The checker reads captured project inputs and the
installed compiler's library files. Capture imported declarations and referenced
project outputs as well as source. Build/watch commands remain unsupported;
a referenced project's source is not inspected unless it belongs to the
setup's program.

Inferred findings count any-typed runtime expression sites per function and
setup. They include `JSON.parse` calls and any-typed value uses, including uses
flowing from explicit `any`. Counts are not distinct unsafe values or implicit
parameter errors. Unknown and out-of-program findings stay separate from zero.
No combined type-safety score is applied. Optional type-safety thresholds are
described below. See the [report fields](report-format.md#type-safety-findings).

Checker diagnostics, suppressed recovery types and enabled `noCheck` produce
unknown findings. Some untyped JavaScript imports also use recovery types and
remain unknown. Without `maxInferredAny`, this does not block CRAP or mutation
results. Checker work shares the helper's existing setup deadline and adds no
per-mutant jobs.
`inferredAny.ms` shows the added checker phase within `compilerStrictnessMs`.
Compatibility and synthetic scaling measurements are recorded in the
[inferred-any evidence](research/inferred-any.md).

With explicit source arguments, strictness comes from command-line options and
compiler defaults, rather than an unrelated `tsconfig.json`. TypeScript 6
requires `--ignoreConfig` for direct files when a config is present; Seshat
reports that error rather than borrowing the ignored config's strictness.

An unavailable compiler, unsupported metadata API, invalid configuration,
timeout or other helper failure produces a visible `unknown` finding. Without
`maxInferredAny`, it does not block an otherwise complete CRAP or mutation
assessment. One case does block, as it does for every other job: if the
helper's process exit cannot be confirmed, its output pipe stays open after it
stops, or its temporary files cannot be removed, part of it may remain. Seshat
then reports the finding as `unknown` with that error, starts no further job
and leaves the assessment incomplete. No settings are invented for unknown findings. Unsupported options remain separate from options
that the compiler supports and disables.

## Quality thresholds

Add optional thresholds at the top level of `seshat.json`:

```json
"thresholds": {
  "maxCrap": 30,
  "maxCognitiveComplexity": 15,
  "minMutationScore": 80,
  "maxInferredAny": 10,
  "maxTypeEscapes": 0
}
```

These are examples, not defaults. `maxCrap` applies to each measured function,
not an average. `maxCognitiveComplexity` accepts a finite number at least zero
and applies to ordinary functions in all three commands, independently of
coverage status. Implicit class scopes are excluded. See the
[calculation and TypeScript choices](cognitive-complexity.md).
`minMutationScore` applies to a complete mutation run. Declared
[equivalent mutants](#equivalent-mutant-declarations) are left out of the
score, as are `compile-error` mutants; when no scored mutant remains, the
check is not applicable. Equality
passes and comparisons use unrounded values, so a measured value exactly equal
to its limit passes. Omit a field or set it to null to disable it. Unknown
fields, invalid types and out-of-range values are errors.

`maxInferredAny` and `maxTypeEscapes` accept non-negative integers and apply in
`crap`, `check` and `mutate`:

- `maxInferredAny` limits the total any-typed runtime expression sites in each
  setup's selected source. Include all function and implicit-scope rows and
  expressions outside them. Each setup must meet the same configured limit;
  counts are never added across setups. A setup with no selected source in its
  compiler program has a not-applicable check.
- `maxTypeEscapes` limits the total `explicitAny`, `tsIgnore`, `tsExpectError`
  and `tsNocheck` syntax counts across selected source, including syntax outside
  functions. Count each site once, independently of the number of setups.
  Type assertions, double assertions and non-null assertions do not contribute.

A selected file may be outside one setup's compiler program, but every selected
source file must have known inferred findings in at least one setup. Missing or
unknown required findings make a configured `maxInferredAny` check incomplete,
mark the report incomplete and exit 2. Valid CRAP and mutation evidence remains
in the report. Compiler failures alone do not block `maxTypeEscapes`, which uses
independent syntax counts. With these limits disabled, compiler findings retain
their existing non-blocking behavior, apart from a helper that could not be
cleaned up. Declaration-only files must still be
excluded from assessment source; capture them as compiler inputs instead.

For consistent inferred counts, use the same compiler version and inputs on
local and CI machines. Every declaration file in the compiler program can affect
these counts. Generate required declaration files before Seshat runs, or commit
them, and include them in `capture`.

These are fixed count limits. Start at the current count and lower the limit as
sites are removed. Seshat does not store a baseline or lower limits automatically;
a new site offset by a removed site can still pass.

Each command evaluates only its requested assessments. Incomplete execution
takes precedence over threshold failure. No applicable functions or mutants is
reported as not applicable, not as an invented passing score.

| Exit status | Meaning |
| --- | --- |
| 0 | Complete execution with no failed applicable threshold |
| 1 | Complete execution with an unmet threshold |
| 2 | Invalid input, failed baseline, incomplete execution, output failure, or handled Windows console cancellation |
| 130 / 143 / 129 | Handled Unix SIGINT / SIGTERM / SIGHUP cancellation |

Without thresholds, successful execution does not mean the scores are good.
In CI, retain both the exit status and JSON report. This POSIX example keeps a
threshold exit of 1 or an incomplete exit of 2 after inspecting the report:

```sh
set +e
./node_modules/.bin/seshat check --config ./seshat.json --json --no-progress > seshat-report.json
status=$?
set -e
node -e "const r=JSON.parse(require('node:fs').readFileSync('seshat-report.json','utf8')); console.log({complete:r.complete, quality:r.quality?.state});"
exit "$status"
```

PowerShell equivalent:

```powershell
& .\node_modules\.bin\seshat.cmd check --config .\seshat.json --json --no-progress > .\seshat-report.json
$status = $LASTEXITCODE
$report = Get-Content .\seshat-report.json -Raw | ConvertFrom-Json
"complete=$($report.complete) quality=$($report.quality.state)"
exit $status
```

## Reports

`--json` emits one schema-version-1 report on stdout for a run that gets as far
as Seshat's output writer, including configuration, baseline and incomplete-run
failures. It records execution completeness, resolved scope, function results,
mutation verdicts, optional threshold results, timings, worker counts and
runtime diagnostics. Diagnostics include runner versions from validated
receipts, exact declaration/lock comparisons, per-test/coverage effective
worker limits when direct command flags or resolved runner configuration make
them knowable, unresolved breakdowns, mutation throughput and bounded
slow-execution rows. Progress uses stderr; `--no-progress` suppresses it while
preserving final measurements.

Unknown measurements are not zero. Incomplete runs preserve available results
but withhold the affected final score. JSON keeps execution `complete` separate
from `quality.state`, so a completed run can still fail a threshold.
On Unix, handled SIGINT, SIGTERM and SIGHUP set `cancelled: true`, set `signal`
to 2, 15 or 1 and return 130, 143 or 129. On Windows, handled `CTRL_C_EVENT` and
`CTRL_BREAK_EVENT` return 2 and set `signal: 2`; that value is a Windows
cancellation marker. Seshat cannot promise JSON when its executable or
interpreter cannot start, stdout cannot be written, or the operating system
forcibly kills the process. Help and version forms are text commands and do not
read configuration. See the [report format](report-format.md) for the stable
fields, nullability and versioning rules.
