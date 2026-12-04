export const publicExampleNames = [
  "node",
  "jest",
  "jest-expo",
  "vitest",
  "workspaces",
];

export function validatePublicExamples(value, expectedCliKind, fail) {
  if (!value) {
    fail("public consumer examples result missing");
    return false;
  }
  if (value.schemaVersion !== 1 || value.validation?.passed !== true) {
    fail("public consumer examples validation failed");
  }
  if (
    value.cli?.kind !== expectedCliKind ||
    !/^[\da-f]{64}$/i.test(value.cli?.sha256 ?? "") ||
    !Number.isInteger(value.cli?.bytes) ||
    value.cli.bytes <= 0
  ) {
    fail(
      `public consumer examples did not retain the ${expectedCliKind} route`,
    );
  }
  if (
    JSON.stringify(Object.keys(value.examples ?? {}).sort()) !==
    JSON.stringify([...publicExampleNames].sort())
  ) {
    fail("public consumer examples are incomplete");
  }
  for (const name of publicExampleNames) {
    const example = value.examples?.[name];
    if (
      !Array.isArray(example?.sourceFiles) ||
      !example.sourceFiles.length ||
      !example.normal?.scope?.files ||
      !example.normal?.result?.sources ||
      !example.normal?.result?.mutation
    ) {
      fail(`public consumer example evidence is incomplete: ${name}`);
    }
    if (
      example?.workers?.one !== 1 ||
      example?.workers?.two !== 2 ||
      example?.workers?.parity !== true
    ) {
      fail(`public consumer example worker parity is incomplete: ${name}`);
    }
  }
  const thresholds = value.thresholds;
  if (
    thresholds?.equality?.state !== "passed" ||
    thresholds?.failure?.state !== "failed" ||
    thresholds?.incomplete?.state !== "incomplete"
  ) {
    fail("public consumer threshold and exit evidence is incomplete");
  }
  return true;
}

export function validateReleaseArchives(
  value,
  artifacts,
  expectedNativeName,
  fail,
) {
  if (!value?.entryArchive || !value.nativeArchive) {
    fail("release npm archive identity is missing");
    return;
  }
  if (
    value.entryArchive.name !== "@binary-balance/seshat" ||
    value.entryArchive.version !== value.version ||
    value.nativeArchive.name !== expectedNativeName ||
    value.nativeArchive.version !== value.version
  ) {
    fail("release npm archive package identity is invalid");
  }
  for (const [key, archive] of [
    ["entry", value.entryArchive],
    ["releaseNative", value.nativeArchive],
  ]) {
    const retained = artifacts?.[key];
    if (!retained) {
      fail(`retained release archive is missing: ${key}`);
      continue;
    }
    if (
      archive.sha256 !== retained.sha256 ||
      archive.bytes !== retained.bytes
    ) {
      fail(`release npm ${key} archive differs from retained artifact`);
    }
  }
}

// Scenario counts of the shared cli.mjs and parallel.mjs fixtures, which every installed proof reruns.
export const cliScenarioCount = 85;
export const parallelControlCount = 11;
export const runnerCases = {
  jestExpo: ["normal-1", "assertion-kill", "survivor", "before-all"],
  vitest: ["stack", "assertion", "survived", "before-all"],
};
export const lifecycleCases = [
  ...["SIGINT", "SIGTERM"].flatMap((signal) =>
    ["typecheck", "baseline", "coverage", "mutation"].map(
      (phase) => `${signal}-${phase}`,
    ),
  ),
  "timeout",
  "overflow",
  "leader-exit",
];
export const environmentNames = [
  "CARGO_HOME",
  "RUSTUP_HOME",
  "CARGO_TARGET_DIR",
  "NODE_OPTIONS",
  "SESHAT_MUTANT_ID",
];

// For summaries that record a verdict per check as well as the combined failures.
export function failuresOf(validate) {
  const failures = [];
  validate((message) => failures.push(message));
  return failures;
}

