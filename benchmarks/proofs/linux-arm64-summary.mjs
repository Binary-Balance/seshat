// Build the portable metadata file retained by the native ARM64 workflow.
import {
  checkNpm,
  checkPackageArchives,
  checkPackageHashes,
  checkPreflight,
  checkRepeatPack,
  checkRunners,
  checkStandalone,
  checkStandaloneMatchesPackage,
  lifecycleCleanup,
  runSummary,
} from "./unix-package-summary.mjs";
import { nodeVersion, rustVersion } from "../../packaging/toolchain.mjs";

runSummary({
  script: "linux-arm64-summary.mjs",
  label: "Linux ARM64 summary",
  inputs: {
    preflight: "preflight.json",
    packed: "package-result.json",
    npm: "npm-package.json",
    publicExamples: "public-consumer-examples.json",
    standalone: "standalone.json",
    jestExpo: "jest-expo-check.json",
    vitest: "vitest-check.json",
    lifecycle: "lifecycle.json",
    repeat: "repeat-pack.json",
  },
  nativeName: () => "@binary-balance/seshat-linux-arm64",
  archives: () => ({
    tarball: "seshat-linux-arm64.tgz",
    standalone: "seshat-linux-arm64-standalone.tar.gz",
    releaseNative: "seshat-linux-arm64-release.tgz",
  }),
  repeatPack: (preflight) => ({
    expectedTarget: "aarch64-unknown-linux-gnu",
    inputMode: "--native-arm64",
    hostGlibc: preflight?.environment?.glibc,
  }),
  checks: [
    checkPreflight,
    checkPackageHashes,
    checkPackageArchives,
    checkRepeatPack,
    checkNpm,
    checkStandalone,
    checkRunners,
  ],
  legacyNpmChecks: 16,
  standaloneChecks: ["installed-cli", "installed-parallel"],
  checkStandaloneArchive: checkStandaloneMatchesPackage,
  summary: ({ lifecycle }, parts) => ({
    schemaVersion: 1,
    kind: "seshat-linux-arm64-package-proof",
    sourceCommit: parts.sourceCommit,
    runner: "ubuntu-22.04-arm",
    userspace: "Ubuntu 22.04 / glibc 2.35",
    node: nodeVersion,
    rust: rustVersion,
    architecture: "aarch64",
    preflight: parts.preflight,
    artifacts: parts.artifacts,
    npm: parts.npm,
    publicExamples: parts.publicExamples,
    standalone: parts.standalone,
    runners: { ...parts.runners, lifecycle: lifecycleCleanup(lifecycle) },
    repeatPack: parts.repeatPack,
    validation: parts.validation,
    limits:
      "Native Ubuntu 22.04 ARM64 proof on the runner kernel. It does not establish a historical minimum kernel or support for other Linux userspaces, macOS or Windows.",
  }),
  selfCheck: {
    preflight: {
      environment: {
        platform: "linux",
        architecture: { node: "arm64", unameMachine: "aarch64" },
        glibc: "2.35",
      },
    },
    failures: [
      [
        ({ evidence }) => {
          delete evidence.preflight.environment.glibc;
        },
        /repeat pack reproducibility proof failed/,
      ],
    ],
  },
});
