// The package proof summary for the Linux and macOS hosts. Each host's script passes its data to
// runSummary: file names, expected cases, its checks in the order they report, and its summary layout.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import {
  packageFiles,
  readArchiveBuild,
  repeatArtifacts,
  repeatPassed,
} from "./repeat-proof.mjs";
import {
  brokenReleaseNpmCases,
  cliScenarioCount,
  parallelControlCount,
  publicExampleNames,
  runnerCases,
  selfCheckLifecycle,
  selfCheckLifecycleFailures,
  selfCheckPublicExamples,
  selfCheckReleaseChecks,
  selfCheckRunner,
  unnamedReleaseNpmFailures,
  validateLifecycle,
  validatePublicExamples,
  validateReleaseNpm,
  validateRunner,
} from "./release-consumer-summary.mjs";

// A host may pass its own cliScenarios or statuses in place of these.
const cliScenarios = (value) =>
  Number(
    value?.checks?.["installed-cli-regression"]?.stdout?.match(
      /CLI passed: (\d+) scenarios/,
    )?.[1] ?? NaN,
  ) || null;
const statuses = (value) =>
  Object.fromEntries(
    Object.entries(value?.checks ?? {}).map(([name, check]) => [
      name,
      check.status,
    ]),
  );

export function checkPreflight({ preflight }, fail) {
  if (!preflight) fail("preflight result missing");
  else if (preflight.validation?.passed !== true)
    fail("preflight validation failed");
}

// Reports nothing for a missing result: checkPackageArchives, which follows it, does.
export function checkPackageHashes({ packed }, fail) {
  if (
    packed &&
    (!packed.tarballSha256 || !packed.binary || !packed.standalone?.sha256)
  )
    fail("package hashes missing");
}

export function checkPackageArchives(
  { host, preflight, packed, artifactDirectory, artifacts },
  fail,
) {
  if (!packed) {
    fail("package result missing");
    return;
  }
  if (packed.tarballSha256 !== packed.standalone?.sha256)
    fail("package npm and standalone hashes differ");
  if (!artifactDirectory) return;
  const names = host.archives(preflight);
  for (const name of [names.tarball, names.standalone]) {
    if (!existsSync(join(artifactDirectory, name)))
      fail(`artifact missing: ${name}`);
  }
  if (!artifacts.tarball?.sha256) fail("npm tarball hash missing");
  if (
    packed.tarballSha256 &&
    artifacts.tarball?.sha256 &&
    artifacts.tarball.sha256 !== packed.tarballSha256
  ) {
    fail("npm tarball hash differs from package evidence");
  }
  if (!artifacts.standalone?.sha256) fail("standalone archive hash missing");
  if (
    packed.standalone?.sha256 &&
    artifacts.standalone?.sha256 &&
    artifacts.standalone.sha256 !== packed.standalone.sha256
  ) {
    fail("standalone archive hash differs from package evidence");
  }
  if (artifacts.tarball?.sha256 !== artifacts.standalone?.sha256)
    fail("npm and standalone artifact hashes differ");
}

function repeatPackPassed({
  host,
  preflight,
  packed,
  build,
  npm,
  standalone,
  repeat,
  artifactDirectory,
  artifacts,
}) {
  return repeatPassed(repeat, {
    sourceCommit: preflight?.provenance?.sourceCommit,
    expectedPlatform: preflight?.environment?.platform,
    expectedArch: preflight?.environment?.architecture?.node,
    expectedMachine: preflight?.environment?.architecture?.unameMachine,
    expectedToolchain: {
      node: preflight?.environment?.node?.version,
      npm: preflight?.environment?.npm?.version,
      rustc: preflight?.environment?.toolchain?.rust?.rustc?.version,
      cargo: preflight?.environment?.toolchain?.rust?.cargo?.version,
    },
    ...host.repeatPack(preflight),
    packed,
    build,
    npm,
    standalone,
    artifacts,
    requireArtifacts: Boolean(artifactDirectory),
    retainedBuild:
      artifactDirectory && artifacts.tarball?.file
        ? readArchiveBuild(join(artifactDirectory, artifacts.tarball.file))
        : null,
  });
}

export function checkRepeatPack(evidence, fail) {
  if (!evidence.repeat) fail("repeat pack result missing");
  else if (!repeatPackPassed(evidence))
    fail("repeat pack reproducibility proof failed");
}

