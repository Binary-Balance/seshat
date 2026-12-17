# Jest/Expo and Node test-file selection

[#186](https://github.com/Binary-Balance/seshat/issues/186) extends the existing
whole-file selector to verified Jest/Expo and Node setups. The
[feasibility probes](jest-node-test-selection.md) established the runner APIs;
this implementation adds continuous counter observation and lifecycle checks.
Plain Jest remains [#220](https://github.com/Binary-Balance/seshat/issues/220).

## Supported routes

- Jest 29.7.0, jest-expo 57.0.5 or 57.0.6, the Seshat Expo environment, one
  project, Babel coverage and babel-jest 29.7.0 transforms. Both serial files
  and process workers are supported.
- Node >=24.20.0 <25, isolated test processes and the existing
  [collector recipe](../../benchmarks/proofs/collect-node.mjs). The collector
  must retain the managed `NODE_OPTIONS` imports and set
  `SESHAT_NODE_ISTANBUL=1` on its test processes. Concurrent files and bodies
  are supported.

Command filters and exclusions are documented in
[configuration](../configuration.md#mutation-execution). Unknown commands or
options use the full command. Jest concurrent bodies, skipped/todo workloads,
custom environments/transforms, worker threads, global lifecycle hooks and V8
coverage do not establish selection evidence. Node skip/todo workloads and
replacement of the observed process exit boundary also use full commands.
A Node test file that starts a worker thread fails the coverage job; see
[worker threads](#worker-threads).
Helper-declared Node tests retain their entry-file ownership; when the first
body boundary cannot be established, coverage attribution remains unavailable.

Node coverage commands remain trusted instrumentation, as with full-run
coverage. A custom collector must instrument every loaded assessed source and
produce complete original-source Istanbul maps; it cannot replace that contract
with synthetic zero maps. The supplied recipe instruments those sources and
preserves both Seshat preloads and supplies that signal. Unknown collectors
leave their globals unchanged and use full commands. Clearing the managed
imports also produces missing child evidence and forces full commands.

The recipes normalize file URLs before their instrumentation lookup, including
query, fragment and encoded-path variants. A noncanonical assessed import
revokes the collector signal; the helper checks it again at finalization.
Coverage still records the real source calls, but selection uses the full
command. A query import cannot appear as an unexecuted source and justify a
zero-coverage skip.

## Evidence and failure handling

The shared observer installs before instrumented imports and watches statement
and function counters, source entries and the coverage root. It rejects resets,
deletions, replacement, changed maps, unrecognized raw identities and malformed
counters. A reset followed by new hits cannot erase the earlier invalidation.
Malformed data accessors are rejected without invoking application getters.
An observed source without calls is distinct from a source never imported.
Only the complete merged source map can establish the latter's zero coverage.

Istanbul's first import can retain the plain object on the right of a global
assignment. Publishing the observed empty root first ensures that import also
receives the observer. This is covered by an explicit regression.

Jest seals its per-file evidence at `run_finish`, preserving the existing hook
receipt. It keeps observing through environment teardown, then rechecks the
global property. A late source call or lost observer creates an exclusive invalid
marker. The root reporter reads markers after workers finish. A missing Jest
coverage map is accepted only when it agrees with empty observer evidence for
that file; malformed or conflicting maps remain unavailable.

Node records file coverage only in direct test children with a matching parent
PID, execution ID and entry file. In their descendants, the preload invalidates
attribution when Node resolves an assessed source or a worker thread starts.
Resolution happens before instrumentation so even a child killed before exit
leaves evidence. Helpers that do neither stay outside the test harness. The
file observer uses the diagnostic first-body boundary and finalizes after synchronous
exit listeners, including later application cleanup. Changes to that exit
boundary disable attribution. Child observations use bounded exclusive files
in the existing job-artifact namespace; root receipts validate ownership,
uniqueness, size and file identity before joining them.

Both runners preserve duplicate names using structured ancestry. Node identities
belong to the entry file even when a helper declares the test. Synthetic passing
empty-file wrappers, skipped tests, todo tests and suite wrappers are not real
executed bodies. Empty runs cannot pass. Optional identity or attribution payloads
that exceed receipt limits are omitted without changing ordinary test counts.

After a selected job, the existing Rust owner verifies its exact executed
workload. A continuable completed run without confirmation gets one full-command
retry. Reports retain the requested files, selected attempt and both job counts.
Jest conservatively omits identities for hook-error/timeout receipts, so its
continuable cases take this retry. Job deadlines, cancelled jobs, execution
failures and cleanup failures cannot be replaced by a full retry.

Existing verdict policies remain authoritative. Jest's attributable `afterEach`
failures, including an assertion plus that hook failure, can kill a mutant;
suite cleanup errors cannot. Node preserves its existing timeout and combined
assertion/hook behaviour. Selection is checked against each runner's full-command
control rather than assigning a new cross-runner policy.

## Worker threads

[#429](https://github.com/Binary-Balance/seshat/issues/429): a worker thread
has its test's PID. The preload ran in the worker as if it were the test, so
both wrote the same exclusive file receipt and the second write failed with
`EEXIST`. The collector recipe names counter files by PID and writes them at
exit, so the test's own write also replaces the worker's counters. With
selection on this always happens, because the observer gives the test's main
thread a coverage root.

Measured on Linux x64 with Node 24.24.0 and the supplied recipe. The worker
calls a function that nothing else calls; "reads 0" means the merged report
shows that function as never called.

| Worker                               | Selection on, before          | Selection off | Thread-unique counter files |
| ------------------------------------ | ----------------------------- | ------------- | --------------------------- |
| Exits; the test loads the source too | job fails, `EEXIST`           | reads 0       | correct                     |
| Exits; the test loads no source      | job fails, `EEXIST`           | correct       | correct                     |
| Terminated by the test               | attribution complete, reads 0 | reads 0       | reads 0                     |
| Still running when the tests end     | attribution complete, reads 0 | reads 0       | reads 0                     |
| Started with `execArgv: []`          | job fails, `EEXIST`           | reads 0       | reads 0                     |
| Started with `env: {}`               | attribution complete, reads 0 | correct       | correct                     |
| Loads no assessed code               | job fails, `EEXIST`           | no effect     | no effect                   |

Through the CLI, the `env: {}` case kept selection available, dropped the only
test file that kills the mutant and scored 0% against 20% with selection off.

The last column is a trial copy of the recipe that added the thread ID to the
file name. It fixes workers that exit normally. A terminated or still-running
worker runs no exit listener and writes nothing. A worker started without the
recipe's preload is not instrumented. So thread-unique files alone cannot make
worker coverage reliable; the recipe would also need to fail when a worker
leaves no counters. The recipes are unchanged here.

Marking attribution unavailable was tried first. Operator verdicts then matched
the full-command run, but the worker's function still read as uncovered and was
not pseudo-tested, so lost counters were still accepted.

Decision: worker-thread coverage is unsupported on the Node route. With
selection on, the test's main thread notes every worker start through Node's
`worker_threads` diagnostics channel, which also sees a worker started without
Seshat's environment. It leaves a marker beside the file receipts, and the
reporter turns a marker into the receipt's `adapterError`,
`worker-coverage-unsupported`, and an error count. The coverage job is then an
execution error in place of the `EEXIST`, a wrong selection or a zero-coverage
skip, and Seshat prints the error under the setup as it does for the Vitest
browser adapter. A marker does not depend on command output, which a job keeps
only 1,000 characters of per stream, or on the exit path: a worker started in
an `exit` listener is refused too. A worker that loads no assessed code gets
the same error: from the main thread it cannot be told apart from one that lost
its environment.

A forked process has no file receipt to fail, so a worker thread started there
marks attribution unavailable and the run uses full commands, as for #408.
Before this, a fork's worker started with `env: {}` left attribution complete:
the CLI dropped the only killing test file and reported the function as
pseudo-tested. A fork started without Seshat's environment is still not
detected.

The thread Node starts for `module.register()` hooks is exempt, so those setups
keep selection. A class name is not evidence: a test can name its own `Worker`
subclass `InternalWorker`. The thread is exempt only when the call stack shows
that Node's `node:internal/modules/esm/hooks` module constructed it. Any other
caller, or a stack that cannot be read, counts as a worker. The stack is read
with `util.getCallSites`, which does not go through `Error.prepareStackTrace`
or `Error.stackTraceLimit`: a read-only formatter and a limit of zero change
neither the refusal nor the exemption. Code that forges that module's file
name through `node:vm`, or replaces `util.getCallSites` and calls
`module.syncBuiltinESMExports()`, would pass; that is not guarded against.
Registration in a test, by an `--import` script and by a `--require` script
that a fork inherits all keep attribution, and the subclass is refused, on
Node 24.20.0 and 24.24.0.

Seshat observes worker starts from the test's main thread, and from a forked
process, only after its own preload has loaded there. Node runs no `--import`
preload in its loader thread, and runs `--require` scripts before any
`--import`. So a worker started inside a `module.register()` hook thread, or
by a `--require` script that runs before Seshat's preload, is not observed
where it starts. A worker thread therefore also reports itself from its own
preload. That detects such a worker only if it gets as far as running
Seshat's preload. It does not when it:

- ends in its own `--require` script;
- is terminated by its starter before its imports run;
- is started without Seshat's environment;
- is a classic `eval` worker, in which Node runs no `--import` preload.

The harness pins seven such starts as unseen: all four in a
`module.register()` hook, and all but termination before imports in a fork's
`--require` script. Each row also requires a fresh signal from that run. In
six the worker writes it after the assessed call. The terminated worker is
held in a `--require` script until its hook terminates it, so the hook writes
the signal once a thread has really started. Each row fails when its worker
start is replaced with a no-op.

The effect is that a killing test can be left out, so the score can read too
low, never too high. The direction was checked through the CLI on Node
24.24.0. A worker that inherited everything and made the only killing call in
a `--require` script, started once from a fork's `--require` script and once
from a hook registered in the test, kept selection available each time and
scored 0% against 20% with selection off. The remedy is
`"testSelection": false`.

No small check closes this: the only signals the main thread has are that
`module.register()` was called and that a process has a `--require` script,
which ordinary setups also do. A `--require` preload would observe these
starts. On Node 24.20.0 and 24.24.0 one from `NODE_OPTIONS` ran in the loader
thread, where it saw a worker start without the environment, and ran before a
fork's own `--require` script. That changes how Seshat installs its preload
and is left for separate work.

With selection off the preload is inactive and nothing detects the loss. Code
that only a worker runs can be reported as uncovered and is then not
pseudo-tested; its operator mutants still run.

## Architecture decision

The assessment's shared-observer candidate now has two concrete consumers.
A private CommonJS module owns counter integrity; each runner keeps ownership
of its lifecycle and receipt. Vitest's existing observer is unchanged because
its installation boundary differs. No generic runner framework was introduced.

The Rust selection/confirmation/retry protocol still has one owner and one
production caller. Both new adapters use the existing `SetupEvidence` interface;
they do not repeat that protocol. The deferred fallback extraction still offers
no demonstrated reduction in caller knowledge or test setup. Large files and
complexity scores remain signals for investigation rather than split targets.

## Reproduce

After installing the locked proof dependencies and building the CLI:

```sh
node --test benchmarks/proofs/coverage-observer.test.cjs \
  benchmarks/proofs/node-file-coverage.test.mjs \
  benchmarks/proofs/jest-file-coverage.test.mjs
SESHAT_PROOF_OUTPUT=work/jest-node-selection.json \
  node benchmarks/proofs/jest-node-selection.mjs \
  --cli crates/seshat/target/debug/seshat
SESHAT_PROOF_OUTPUT=work/selection-cancellation.json \
  node benchmarks/proofs/selection-cancellation.mjs \
  crates/seshat/target/debug/seshat
```

The cancellation script runs on Unix; existing Windows console proofs remain
responsible for platform signal delivery. It compares selected/full jobs under
SIGINT and SIGTERM, checking a single attempted job, cancelled verdict, source
preservation, descendant removal and empty scratch directories.

The matched runner proof retains ordinary/equivalent mutants, verified zero
coverage, module loading, file hooks, parallel files, concurrent bodies,
missing attribution, command filters, changed identities, empty runs, timeouts,
cleanup failures, counter resets/deletion, process errors and artifact-cleanup
failure. It records full/selected outcomes, completeness, scores, job counts
and phase/job times. Samples are paired fixture observations, not consumer
performance claims. Cross-file order or state dependencies remain a reason
to set `"testSelection": false`.

## Retained validation

The [portable results](../../outputs/jest-node-selection.json) retain 33 matched
pairs: 22 Node cases on 24.20.0 and 11 Jest cases on 24.22.2, plus four Unix
cancellation controls. Each comparison records its actual binary hash; earlier
passing controls are retained alongside the final integrity/collector changes.
The ordinary fixture preserves its 20% score while reducing operator jobs from
five to three for both runners. Timing fields remain individual fixture samples.

Final local checks passed 197 Rust tests, formatting and Clippy with warnings
denied, 85 CLI scenarios plus legacy parity, eight shared-observer checks and
twenty-one Node-adapter checks. Jest producer checks passed against both recorded
Expo versions, including Node 24.20.0 controls and the unrelated-file regression.

When #186 merged, CI repeated twenty-two Node cases and eighteen Jest cases on
minimum Node 24.20.0/Linux x64, and the latest-Node compatibility checks
repeated ten Node cases and eight Jest cases across the five supported hosts.
After #429, the Linux x64 job runs twenty-nine Node cases, twenty-one Jest
cases and the Node adapter harness on 24.20.0. The compatibility checks run
fourteen Node cases and eight Jest cases on the latest Node 24 on each host.
The two direct worker cases, `worker` and `worker-env`, assert a refusal and are
not entries in the proof's `comparisons` array, so its count omits them. These
checks validate the PR head rather than relying only on the retained
development samples.

Independent review reproduced an unsafe omission before the URL guard: a query
import bypassed instrumentation, so full mutation execution scored 50% while
selection skipped both jobs and scored 0%. The retained regression now verifies
50% for both full and selected configurations using both collector recipes.
Both use full commands, attempt two operator jobs and retain real source
coverage. Separate query, fragment, encoded-query and module-load fixtures
also match their full-command controls.
