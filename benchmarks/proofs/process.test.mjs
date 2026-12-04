import assert from "node:assert/strict";
import test from "node:test";
import { nodeCommand, runProcess, rustFreeEnvironment } from "./process.mjs";

const node = (source, ...options) =>
  runProcess(nodeCommand, ["-e", source], process.cwd(), {}, ...options);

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
