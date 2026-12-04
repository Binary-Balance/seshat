// Release install jobs first confirm the pinned Node and npm run on the host
// that the target names, so their evidence describes the intended platform.
// Usage: node benchmarks/proofs/host-runtime-check.mjs <target>
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { validateHost } from "./registry-install.mjs";
import { nodeVersion } from "../../packaging/toolchain.mjs";

assert.equal(process.version, `v${nodeVersion}`);
// The npm on PATH is the one a consumer runs; Windows needs a shell for npm.cmd.
const [npm, options] =
  process.platform === "win32" ? ["npm.cmd", { shell: true }] : ["npm", {}];
assert.equal(
  execFileSync(npm, ["--version"], { encoding: "utf8", ...options }).trim(),
  "11.19.0",
);
validateHost(process.argv[2]);