export function checkNpm(
  {
    host,
    preflight,
    packed,
    npm,
    publicExamples,
    artifactDirectory,
    artifacts,
  },
  fail,
) {
  if (!npm) {
    fail("npm result missing");
    return;
  }
  if (
    validateReleaseNpm(
      npm,
      {
        packed,
        artifacts,
        artifactDirectory,
        nativeName: host.nativeName(preflight),
      },
      fail,
    )
  ) {
    host.checkBuildTarget?.("release npm", npm.build, fail);
    validatePublicExamples(publicExamples, "node-launcher", fail);
    return;
  }
  if (Object.keys(npm.checks ?? {}).length !== host.legacyNpmChecks)
    fail(`npm proof did not retain ${host.legacyNpmChecks} checks`);
  if (npm.checks?.["installed-cli-regression"]?.status !== 0)
    fail("npm installed CLI check failed");
  if ((host.cliScenarios ?? cliScenarios)(npm) !== cliScenarioCount)
    fail(`npm proof did not retain ${cliScenarioCount} CLI scenarios`);
  if (packed && npm.build?.binarySha256 !== packed.binary)
    fail("npm binary hash differs from package metadata");
  host.checkBuildTarget?.("npm", npm.build, fail);
}

export function checkStandalone({ host, packed, standalone, artifacts }, fail) {
  if (!standalone) {
    fail("standalone result missing");
    return;
  }
  for (const name of host.standaloneChecks) {
    if (standalone.checks?.[name]?.status !== 0)
      fail(`standalone ${name} check failed`);
  }
  if (standalone.cliScenarios !== cliScenarioCount)
    fail(`standalone proof did not retain ${cliScenarioCount} CLI scenarios`);
  if (
    Object.keys(standalone.parallelChecks ?? {}).length !== parallelControlCount
  ) {
    fail(
      `standalone proof did not retain ${parallelControlCount} parallel controls`,
    );
  }
  host.checkStandaloneArchive({ packed, standalone, artifacts }, fail);
  if (packed && standalone.build?.binarySha256 !== packed.binary)
    fail("standalone binary hash differs from package metadata");
  host.checkBuildTarget?.("standalone", standalone.build, fail);
}

export function checkStandaloneMatchesPackage({ packed, standalone }, fail) {
  if (packed?.standalone?.sha256 !== standalone.archiveSha256)
    fail("standalone archive hash differs from package metadata");
}

export function checkRunners(
  { packed, jestExpo, vitest, lifecycle, artifacts },
  fail,
) {
  validateRunner(
    "Jest/Expo",
    jestExpo,
    { cases: runnerCases.jestExpo, packed, artifacts },
    fail,
  );
  validateRunner(
    "Vitest",
    vitest,
    { cases: runnerCases.vitest, packed, artifacts },
    fail,
  );
  validateLifecycle(lifecycle, fail);
}

function validate(
  host,
  evidence,
  parseErrors = {},
  artifactDirectory = null,
  artifacts = {},
) {
  const failures = Object.entries(parseErrors).map(
    ([name, message]) => `${name}: invalid JSON (${message})`,
  );
  for (const check of host.checks)
    check({ ...evidence, host, artifactDirectory, artifacts }, (message) =>
      failures.push(message),
    );
  return failures;
}

// The lifecycle record the Linux summaries retain under `runners`.
export const lifecycleCleanup = (lifecycle) => {
  if (!lifecycle) return null;
  const rows = Object.entries(lifecycle).filter(
    ([name]) => name !== "completed",
  );
  return {
    completed: lifecycle.completed === true,
    cases: rows.map(([name]) => name),
    cleanup: Object.fromEntries(
      rows.map(([name, row]) => [
        name,
        {
          exit: row.exit,
          leaderAlive: row.leaderAlive,
          descendantAlive: row.descendantAlive,
          remainingScratch: row.remainingScratch,
        },
      ]),
    ),
  };
};

const runnerRecord = (value) =>
  value
    ? {
        environment: value.environment,
        cli: value.cli,
        dependencies: value.dependencies,
        noConsumingRust: value.noConsumingRust,
        checks: value.checks,
        originalsPreserved: value.originalsPreserved,
      }
    : null;

