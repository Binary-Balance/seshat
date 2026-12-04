import { existsSync } from "node:fs";
import { join } from "node:path";
import { failuresOf, validateLifecycle } from "./release-consumer-summary.mjs";
import { nodeVersion, rustVersion } from "../../packaging/toolchain.mjs";
import {
  checkNpm,
  checkPackageArchives,
  checkPackageHashes,
  checkPreflight,
  checkRepeatPack,
  checkRunners,
  checkStandalone,
  checkStandaloneMatchesPackage,
  runSummary,
} from "./unix-package-summary.mjs";

// One script serves both CPUs: the preflight records which one this proof ran on.
const cpuOf = (preflight) => preflight?.candidate?.cpu ?? "unknown";

function checkBuild({ packed, build, artifactDirectory }, fail) {
  if (!build) {
    fail("BUILD.json missing");
    return;
  }
  if (!build.binarySha256) fail("BUILD.json binary hash missing");
  if (packed && build.binarySha256 !== packed.binary)
    fail("BUILD.json binary hash differs from package metadata");
  if (!/^[\w-]+-apple-darwin$/.test(build.target ?? ""))
    fail("BUILD.json target is not macOS");
  if (artifactDirectory && !existsSync(join(artifactDirectory, "BUILD.json")))
    fail("artifact missing: BUILD.json");
}

function checkBuildTarget(label, build, fail) {
  if (!/^\w+-apple-darwin$/.test(build?.target ?? ""))
    fail(`${label} build target is not macOS`);
}

function checkLifecycleLog({ lifecycle, artifactDirectory }, fail) {
  if (
    lifecycle &&
    artifactDirectory &&
    !existsSync(join(artifactDirectory, "lifecycle.log"))
  )
    fail("artifact missing: lifecycle.log");
}

runSummary({
  script: "macos-package-summary.mjs",
  label: "macOS package summary",
  inputs: {
    preflight: "preflight.json",
    packed: "package-result.json",
    npm: "npm-package.json",
    publicExamples: "public-consumer-examples.json",
    standalone: "standalone.json",
    jestExpo: "jest-expo-check.json",
    vitest: "vitest-check.json",
    build: "BUILD.json",
    lifecycle: "lifecycle.json",
    repeat: "repeat-pack.json",
  },
  nativeName: (preflight) =>
    `@binary-balance/seshat-darwin-${cpuOf(preflight)}`,
  archives: (preflight) => ({
    tarball: `seshat-macos-${cpuOf(preflight)}.tgz`,
    standalone: `seshat-macos-${cpuOf(preflight)}-standalone.tar.gz`,
    releaseNative: `seshat-darwin-${cpuOf(preflight)}-release.tgz`,
  }),
  repeatPack: (preflight) => ({
    expectedTarget: preflight?.candidate?.target,
    inputMode: "--native-macos",
  }),
  checks: [
    checkPreflight,
    checkPackageHashes,
    checkPackageArchives,
    checkRepeatPack,
    checkBuild,
    checkNpm,
    checkStandalone,
    checkRunners,
    checkLifecycleLog,
  ],
  legacyNpmChecks: 14,
  standaloneChecks: ["installed-cli", "installed-parallel"],
  checkStandaloneArchive: checkStandaloneMatchesPackage,
  checkBuildTarget,
  summary: ({ preflight, packed, build, lifecycle }, parts) => ({
    schemaVersion: 1,
    kind: `seshat-macos-${cpuOf(preflight)}-package-proof`,
    sourceCommit: parts.sourceCommit,
    testedCommit: parts.sourceCommit,
    pullRequestHead: preflight?.provenance?.pullRequestHead ?? null,
    runner: preflight?.candidate?.runner ?? null,
    os: preflight?.candidate?.os ?? "macOS 15",
    osVersion: preflight?.environment?.os?.productVersion ?? null,
    architecture: cpuOf(preflight),
    node: nodeVersion,
    rust: rustVersion,
    deploymentTarget: preflight?.environment?.deploymentTarget ?? null,
    sdk: preflight?.environment?.toolchain?.sdk?.version ?? null,
    clang: preflight?.environment?.toolchain?.clang?.version ?? null,
    preflight: parts.preflight,
    artifacts: parts.artifacts && {
      build: build ? parts.file("BUILD.json") : null,
      ...parts.artifacts,
    },
    npm: parts.npm && {
      ...parts.npm,
      tarballSha256: packed?.tarballSha256 ?? null,
    },
    publicExamples: parts.publicExamples,
    standalone: parts.standalone,
    runners: parts.runners,
    lifecycle: lifecycle
      ? {
          cases: Object.keys(lifecycle).filter((name) => name !== "completed")
            .length,
          completed: lifecycle.completed === true,
          passed:
            failuresOf((fail) => validateLifecycle(lifecycle, fail)).length ===
            0,
        }
      : null,
    repeatPack: parts.repeatPack,
    validation: parts.validation,
    limits:
      "Native macOS 15 proof on the selected GitHub-hosted CPU runner. It does not establish support for older macOS versions, Rosetta execution, the other CPU architecture, signing, notarization or public release distribution.",
  }),
  selfCheck: {
    preflight: {
      candidate: { cpu: "arm64", target: "aarch64-apple-darwin" },
      environment: {
        platform: "darwin",
        architecture: { node: "arm64", unameMachine: "arm64" },
      },
    },
    evidence: ({ build }) => ({ build }),
    failures: [
      [
        ({ evidence }) => {
          evidence.build = null;
        },
        /BUILD\.json missing/,
      ],
      [
        ({ evidence }) => {
          evidence.build = { ...evidence.build, binarySha256: null };
        },
        /BUILD\.json binary hash missing/,
      ],
      [
        ({ evidence }) => {
          evidence.build = { ...evidence.build, binarySha256: "d".repeat(64) };
        },
        /BUILD\.json binary hash differs from package metadata/,
      ],
      [
        ({ evidence }) => {
          evidence.build = {
            ...evidence.build,
            target: "aarch64-unknown-linux-gnu",
          };
        },
        /BUILD\.json target is not macOS/,
      ],
      [
        (scenario) => {
          scenario.artifactDirectory = "/missing-archives";
        },
        /artifact missing: BUILD\.json/,
      ],
      [
        (scenario) => {
          scenario.artifactDirectory = "/missing-archives";
        },
        /artifact missing: lifecycle\.log/,
      ],
      [
        ({ evidence }) => {
          evidence.standalone.build.target = "aarch64-unknown-linux-gnu";
        },
        /standalone build target is not macOS/,
      ],
    ],
  },
});
