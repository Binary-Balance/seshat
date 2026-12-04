import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// rust-toolchain.toml and .node-version pin the project's toolchain; scripts read it from there.
const read = (name) =>
  readFileSync(new URL(`../${name}`, import.meta.url), "utf8");
export const nodeVersion = read(".node-version").trim();
const rustChannel = read("rust-toolchain.toml").match(/^channel = "([^"]+)"/m);
assert.ok(rustChannel, "rust-toolchain.toml must name a channel");
export const rustVersion = rustChannel[1];