function writeSummary(host, directory) {
  const parseErrors = {};
  const read = (name) => {
    const path = join(directory, name);
    if (!existsSync(path)) return null;
    try {
      return JSON.parse(readFileSync(path, "utf8"));
    } catch (error) {
      parseErrors[name] = error.message;
      return null;
    }
  };
  const file = (name) => {
    const path = join(directory, name);
    if (!existsSync(path) || !statSync(path).isFile()) return null;
    return {
      file: name,
      sha256: createHash("sha256").update(readFileSync(path)).digest("hex"),
      bytes: statSync(path).size,
    };
  };
  // The order of host.inputs is the order parse errors are reported in.
  const evidence = Object.fromEntries(
    Object.entries(host.inputs).map(([key, name]) => [key, read(name)]),
  );
  const {
    preflight,
    packed,
    npm,
    publicExamples,
    standalone,
    jestExpo,
    vitest,
    repeat,
  } = evidence;
  const names = host.archives(preflight);
  const artifacts = {};
  for (const [key, name] of [
    ["tarball", names.tarball],
    ["standalone", names.standalone],
    ["entry", "seshat-entry.tgz"],
    ["releaseNative", names.releaseNative],
  ]) {
    const retained = file(name);
    if (retained) artifacts[key] = retained;
  }
  const failures = validate(host, evidence, parseErrors, directory, artifacts);
  const portablePackage =
    packed && artifacts.tarball && artifacts.standalone
      ? {
          ...packed,
          tarball: artifacts.tarball.file,
          proofBinary: null,
          tarballSha256: artifacts.tarball.sha256,
          standalone: {
            path: artifacts.standalone.file,
            sha256: artifacts.standalone.sha256,
            bytes: artifacts.standalone.bytes,
          },
        }
      : null;
  const summary = host.summary(evidence, {
    file,
    sourceCommit:
      process.env.GITHUB_SHA ?? preflight?.provenance?.sourceCommit ?? null,
    preflight: preflight
      ? {
          environment: preflight.environment,
          validation: preflight.validation,
          provenance: preflight.provenance,
        }
      : null,
    artifacts: packed
      ? {
          npmTarball: artifacts.tarball ?? null,
          entryArchive: artifacts.entry ?? null,
          releaseNativeArchive: artifacts.releaseNative ?? null,
          standalone: artifacts.standalone ?? null,
          binary: { sha256: packed.binary, bytes: packed.binaryBytes },
        }
      : null,
    npm: npm
      ? {
          build: npm.build,
          tarballSha256: artifacts.tarball?.sha256 ?? null,
          cliScenarios: (host.cliScenarios ?? cliScenarios)(npm),
          checks: (host.statuses ?? statuses)(npm),
          entryArchive: npm.entryArchive,
          nativeArchive: npm.nativeArchive,
        }
      : null,
    publicExamples: publicExamples
      ? {
          cli: publicExamples.cli,
          examples: publicExamples.examples,
          thresholds: publicExamples.thresholds,
          validation: publicExamples.validation,
        }
      : null,
    standalone: standalone
      ? {
          build: standalone.build,
          archiveSha256: standalone.archiveSha256,
          archiveBytes: standalone.archiveBytes,
          cliScenarios: standalone.cliScenarios,
          checks: (host.statuses ?? statuses)(standalone),
        }
      : null,
    runners: { jestExpo: runnerRecord(jestExpo), vitest: runnerRecord(vitest) },
    repeatPack: repeat
      ? {
          sourceCommit: repeat.sourceCommit,
          host: repeat.host,
          toolchain: repeat.toolchain,
          input: repeat.input,
          runs: repeat.runs,
          comparisons: repeat.comparisons,
          validation: repeat.validation,
        }
      : null,
    validation: {
      package: Boolean(portablePackage),
      npm: Boolean(npm),
      publicExamples: Boolean(publicExamples),
      standalone: Boolean(standalone),
      jestExpo: Boolean(jestExpo),
      vitest: Boolean(vitest),
      lifecycle: Boolean(evidence.lifecycle),
      repeatPack: Boolean(
        repeat &&
        repeatPackPassed({
          ...evidence,
          host,
          artifactDirectory: directory,
          artifacts,
        }),
      ),
      passed: failures.length === 0,
      failures,
    },
  });
  writeFileSync(
    join(directory, "summary.json"),
    JSON.stringify(summary, null, 2) + "\n",
  );
  if (portablePackage)
    writeFileSync(
      join(directory, "package-result.json"),
      JSON.stringify(portablePackage, null, 2) + "\n",
    );
  if (failures.length) {
    console.error(failures.join("\n"));
    process.exitCode = 1;
  } else {
    console.log(`Wrote ${join(directory, "summary.json")}`);
  }
}

