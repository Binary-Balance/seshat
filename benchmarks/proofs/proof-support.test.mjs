import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { join, relative } from "node:path";
import test from "node:test";
import {
  removeAfterSuccess,
  repo,
  sanitize,
  workDirectory,
  writeEvidence,
} from "./proof-support.mjs";

test("sanitize replaces raw, JSON-escaped and forward-slash forms in order", () => {
  const work = String.raw`C:\repo\work`;
  const value = {
    [work]: String.raw`C:\repo\work\input`,
    printed: "C:/repo/work/input",
    project: String.raw`C:\repo\outside`,
  };
  assert.deepEqual(
    sanitize(value, [
      [work, "<work>"],
      [String.raw`C:\repo`, "<repo>"],
    ]),
    {
      "<work>": "<work>\\input",
      printed: "<work>/input",
      project: "<repo>\\outside",
    },
  );
});

test("evidence keeps its result and the cleanup removes only what it names", () => {
  const work = workDirectory("proof-support-test");
  try {
    assert.match(
      relative(join(repo, "work/assurance-proofs"), work),
      /^proof-support-test-/,
    );
    const scratch = join(work, "scratch");
    mkdirSync(join(scratch, "nested"), { recursive: true });
    const result = join(work, "evidence/result.json");
    writeEvidence(result, { path: join(work, "input") }, [[work, "<work>"]]);
    removeAfterSuccess([scratch, join(work, "missing")]);
    assert.equal(existsSync(scratch), false);
    assert.deepEqual(JSON.parse(readFileSync(result, "utf8")), {
      path: join("<work>", "input"),
    });
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
