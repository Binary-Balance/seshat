import { subscribe, tracingChannel } from "node:diagnostics_channel";
import { readFileSync, writeFileSync } from "node:fs";
import * as nodeModule from "node:module";
import { isAbsolute, normalize } from "node:path";
import { fileURLToPath } from "node:url";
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
    let invalidated = false;
    const invalidate = () => {
      if (invalidated) return;
      try {
        writeFileSync(`${stem}.invalid`, executionId, { flag: "wx" });
      } catch (error) {
        // Worker threads share a PID. One marker rules out the whole process.
        if (error.code !== "EEXIST") throw error;
      }
      invalidated = true;
    };
    if (parent.pid !== process.ppid) {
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
    } else if (isMainThread && typeof file === "string" && isAbsolute(file)) {
      // A worker thread has its test's PID, so it must not write the receipt.
      observeTest(sources, stem, invalidate);
    }
  }
}

// Node's thread for module.register() hooks runs no test code. Its class name
// is internal, so a change fails closed: any other thread counts as a worker.
function onWorker(listener) {
  subscribe("worker_threads", ({ worker }) => {
    if (worker.constructor.name !== "InternalWorker") listener();
  });
}

function observeTest(sources, stem, invalidate) {
  let started = false,
    finished = false,
    worker = false;
  const observer = observeCoverage(globalThis, sources, invalidate);
  // A worker thread's counters can be lost: one that is terminated writes
  // none, and the collector may name its file by this PID. The main thread
  // sees every start, even of a worker without Seshat's environment.
  onWorker(() => {
    worker = true;
    invalidate();
  });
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
    if (worker) {
      Reflect.apply(emit, this, [event, ...args]);
      // Failing here, after the tests, reports the file and not one test.
      throw new Error(
        "Seshat worker-coverage-unsupported: this test file started a " +
          "worker thread. Coverage of code that runs in worker threads is " +
          'not supported. Setting "testSelection": false avoids this ' +
          "error but does not collect that coverage: code that only a " +
          "worker runs can be reported as uncovered.",
      );
    }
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
