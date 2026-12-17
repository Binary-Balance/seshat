// Exercise the private adapters with simulated Jest events and malformed sidecars.
import assert from "node:assert/strict";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { sha256 } from "./proof-support.mjs";

const require = createRequire(import.meta.url);
const Reporter = require("../../crates/seshat/adapters/jest-reporter.cjs");
const work = mkdtempSync(join(tmpdir(), "seshat-jest-hooks-"));
const previousCwd = process.cwd();
const previousReceipt = process.env.SESHAT_RECEIPT;
const previousId = process.env.SESHAT_EXECUTION_ID;
const previousEnvironment = process.env.SESHAT_JEST_ENVIRONMENT;
const base = join(work, "base.cjs");
writeFileSync(base, "module.exports = class {};");
for (const [name, version] of [
  ["jest", "29.7.0"],
  ["jest-expo", "57.0.5"],
]) {
  const directory = join(work, "node_modules", name);
  mkdirSync(directory, { recursive: true });
  writeFileSync(
    join(directory, "package.json"),
    JSON.stringify({ name, version }),
  );
}
writeFileSync(
  join(work, "node_modules/jest-expo/jest-preset.js"),
  `module.exports = {testEnvironment:${JSON.stringify(base)}};`,
);
process.chdir(work);
process.env.SESHAT_EXECUTION_ID = "current";
process.env.SESHAT_JEST_ENVIRONMENT = JSON.stringify({
  kind: "expo",
  path: base,
});

