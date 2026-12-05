// The environment preflight for the Linux and macOS hosts. Each host's script passes runPreflight how to
// collect its report, its checks and its self-check fixtures; the two Linux hosts share linuxPreflight.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { release } from "node:os";
import { nodeVersion } from "../../packaging/toolchain.mjs";
import { probe, publicProbe } from "./preflight-probes.mjs";
import { writeEvidence } from "./proof-support.mjs";

export function option(name) {
  const index = process.argv.indexOf(name);
  assert.ok(index >= 0 && process.argv[index + 1], `${name} needs a value`);
  return process.argv[index + 1];
}

export function rustInfo() {
  const rustc = probe("rustc");
  const details = rustc.available ? probe("rustc", ["-vV"]) : null;
  return {
    rustc: publicProbe(rustc),
    cargo: publicProbe(probe("cargo")),
    host: details?.text.match(/^host:\s*(.+)$/m)?.[1] ?? null,
  };
}

export const runnerImage = (label) => ({
  label,
  os: process.env.RUNNER_OS ?? null,
  architecture: process.env.RUNNER_ARCH ?? null,
  name: process.env.RUNNER_NAME ?? null,
  imageOS: process.env.ImageOS ?? null,
  imageVersion: process.env.ImageVersion ?? null,
});

function sourceCommit() {
  if (process.env.GITHUB_SHA) return process.env.GITHUB_SHA;
  const result = probe("git", ["rev-parse", "HEAD"]);
  return result.available ? result.version : null;
}

export const provenance = () => ({
  repository: process.env.GITHUB_REPOSITORY ?? null,
  ref: process.env.GITHUB_REF ?? null,
  event: process.env.GITHUB_EVENT_NAME ?? null,
  workflow: process.env.GITHUB_WORKFLOW ?? null,
  workflowRef: process.env.GITHUB_WORKFLOW_REF ?? null,
  workflowSha: process.env.GITHUB_WORKFLOW_SHA ?? null,
  job: process.env.GITHUB_JOB ?? null,
  runId: process.env.GITHUB_RUN_ID ?? null,
  runAttempt: process.env.GITHUB_RUN_ATTEMPT ?? null,
  sourceCommit: sourceCommit(),
});

export function runPreflight({
  label,
  defaultOutput,
  collect,
  validate,
  selfCheck,
}) {
  if (process.argv.includes("--self-check")) {
    assert.deepEqual(validate(selfCheck.passing), []);
    for (const [change, expected] of selfCheck.failures) {
      const report = structuredClone(selfCheck.passing);
      change(report);
      assert.ok(
        validate(report).join("\n").includes(expected),
        `self-check did not report: ${expected}`,
      );
    }
    selfCheck.also?.();
    console.log(`${label} preflight self-check passed`);
    return;
  }
  const path = process.argv.includes("--output")
    ? option("--output")
    : defaultOutput;
  const report = collect();
  const failures = validate(report);
  report.validation = { passed: failures.length === 0, failures };
  writeEvidence(path, report);
  if (failures.length) {
    console.error(failures.join("\n"));
    process.exitCode = 1;
  } else {
    console.log(`${label} preflight passed. Artifact: ${path}`);
  }
}

const linux = {
  node: `v${nodeVersion}`,
  os: { id: "ubuntu", version: "22.04", codename: "jammy" },
  glibc: "2.35",
};

function readRelease() {
  try {
    return Object.fromEntries(
      readFileSync("/etc/os-release", "utf8")
        .split("\n")
        .flatMap((line) => {
          const match = line.match(/^([A-Z_]+)=(.*)$/);
          return match ? [[match[1], match[2].replace(/^"|"$/g, "")]] : [];
        }),
    );
  } catch {
    return {};
  }
}

function kernelAtLeast(value, floor) {
  const match = String(value ?? "").match(/^(\d+)\.(\d+)/);
  if (!match) return false;
  const major = Number(match[1]);
  const minor = Number(match[2]);
  return major > floor.major || (major === floor.major && minor >= floor.minor);
}