// `source` is how the proof obtained the CLI: an installed tarball, or the built executable.
export function validateRunner(
  label,
  value,
  { cases, packed, artifacts, source = "tarball" },
  fail,
) {
  if (!value) {
    fail(`${label} result missing`);
    return;
  }
  if (value.version !== 1) fail(`${label} result version missing`);
  if (
    value.checks?.requested !== cases.length ||
    value.checks?.completed !== cases.length
  ) {
    fail(`${label} did not retain ${cases.length} requested checks`);
  }
  if (!value.originalsPreserved)
    fail(`${label} source preservation check failed`);
  const noRust = value.noConsumingRust;
  if (!noRust) fail(`${label} no-Rust evidence missing`);
  else {
    for (const command of ["cargo", "rustc"]) {
      if (
        noRust.probes?.find((probe) => probe.command === command)
          ?.unavailable !== true
      ) {
        fail(`${label} consuming ${command} probe was available`);
      }
    }
    if (
      !environmentNames.every((name) => noRust.environmentUnset?.includes(name))
    ) {
      fail(`${label} consuming environment was not sanitized`);
    }
  }
  if (value.cli?.source !== source)
    fail(`${label} did not record ${source} installation`);
  const expectedVersion = packed?.version;
  if (expectedVersion && value.cli?.version !== `seshat ${expectedVersion}`)
    fail(`${label} version missing`);
  if (packed && value.cli?.binarySha256 !== packed.binary)
    fail(`${label} binary hash differs from package metadata`);
  if (
    artifacts.tarball?.sha256 &&
    value.cli?.tarballSha256 !== artifacts.tarball.sha256
  ) {
    fail(`${label} tarball hash differs from retained archive`);
  }
  const runs = value.runs;
  if (!runs || Object.keys(runs).length !== cases.length)
    fail(`${label} result is partial`);
  for (const name of cases) {
    const run = runs?.[name];
    if (!run) {
      fail(`${label} check missing: ${name}`);
      continue;
    }
    const result = run.result ?? run.report?.result;
    const expectedComplete = name !== "before-all";
    if (!run.report || run.report.complete !== expectedComplete)
      fail(`${label} report incomplete: ${name}`);
    if (result?.complete !== expectedComplete)
      fail(`${label} result verdict mismatch: ${name}`);
    if (run.execution?.status !== (expectedComplete ? 0 : 2))
      fail(`${label} exit status mismatch: ${name}`);
    if (result?.mutation?.unresolved !== (expectedComplete ? 0 : 1))
      fail(`${label} unresolved result mismatch: ${name}`);
  }
}

const releaseNpmStatuses = {
  "registry-install": 0,
  "native-version": 0,
  "launcher-version": 0,
  "npm-exec": 0,
  "package-script": 0,
  "unknown-command-json": 2,
  "argument-forwarding-json": 2,
  "unsupported-platform-json": 2,
  "missing-payload-json": 2,
  "version-mismatch-json": 2,
  "offline-ci": 0,
  "version-after-ci": 0,
  "public-examples": 0,
};
const unixReleaseNpmStatuses = { "signal-lifecycle": 143 };

// Returns false, checking nothing, when the value is not a release npm install result.
// `hostStatuses` are the checks whose presence or exit status depends on the platform.
export function validateReleaseNpm(
  value,
  {
    packed,
    artifacts,
    artifactDirectory,
    nativeName,
    hostStatuses = unixReleaseNpmStatuses,
  },
  fail,
) {
  if (value?.kind !== "seshat-release-npm-install") return false;
  if (value.schemaVersion !== 1 || value.version !== packed?.version)
    fail("release npm version missing");
  for (const [name, expected] of Object.entries({
    ...releaseNpmStatuses,
    ...hostStatuses,
  })) {
    if (value.checks?.[name]?.status !== expected)
      fail(`release npm check failed: ${name}`);
  }
  if (packed && value.build?.binarySha256 !== packed.binary)
    fail("release npm binary hash differs from package metadata");
  if (value.build?.packageVersion !== value.version)
    fail("release npm BUILD version differs from package");
  if (!nativeName || value.build?.package !== nativeName)
    fail("release npm BUILD package identity is invalid");
  if (
    value.nativeNotices?.hasCopyright !== true ||
    value.nativeNotices?.hasUnlicense !== true
  ) {
    fail("release npm native notices are incomplete");
  }
  if (artifactDirectory)
    validateReleaseArchives(value, artifacts, nativeName, fail);
  return true;
}

