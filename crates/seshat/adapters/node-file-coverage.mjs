import { subscribe, tracingChannel } from "node:diagnostics_channel";
import { readFileSync, writeFileSync } from "node:fs";
import * as nodeModule from "node:module";
import { isAbsolute, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { getCallSites } from "node:util";
import { isMainThread } from "node:worker_threads";
import { observeCoverage } from "./coverage-observer.cjs";

const supported =
  /^24\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/.test(process.versions.node) &&
  Number(process.versions.node.split(".")[1]) >= 20;
let parent;
try {
  parent = JSON.parse(process.env.SESHAT_NODE_TEST_PARENT);
} catch {
  // Not a Seshat test child: the checks below leave the adapter inactive.
}
const file = process.argv[1],
  executionId = process.env.SESHAT_EXECUTION_ID;
if (
  supported &&
  process.env.NODE_TEST_CONTEXT === "child-v8" &&
  parent?.executionId === executionId &&
  typeof executionId === "string" &&
  executionId.length > 0 &&
  process.env.SESHAT_TEST_SELECTION === "1" &&
  process.env.SESHAT_COVERAGE_REPORT &&
  process.env.SESHAT_NODE_ISTANBUL === "1" &&
  process.env.SESHAT_SOURCES &&
  process.env.SESHAT_RECEIPT
) {
  let sources;
  try {
    sources = JSON.parse(readFileSync(process.env.SESHAT_SOURCES, "utf8"));
  } catch {
    // Unreadable sources fail the check below.
  }
  if (
    Array.isArray(sources) &&
    sources.every((path) => typeof path === "string" && isAbsolute(path)) &&
    new Set(sources).size === sources.length
  ) {
    const stem = `${process.env.SESHAT_RECEIPT}.events-node-${process.pid}`;
    const mark = (kind) => {
      try {
        writeFileSync(`${stem}.${kind}`, executionId, { flag: "wx" });
      } catch (error) {
        // Worker threads share a PID. One marker rules out the whole process.
        if (error.code !== "EEXIST") throw error;
      }
    };
    let invalidated = false;
    const invalidate = () => {
      if (invalidated) return;
      mark("invalid");
      invalidated = true;
    };
    // The reporter turns this marker into the worker-coverage-unsupported
    // error. A marker survives any amount of test output and any exit path.
    const refuse = () => mark("worker");
    if (parent.pid !== process.ppid) {
      // A worker reports itself: it may have started before this process
      // could watch, as from a --require script.
      if (!isMainThread) invalidate();
      // Descendants have no test-file receipt. Resolve before the collector
      // can short-circuit loading, even if the child never runs exit hooks.
      const paths = new Set(sources.map(normalize));
      nodeModule.registerHooks({
        resolve(specifier, context, next) {
          const result = next(specifier, context);
          if (
            result.url.startsWith("file:") &&
            paths.has(fileURLToPath(result.url))
          )
            invalidate();
          return result;
        },
      });
      // A worker started without Seshat's environment has no such hook.
      onWorker(invalidate);
    } else if (!isMainThread) {
      // A worker thread has its test's PID, so it must not write the receipt.
      // It reports itself: the main thread cannot see into Node's loader thread.
      refuse();
    } else if (typeof file === "string" && isAbsolute(file)) {
      observeTest(sources, stem, invalidate, refuse);
    }
  }
}

// Node's thread for module.register() hooks runs no test code, so it is not
// reported. Only a thread that Node's hooks module constructs is taken for it:
// a test can name its own Worker subclass InternalWorker. Anything else, or a
// stack that cannot be read, counts as a worker.
function onWorker(listener) {
  subscribe("worker_threads", () => {
    const constructor = "node:internal/worker";
    let loader = false;
    try {
      // This does not go through Error.prepareStackTrace, which the code
      // under test can replace or freeze.
      const scripts = getCallSites().map((site) => site.scriptName),
        first = scripts.indexOf(constructor);
      loader =
        first >= 0 &&
        scripts.slice(first).find((script) => script !== constructor) ===
          "node:internal/modules/esm/hooks";
    } catch {
      // No evidence: report the thread.
    }
    if (!loader) listener();
  });
}

function observeTest(sources, stem, invalidate, refuse) {
  let started = false,
    finished = false;
  const observer = observeCoverage(globalThis, sources, invalidate);
  // A worker thread's counters can be lost: one that is terminated writes
  // none, and the collector may name its file by this PID. The main thread
  // sees every start, even of a worker without Seshat's environment.
  onWorker(refuse);
  tracingChannel("node.test").start.subscribe((context) => {
    if (
      !started &&
      context.type === "test" &&
      context.name !== "<root>" &&
      context.file === file &&
      typeof context.name === "string" &&
      Number.isSafeInteger(context.nesting) &&
      context.nesting >= 0
    ) {
      started = true;
      observer.start();
    }
  });
  const emit = process.emit;
  const observeExit = function (event, ...args) {
    if (event !== "exit") return Reflect.apply(emit, this, [event, ...args]);
    try {
      return Reflect.apply(emit, this, [event, ...args]);
    } finally {
      // A preload's exit listener precedes application cleanup and collector listeners.
      let result = observer.finish();
      if (
        process.emit !== observeExit ||
        process.env.SESHAT_NODE_ISTANBUL !== "1"
      )
        result = { complete: false, sources: [] };
      if (finished) invalidate();
      else {
        finished = true;
        const record = {
          version: 1,
          executionId,
          file,
          pid: process.pid,
          parentPid: process.ppid,
          coverage: started ? result : { complete: false, sources: [] },
        };
        // The reporter bounds what it reads, and says so when that drops this.
        writeFileSync(`${stem}.json`, JSON.stringify(record), {
          flag: "wx",
        });
      }
    }
  };
  process.emit = observeExit;
}
