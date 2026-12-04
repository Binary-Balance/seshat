// Disposable, real Node tests. Event files deliberately share only this proof's directory.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { alive } from "./liveness.mjs";
import { killTree } from "./process.mjs";

const here = dirname(fileURLToPath(import.meta.url)),
  repo = resolve(here, "../..");
mkdirSync(join(repo, "work/assurance-proofs"), { recursive: true });
const work = mkdtempSync(join(repo, "work/assurance-proofs/parallel-"));
const candidate = process.env.SESHAT_PARALLEL_CLI === "1";
const cancellationRepeats = Number(
  process.env.SESHAT_PARALLEL_CANCEL_REPEATS ??
    (process.platform === "win32" ? "10" : "1"),
);
assert.ok(
  Number.isSafeInteger(cancellationRepeats) && cancellationRepeats > 0,
  "SESHAT_PARALLEL_CANCEL_REPEATS must be a positive safe integer",
);
const executableSuffix = process.platform === "win32" ? ".exe" : "";
const binary =
  candidate && process.env.SESHAT_CLI_BINARY
    ? resolve(process.env.SESHAT_CLI_BINARY)
    : join(
        repo,
        "crates/seshat/target/release",
        `${candidate ? "seshat" : "seshat-proofs"}${executableSuffix}`,
      );
const consoleHelper = resolve(
  process.env.SESHAT_CONSOLE_HELPER_BINARY ??
    join(
      repo,
      `crates/seshat/target/release/windows-console-helper${executableSuffix}`,
    ),
);
const input = join(work, "input");
mkdirSync(input);
const source =
  "export function adult(age: number) { return age >= 18; }\nexport const initial = 2 < 3;\n";
const originals = {
  "package.json": '{"type":"module"}',
  "subject.ts": source,
  "high.mjs":
    "import {test} from 'node:test';import assert from 'node:assert/strict';import {adult,initial} from './subject.ts';test('high',()=>{assert.equal(adult(20),true);assert.equal(initial,true);});",
  "low.mjs":
    "import {test} from 'node:test';import assert from 'node:assert/strict';import {adult,initial} from './subject.ts';test('low',()=>{assert.equal(adult(10),false);assert.equal(initial,true);});",
  "runner.cjs": String.raw`const fs=require('node:fs'),assert=require('node:assert/strict'),{spawn}=require('node:child_process');
const [test,mode,events]=process.argv.slice(2),execution=process.env.SESHAT_EXECUTION_ID;
const mutant=execution.match(/-mutant-(\d+)-/),source=fs.readFileSync('subject.ts','utf8');
const record=(kind,extra={})=>{const path=events+'/'+process.pid+'-'+kind+'.json';
  fs.writeFileSync(path+'.tmp',JSON.stringify({kind,pid:process.pid,cwd:process.cwd(),execution,source,time:Date.now(),...extra}));fs.renameSync(path+'.tmp',path);};
if(!mutant&&mode==='worker-baseline-error'&&execution.includes('-worker-'))process.exit(1);
async function main(){
  if(mutant){
    fs.writeFileSync('worker-state.txt',String(process.pid));
    if(mode==='cancel'||mode==='timeout'&&mutant[1]==='0'&&test==='high'){
      const child=spawn(process.execPath,['-e','setInterval(()=>{},1000)'],{stdio:'inherit'});
      record('start',{descendant:child.pid});setInterval(()=>{},1000);return;
    }
    record('start');
    await new Promise(resolve=>setTimeout(resolve,400));
    assert.equal(fs.readFileSync('worker-state.txt','utf8'),String(process.pid));
    assert.equal(fs.readFileSync('subject.ts','utf8'),source);
    if(mode==='source-error'){fs.writeFileSync('subject.ts','changed');process.exit(1);}
    if(mode==='receipt-error')process.exit(1);
  }
  const child=spawn(process.execPath,['--test','--test-concurrency=1','--test-reporter='+process.env.SESHAT_NODE_REPORTER,test+'.mjs'],{stdio:'inherit'});
  child.on('exit',(code)=>{if(mutant){assert.equal(fs.readFileSync('subject.ts','utf8'),source);record('end');}process.exit(code??2);});
}
main().catch(error=>{console.error(error);process.exit(2);});`,
};
for (const [name, bytes] of Object.entries(originals))
  writeFileSync(join(input, name), bytes);
