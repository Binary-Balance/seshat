// Setup the proof scripts share. Importing it has no side effects.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export { until } from "./process.mjs";

export const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../..");

// Cargo's local build, for a proof run that names no binary.
export function targetBinary(name, profile = "release") {
  const suffix = process.platform === "win32" ? ".exe" : "";
  return join(repo, "crates/seshat/target", profile, name + suffix);
}

// A relative override resolves against the current directory: CI and the
// docs pass paths relative to where they run the proof.
export const cliBinary = resolve(
  process.env.SESHAT_CLI_BINARY ?? targetBinary("seshat"),
);
export const proofBinary = resolve(
  process.env.SESHAT_PROOF_BINARY ?? targetBinary("seshat-proofs"),
);
export const consoleHelperBinary = resolve(
  process.env.SESHAT_CONSOLE_HELPER_BINARY ??
    targetBinary("windows-console-helper"),
);

export const typescriptCompiler = join(
  repo,
  "benchmarks/node_modules/typescript/bin/tsc",
);

export const sha256 = (data) => createHash("sha256").update(data).digest("hex");

export function workDirectory(prefix) {
  const parent = join(repo, "work/assurance-proofs");
  mkdirSync(parent, { recursive: true });
  return mkdtempSync(join(parent, `${prefix}-`));
}

// Call this last, once the proof has passed. A failure throws before it and
// keeps everything for diagnosis; dependency copies and scratch are large and
// reproducible.
export function removeAfterSuccess(paths) {
  for (const path of paths)
    rmSync(path, { recursive: true, force: true, maxRetries: 3 });
}

export function assertScratchEmpty(scratch, message) {
  assert.deepEqual(readdirSync(scratch), [], message);
}

// Replaces each [path, placeholder] pair in order. JSON escapes Windows path
// separators, and tools such as Vite print them as forward slashes, so those
// forms are replaced too.
export function sanitize(value, replacements) {
  let text = JSON.stringify(value);
  for (const [path, placeholder] of replacements)
    for (const form of [
      JSON.stringify(path).slice(1, -1),
      path.replaceAll("\\", "/"),
      path,
    ])
      text = text.replaceAll(form, placeholder);
  return JSON.parse(text);
}

export function writeEvidence(path, value, replacements = []) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(
    path,
    JSON.stringify(sanitize(value, replacements), null, 2) + "\n",
  );
}
