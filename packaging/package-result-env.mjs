// Prints the package result fields that the Linux and macOS package workflows
// use, as NAME=value lines for $GITHUB_ENV, so later steps read the result once.
// The names avoid SESHAT_*, which proof scripts read from the environment.
// Usage: node packaging/package-result-env.mjs <package-result.json>
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const result = JSON.parse(readFileSync(process.argv[2], "utf8"));
const fields = {
  PACKAGE_TARBALL: result.tarball,
  PACKAGE_TARBALL_SHA256: result.tarballSha256,
  PACKAGE_BINARY_PATH: result.binaryPath,
  PACKAGE_BINARY_SHA256: result.binary,
  PACKAGE_PROOF_BINARY: result.proofBinary,
  PACKAGE_STANDALONE: result.standalone?.path,
  PACKAGE_STANDALONE_SHA256: result.standalone?.sha256,
};
for (const [name, value] of Object.entries(fields)) {
  // One line each: a newline would inject another variable into $GITHUB_ENV.
  assert.ok(
    typeof value === "string" && /^[^\r\n]+$/.test(value),
    `${name} must be one non-empty line`,
  );
  console.log(`${name}=${value}`);
}