const read = (path) => JSON.parse(readFileSync(path, "utf8"));
const events = (path) =>
  readdirSync(path)
    .filter((name) => name.endsWith(".json"))
    .map((name) => read(join(path, name)));
async function until(predicate, timeout = 30000) {
  const end = performance.now() + timeout;
  while (performance.now() < end) {
    if (predicate()) return;
    await delay(10);
  }
  throw Error("Timed out waiting for proof processes");
}
const results = {};
function launch(args, directory, signal, attempt) {
  const expectedStatus =
    process.platform === "win32" ? 2 : signal === "SIGINT" ? 130 : 143;
  if (process.platform !== "win32" || !signal) {
    return {
      child: spawn(binary, args, { stdio: ["ignore", "pipe", "pipe"] }),
      mechanism: signal ?? null,
      expectedStatus,
    };
  }
  const ready = join(directory, "console-ready");
  const ctrlC = attempt % 2 === 0;
  return {
    child: spawn(
      consoleHelper,
      [
        ...(ctrlC ? ["--ctrl-c"] : []),
        ready,
        join(directory, "console.stdout"),
        join(directory, "console.stderr"),
        binary,
        ...args,
      ],
      {
        stdio: ["ignore", "pipe", "pipe"],
      },
    ),
    mechanism: ctrlC ? "CTRL_C_EVENT" : "CTRL_BREAK_EVENT",
    expectedStatus,
    ready,
  };
}
async function check(name, workers, mode = "normal", signal, attempt = 1) {
  const directory = join(work, attempt === 1 ? name : `${name}-${attempt}`);
  mkdirSync(directory);
  const scratch = join(directory, "scratch"),
    journal = join(directory, "events");
  mkdirSync(scratch);
  mkdirSync(journal);
  // Setup and coverage must finish before the mutant-timeout check can run.
  const setups = ["high", "low"].map((test, index) => ({
    name: test,
    runner: "node",
    cwd: ".",
    timeoutMs: 30000,
    typecheck: [
      process.execPath,
      join(repo, "benchmarks/node_modules/typescript/bin/tsc"),
      "--ignoreConfig",
      "--strict",
      "--noEmit",
      "--skipLibCheck",
      "subject.ts",
    ],
    test: [process.execPath, "runner.cjs", test, mode, journal],
    coverage: {
      command: [
        process.execPath,
        join(here, "collect-node.mjs"),
        test + ".mjs",
      ],
      report: "coverage-" + index + "/final.json",
    },
  }));
  const config = {
    source: { include: ["subject.ts"] },
    capture: Object.keys(originals),
    setups,
  };
  if (workers !== undefined) config.workers = workers;
  const path = join(input, "seshat.json");
  writeFileSync(path, JSON.stringify(config));
  const start = performance.now();
  const launched = launch(
    candidate
      ? ["check", "--config", path, "--scratch", scratch, "--json"]
      : ["check", path, scratch],
    directory,
    signal,
    attempt,
  );
  const child = launched.child;
  let stdout = "",
    stderr = "",
    exit;
  child.stdout.on("data", (d) => (stdout += d));
  child.stderr.on("data", (d) => (stderr += d));
  const done = new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("close", (code, signal) => {
      exit = { code, signal };
      resolve();
    });
  });
  try {
    if (signal) {
      await until(
        () =>
          events(journal).filter((e) => e.kind === "start").length === workers,
      );
      if (process.platform === "win32")
        writeFileSync(launched.ready, "ready\n");
      else child.kill(signal);
    }
    await until(() => exit, 90000);
    await done;
    const report = JSON.parse(stdout),
      result = candidate ? report.result : report,
      observed = events(journal),
      ms = performance.now() - start;
    results[name] = {
      ms,
      result,
      progress: stderr,
      events: observed,
      cancellation: signal
        ? {
            mechanism: launched.mechanism,
            expectedHostStatus: launched.expectedStatus,
            runs: [
              ...(results[name]?.cancellation.runs ?? []),
              {
                attempt,
                mechanism: launched.mechanism,
                exit,
                verdicts: result.mutation.outcomes.map((m) => m.verdict),
              },
            ],
          }
        : undefined,
    };
    writeFileSync(
      join(work, "result.json"),
      JSON.stringify(results, null, 2) + "\n",
    );
    try {
      if (candidate) {
        const snapshots = [
          ...stderr.matchAll(
            /mutation: completed (\d+)\/(\d+), running (\d+), remaining (\d+)/g,
          ),
        ];
        for (const snapshot of snapshots) {
          const [completed, total, running, remaining] = snapshot
            .slice(1)
            .map(Number);
          assert.equal(total, 4);
          assert.equal(completed + running + remaining, total);
          assert.ok(running <= Math.min(workers ?? 1, 4));
        }
        assert.match(
          stderr,
          new RegExp(
            `mutation finished: completed ${result.mutation.completed}/4, running 0, not run ${result.mutation.notRun}, resolved ${result.mutation.killed + result.mutation.survived}, unresolved ${result.mutation.unresolved}`,
          ),
        );
        assert.equal(result.mutation.completed + result.mutation.notRun, 4);
        assert.equal(
          result.mutation.unresolved,
          4 - result.mutation.killed - result.mutation.survived,
        );
        if (mode === "normal")
          assert.ok(snapshots.some((s) => Number(s[3]) > 0));
      }
      assert.equal(
        exit.code,
        signal ? launched.expectedStatus : result.complete ? 0 : 2,
        stdout + stderr,
      );
      assert.deepEqual(readdirSync(scratch), []);
      for (const [name, bytes] of Object.entries(originals))
        assert.equal(readFileSync(join(input, name), "utf8"), bytes);
      const starts = observed.filter((e) => e.kind === "start");
      assert.ok(
        starts.every(
          (e) => e.cwd === scratch || e.cwd.startsWith(scratch + sep),
        ),
      );
      assert.ok(
        starts.every(
          (e) => !alive(e.pid) && (!e.descendant || !alive(e.descendant)),
        ),
      );
      if (mode === "normal") {
        assert.equal(result.complete, true, stdout);
        assert.deepEqual(
          result.mutation.outcomes.map((m) => m.verdict),
          ["survived", "killed", "survived", "killed"],
        );
        assert.equal(result.mutation.score, 50);
        assert.equal(result.mutation.jobsAttempted, 8);
        const inferredAny = ["high", "low"].map((setup) => ({
          setup,
          state: "known",
          count: 0,
          locations: [],
        }));
        assert.deepEqual(result.sources, [
          {
            path: "subject.ts",
            result: {
              complete: true,
              functions: [
                {
                  complexity: 1,
                  cognitiveComplexity: 0,
                  coverage: 1,
                  covered: 1,
                  crap: 1,
                  name: "adult",
                  start: 7,
                  status: "measured",
                  total: 1,
                  coverageSuppressions: 0,
                  branchCovered: 0,
                  branchTotal: 0,
                  branchCoverage: null,
                  coverageBasis: "statement",
                  pseudoTested: false,
                  pseudoTestStatus: "checked",
                  pseudoTestReason: null,
                  typeSafety: {
                    explicitAny: 0,
                    typeAssertions: 0,
                    doubleAssertions: 0,
                    nonNullAssertions: 0,
                    tsIgnore: 0,
                    tsExpectError: 0,
                    tsNocheck: 0,
                    inferredAny,
                  },
                },
              ],
              problems: [],
              coverageSuppressions: { count: 0, hints: [] },
              equivalentDeclarations: [],
              typeSafety: {
                unowned: {
                  explicitAny: 0,
                  typeAssertions: 0,
                  doubleAssertions: 0,
                  nonNullAssertions: 0,
                  tsIgnore: 0,
                  tsExpectError: 0,
                  tsNocheck: 0,
                },
                suppressions: [],
                inferredAny,
              },
            },
          },
        ]);
        const count = Math.min(workers ?? 1, 4);
        assert.equal(result.mutation.workersUsed, count);
        assert.equal(result.mutation.workerBaselineJobs, (count - 1) * 2);
        // Two compiler helpers replace tsc, leaving two baselines and two coverage runs.
        assert.equal(result.jobsAttempted, 8 + 2 + 6 + (count - 1) * 2);
        let active = 0,
          peak = 0;
        const activeRoots = new Set();
        for (const event of observed.sort(
          (a, b) => a.time - b.time || (a.kind === "end" ? -1 : 1),
        )) {
          if (event.kind === "start") {
            assert.ok(
              !activeRoots.has(event.cwd),
              "workers shared writable files",
            );
            activeRoots.add(event.cwd);
            peak = Math.max(peak, ++active);
          } else {
            assert.ok(activeRoots.delete(event.cwd));
            active--;
          }
        }
        assert.equal(active, 0);
        assert.equal(peak, count, "configured workers did not overlap");
        assert.equal(new Set(starts.map((e) => e.cwd)).size, count);
      } else {
        assert.equal(result.complete, false);
        assert.equal(result.mutation.score, null);
        if (mode === "worker-baseline-error") {
          assert.equal(result.mutation.jobsAttempted, 0);
          assert.equal(starts.length, 0);
          assert.equal(
            result.mutation.workerBaselines[0].state,
            "execution-error",
          );
        } else if (signal) {
          assert.equal(result.cancelled, true);
          assert.equal(
            result.signal,
            process.platform === "win32" ? 2 : signal === "SIGINT" ? 2 : 15,
          );
          assert.deepEqual(
            result.mutation.outcomes.map((m) => m.verdict),
            ["cancelled", "cancelled", "not-run", "not-run"],
          );
          assert.equal(result.mutation.jobsAttempted, 2);
        } else if (mode === "receipt-error") {
          assert.ok(
            result.mutation.outcomes.every(
              (m) => m.verdict === "execution-error",
            ),
          );
          assert.equal(result.mutation.completed, 4);
          assert.equal(result.mutation.notRun, 0);
          assert.equal(result.mutation.jobsAttempted, 8);
        } else if (mode === "timeout") {
          assert.deepEqual(
            result.mutation.outcomes.map((m) => m.verdict),
            ["timed-out", "killed", "survived", "killed"],
          );
          assert.equal(result.mutation.notRun, 0);
          assert.equal(result.mutation.jobsAttempted, 8);
        } else {
          assert.ok(
            result.mutation.outcomes.some((m) => m.verdict === "not-run"),
          );
          assert.ok(
            result.mutation.outcomes.some(
              (m) => m.verdict === "execution-error",
            ),
          );
        }
      }
    } catch (error) {
      console.error(
        `[parallel-failure-report] ${name}\nstdout:\n${stdout}\nstderr:\n${stderr}`,
      );
      throw error;
    }
    console.log(
      name +
        (signal ? ` ${attempt}/${cancellationRepeats}` : "") +
        ": " +
        JSON.stringify({
          complete: result.complete,
          ms,
          workers: result.mutation.workersUsed,
          preparationMs: result.mutation.workerPreparationMs,
          mutationMs: result.mutation.mutationWallMs,
        }),
    );
    return result;
  } finally {
    if (!exit) {
      const forceKill = () =>
        process.platform === "win32"
          ? killTree(child.pid)
          : child.kill("SIGKILL");
      forceKill();
      try {
        await until(() => exit, 5000);
      } catch {
        forceKill();
      }
    }
    await done;
    // The fixture records only its own process trees and descendant PIDs.
    for (const event of events(journal).filter((e) => e.kind === "start")) {
      if (alive(event.pid) || (event.descendant && alive(event.descendant))) {
        killTree(event.pid);
        await until(
          () =>
            !alive(event.pid) &&
            (!event.descendant || !alive(event.descendant)),
          5000,
        );
      }
    }
  }
}
const cases = {
  serial: [undefined],
  parallel: [2],
  repeat: [2],
  four: [4],
  capped: [20],
  "worker-baseline-error": [2, "worker-baseline-error"],
  "receipt-error": [2, "receipt-error"],
  "source-error": [2, "source-error"],
  timeout: [2, "timeout"],
  SIGINT: [2, "cancel", "SIGINT"],
  SIGTERM: [2, "cancel", "SIGTERM"],
};
for (const name of (
  process.env.SESHAT_PARALLEL_CASES ?? Object.keys(cases).join(",")
).split(",")) {
  assert.ok(Object.hasOwn(cases, name));
  const [workers, mode, signal] = cases[name];
  for (
    let attempt = 1;
    attempt <= (signal ? cancellationRepeats : 1);
    attempt++
  ) {
    await check(name, workers, mode, signal, attempt);
  }
}
const resultPath = process.env.SESHAT_PROOF_OUTPUT
  ? resolve(process.env.SESHAT_PROOF_OUTPUT)
  : join(work, "result.json");
mkdirSync(dirname(resultPath), { recursive: true });
writeFileSync(resultPath, JSON.stringify(results, null, 2) + "\n");
console.log("Parallel evidence: " + resultPath);