// One rule for every Unix host: lifecycle.mjs writes the same evidence on each.
export function validateLifecycle(value, fail) {
  if (!value) {
    fail("lifecycle result missing");
    return;
  }
  const rows = Object.fromEntries(
    Object.entries(value).filter(([name]) => name !== "completed"),
  );
  if (value.completed !== true) fail("lifecycle completion marker missing");
  if (
    Object.keys(rows).length !== lifecycleCases.length ||
    lifecycleCases.some((name) => !rows[name])
  ) {
    fail("lifecycle result is partial");
  }
  for (const name of lifecycleCases) {
    const row = rows[name];
    if (!row) continue;
    if (typeof row.ms !== "number") fail(`lifecycle duration missing: ${name}`);
    if (row.exit?.signal !== null)
      fail(`lifecycle did not exit with a status: ${name}`);
    if (row.leaderAlive !== false || row.descendantAlive !== false)
      fail(`lifecycle cleanup failed: ${name}`);
    if (!Array.isArray(row.remainingScratch) || row.remainingScratch.length)
      fail(`lifecycle scratch was not empty: ${name}`);
    let report;
    try {
      report = JSON.parse(row.stdout);
    } catch {
      report = null;
    }
    if (!report || report.complete !== false)
      fail(`lifecycle report incomplete: ${name}`);
    const signal = name.match(/^(SIGINT|SIGTERM)-/)?.[1];
    if (signal) {
      if (
        report?.cancelled !== true ||
        row.exit?.code !== (signal === "SIGINT" ? 130 : 143)
      ) {
        fail(`lifecycle cancellation verdict mismatch: ${name}`);
      }
    } else if (report?.cancelled === true || row.exit?.code !== 2) {
      fail(`lifecycle failure verdict mismatch: ${name}`);
    }
  }
}

export const selfCheckRunner = (
  cases,
  binary = "binary",
  tarball = "tarball",
) => ({
  version: 1,
  cli: {
    source: "tarball",
    version: "seshat 0.2.0",
    tarballSha256: tarball,
    binarySha256: binary,
  },
  noConsumingRust: {
    probes: [
      { command: "cargo", unavailable: true },
      { command: "rustc", unavailable: true },
    ],
    environmentUnset: environmentNames,
  },
  checks: { requested: cases.length, completed: cases.length },
  originalsPreserved: true,
  runs: Object.fromEntries(
    cases.map((name) => {
      const complete = name !== "before-all";
      return [
        name,
        {
          execution: { status: complete ? 0 : 2 },
          report: {
            complete,
            result: { complete, mutation: { unresolved: complete ? 0 : 1 } },
          },
        },
      ];
    }),
  ),
});

export const selfCheckLifecycle = Object.fromEntries(
  lifecycleCases.map((name) => {
    const signal = name.match(/^(SIGINT|SIGTERM)-/)?.[1];
    return [
      name,
      {
        ms: 1,
        exit: {
          code: signal ? (signal === "SIGINT" ? 130 : 143) : 2,
          signal: null,
        },
        leaderAlive: false,
        descendantAlive: false,
        remainingScratch: [],
        stdout: JSON.stringify({ complete: false, cancelled: Boolean(signal) }),
      },
    ];
  }),
);
selfCheckLifecycle.completed = true;