try {
  const Environment = require("../../crates/seshat/adapters/jest-expo-environment.cjs");
  let sequence = 0;
  // What Jest Circus 29.7.0 rejects with when its own timer ends a hook or test.
  const circusTimeout = (kind, ms = 5000) =>
    `Exceeded timeout of ${ms} ms for a ${kind}.\nAdd a timeout value to this test to increase the timeout, if this is a long-running test. See https://jestjs.io/docs/api#testname-fn-timeout.`;
  async function receipt(
    failures,
    { passed = 0, failed = 1, modifyEvent, modifyResult } = {},
  ) {
    process.env.SESHAT_RECEIPT = join(work, `receipt-${sequence++}.json`);
    const file = join(work, "test.js");
    const environment = new Environment({}, { testPath: file });
    const state = { unhandledErrors: [], testTimeout: 5000 };
    const test = { errors: [], fn() {} };
    for (const {
      kind,
      hook = "afterEach",
      attached = true,
      observed = true,
      error = new Error(kind),
    } of failures) {
      if (attached) test.errors.push([error, new Error("registration")]);
      if (observed)
        await environment.handleTestEvent(
          kind === "assertion"
            ? { name: "test_fn_failure", test, error }
            : {
                name: "hook_failure",
                hook: { type: hook, fn() {} },
                test: hook.endsWith("Each") ? test : undefined,
                error,
              },
          state,
        );
    }
    await environment.handleTestEvent({ name: "test_done", test }, state);
    await environment.handleTestEvent({ name: "run_finish" }, state);
    const key = sha256(file);
    const sidecar = `${process.env.SESHAT_RECEIPT}.events-${key}`;
    if (modifyEvent) {
      const event = JSON.parse(readFileSync(sidecar, "utf8"));
      modifyEvent(event);
      writeFileSync(sidecar, JSON.stringify(event));
    }
    const result = {
      numRuntimeErrorTestSuites: 0,
      wasInterrupted: false,
      numTotalTestSuites: 1,
      numPassedTests: passed,
      numFailedTests: failed,
      testResults: [
        {
          testFilePath: file,
          numPassingTests: passed,
          numFailingTests: failed,
        },
      ],
    };
    modifyResult?.(result);
    new Reporter().onRunComplete(new Set([{}]), result);
    return JSON.parse(readFileSync(process.env.SESHAT_RECEIPT, "utf8"));
  }

  const mixed = await receipt([
    { kind: "assertion" },
    { kind: "cleanup" },
    { kind: "cleanup" },
  ]);
  assert.equal(mixed.complete, true);
  assert.equal(mixed.failed, 1, "count failed tests, not failure events");
  assert.equal(mixed.errors, 2);
  assert.equal(mixed.testHookErrors, 2);
  // Errors Jest adds at test_done, such as expect.assertions counts, join the test's own failure.
  const assertionCount = await receipt([
    { kind: "assertion" },
    { kind: "unknown", observed: false },
  ]);
  assert.equal(assertionCount.errors, 0, JSON.stringify(assertionCount));
  const cleanupCount = await receipt([
    { kind: "assertion" },
    { kind: "cleanup" },
    { kind: "unknown", observed: false },
  ]);
  assert.equal(cleanupCount.errors, 1, JSON.stringify(cleanupCount));
  assert.equal(cleanupCount.testHookErrors, 1);
  // Jest copies a beforeAll timeout onto each test below it; it stays one timeout.
  const suiteTimeout = await receipt([
    { kind: "timeout", hook: "beforeAll", error: circusTimeout("hook") },
  ]);
  assert.equal(suiteTimeout.errors, 0, JSON.stringify(suiteTimeout));
  assert.equal(suiteTimeout.timeouts, 1);
  const testTimeout = await receipt([
    { kind: "assertion", error: circusTimeout("test") },
  ]);
  assert.equal(testTimeout.errors, 0, JSON.stringify(testTimeout));
  assert.equal(testTimeout.timeouts, 1);
  // Only that exact string is a timeout. An application error resembling it
  // stays a suite hook error, which no timeout policy counts.
  for (const error of [
    new Error("Exceeded timeout of external API"),
    "Exceeded timeout of external API",
    new Error(circusTimeout("hook")),
    circusTimeout("hook", 25),
    circusTimeout("test"),
  ]) {
    const report = await receipt([{ kind: "suite", hook: "beforeAll", error }]);
    assert.equal(report.timeouts, 0, JSON.stringify(report));
    assert.equal(report.errors, 1);
    assert.equal(report.testHookErrors, 0);
  }
  for (const hook of ["beforeEach", "afterEach"]) {
    const report = await receipt([{ kind: "hook", hook }]);
    assert.equal(report.failed, 1);
    assert.equal(report.errors, 1);
    assert.equal(report.testHookErrors, 1);
  }
  for (const failures of [
    [{ kind: "suite", hook: "beforeAll" }],
    [{ kind: "suite", hook: "afterAll", attached: false }],
    [{ kind: "cleanup", attached: false }],
    [{ kind: "unknown", observed: false }],
    [
      { kind: "assertion" },
      { kind: "cleanup" },
      { kind: "suite", hook: "afterAll", attached: false },
    ],
  ]) {
    const report = await receipt(failures);
    assert.ok(report.errors > report.testHookErrors, JSON.stringify(report));
  }
  for (const modifyEvent of [
    (event) => {
      event.version = 1;
    },
    (event) => {
      event.executionId = "stale";
    },
    (event) => {
      event.file = "another-test.js";
    },
    (event) => {
      delete event.testHookErrors;
    },
    (event) => {
      event.testHookErrors = "1";
    },
    (event) => {
      event.testHookErrors = 1.5;
    },
    (event) => {
      event.testHookErrors = Number.MAX_SAFE_INTEGER + 1;
    },
    (event) => {
      event.testHookErrors = -1;
    },
    (event) => {
      event.testHookErrors = 2;
    },
    (event) => {
      event.failed = 0;
    },
    (event) => {
      event.retries = 1;
    },
    (event) => {
      event.unattributedErrors = "0";
    },
    (event) => {
      event.passed = 1;
    },
  ]) {
    const report = await receipt([{ kind: "cleanup" }], { modifyEvent });
    assert.ok(report.errors > report.testHookErrors, JSON.stringify(report));
  }
  for (const modifyResult of [
    (result) => {
      result.numRuntimeErrorTestSuites = 1;
    },
    (result) => {
      result.wasInterrupted = true;
    },
    (result) => {
      result.testResults[0].testExecError = { message: "load failed" };
    },
    (result) => {
      result.numFailedTests = 2;
    },
    (result) => {
      result.testResults[0].numFailingTests = 2;
    },
    (result) => {
      result.testResults.push(result.testResults[0]);
    },
  ]) {
    const report = await receipt([{ kind: "cleanup" }], { modifyResult });
    assert.ok(report.errors > report.testHookErrors, JSON.stringify(report));
  }
  console.log(
    "Jest hook evidence checks passed: only per-test hook errors are attributable.",
  );
} finally {
  process.chdir(previousCwd);
  if (previousReceipt === undefined) delete process.env.SESHAT_RECEIPT;
  else process.env.SESHAT_RECEIPT = previousReceipt;
  if (previousId === undefined) delete process.env.SESHAT_EXECUTION_ID;
  else process.env.SESHAT_EXECUTION_ID = previousId;
  if (previousEnvironment === undefined)
    delete process.env.SESHAT_JEST_ENVIRONMENT;
  else process.env.SESHAT_JEST_ENVIRONMENT = previousEnvironment;
  rmSync(work, { recursive: true, force: true });
}
