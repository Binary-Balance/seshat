# Vitest browser mode feasibility

Issue [#159](https://github.com/Binary-Balance/seshat/issues/159) asks whether
code that needs a real browser can get Seshat's runner evidence and
source-mapped coverage through Vitest browser mode. This note records the
bounded investigation. It does not add browser support.

**Verdict: feasible, but only through an undocumented Vitest internal.**
Browser mode has no supported way to install a custom runner, so the shipped
Vitest adapter cannot work there. A setup file that wraps the live browser
runner can install the same evidence hooks. With it, the unchanged native CLI
and Vitest reporter gave the expected verdict in every case below, on Vitest
5.0.0 and on a 5.1.0 subset. The later #293 implementation is now on `main`,
included in 0.18.0. See the [user configuration](../configuration.md#vitest-browser-mode),
[support limits](../runner-compatibility.md#vitest-browser-mode) and the
implementation record at the end. Publication still needs release preparation.

## Tested boundary

Linux x64, Node 24.22.2, Playwright 1.63.0 with Chrome Headless Shell
153.0.8010.12 (revision 1243), React 19.2.8 and TypeScript 6.0.3.

- Full matrix: Vitest, `@vitest/browser`, `@vitest/browser-playwright` and
  `@vitest/coverage-istanbul` 5.0.0.
- Subset (`stack`, `switching`, `coverage-maps`, `missing-evidence`,
  `timeout`): the same four packages at 5.1.0, the latest release.

WebKit, headed browsers, the WebdriverIO and preview providers and other
Vitest 5 releases are untested. Firefox was added later; see
[Firefox](#firefox).

For [#293](https://github.com/Binary-Balance/seshat/issues/293), the full 5.0.0
matrix also ran in CI on all five supported hosts: Linux x64 and ARM64
(Ubuntu 22.04), macOS x64 and ARM64 (macOS 15) and Windows x64 (Windows Server
2022), with Node 24.20.0 and the same browser build. Every case gave the same
result as the Linux run, including the leftover counts below. The per-host
summaries are in [`vitest-browser-hosts.json`](vitest-browser-hosts.json).

## Fixture

[`fixtures/vitest-browser`](../../benchmarks/proofs/fixtures/vitest-browser)
is self-contained:

- `meter.tsx` renders a React component with `createRoot` and reads its
  laid-out width with `getBoundingClientRect`, which needs a real rendering
  engine. It contains a nested arrow function and an arrow in an object.
- `gain.ts` renders a gain stage with `OfflineAudioContext`. Autoplay rules
  can start a live `AudioContext` suspended; offline rendering does not depend
  on them.
- `evidence-setup.ts` was the prototype adapter described below. #293 replaced
  it with the [embedded adapter](#embedded-adapter).

[`vitest-browser-check.mjs`](../../benchmarks/proofs/vitest-browser-check.mjs)
copies the fixture and runs `seshat check` for each case. The recorded
summaries come from one [full 5.0.0 run](vitest-browser.json) and one
[5.1.0 subset run](vitest-browser-5.1.0.json).

## Findings

### Custom runners are ignored

Browser mode silently ignores `test.runner`. In a manual check, a runner
module that throws on import still produced a passing run, with no warning.
In the installed code,
`@vitest/browser`'s tester builds its runner class directly from `vitest`'s
`TestRunner`; only the Node pools read `config.runner`. The
[`runner` option docs](https://vitest.dev/config/runner) and the
[browser mode guide](https://vitest.dev/guide/browser/) do not mention this.

So the shipped [`vitest-runner.mjs`](../../crates/seshat/adapters/vitest-runner.mjs)
cannot be used. A browser config that keeps the Node runner setting produces
no evidence and stops at the baseline (`missing-evidence`).

### Evidence hooks through a setup file

The prototype setup file wraps the live runner instance at
`window.__vitest_browser_runner__.runner` and installs the Node adapter's three
hooks: `onBeforeRunTask` records identity, `runTask` marks entry and calls
`TestRunner.getTestFn`, and `onTaskFinished` snapshots errors before cleanup.
`test.meta` set in the page reached the Node reporter unchanged, so the
reporter needed no changes.

This is a weaker dependency than the Node adapter's. That adapter uses the
documented `runner` option and extends Vitest's runner class; this one patches
an undocumented global. In the prototype, a moved global meant no hooks and a
failed baseline (`missing-evidence`), so the failure was closed, not silent.
The embedded adapter now names the missing piece; see
[Runner shape and page evidence](#runner-shape-and-page-evidence).

### Public hooks are not enough

A setup file using only public hooks (`beforeEach` and `afterEach`, without
the runner global) was tried in an experimental copy of the proof:

```ts
import {afterEach, beforeEach, inject} from 'vitest';
const executionId = inject('seshatExecutionId' as never);
beforeEach(({task}: any) => {
  task.meta.seshat = {executionId, entered: false, unsupported:
    Boolean(task.fails || task.concurrent || task.retry || task.repeats)};
});
afterEach(({task}: any) => {
  task.meta.seshat.entered = task.result?.hooks?.beforeEach === 'pass';
  task.meta.seshat.beforeCleanup = JSON.stringify((task.result?.errors ?? [])
    .map((e: any) => [e.name, e.message, e.stack]));
});
```

With the prototype's mutant ID shim added, it gave the expected verdict in all
33 cases on 5.0.0, three nested `describe` cases and a 12-case 5.1.0 subset. But
it gives a wrong verdict in a case those runs did not cover. Its error snapshot
must be taken before cleanup, but the setup file's `afterEach` runs after the
test file's own: always for hooks inside a `describe`, and by default
(`sequence.hooks: 'stack'`) for file-level ones. A failing `expect.soft` in a
test file's `afterEach` records its error without throwing, so the snapshot
includes it and the mutant counts as killed. The prototype takes its snapshot in
`onTaskFinished`, before any `afterEach`, and gives an execution error for the
same case (`soft-after-each`). The public-hooks experiment itself is not
committed. #293 added `soft-after-each` and nested `describe` cases to the
proof; see [Runner shape and page evidence](#runner-shape-and-page-evidence).

It also relies on undocumented details of Vitest's test loop: that
`task.result.hooks.beforeEach` reads `'pass'` only if every `beforeEach` hook
passed, and that thrown `afterEach` errors are added only after the hooks
stop. Changes to either could also turn a setup or cleanup failure into a
kill.

`TestRunner.setTestFn` cannot wrap the test body instead: in Vitest 5.0 and 5.1,
`setTestFn` and `setSuiteHooks` are the lookup functions `getFn` and `getHooks`,
so they set nothing
([vitest#11639](https://github.com/vitest-dev/vitest/issues/11639)). Patching
the exported `TestRunner.prototype`, which the browser runner inherits from, was
not tried. The browser runner sets its own `onTaskFinished` on each instance, so
a prototype `runTask` alone would cover only entry. A prototype hook could still
reach the instance through `this` and wrap its `onTaskFinished`, but that is as
undocumented as the global.

### Execution identity

The page has no `process.env` (`globalThis.process` is `undefined`), so the
job identity cannot be read there. The prototype config forwarded it with
`provide: {seshatExecutionId: process.env.SESHAT_EXECUTION_ID}` and the setup
file read it with `inject`. A missing adapter and a fixed, replayed identity
both stop at the baseline as execution errors.

### Embedded adapter

For #293, Seshat embeds the setup file as
[`vitest-browser-setup.mjs`](../../crates/seshat/adapters/vitest-browser-setup.mjs)
and adds it with a small Vite plugin,
[`vitest-browser-plugin.mjs`](../../crates/seshat/adapters/vitest-browser-plugin.mjs).
Each job gets the plugin's file URL in `SESHAT_VITEST_BROWSER`, so the user's
config needs one line, which does nothing outside Seshat:

```js
plugins: [process.env.SESHAT_VITEST_BROWSER
  && import(process.env.SESHAT_VITEST_BROWSER).then(m => m.default)],
```

The plugin uses only documented hooks. Vite's `config` hook adds the setup file
to `test.setupFiles`, the job identity to `test.provide` and the setup file to
`server.fs.allow`. Vitest's `configureVitest` hook passes the Vitest version to
browser projects (see below). Unlike the reporter route below, it adds no dependency on
Vitest internals beyond the runner global and the `vitest` resolution noted
below.

- The user's own setup files still run, before Seshat's.
- The plugin's identity replaces one from the user's `provide`. A plugin listed
  after it can still replace the identity; the baseline then fails
  (`replayed-identity`).
- Seshat's evidence directory is outside the project copy, where Vite's
  `server.fs.strict` refuses to serve files. Without the allow entry the page
  cannot fetch the setup file and every test file fails to load. Vitest still
  adds the project root after plugins run, so the entry only widens access.
- The setup file's bare `vitest` import resolves although the evidence
  directory has no `node_modules`: browser mode pre-bundles `vitest` for the
  page, and Vite serves that copy to any importer by name. This is Vitest's
  own setup, not documented; if it changes, the import can fail, and so does
  the baseline.

This was checked by hand on Vitest 5.0.0 and 5.1.0, and the proof now runs
through the embedded adapter. The existing reporter could add the same three
settings when Vitest starts, with no config line, but only by changing
Vitest's resolved project config and the live Vite server's allow list, two
more undocumented internals. The maintainer chose the plugin line on
2026-11-13.

### Runner shape and page evidence

The setup file checks the runner before wrapping it: the global must exist,
`onBeforeRunTask` and `onTaskFinished` must be functions, `runTask` must be
absent (replacing one of Vitest's own would drop what it does) and
`TestRunner.getTestFn` must be a function. Otherwise it throws an error naming
the missing piece and the Vitest version:

```text
Seshat cannot record evidence in Vitest 5.0.0 browser mode: runner.onTaskFinished is not a function
```

Every test file then fails to load and the baseline is an execution error.
The plugin provides the version through Vitest's `configureVitest` hook, and
only to browser projects, so the setup file does nothing when a config shared
with Node mode loads it (`node-reference`).

Command diagnostics keep only the first 1,000 characters of each stream, and
Vite's warnings fill stderr before Vitest prints that error. So the reporter
also copies the message into its receipt as `adapterError`, which appears in
the baseline's `report` and in the readable output.

The setup file marks the runner once wrapped. A second run on the same runner
skips the wrap; without the mark it would find its own `runTask` and fail
(`setup-twice`).

The reporter now accepts page evidence only with the exact values the adapters
write: `entered` must be `true`, `unsupported` must be `false`, and a passed
test must carry the empty error snapshot. A mistyped `entered`, a missing `unsupported`
or a missing snapshot fails the baseline (`mistyped-evidence`,
`partial-evidence`, `missing-snapshot`); with the earlier reporter all three
passed. The Node adapter writes the same record, so the Node-mode Vitest proofs
keep their verdicts.

The proof also covers a failing `expect.soft` in `afterEach`
(`soft-after-each`, an execution error, as the
[public hooks experiment](#public-hooks-are-not-enough) predicted) and hooks
in nested `describe` blocks (`nested-hooks`, `nested-before-each`,
`nested-after-each`).

### Browser setup in the receipt

The reporter records each browser project in the receipt. Vitest makes one
project per browser instance:

```json
"browser": [{"provider": "playwright", "name": "chromium",
  "version": "153.0.8010.12", "isolate": true, "headless": true,
  "defaultLaunch": true}]
```

The page reads the version from `navigator.userAgentData`, Chromium's
User-Agent Client Hints API, whose full version list survives Chromium's
shortened user agent. Browsers without it record `null`, as does a malformed
value from the page. Firefox has no such API; its user agent gives the major
and minor version (`155.0`), the same as Playwright reports. The version is
recorded, not checked. The proof
compares it with the browser version Playwright installs
(`stack`). Node-mode receipts have no `browser` entry (`node-reference`).

Seshat rejects two setups that change how tests run. Each fails the baseline
with an `evidenceError`:

- More than one browser instance (`two-instances`): `unsupported Vitest
  browser setup: 2 browser instances; supported: 1`.
- Non-default isolation (`no-isolation`): `unsupported Vitest browser setup:
  isolate false; supported: true`.

Vitest stays `>=5.0.0 <6`, checked in Rust as before. A weekly CI job runs the
verdict cases against the latest Vitest 5 release, with both browsers.

### Firefox

Added to #293's scope on 2026-11-16. This is the Firefox build Playwright
installs (155.0, revision 1543), not stock Firefox. In CI on all five hosts
(run 43856617259, commit `7bffefc`), the proof (`--browser firefox`) gave the
Chromium result in every case: all verdict cases, identical coverage maps,
and the deadline, blocked-page and cancellation cases with no browser process
left behind. The one exception is a tolerated `workers` stall on Windows,
described below. Each killed job left one `playwright_firefoxdev_profile-*`
and one artifacts directory, as Chromium does. Mean mutant jobs in `stack`
took 1.4 to 3.6 times Chromium's: 2.5 s against 1.8 s on Linux x64, 6.1 s
against 1.7 s on macOS ARM64. The per-host summaries are in
[`vitest-browser-firefox-hosts.json`](vitest-browser-firefox-hosts.json).

Firefox has no Chrome DevTools Protocol, so `page-crash` and
`continue-after-crash` load `about:crashcontent` instead. Playwright then
reports the page as closed, not crashed, and navigating to `about:blank` gives
the same Vitest error, so these cases do not prove a content-process crash.
They do show that a page lost mid-test is an execution error and the next
mutant still runs.

On Windows x64, `workers` (two jobs at once) hit an open Vitest bug,
[vitest-dev/vitest#10166](https://github.com/vitest-dev/vitest/issues/10166).
When the page's first websocket attempt to Vitest fails, the client
reconnects, but the page keeps waiting on the failed attempt and never tells
Vitest it is ready. The job then waits until a timeout. A Windows CI
experiment on 2026-11-16
([run 43847760667](https://github.com/Binary-Balance/seshat/actions/runs/43847760667))
found it in 11 of 150 plain Vitest runs (no Seshat; two lanes at once, each
starting Firefox runs back to back), in 10 of 208 Seshat jobs while the proof
sampled processes every 200 ms, and in 1 of 208 without sampling. The faulty
code is not Firefox-specific, and the issue reports it with Chromium on
Windows, but this proof has seen it only with Firefox on Windows.

Such a job runs no test. When Vitest's `browser.connectTimeout` (default 60 s)
fires first, the job is an `execution-error`. When Seshat's mutant limit
(default 30 s) comes first, it is `timed-out`, and with `countTimeoutsAsKilled`
that deadline counted the mutant as killed although no test ran.

Each test file's frame has its own websocket client with the same flaw, so a
later file can stall the same way after earlier files ran. No Vitest timeout
covers that wait, so the job runs to Seshat's deadline.

Seshat now detects such a job and runs it once more. The Vitest reporter keeps
`<receipt>.browser-waiting` present while a browser run has no test file in
progress, in any project: it writes the file when a run with browser test
files starts and whenever the last running file ends, removes it when Vitest
reports a file as queued, and removes it when a run that started a browser
test file ends. The page reports a file as queued before it runs setup files
or imports the test file (Vitest 5.0.0 and 5.1.0), so a mutant that blocks the
page while loading still counts as running. Vitest reports a file as finished
before the page's cleanup (unmounting components, for example), so a mutant
that hangs there looks like a stall: it is retried and never counted, which
can miss a kill but not invent one. A job that leaves the file is marked
`browserConnected: false`; Seshat runs it again, keeps the first attempt under
`browserRetry` and counts both in `jobsAttempted`. Its deadline never counts
as a kill. A lower `browser.connectTimeout` only makes such a job fail sooner.
The proof uses 20 s, and 40 s on Intel macOS, where the runner can take over
20 s to start a browser (#399). The retry goes once Vitest fixes the bug (#299).

The proof stands in for the bug with a plugin that refuses Vitest's browser
websocket, which gives the same "Failed to connect to the browser session"
error. In `connect-retry` only a mutant's first attempt is refused, and the
retry kills the mutant. In `never-connects` every attempt is refused, with
`countTimeoutsAsKilled` on and `connectTimeout` beyond the deadline; the
mutant stays `timed-out` and is not counted. In `later-file-stall` only the
second test file's frame is refused, on the first attempt, so it runs to the
deadline without counting and the retry kills the mutant. In
`counted-load-hang` the mutant blocks the page while its test file loads, and
its deadline counts. With these cases the full proof (all but `cancellation`)
passed with Chromium and Firefox on Linux x64 on 2026-11-17, and no `workers`
job needed a retry.

A browser that never connects also runs a hanging mutant's job to its deadline,
so the `deadline` and `blocked-page` cases could pass without the page running
anything (#403). They now assert that the mutant's browser connected, and set
the mutant limit 20 s above Vitest's wait so that it has time to.

Before the retry, the proof sampled processes once a second on Windows and
accepted up to two stalled jobs in Windows `workers`. Sixteen repeated
Windows `workers` rounds with these settings
([run 43853866908](https://github.com/Binary-Balance/seshat/actions/runs/43853866908))
all passed, with 7 stalls in about 400 jobs and at most two in one round.
`workers` now records retries (`connectRetries`) and accepts up to two
Windows jobs whose retry also failed (`connectFailures`).

### Unverified browser setups

Playwright with headless Chromium or Firefox and its default launch (its own
browser build and a fresh profile) is what the proof covers. Any other
provider or browser, a headed browser, or a custom launch (`channel`,
`executablePath`, `persistentContext` or `connectOptions`) still runs. The
setup's `diagnostics.runnerVersions` entry then carries the receipt's browser
entry with `"supported": false`, and the readable output warns:

```text
Warning: setup "browser" uses Vitest browser mode with "playwright" "webkit", which Seshat has not verified. Results and cleanup after killed jobs may be unreliable.
```

The warning does not change verdicts, the score or completeness. Cleanup is the
main risk: the lifecycle cases were run only for Playwright's Chromium and
Firefox.

### Coverage

Browser-mode Istanbul produced statement, branch and function maps identical
to Vitest's Node mode for both sources (`coverage-maps`). Seshat's importer
accepted them and attributed all seven functions. These values were counted by
hand from the fixture and match both Vitest versions:

| Function | Complexity | Covered branches | CRAP |
| --- | ---: | ---: | ---: |
| `renderPeak` | 4 | 4/4 | 4 |
| `describeLevel` | 3 | 3/4, `'silent'` never returned | 3.141 |
| `Meter` | 1 | none; statements | 1 |
| `band` (`arrow@174`) | 3 | 3/4, `'silent'` never returned | 3.141 |
| `mountMeter` | 4 | 2/4, `?? ''` and `: 0` never taken | 6 |
| `flushSync` callback (`arrow@481`) | 1 | none; statements | 1 |
| `unmount` (`arrow@741`) | 1 | none; statements | 1 |

`stack` plans 19 mutants: 13 killed and 6 survived. The survivors are four
`>` to `>=` mutants: three boundaries the tests never reach (a gain of exactly
1, and a zero level in `describeLevel` and `band`) and the peak comparison,
where `>=` gives the same peak. The other two are the `?.` and `??` in
`mountMeter`, where the element always exists. Replacement, two workers and
switching gave identical verdicts.

The reporter rejects whole-file attribution when `browser.enabled` is set, so
every mutant ran the full command (`attribution-unavailable`). That is the
safe fallback; browser test-file selection is not proposed here.

### Failure classification

Each control has one comparison mutant on `1 === 1`, as in
[`vitest-check.mjs`](../../benchmarks/proofs/vitest-check.mjs). Cases that
share a name with that Node proof gave the same verdict there. Cases marked *
have no Node counterpart; they gave the verdict expected from the reporter's
rules.

| Case | Mutant behaviour | Verdict |
| --- | --- | --- |
| `assertion`, `clean-hooks`, `assertion-count` | Assertion fails | killed |
| `application-error` * | Test body throws a `TypeError` | killed |
| `survived` | No test notices | survived |
| `before-all`, `before-each` | Setup hook throws | execution error |
| `after-each`, `cleanup`, `mixed`, `around-each` | Cleanup throws | execution error |
| `import-error` | Module throws on load | execution error |
| `unhandled` | Unhandled rejection | execution error |
| `page-crash` * | Renderer crashes mid-test (`Page.crash`) | execution error |
| `timeout`, `hook-timeout` | Test or hook times out in the page | timed out, test timeout |
| `deadline` * | Test waits past the job deadline | timed out, deadline |
| `blocked-page` * | Test blocks the page with a busy loop | timed out, deadline |

Every result other than killed or survived withheld the score. Browser
timeout messages match the reporter's existing `Test|Hook timed out` pattern,
and no timeout counted as a kill, as the post-#156 policy requires.

`continue-after-timeout` and `continue-after-crash` check the same rule as the
Node proof's `operator-timeout-continues` and `operator-crash-continues`, with
one setup. A test timeout or a page crash on the first of three mutants left
the other two runnable: both were killed, none was skipped, and the score was
withheld.

`missing-evidence` (the Node proof's `missing-runner`), `replayed-identity`
(no Node counterpart), `retry`, `repeat`, `expected-failure` and `concurrent`
failed the baseline, so no mutant ran. #159 did not test malformed evidence
from the page, such as a wrongly typed `test.meta`. #293 added those cases and
a stricter reporter check; see
[Runner shape and page evidence](#runner-shape-and-page-evidence).

### Lifecycle and cleanup

On Linux and macOS, Playwright starts Chromium in its own session and process
group, so Seshat's process-group kill does not reach it. Chromium exits by
itself when its pipe to the killed Vitest process closes; one manual
measurement took 480 ms. The proof waits up to 5 s and found no surviving
browser process after any case, including `deadline`, `blocked-page` and
`cancellation` (SIGINT during a mutant job). On Windows, Playwright does not
detach Chromium, so it stays in the job's process tree; no browser process
survived there either. The Windows `cancellation` case sends Ctrl+Break
through the console helper, whose own cleanup ends any process still in its
job, so that case alone cannot show a leftover browser there.

Linux matches leftover processes by the proof's private `TMPDIR` or a job's
temporary directory inside scratch. macOS and
Windows cannot read another process's environment, so the proof matches the
commands a job runs (Playwright's browser install directory, `vitest.mjs`,
`esbuild`), which assumes no other Vitest or Playwright browser runs on the
host. On every host the same check saw two to eight Chromium processes during
`stack` and `workers`, and 6 to 8 Firefox processes in `stack` and 12 to 15 in
`workers`, so a missed match would show.

A killed job cannot run Playwright's Node-side cleanup. Before per-job temporary
directories, each deadline or cancellation left one Chromium profile and one
artifacts directory in the temporary directory (`TMPDIR`, or `TEMP`/`TMP` on
Windows), about 230 KB
in a manual check. Every host showed this. Normal Chromium runs leave none;
Firefox on Windows also leaves a `mozilla-temp-files` directory after normal
runs.

Seshat now gives each job attempt a fresh temporary directory inside its
execution copy, setting `TMPDIR`, `TEMP` and `TMP`, and removes it after the
attempt. The proof requires no Playwright files in the inherited temporary
directory and no execution copies after any case, including deadlines,
cancellation and browser retries. Cleanup errors remain visible and prevent a
deadline from counting as a kill.

Firefox exposed a shutdown race: deleting its profile as soon as Vitest stops
lets Firefox recreate it with shutdown telemetry. For Unix browser jobs the
plugin records detached child PIDs through Node's `spawn` API. Seshat waits up
to five seconds for them to disappear before removing temporary files, without
sending signals to those PIDs. A reused PID can cause a conservative cleanup
failure. Successful waits record `detachedProcesses` in the job details. Windows
already stops these browsers in the job's process tree.

Each job starts its own Vitest server. In a manual check, two concurrent runs
took the next free API port (63315, then 63316). `workers` saw two jobs
running at the same time, with identical verdicts.

That fixed default failed on a Windows runner
([#366](https://github.com/Binary-Balance/seshat/issues/366)) with `listen
EACCES` on 63315. The runner's reserved ranges were not recorded, so a
reservation is the likely cause and not a shown one. Vite 8 moves to
the next port only for `EADDRINUSE`, so Vitest stopped at startup. Vitest 5
reads the port from `test.api.port` (`test.browser.api` is deprecated and
ignored) and replaces port 0 with its default. So the plugin's `config` hook
asks the operating system for a free port and sets `test.api.port`, unless the
config or command line already sets one. Vitest merges its command-line
options before that hook runs. The plugin also listens for a failed `listen`
with `EACCES` and prints what it means, because Seshat keeps only the first
1,000 characters of each output stream. Two browser instances share the one
server and port. The proof records the port each job listened on: jobs must
not all share one, a configured port must be kept, and a simulated refusal
must produce the message.

A one-off run on `windows-2022`
([48946335079](https://github.com/Binary-Balance/seshat/actions/runs/48946335079))
reserved ports 63315 to 63334 with the Windows API
`CreatePersistentTcpPortReservation`. Listening on 63315 then failed
with `EACCES` on `::1`, `127.0.0.1` and the wildcard address, and both
`netsh int ipv4` and `netsh int ipv6 show excludedportrange protocol=tcp`
listed the range. With the port reserved, the `assertion` and `workers` cases
passed. With `test.api.port` set to 63315, the baseline was an
`execution-error` whose output held the plugin's message and the `netsh`
command. A range excluded with `netsh int ipv4 add excludedportrange` did not
reproduce the failure: it only stops Windows handing those ports out, and a
program can still listen on one
([48945858214](https://github.com/Binary-Balance/seshat/actions/runs/48945858214)).

Vitest captures a screenshot of each failed test by default in headless mode,
writing PNG files into the job's copy. Killed mutants pay that cost. It was
not measured.

### Switching

Replacement works without changes. Experimental switching fails closed: its
guard throws when `globalThis.process.env` is missing, the prepared baseline
fails, no mutant runs and the score is withheld (`switching-closed`). When the
config also forwards `SESHAT_MUTANT_ID` and the setup file exposes it as
`globalThis.process.env`, switching gives the same verdicts as replacement
(`switching`). Both routes are feasible; switching can stay unsupported for
browser setups without affecting replacement. The embedded adapter does not
ship the shim, so the proof no longer has a `switching` case.

### Cost

These numbers come from the recorded 5.0.0 run on a shared 2-vCPU host. Other
projects' work was running; `uptime` showed load averages between 2 and 6 at
the end. Treat them as rough proportions, not benchmarks. The 5.1.0 subset ran
next; `uptime` showed load averages between 3 and 4 at its end. Each of its
cases took 60% to 100% of the 5.0.0 time.

- The same one-test control took 2.3 s per mutant job in browser mode and
  0.6 s in Vitest's Node mode (`assertion` against `node-reference`), almost
  4 times as long. The difference is mostly starting Vite and Chromium.
- `stack` averaged 4.5 s per mutant job across 19 mutants.
- Two workers cut `stack`'s mutation time only from 85 s to 77 s. Each job
  runs a Vite server and a browser, so two at once compete for the 2 vCPUs.

The same mean mutant job times (`assertion` against `node-reference`) from two
CI runs on the five hosts,
[43366513571](https://github.com/Binary-Balance/seshat/actions/runs/43366513571)
and [43373505992](https://github.com/Binary-Balance/seshat/actions/runs/43373505992)
(the second is in `vitest-browser-hosts.json`), gave 1.0 s and 1.4 s against 0.3 s
and 0.4 s on Linux x64. On every host but macOS x64, browser mode took 2.4 to
3.2 times as long; on macOS x64 it took 3.5 times in one run and 6.1 in the
other, so its runner is too noisy to compare. Scope and evidence were not
reduced to improve these numbers. The
[repeated post-#301 measurements](vitest-browser-cost.md) record cache reuse,
screenshot cost and worker effects on Linux x64.

## Implementation status

Follow-up [#293](https://github.com/Binary-Balance/seshat/issues/293) targets
0.18.0:

1. Ship the setup file as an embedded adapter, referenced like the runner and
   reporter, and decide how the identity reaches the page. The prototype needs
   the user's config to forward it. Done in #293; see
   [Embedded adapter](#embedded-adapter).
2. Detect browser mode in the reporter, record the provider, browser and
   browser version in the receipt, and validate the supported versions in Rust.
   Detect the internal runner global explicitly so a Vitest change gives a
   clear error. Done in #293; see
   [Runner shape and page evidence](#runner-shape-and-page-evidence) and
   [Browser setup in the receipt](#browser-setup-in-the-receipt).
3. Give each job a private `TMPDIR` inside its scratch copy, so profiles left
   by killed jobs are removed with it. Implemented; see
   [Lifecycle and cleanup](#lifecycle-and-cleanup).
4. Keep switching unsupported; source replacement is the supported route.
   Documented in the user configuration and runner compatibility guide.
5. Measure cache, screenshots and worker costs. Done in #302; see the
   [cost study](vitest-browser-cost.md). Keep cache and worker defaults;
   disabling screenshots is an explicit project choice.
6. Add the proof to the release checks on each supported host, including the
   browser install, and document configuration and limits. The
   [workflow](../../.github/workflows/vitest-browser.yml) covers both browsers
   on all five hosts. User docs and the publication runbook now describe the
   setup, limits and release evidence gate. The [0.18.0 preparation](../releases/0.18.0.md)
   records archive and browser proofs; final release gates remain there.

## Reproduce

```sh
npm ci --prefix benchmarks/proofs/fixtures/vitest-browser
npx --prefix benchmarks/proofs/fixtures/vitest-browser playwright install chromium-headless-shell firefox
node benchmarks/proofs/vitest-browser-check.mjs --cli crates/seshat/target/release/seshat
```

`--browser firefox` runs it with Firefox (default `chromium`). `--cases` runs
a subset, `--skip` leaves cases out and `--deps DIR` uses another installed
dependency set. `SESHAT_PROOF_OUTPUT` receives the portable summary; the full
report with raw receipts stays in
`work/assurance-proofs/vitest-browser-check-*`. The
[Vitest browser proof workflow](../../.github/workflows/vitest-browser.yml)
runs it on each supported host.
