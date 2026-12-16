import assert from "node:assert/strict";
import {
  checkNpm,
  checkPackageArchives,
  checkPreflight,
  checkRepeatPack,
  checkRunners,
  checkStandalone,
  cliScenarios,
  lifecycleCleanup,
  runSummary,
} from "./unix-package-summary.mjs";
import {
  cliScenarioCount,
  parallelControlCount,
} from "./release-consumer-summary.mjs";
import { nodeVersion, rustVersion } from "../../packaging/toolchain.mjs";

// The Debian proof records its CLI scenarios as one entry each, with no `checks` wrapper.
const debianCliScenarios = (value) => {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  return Object.keys(value).length;
};
const statuses = (value) =>
  Object.fromEntries(
    Object.entries(value?.checks ?? value ?? {}).map(([name, check]) => [
      name,
      check.status,
    ]),
  );
const kernelAtLeast = (value) => {
  const match = String(value ?? "").match(/^(\d+)\.(\d+)/);
  return (
    Boolean(match) &&
    (Number(match[1]) > 6 || (Number(match[1]) === 6 && Number(match[2]) >= 8))
  );
};

// Reports nothing for a missing result: checkPackageArchives, which follows it, does.
function checkPackageMetadata({ packed }, fail) {
  if (!packed) return;
  if (!packed.binary || !packed.binaryBytes)
    fail("package binary metadata missing");
  if (!packed.tarballSha256 || !packed.standalone?.sha256)
    fail("package archive hashes missing");
}

function checkStandaloneMatchesArtifact({ standalone, artifacts }, fail) {
  if (artifacts.standalone?.sha256 !== standalone.archiveSha256)
    fail("standalone archive hash differs from proof evidence");
}

function checkDebian({ preflight, debian, artifacts }, fail) {
  if (!debian) {
    fail("Debian 11 result missing");
    return;
  }
  if (debian.architecture !== "x64") fail("Debian proof architecture mismatch");
  if (debian.glibc !== "2.31") fail("Debian proof did not run with glibc 2.31");
  if (debian.rustAvailable !== false)
    fail("Debian proof exposed a Rust toolchain");
  if (debian.network !== "isolated namespace")
    fail("Debian proof network isolation missing");
  if (!kernelAtLeast(debian.kernel))
    fail(
      `Debian proof kernel is below Linux 6.8: ${debian.kernel ?? "unknown"}`,
    );
  if (
    preflight?.environment?.kernel?.release &&
    debian.kernel !== preflight.environment.kernel.release
  ) {
    fail("Debian proof kernel differs from native preflight");
  }
  for (const name of [
    "installed-package",
    "installed-parallel",
    "installed-standalone",
  ]) {
    if (debian.checks?.[name]?.status !== 0)
      fail(`Debian ${name} check failed`);
  }
  if (debianCliScenarios(debian.cliChecks) !== cliScenarioCount)
    fail(`Debian npm proof did not retain ${cliScenarioCount} CLI scenarios`);
  if (
    Object.keys(debian.parallelChecks ?? {}).length !== parallelControlCount
  ) {
    fail(
      `Debian npm proof did not retain ${parallelControlCount} parallel controls`,
    );
  }
  if (debian.standaloneCliScenarios !== cliScenarioCount)
    fail(
      `Debian standalone proof did not retain ${cliScenarioCount} CLI scenarios`,
    );
  if (
    Object.keys(debian.standaloneParallelChecks ?? {}).length !==
    parallelControlCount
  ) {
    fail(
      `Debian standalone proof did not retain ${parallelControlCount} parallel controls`,
    );
  }
  if (
    artifacts.tarball?.sha256 &&
    debian.tarballSha256 !== artifacts.tarball.sha256
  )
    fail("Debian npm archive hash differs from retained archive");
  if (
    artifacts.standalone?.sha256 &&
    debian.standaloneArchiveSha256 !== artifacts.standalone.sha256
  )
    fail("Debian standalone archive hash differs from retained archive");
}

