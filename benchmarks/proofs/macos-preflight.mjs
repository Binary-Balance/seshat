import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { release } from "node:os";
import { firstLine, probe, publicProbe } from "./preflight-probes.mjs";
import {
  option,
  provenance,
  runPreflight,
  runnerImage,
  rustInfo,
} from "./unix-preflight.mjs";
import {
  nodeVersion,
  rustVersion as expectedRust,
} from "../../packaging/toolchain.mjs";

const expectedNode = `v${nodeVersion}`;
const expectedDeploymentTarget = "15.0";

function translatedProbe() {
  // Native Intel lacks this key; omit sysctl -i so only its diagnostic is treated as absence.
  const result = spawnSync("sysctl", ["-n", "sysctl.proc_translated"], {
    encoding: "utf8",
  });
  const stderr = (result.stderr ?? "").trim();
  const absentKey = result.status !== 0 && /unknown oid/i.test(stderr);
  return {
    value:
      result.status === 0 ? firstLine(result.stdout) : absentKey ? "0" : null,
    status: result.status ?? null,
    absentKey,
    error: result.error?.code ?? null,
  };
}

function pullRequestHead() {
  const eventPath = process.env.GITHUB_EVENT_PATH;
  if (!eventPath) return null;
  try {
    return (
      JSON.parse(readFileSync(eventPath, "utf8")).pull_request?.head?.sha ??
      null
    );
  } catch {
    return null;
  }
}

function collect({ cpu, target, runner }) {
  const productVersion = probe("sw_vers", ["-productVersion"]).version;
  const translated = translatedProbe();
  const machine = probe("sysctl", ["-n", "hw.machine"]);
  const unameMachine = probe("uname", ["-m"]);
  const unameRelease = probe("uname", ["-r"]);
  const sdk = probe("xcrun", ["--sdk", "macosx", "--show-sdk-version"]);
  const clang = probe("clang");
  const rust = rustInfo();
  const npm = probe("npm", ["--version"]);
  const deploymentTarget = process.env.MACOSX_DEPLOYMENT_TARGET ?? null;
  return {
    schemaVersion: 1,
    kind: `seshat-macos-${cpu}-preflight`,
    capturedAt: new Date().toISOString(),
    candidate: {
      runner,
      os: "macOS 15",
      cpu,
      target,
      node: nodeVersion,
      deploymentTarget,
    },
    environment: {
      platform: process.platform,
      os: { productVersion },
      architecture: {
        node: process.arch,
        unameMachine: unameMachine.version,
        machine: machine.version,
        translated: translated.value,
        translatedProbe: {
          status: translated.status,
          absentKey: translated.absentKey,
          error: translated.error,
        },
      },
      kernel: { release: release(), unameRelease },
      node: { version: process.version },
      npm: publicProbe(npm),
      toolchain: { rust, clang: publicProbe(clang), sdk: publicProbe(sdk) },
      deploymentTarget,
      runnerImage: runnerImage(runner),
    },
    provenance: { ...provenance(), pullRequestHead: pullRequestHead() },
  };
}

function validate(report) {
  const failures = [];
  const candidate = report.candidate ?? {};
  const environment = report.environment ?? {};
  const architecture = environment.architecture ?? {};
  const toolchain = environment.toolchain ?? {};
  const rust = toolchain.rust ?? {};
  const expectedMachine = candidate.cpu === "arm64" ? "arm64" : "x86_64";
  const expectedTarget =
    candidate.cpu === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";
  const version = environment.os?.productVersion;
  if (environment.platform !== "darwin")
    failures.push(
      `OS: expected macOS, got ${environment.platform ?? "unknown"}`,
    );
  if (!/^15\./.test(version ?? ""))
    failures.push(`OS: expected macOS 15, got ${version ?? "unknown"}`);
  if (candidate.cpu !== "x64" && candidate.cpu !== "arm64")
    failures.push(`CPU: unsupported candidate ${candidate.cpu ?? "unknown"}`);
  if (architecture.node !== candidate.cpu)
    failures.push(
      `architecture: expected process.arch=${candidate.cpu}, got ${architecture.node ?? "unknown"}`,
    );
  if (architecture.unameMachine !== expectedMachine)
    failures.push(
      `architecture: expected uname -m=${expectedMachine}, got ${architecture.unameMachine ?? "unknown"}`,
    );
  if (architecture.machine !== expectedMachine)
    failures.push(
      `architecture: expected hw.machine=${expectedMachine}, got ${architecture.machine ?? "unknown"}`,
    );
  if (architecture.translated !== "0")
    failures.push(
      `Rosetta: expected sysctl.proc_translated=0, got ${architecture.translated ?? "unknown"}`,
    );
  if (candidate.target !== expectedTarget)
    failures.push(
      `Rust target: expected ${expectedTarget}, got ${candidate.target ?? "unknown"}`,
    );
  if (environment.node?.version !== expectedNode)
    failures.push(
      `Node: expected ${expectedNode}, got ${environment.node?.version ?? "unknown"}`,
    );
  if (!environment.npm?.available) failures.push("npm: npm is unavailable");
  if (environment.deploymentTarget !== expectedDeploymentTarget)
    failures.push(
      `deployment target: expected ${expectedDeploymentTarget}, got ${environment.deploymentTarget ?? "unknown"}`,
    );
  if (!toolchain.sdk?.available)
    failures.push("SDK: xcrun macOS SDK is unavailable");
  if (!toolchain.clang?.available) failures.push("Clang: clang is unavailable");
  if (!rust.rustc?.available || !rust.cargo?.available)
    failures.push("Rust: rustc and cargo are required before the build");
  if (!rust.rustc?.version?.startsWith(`rustc ${expectedRust}`))
    failures.push(
      `rustc: expected ${expectedRust}, got ${rust.rustc?.version ?? "unknown"}`,
    );
  if (!rust.cargo?.version?.startsWith(`cargo ${expectedRust}`))
    failures.push(
      `cargo: expected ${expectedRust}, got ${rust.cargo?.version ?? "unknown"}`,
    );
  if (rust.host !== candidate.target)
    failures.push(
      `Rust host: expected ${candidate.target}, got ${rust.host ?? "unknown"}`,
    );
  return failures;
}

