import assert from "node:assert/strict";

// Build-time facts for each native payload, in the entry package's optionalDependencies order.
// The launcher keeps its own table because it ships standalone; metadata.test.mjs checks it.
export const nativeTargets = Object.freeze(
  [
    {
      key: "linux-x64-musl",
      triple: "x86_64-unknown-linux-musl",
      packageName: "@binary-balance/seshat-linux-x64-musl",
      os: "linux",
      cpu: "x64",
      libc: "musl",
      executable: "seshat",
      elfMachine: 62,
    },
    {
      key: "linux-arm64-musl",
      triple: "aarch64-unknown-linux-musl",
      packageName: "@binary-balance/seshat-linux-arm64-musl",
      os: "linux",
      cpu: "arm64",
      libc: "musl",
      executable: "seshat",
      elfMachine: 183,
    },
    {
      key: "linux-x64",
      triple: "x86_64-unknown-linux-gnu",
      packageName: "@binary-balance/seshat-linux-x64",
      os: "linux",
      cpu: "x64",
      libc: "glibc",
      executable: "seshat",
      elfMachine: 62,
    },
    {
      key: "linux-arm64",
      triple: "aarch64-unknown-linux-gnu",
      packageName: "@binary-balance/seshat-linux-arm64",
      os: "linux",
      cpu: "arm64",
      libc: "glibc",
      executable: "seshat",
      elfMachine: 183,
    },
    {
      key: "darwin-x64",
      triple: "x86_64-apple-darwin",
      packageName: "@binary-balance/seshat-darwin-x64",
      os: "darwin",
      cpu: "x64",
      libc: null,
      executable: "seshat",
    },
    {
      key: "darwin-arm64",
      triple: "aarch64-apple-darwin",
      packageName: "@binary-balance/seshat-darwin-arm64",
      os: "darwin",
      cpu: "arm64",
      libc: null,
      executable: "seshat",
    },
    {
      key: "win32-x64",
      triple: "x86_64-pc-windows-msvc",
      packageName: "@binary-balance/seshat-win32-x64",
      os: "win32",
      cpu: "x64",
      libc: null,
      executable: "seshat.exe",
    },
  ].map(Object.freeze),
);

export function nativeTarget(key) {
  const target = nativeTargets.find((value) => value.key === key);
  assert.ok(target, `unknown native target ${key}`);
  return target;
}
