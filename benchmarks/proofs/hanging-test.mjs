// Write a node:test file whose test never finishes, so the npm package proof
// can cancel it, and the readiness check can pause its receipt write.
import { writeFileSync } from "node:fs";
import { join } from "node:path";

export function writeHangingTest(project, signalReady, signalStop) {
  // Failure cleanup is independent of native supervision and never signals saved PIDs.
  const fixtureCleanup = `setInterval(() => { if (existsSync(${JSON.stringify(signalStop)})) process.exit(0); }, 20); setTimeout(() => process.exit(0), 120_000);`;
  writeFileSync(
    join(project, "hang.mjs"),
    [
      "import {test} from 'node:test';",
      "import {spawn} from 'node:child_process';",
      "import {existsSync, renameSync, writeFileSync} from 'node:fs';",
      fixtureCleanup,
      `const descendant = spawn(process.execPath, ['-e', ${JSON.stringify("const {existsSync} = require('node:fs');" + fixtureCleanup)}], {stdio: 'ignore'});`,
      // The reader polls for existence, so publish only the complete JSON receipt.
      "test('launcher cancellation', async () => {",
      `  writeFileSync(${JSON.stringify(signalReady + ".tmp")}, JSON.stringify({cwd: process.cwd(), pid: process.pid, descendant: descendant.pid}));`,
      `  renameSync(${JSON.stringify(signalReady + ".tmp")}, ${JSON.stringify(signalReady)});`,
      "  if (process.env.SESHAT_CONSOLE_READY) writeFileSync(process.env.SESHAT_CONSOLE_READY, 'ready\\n');",
      "  await new Promise(() => {});",
      "});",
    ].join("\n"),
  );
}