const passing = {
  candidate: { cpu: "arm64", target: "aarch64-apple-darwin" },
  environment: {
    platform: "darwin",
    os: { productVersion: "15.7.1" },
    architecture: {
      node: "arm64",
      unameMachine: "arm64",
      machine: "arm64",
      translated: "0",
    },
    node: { version: expectedNode },
    npm: { available: true },
    deploymentTarget: expectedDeploymentTarget,
    toolchain: {
      sdk: { available: true },
      clang: { available: true },
      rust: {
        rustc: { available: true, version: `rustc ${expectedRust}` },
        cargo: { available: true, version: `cargo ${expectedRust}` },
        host: "aarch64-apple-darwin",
      },
    },
  },
};

function selfCheckTranslatedProbe() {
  if (process.platform !== "darwin") return;
  const actual = translatedProbe();
  assert.equal(actual.value, "0");
  assert.equal(actual.error, null);
  assert.equal(actual.status === 0 || actual.absentKey, true);
  if (process.arch === "x64") assert.equal(actual.absentKey, true);
}

runPreflight({
  label: "macOS",
  defaultOutput: "macos-preflight.json",
  collect: () =>
    collect({
      cpu: option("--cpu"),
      target: option("--target"),
      runner: option("--runner"),
    }),
  validate,
  selfCheck: {
    passing,
    failures: [
      [
        (value) => {
          value.environment.platform = "linux";
        },
        "expected macOS",
      ],
      [
        (value) => {
          value.environment.architecture.translated = "1";
        },
        "Rosetta",
      ],
      [
        (value) => {
          value.environment.architecture.unameMachine = "x86_64";
        },
        "uname",
      ],
      [
        (value) => {
          value.environment.os.productVersion = "14.7";
        },
        "macOS 15",
      ],
      [
        (value) => {
          value.environment.deploymentTarget = "14.0";
        },
        "deployment target",
      ],
      [
        (value) => {
          value.environment.toolchain.rust.host = "x86_64-apple-darwin";
        },
        "Rust host",
      ],
      [
        (value) => {
          value.candidate.cpu = "ppc64";
        },
        "CPU: unsupported",
      ],
      [
        (value) => {
          value.environment.architecture.node = "x64";
        },
        "process.arch",
      ],
      [
        (value) => {
          value.environment.architecture.machine = "x86_64";
        },
        "hw.machine",
      ],
      [
        (value) => {
          value.candidate.target = "x86_64-apple-darwin";
        },
        "Rust target",
      ],
      [
        (value) => {
          value.environment.node.version = "v0.0.0";
        },
        "Node: expected",
      ],
      [
        (value) => {
          value.environment.npm.available = false;
        },
        "npm is unavailable",
      ],
      [
        (value) => {
          value.environment.toolchain.sdk.available = false;
        },
        "SDK:",
      ],
      [
        (value) => {
          value.environment.toolchain.clang.available = false;
        },
        "Clang:",
      ],
      [
        (value) => {
          value.environment.toolchain.rust.cargo.available = false;
        },
        "rustc and cargo are required",
      ],
      [
        (value) => {
          value.environment.toolchain.rust.rustc.version = "rustc 0.0.0";
        },
        "rustc: expected",
      ],
      [
        (value) => {
          value.environment.toolchain.rust.cargo.version = "cargo 0.0.0";
        },
        "cargo: expected",
      ],
    ],
    also: selfCheckTranslatedProbe,
  },
});
