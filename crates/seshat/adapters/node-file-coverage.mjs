import { tracingChannel } from "node:diagnostics_channel";
import { readFileSync, writeFileSync } from "node:fs";
import * as nodeModule from "node:module";
import { isAbsolute, normalize } from "node:path";
import { fileURLToPath } from "node:url";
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
    } else if (typeof file === "string" && isAbsolute(file)) {
      observeTest(sources, stem, invalidate);
    }
  }
}

function observeTest(sources, stem, invalidate) {
  let started = false,
    finished = false;
  const observer = observeCoverage(globalThis, sources, invalidate);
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