runSummary({
  script: "linux-x64-summary.mjs",
  label: "Linux x64 summary",
  inputs: {
    preflight: "preflight.json",
    packed: "package-result.json",
    npm: "npm-package.json",
    publicExamples: "public-consumer-examples.json",
    standalone: "standalone.json",
    debian: "debian11.json",
    jestExpo: "jest-expo-check.json",
    vitest: "vitest-check.json",
    lifecycle: "lifecycle.json",
    repeat: "repeat-pack.json",
  },
  nativeName: () => "@binary-balance/seshat-linux-x64",
  archives: () => ({
    tarball: "seshat-linux-x64.tgz",
    standalone: "seshat-linux-x64-standalone.tar.gz",
    releaseNative: "seshat-linux-x64-release.tgz",
  }),
  repeatPack: (preflight) => ({
    expectedTarget: "x86_64-unknown-linux-gnu",
    inputMode: "debian-x64",
    hostGlibc: preflight?.environment?.glibc,
  }),
  checks: [
    checkPreflight,
    checkPackageMetadata,
    checkPackageArchives,
    checkRepeatPack,
    checkNpm,
    checkStandalone,
    checkDebian,
    checkRunners,
  ],
  legacyNpmChecks: 16,
  standaloneChecks: [
    "archive-list",
    "extract",
    "installed-cli",
    "installed-parallel",
  ],
  checkStandaloneArchive: checkStandaloneMatchesArtifact,
  statuses,
  summary: ({ preflight, packed, debian, lifecycle }, parts) => ({
    schemaVersion: 1,
    kind: "seshat-linux-x64-package-proof",
    sourceCommit: parts.sourceCommit,
    runner: "ubuntu-22.04",
    userspace:
      "Native Ubuntu 22.04 / glibc 2.35 host; pinned Debian 11 / glibc 2.31 installed proof",
    kernel: {
      candidateFloor: "Linux 6.8 family",
      native: preflight?.environment?.kernel?.release ?? null,
      debian: debian?.kernel ?? null,
    },
    node: nodeVersion,
    rust: rustVersion,
    architecture: "x86_64",
    elfMachine: 62,
    glibcFloor: "2.31",
    preflight: parts.preflight,
    artifacts: parts.artifacts && {
      ...parts.artifacts,
      binary: {
        sha256: packed.binary ?? null,
        bytes: packed.binaryBytes ?? null,
      },
    },
    npm: parts.npm,
    publicExamples: parts.publicExamples,
    standalone: parts.standalone,
    debian11: debian
      ? {
          kernel: debian.kernel,
          glibc: debian.glibc,
          node: debian.node,
          npm: debian.npm,
          rustAvailable: debian.rustAvailable,
          network: debian.network,
          npmCliScenarios: debianCliScenarios(debian.cliChecks),
          npmParallelControls: Object.keys(debian.parallelChecks ?? {}).length,
          standaloneCliScenarios: debian.standaloneCliScenarios,
          standaloneParallelControls: Object.keys(
            debian.standaloneParallelChecks ?? {},
          ).length,
          checks: statuses(debian),
          npmChecks: statuses(debian.cliChecks),
          standaloneChecks: statuses({ checks: debian.standaloneChecks }),
        }
      : null,
    repeatPack: parts.repeatPack,
    runners: { ...parts.runners, lifecycle: lifecycleCleanup(lifecycle) },
    validation: {
      package: parts.validation.package,
      npm: parts.validation.npm,
      publicExamples: parts.validation.publicExamples,
      standalone: parts.validation.standalone,
      debian11: Boolean(debian),
      repeatPack: parts.validation.repeatPack,
      jestExpo: parts.validation.jestExpo,
      vitest: parts.validation.vitest,
      lifecycle: parts.validation.lifecycle,
      passed: parts.validation.passed,
      failures: parts.validation.failures,
    },
    limits:
      "The Linux 6.8 family is a fail-closed candidate runner floor, verified on the recorded host kernel rather than by booting an older kernel. Debian 11 LTS ended 2026-08-31; its pinned userspace is retained as a compatibility snapshot. This proof does not establish support for glibc below 2.31, other Linux userspaces, macOS or Windows.",
  }),
  selfCheck: {
    preflight: {
      environment: {
        platform: "linux",
        architecture: { node: "x64", unameMachine: "x86_64" },
        kernel: { release: "6.8.0-test" },
        glibc: "2.35",
      },
    },
    repeatArchives: [
      { file: "libc6.deb", sha256: "d".repeat(64) },
      { file: "libc6-dev.deb", sha256: "e".repeat(64) },
      { file: "libgcc-s1.deb", sha256: "f".repeat(64) },
    ],
    evidence: ({ archiveHash, parallelChecks }) => ({
      debian: {
        architecture: "x64",
        glibc: "2.31",
        rustAvailable: false,
        network: "isolated namespace",
        kernel: "6.8.0-test",
        checks: {
          "installed-package": { status: 0 },
          "installed-parallel": { status: 0 },
          "installed-standalone": { status: 0 },
        },
        cliChecks: Object.fromEntries(
          Array.from({ length: cliScenarioCount }, (_, index) => [
            `scenario-${index}`,
            { status: 0 },
          ]),
        ),
        parallelChecks,
        standaloneCliScenarios: cliScenarioCount,
        standaloneParallelChecks: parallelChecks,
        tarballSha256: archiveHash,
        standaloneArchiveSha256: archiveHash,
      },
    }),
    failures: [
      [
        ({ evidence }) => {
          delete evidence.preflight.environment.glibc;
        },
        /repeat pack reproducibility proof failed/,
      ],
      [
        ({ evidence }) => {
          delete evidence.packed.binaryBytes;
        },
        /package binary metadata missing/,
      ],
      [
        ({ evidence }) => {
          evidence.standalone.checks["archive-list"].status = 1;
        },
        /standalone archive-list check failed/,
      ],
      [
        ({ evidence }) => {
          evidence.debian = null;
        },
        /Debian 11 result missing/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.architecture = "arm64";
        },
        /Debian proof architecture mismatch/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.glibc = "2.36";
        },
        /Debian proof did not run with glibc 2\.31/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.rustAvailable = true;
        },
        /Debian proof exposed a Rust toolchain/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.network = "host";
        },
        /Debian proof network isolation missing/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.kernel = "6.7.0-test";
        },
        /below Linux 6\.8/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.kernel = "6.9.0-test";
        },
        /Debian proof kernel differs from native preflight/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.checks["installed-standalone"].status = 1;
        },
        /Debian installed-standalone check failed/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.cliChecks = {};
        },
        /Debian npm proof did not retain \d+ CLI scenarios/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.parallelChecks = {};
        },
        /Debian npm proof did not retain \d+ parallel controls/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.standaloneCliScenarios = cliScenarioCount - 1;
        },
        /Debian standalone proof did not retain \d+ CLI scenarios/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.standaloneParallelChecks = {};
        },
        /Debian standalone proof did not retain \d+ parallel controls/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.tarballSha256 = "d".repeat(64);
        },
        /Debian npm archive hash differs from retained archive/,
      ],
      [
        ({ evidence }) => {
          evidence.debian.standaloneArchiveSha256 = "d".repeat(64);
        },
        /Debian standalone archive hash differs from retained archive/,
      ],
    ],
    also: ({ debian, npm }) => {
      // A release npm report has no installed CLI result, so nothing was measured.
      assert.equal(cliScenarios(npm), null);
      assert.equal(
        cliScenarios({
          checks: {
            "installed-cli-regression": { stdout: "CLI passed: 7 scenarios" },
          },
        }),
        7,
      );
      assert.equal(debianCliScenarios(debian.cliChecks), cliScenarioCount);
      assert.equal(
        Object.keys(statuses(debian.cliChecks)).length,
        cliScenarioCount,
      );
    },
  },
});