// Evidence every check of the host accepts, built from the host's own names and cases.
function selfCheckScenario(host) {
  const binaryHash = "b".repeat(64);
  const archiveHash = "c".repeat(64);
  const sourceCommit = "a".repeat(40);
  const toolchain = {
    node: "v24.20.0",
    npm: "11.0.0",
    rustc: "rustc 1.98.1",
    cargo: "cargo 1.98.1",
  };
  const environment = {
    ...host.selfCheck.preflight.environment,
    node: { version: toolchain.node },
    npm: { version: toolchain.npm },
    toolchain: {
      rust: {
        rustc: { version: toolchain.rustc },
        cargo: { version: toolchain.cargo },
      },
    },
  };
  const preflight = {
    ...host.selfCheck.preflight,
    validation: { passed: true },
    provenance: { sourceCommit },
    environment,
  };
  const { expectedTarget, inputMode } = host.repeatPack(preflight);
  const nativeName = host.nativeName(preflight);
  const build = {
    target: expectedTarget,
    rust: toolchain.rustc,
    binarySha256: binaryHash,
    binaryBytes: 1,
  };
  const parallelChecks = Object.fromEntries(
    Array.from({ length: parallelControlCount }, (_, index) => [
      `case-${index}`,
      {},
    ]),
  );
  const evidence = {
    preflight,
    packed: {
      version: "0.2.0",
      binary: binaryHash,
      binaryBytes: 1,
      tarballSha256: archiveHash,
      standalone: { sha256: archiveHash, bytes: 2 },
    },
    npm: {
      kind: "seshat-release-npm-install",
      schemaVersion: 1,
      version: "0.2.0",
      build: { ...build, package: nativeName, packageVersion: "0.2.0" },
      checks: selfCheckReleaseChecks(),
      entryArchive: { name: "@binary-balance/seshat", version: "0.2.0" },
      nativeArchive: { name: nativeName, version: "0.2.0" },
      nativeNotices: { hasCopyright: true, hasUnlicense: true },
    },
    standalone: {
      archiveSha256: archiveHash,
      archiveBytes: 2,
      cliScenarios: cliScenarioCount,
      build,
      checks: Object.fromEntries(
        host.standaloneChecks.map((name) => [name, { status: 0 }]),
      ),
      parallelChecks,
    },
    jestExpo: selfCheckRunner(runnerCases.jestExpo, binaryHash, archiveHash),
    vitest: selfCheckRunner(runnerCases.vitest, binaryHash, archiveHash),
    lifecycle: selfCheckLifecycle,
    publicExamples: selfCheckPublicExamples("node-launcher"),
    repeat: {
      schemaVersion: 1,
      sourceCommit,
      host: {
        platform: environment.platform,
        arch: environment.architecture.node,
        glibc: environment.glibc ?? null,
        uname: {
          system: environment.platform === "linux" ? "Linux" : "Darwin",
          release: "1.0.0-test",
          machine: environment.architecture.unameMachine,
        },
      },
      toolchain,
      input: { mode: inputMode, archives: host.selfCheck.repeatArchives ?? [] },
      runs: Array.from({ length: 2 }, () => ({
        binary: { sha256: binaryHash, bytes: 1 },
        build: { sha256: "1".repeat(64), bytes: 3 },
        npmArchive: { sha256: archiveHash, bytes: 2 },
        standaloneArchive: { sha256: archiveHash, bytes: 2 },
        files: packageFiles,
      })),
      comparisons: Object.fromEntries(
        repeatArtifacts.map((name) => [
          name,
          { hash: true, bytes: true, passed: true },
        ]),
      ),
      validation: {
        passed: true,
        reason:
          "two clean packer invocations produced identical native binary and archive bytes",
      },
    },
    ...host.selfCheck.evidence?.({ build, archiveHash, parallelChecks }),
  };
  return {
    evidence,
    artifactDirectory: null,
    artifacts: {
      tarball: { sha256: archiveHash, bytes: 2 },
      standalone: { sha256: archiveHash, bytes: 2 },
    },
  };
}