// Each entry breaks one part of the lifecycle rule in a copy of selfCheckLifecycle.
export const selfCheckLifecycleFailures = [
  [
    (value) => {
      delete value.completed;
    },
    /lifecycle completion marker missing/,
  ],
  [
    (value) => {
      delete value["leader-exit"];
    },
    /lifecycle result is partial/,
  ],
  [
    (value) => {
      delete value.overflow.ms;
    },
    /lifecycle duration missing: overflow/,
  ],
  [
    (value) => {
      value.timeout.exit.signal = "SIGKILL";
    },
    /lifecycle did not exit with a status: timeout/,
  ],
  [
    (value) => {
      value["SIGTERM-typecheck"].leaderAlive = true;
    },
    /lifecycle cleanup failed: SIGTERM-typecheck/,
  ],
  [
    (value) => {
      value["SIGINT-baseline"].descendantAlive = true;
    },
    /lifecycle cleanup failed: SIGINT-baseline/,
  ],
  [
    (value) => {
      value.timeout.remainingScratch = ["left"];
    },
    /lifecycle scratch was not empty: timeout/,
  ],
  [
    (value) => {
      value["SIGTERM-mutation"].stdout = "";
    },
    /lifecycle report incomplete: SIGTERM-mutation/,
  ],
  [
    (value) => {
      value["SIGINT-coverage"].stdout = JSON.stringify({
        complete: false,
        cancelled: false,
      });
    },
    /lifecycle cancellation verdict mismatch: SIGINT-coverage/,
  ],
  [
    (value) => {
      value["SIGTERM-coverage"].exit.code = 2;
    },
    /lifecycle cancellation verdict mismatch: SIGTERM-coverage/,
  ],
  [
    (value) => {
      value.overflow.stdout = JSON.stringify({
        complete: false,
        cancelled: true,
      });
    },
    /lifecycle failure verdict mismatch: overflow/,
  ],
  [
    (value) => {
      value["leader-exit"].exit.code = 1;
    },
    /lifecycle failure verdict mismatch: leader-exit/,
  ],
];

export const selfCheckReleaseChecks = (hostStatuses = unixReleaseNpmStatuses) =>
  Object.fromEntries(
    Object.entries({ ...releaseNpmStatuses, ...hostStatuses }).map(
      ([name, status]) => [name, { status }],
    ),
  );

export const selfCheckPublicExamples = (cliKind) => ({
  schemaVersion: 1,
  cli: { kind: cliKind, sha256: "a".repeat(64), bytes: 1 },
  validation: { passed: true },
  examples: Object.fromEntries(
    publicExampleNames.map((name) => [
      name,
      {
        sourceFiles: ["src/example.ts"],
        normal: {
          scope: { files: ["src/example.ts"] },
          result: { sources: [], mutation: {} },
        },
        workers: { one: 1, two: 2, parity: true },
      },
    ]),
  ),
  thresholds: {
    equality: { state: "passed" },
    failure: { state: "failed" },
    incomplete: { state: "incomplete" },
  },
});

const otherNativeName = (name) =>
  name === "@binary-balance/seshat-linux-x64"
    ? "@binary-balance/seshat-linux-arm64"
    : "@binary-balance/seshat-linux-x64";

// Every summary's self-check must reject each of these, so no host can drop a shared rule unnoticed.
export const brokenReleaseNpmCases = [
  [
    (value) => ({
      ...value,
      nativeNotices: { ...value.nativeNotices, hasUnlicense: false },
    }),
    /release npm native notices are incomplete/,
  ],
  // Another target's package: only an exact match with this host's name rejects it.
  [
    (value) => ({
      ...value,
      build: { ...value.build, package: otherNativeName(value.build.package) },
    }),
    /release npm BUILD package identity is invalid/,
  ],
];

// Every summary passes its host's name, so only a direct call reaches the guard against a missing one.
export const unnamedReleaseNpmFailures = (value) => {
  const { package: omitted, ...build } = value.build;
  return failuresOf((fail) =>
    validateReleaseNpm({ ...value, build }, {}, fail),
  );
};
