import assert from "node:assert/strict";
import test from "node:test";
import { alive } from "./liveness.mjs";
import {
  nodeCommand,
  runProcess,
  rustFreeEnvironment,
  until,
} from "./process.mjs";

const node = (source, ...options) =>
  runProcess(nodeCommand, ["-e", source], process.cwd(), {}, ...options);

test("a child that ignores SIGTERM is killed at the deadline", async () => {
  const result = await node(
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
    1000,
  );
  assert.equal(result.timedOut, true);
  assert.ok(result.ms < 10_000, `took ${result.ms}ms`);
});

test(
  "a grandchild holding the output pipe does not outlive its parent",
  { skip: process.platform === "win32" && "taskkill needs a live parent" },
  async () => {
    const grandchild = JSON.stringify(
      "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
    );
    const result = await node(
      `const child = require('node:child_process').spawn(process.execPath, ['-e', ${grandchild}], {stdio: 'inherit'});
      child.unref();
      console.log(child.pid);`,
      30_000,
    );
    assert.equal(result.timedOut, false);
    assert.equal(result.status, 0);
    assert.ok(result.ms < 10_000, `took ${result.ms}ms`);
    const pid = Number(result.stdout);
    await until(() => !alive(pid), "grandchild exit", 5000);
  },
);

test("restartDeadline lets a command that reports progress finish", async () => {
  // Ticks run for 3 s, beyond the 2 s deadline, with ample slack per tick.
  const ticking =
    "let n = 0; const t = setInterval(() => { process.stderr.write('tick\\n'); if (++n === 30) clearInterval(t); }, 100);";
  const restarted = await node(ticking, 2000, {
    onStderr: (text, stderr, restartDeadline) => restartDeadline(),
  });
  assert.equal(restarted.timedOut, false);
  assert.equal(restarted.status, 0);
  assert.equal(restarted.stderr, "tick\n".repeat(30));
  assert.equal((await node(ticking, 2000)).timedOut, true);
});

test("a character split across output chunks stays intact", async () => {
  const result = await node(
    "process.stdout.write(Buffer.from([0xf0, 0x9f])); setTimeout(() => process.stdout.write(Buffer.from([0x8e, 0xb8])), 100);",
    5000,
  );
  assert.equal(result.stdout, "🎸");
});

for (const key of ["PATH", "Path", "pAtH"]) {
  test(`Rust-free Windows proof preserves Node with ${key}`, () => {
    // Windows process.env lookups ignore case; a spread copy is a plain object.
    const variables = { [key]: "C:/node;C:/cargo;C:/Windows" };
    const env = new Proxy(variables, {
      get(target, name) {
        return target[
          Object.keys(target).find(
            (key) => key.toUpperCase() === String(name).toUpperCase(),
          )
        ];
      },
    });
    const value = rustFreeEnvironment(
      env,
      "win32",
      (path) => path === "C:\\cargo\\cargo.exe",
    );
    assert.equal(value.PATH, "C:/node;C:/Windows");
    assert.deepEqual(
      Object.keys(value).filter((key) => key.toUpperCase() === "PATH"),
      ["PATH"],
    );
  });
}
