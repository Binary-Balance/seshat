import assert from "node:assert/strict";
import { basename } from "node:path";
import test from "node:test";
import { runSuites } from "./runner-compatibility.mjs";

const node = process.versions.node;
const proof = (verdict, report) => () =>
  JSON.stringify({
    "module-guard": { outcomes: [{ verdict, evidence: { report } }] },
  });

// Exercise the real wrapper with elapsed suite times instead of waiting ten minutes.
for (const platform of ["win32", "linux", "darwin"]) {
  test(`${platform} compatibility budgets allow the full parallel proof`, (t) => {
    t.mock.method(console, "log", () => {});
    const evidence = { checks: [] };
    const calls = [];
    runSuites({
      output: "<output>",
      jestDeps: "<jest-deps>",
      payload: { binaryPath: "<binary>", tarball: "<archive>" },
      env: {},
      evidence,
      platform,
      write() {},
      read: proof("killed", { node, moduleFailures: [{}] }),
      run(command, args, options) {
        const name = basename(args[0], ".mjs");
        calls.push(name);
        // A healthy Windows run passed 19/20 cancellation checks before its 600 s cutoff.
        // A slow Intel macOS run had matched 17 of 18 selection cases at 30 minutes (#400).
        const macSelection =
          platform === "darwin" && name === "jest-node-selection";
        const elapsedMs =
          platform === "win32" && name === "parallel"
            ? 610_000
            : macSelection
              ? 2_040_000
              : 1_000;
        if (options.timeout < elapsedMs) {
          return {
            status: null,
            stdout: "",
            stderr: "",
            error: Object.assign(new Error("spawnSync ETIMEDOUT"), {
              code: "ETIMEDOUT",
            }),
          };
        }
        if (name !== "parallel" || platform !== "win32") {
          assert.equal(
            options.timeout,
            macSelection
              ? 2_700_000
              : ["jest-expo-check", "jest-node-selection"].includes(name)
                ? 1_800_000
                : 600_000,
          );
        }
        assert.ok(options.timeout <= 2_700_000, "suite remains bounded");
        return { status: 0, stdout: "", stderr: "" };
      },
    });
    assert.deepEqual(calls, [
      "cli",
      "parallel",
      "node-load-failure",
      "jest-hook-errors",
      "jest-check",
      "jest-expo-check",
      "vitest-check",
      "jest-node-selection",
    ]);
    assert.equal(evidence.checks.length, calls.length);
    assert.ok(evidence.checks.every((check) => check.passed));
    assert.deepEqual(evidence.importFailureObserver, {
      node,
      state: "active",
      verdict: "killed",
    });
  });
}

for (const [name, reportNode, verdict, moduleFailures] of [
  ["inactive observer", node, "execution-error", []],
  ["wrong runtime", "24.0.0", "killed", [{}]],
]) {
  test(`compatibility fails for ${name} despite a successful child process`, (t) => {
    t.mock.method(console, "log", () => {});
    const evidence = { checks: [] };
    const summaries = [];
    assert.throws(
      () =>
        runSuites({
          output: "<output>",
          jestDeps: "<jest-deps>",
          payload: { binaryPath: "<binary>", tarball: "<archive>" },
          env: {},
          evidence,
          platform: "linux",
          run() {
            return { status: 0, stdout: "", stderr: "" };
          },
          read: proof(verdict, { node: reportNode, moduleFailures }),
          write(path, contents) {
            if (basename(path) === "summary.json")
              summaries.push(JSON.parse(contents));
          },
        }),
      /must prove an active import-failure observer/,
    );
    assert.equal(evidence.checks.at(-1).name, "node-load-failure");
    assert.equal(evidence.checks.at(-1).passed, false);
    assert.equal(summaries.at(-1).checks.at(-1).passed, false);
  });
}