// `kernelFloor` and `floorCandidate` belong to a host that enforces a minimum kernel; the others omit both.
// Such a host passes its own self-check fixtures, so dropping the floor from its data fails its self-check.
export function linuxPreflight({
  name,
  label,
  runner,
  architecture,
  unameMachine,
  rustHost,
  kernelFloor,
  floorCandidate,
  selfCheck = {},
}) {
  function collect() {
    const osRelease = readRelease();
    const machine = probe("uname", ["-m"]).version;
    const unameRelease = probe("uname", ["-r"]).version;
    const kernelRelease = release();
    const npm = probe("npm", ["--version"]);
    const rust = rustInfo();
    const killVersion = probe("kill");
    let posixKillAvailable = true;
    let posixKillError = null;
    try {
      process.kill(process.pid, 0);
    } catch (error) {
      posixKillAvailable = false;
      posixKillError = error.code ?? error.name;
    }
    return {
      schemaVersion: 1,
      kind: `seshat-${name}-preflight`,
      capturedAt: new Date().toISOString(),
      candidate: {
        runner,
        userspace: "Ubuntu 22.04 / glibc 2.35",
        ...floorCandidate,
        node: nodeVersion,
      },
      environment: {
        platform: process.platform,
        os: { release: osRelease },
        architecture: { node: process.arch, unameMachine: machine },
        kernel: {
          release: kernelRelease,
          unameRelease,
          ...(kernelFloor && {
            meetsCandidateFloor: kernelAtLeast(kernelRelease, kernelFloor),
          }),
        },
        glibc:
          process.report?.getReport?.().header?.glibcVersionRuntime ?? null,
        node: { version: process.version },
        npm: publicProbe(npm),
        toolchain: {
          rust,
          gcc: publicProbe(probe("gcc")),
          gxx: publicProbe(probe("g++")),
          clang: publicProbe(probe("clang")),
          cc: publicProbe(probe("cc")),
          linker: publicProbe(probe("ld")),
          make: publicProbe(probe("make")),
          python: publicProbe(probe("python3")),
        },
        kill: {
          available: posixKillAvailable && killVersion.available,
          status: killVersion.status,
          error:
            posixKillError ??
            (killVersion.available ? null : killVersion.error),
          version: killVersion.version,
        },
        runnerImage: runnerImage(runner),
      },
      provenance: provenance(),
    };
  }

  function validate(report) {
    const failures = [];
    const environment = report.environment;
    const os = environment.os.release;
    if (environment.platform !== "linux")
      failures.push(
        `OS: expected Linux, got ${environment.platform ?? "unknown"}`,
      );
    if (environment.architecture.node !== architecture) {
      failures.push(
        `architecture: expected process.arch=${architecture}, got ${environment.architecture.node ?? "unknown"}`,
      );
    }
    if (environment.architecture.unameMachine !== unameMachine) {
      failures.push(
        `architecture: expected uname -m=${unameMachine}, got ${environment.architecture.unameMachine ?? "unknown"}`,
      );
    }
    if (
      os.ID !== linux.os.id ||
      os.VERSION_ID !== linux.os.version ||
      os.VERSION_CODENAME !== linux.os.codename
    ) {
      failures.push(
        `OS: expected Ubuntu 22.04 (jammy), got ${os.PRETTY_NAME ?? "unknown"}`,
      );
    }
    if (environment.glibc !== linux.glibc)
      failures.push(
        `glibc: expected ${linux.glibc}, got ${environment.glibc ?? "unknown"}`,
      );
    if (environment.node.version !== linux.node)
      failures.push(
        `Node: expected ${linux.node}, got ${environment.node.version ?? "unknown"}`,
      );
    if (
      kernelFloor &&
      (!environment.kernel.meetsCandidateFloor ||
        !kernelAtLeast(environment.kernel.release, kernelFloor))
    ) {
      failures.push(
        `kernel: expected Linux ${kernelFloor.major}.${kernelFloor.minor} or newer, got ${environment.kernel.release ?? "unknown"}`,
      );
    }
    if (!environment.kill.available)
      failures.push("kill: POSIX kill -0 is unavailable");
    const rust = environment.toolchain.rust;
    if (rust.rustc.available && rust.host !== rustHost)
      failures.push(
        `Rust host: expected ${rustHost}, got ${rust.host ?? "unknown"}`,
      );
    return failures;
  }

  const passing = {
    environment: {
      platform: "linux",
      os: {
        release: {
          ID: "ubuntu",
          VERSION_ID: "22.04",
          VERSION_CODENAME: "jammy",
        },
      },
      architecture: { node: architecture, unameMachine },
      glibc: "2.35",
      node: { version: linux.node },
      kill: { available: true },
      toolchain: { rust: { rustc: { available: false }, host: null } },
      ...selfCheck.environment,
    },
  };
  const failures = [
    [
      (report) => {
        report.environment.platform = "darwin";
      },
      "expected Linux",
    ],
    [
      (report) => {
        report.environment.architecture.node = "other";
      },
      "process.arch",
    ],
    [
      (report) => {
        report.environment.architecture.unameMachine = "other";
      },
      "uname -m",
    ],
    [
      (report) => {
        report.environment.os.release.VERSION_ID = "24.04";
      },
      "Ubuntu 22.04",
    ],
    [
      (report) => {
        report.environment.glibc = "2.34";
      },
      "glibc",
    ],
    [
      (report) => {
        report.environment.node.version = "v22.0.0";
      },
      "Node",
    ],
    [
      (report) => {
        report.environment.kill.available = false;
      },
      "kill",
    ],
    [
      (report) => {
        report.environment.toolchain.rust.rustc.available = true;
        report.environment.toolchain.rust.host = "other";
      },
      "Rust host",
    ],
    ...(selfCheck.failures ?? []),
  ];
  return {
    label,
    defaultOutput: `${name}-preflight.json`,
    collect,
    validate,
    selfCheck: { passing, failures },
  };
}
