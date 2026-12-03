// Run every check a contributor can run locally: `node check.mjs [rust|js|lint]`.
// The Linux x64 package workflow runs it too. A script rather than a root
// package.json, which would change npm's prefix and Node's module type lookup
// for projects that proofs generate under work/. ESLint and Prettier are
// pinned in tools/lint for the same reason.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(fileURLToPath(import.meta.url));
const manifest = ["--manifest-path", "crates/seshat/Cargo.toml"];
const lintTools = "tools/lint/node_modules";
const checks = {
  rust: [
    ["cargo", "fmt", "--all", ...manifest, "--", "--check"],
    [
      "cargo",
      "clippy",
      "--locked",
      "--all-targets",
      ...manifest,
      "--",
      "-D",
      "warnings",
    ],
    ["cargo", "test", "--locked", ...manifest],
  ],
  // Patterns pick up new test files; each file runs in its own process.
  js: [
    [
      process.execPath,
      "--test",
      "benchmarks/proofs/*.test.{mjs,cjs}",
      "packaging/*.test.{mjs,cjs}",
    ],
  ],
  lint: [
    [
      process.execPath,
      `${lintTools}/eslint/bin/eslint.js`,
      "--config",
      "tools/lint/eslint.config.mjs",
      ".",
    ],
    [
      process.execPath,
      `${lintTools}/prettier/bin/prettier.cjs`,
      "--check",
      "**/*.{mjs,cjs,js}",
    ],
  ],
};

const selected = process.argv.slice(2);
for (const name of selected) {
  if (!Object.hasOwn(checks, name))
    throw new Error(`usage: node check.mjs [${Object.keys(checks).join("|")}]`);
}
const names = selected.length ? selected : Object.keys(checks);
if (names.includes("lint") && !existsSync(join(root, lintTools))) {
  console.error(
    "ESLint and Prettier are not installed. Run: npm ci --prefix tools/lint --ignore-scripts --no-audit --no-fund",
  );
  process.exit(1);
}
const commands = names.flatMap((name) => checks[name]);
for (const [command, ...args] of commands) {
  console.log(`> ${[command, ...args].join(" ")}`);
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