const repeatFailed = /repeat pack reproducibility proof failed/;
// Each entry breaks one rule in a copy of the scenario; every host must report it.
const selfCheckFailures = [
  [
    ({ evidence }) => {
      evidence.preflight = null;
    },
    /preflight result missing/,
  ],
  [
    ({ evidence }) => {
      evidence.preflight.validation.passed = false;
    },
    /preflight validation failed/,
  ],
  [
    ({ evidence }) => {
      delete evidence.packed.tarballSha256;
    },
    /package (archive )?hashes missing/,
  ],
  [
    ({ evidence }) => {
      evidence.packed = null;
    },
    /package result missing/,
  ],
  [
    ({ evidence }) => {
      evidence.packed.standalone.sha256 = "d".repeat(64);
    },
    /package npm and standalone hashes differ/,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
    },
    /artifact missing: seshat-/,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
      delete scenario.artifacts.tarball;
    },
    /npm tarball hash missing/,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
      scenario.artifacts.tarball.sha256 = "d".repeat(64);
    },
    /npm tarball hash differs from package evidence/,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
      scenario.artifacts.standalone.sha256 = "d".repeat(64);
    },
    /standalone archive hash differs from package evidence/,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
      scenario.artifacts.standalone.sha256 = "d".repeat(64);
    },
    /npm and standalone artifact hashes differ/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone = null;
    },
    /standalone result missing/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone.cliScenarios = cliScenarioCount - 1;
    },
    /standalone proof did not retain \d+ CLI scenarios/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone.archiveSha256 = "changed";
    },
    /standalone archive hash differs from/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone.checks["installed-parallel"].status = 1;
    },
    /standalone installed-parallel check failed/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone.parallelChecks = {};
    },
    /standalone proof did not retain \d+ parallel controls/,
  ],
  [
    ({ evidence }) => {
      evidence.standalone.build = {
        ...evidence.standalone.build,
        binarySha256: "d".repeat(64),
      };
    },
    /standalone binary hash differs from package metadata/,
  ],
  [
    ({ evidence }) => {
      evidence.npm = null;
    },
    /npm result missing/,
  ],
  ...publicExampleNames.map((name) => [
    ({ evidence }) => {
      delete evidence.publicExamples.examples[name];
    },
    /public consumer examples are incomplete/,
  ]),
  [
    ({ evidence }) => {
      evidence.vitest = null;
    },
    /Vitest result missing/,
  ],
  [
    ({ evidence }) => {
      evidence.vitest.cli.source = "executable";
    },
    /Vitest did not record tarball installation/,
  ],
  [
    ({ evidence }) => {
      delete evidence.jestExpo.runs["before-all"];
    },
    /Jest\/Expo result is partial/,
  ],
  [
    ({ evidence }) => {
      evidence.jestExpo.cli.tarballSha256 = "changed";
    },
    /Jest\/Expo tarball hash differs/,
  ],
  ...selfCheckLifecycleFailures.map(([breakLifecycle, expected]) => [
    ({ evidence }) => breakLifecycle(evidence.lifecycle),
    expected,
  ]),
  ...brokenReleaseNpmCases.map(([broken, expected]) => [
    (scenario) => {
      scenario.evidence.npm = broken(scenario.evidence.npm);
    },
    expected,
  ]),
  [
    ({ evidence }) => {
      evidence.repeat = null;
    },
    /repeat pack result missing/,
  ],
  [
    ({ evidence }) => {
      evidence.repeat.runs.pop();
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      delete evidence.repeat.runs;
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      evidence.repeat.sourceCommit = "0".repeat(40);
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      delete evidence.preflight.provenance;
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      delete evidence.preflight.environment.node.version;
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      evidence.repeat.toolchain.rustc = "rustc 0.0.0";
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      evidence.npm.build.rust = "rustc 0.0.0";
    },
    repeatFailed,
  ],
  [
    ({ evidence }) => {
      evidence.packed.binary = "0".repeat(64);
    },
    repeatFailed,
  ],
  [
    ({ artifacts }) => {
      artifacts.tarball.sha256 = "0".repeat(64);
    },
    repeatFailed,
  ],
  [
    (scenario) => {
      scenario.artifactDirectory = "/missing-archives";
      delete scenario.artifacts.standalone;
    },
    /standalone archive hash missing/,
  ],
];

function selfCheckSummary(host) {
  const report = ({ evidence, artifactDirectory, artifacts }) =>
    validate(host, evidence, {}, artifactDirectory, artifacts).join("\n");
  const passing = selfCheckScenario(host);
  assert.equal(report(passing), "");
  for (const [change, expected] of [
    ...selfCheckFailures,
    ...host.selfCheck.failures,
  ]) {
    const scenario = structuredClone(passing);
    change(scenario);
    assert.match(report(scenario), expected);
  }
  assert.match(
    unnamedReleaseNpmFailures(passing.evidence.npm).join("\n"),
    /release npm BUILD package identity is invalid/,
  );
  host.selfCheck.also?.(passing.evidence);
  console.log(`${host.label} self-check passed`);
}

export function runSummary(host) {
  const selfCheck = process.argv[2] === "--self-check";
  assert.ok(
    selfCheck || process.argv.length === 3,
    `usage: node benchmarks/proofs/${host.script} <artifact directory> | --self-check`,
  );
  if (selfCheck) selfCheckSummary(host);
  else writeSummary(host, resolve(process.argv[2]));
}
