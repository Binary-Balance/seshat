import assert from "node:assert/strict";
import test from "node:test";
import { rustFreeEnvironment } from "./process.mjs";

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
