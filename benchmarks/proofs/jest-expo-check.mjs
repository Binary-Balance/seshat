// Installed-command proof for the checked-in Jest/Expo fixture.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { npmCommand } from "../../packaging/npm.mjs";
import { nodeCommand, noRustProof, runProcess } from "./process.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");
const [npm, ...npmArgs] = npmCommand();
const fixture = join(here, "fixtures/jest-expo");
const sourceVersion = readFileSync(
  join(repo, "crates/seshat/Cargo.toml"),
  "utf8",
).match(/^version\s*=\s*"([^"]+)"/m)?.[1];
assert.ok(
  sourceVersion,
  "Seshat version is missing from crates/seshat/Cargo.toml",
);
const baseFiles = [
  "package.json",
  "package-lock.json",
  "tsconfig.json",
  "babel.config.cjs",
  "jest.config.cjs",
  "src/status.tsx",
  "tests/status.test.tsx",
  "src/session.ts",
  "tests/automatic-cleanup.test.tsx",
];
const fixtureBytes = Object.fromEntries(
  baseFiles.map((path) => [path, readFileSync(join(fixture, path))]),
);
const projectBytes = { ...fixtureBytes };

const { values } = parseArgs({
  args: process.argv.slice(2),
  allowPositionals: false,
  options: {
    cli: { type: "string" },
    deps: { type: "string" },
    tarball: { type: "string" },
    cases: { type: "string" },
  },
});
const tarballArg = values.tarball ?? process.env.SESHAT_CLI_TARBALL;
const cliArg = values.cli ?? process.env.SESHAT_CLI_BINARY;
assert.ok(
  Boolean(tarballArg) !== Boolean(cliArg),
  "usage: node benchmarks/proofs/jest-expo-check.mjs (--tarball PATH | --cli PATH) [--deps PATH] [--cases LIST]",
);

const defaultCases = [
  "normal-1",
  "normal-repeat",
  "normal-2",
  "nested-root",
  "npm-wrapper",
  "assertion-kill",
  "expect-assertions",
  "assertion-error",
  "survivor",
  "before-all",
  "after-all",
  "before-each",
  "after-each",
  "mixed-assertion-hook",
  "automatic-cleanup",
  "mixed-load-hook",
  "mixed-suite-hook",
  "import-failure",
  "test-timeout",
  "hook-timeout",
  "before-all-timeout",
  "missing-events",
  "missing-receipt",
  "retry-eventually-passes",
  "retry-baseline",
];
const requestedCases = (values.cases ?? defaultCases.join(","))
  .split(",")
  .map((name) => name.trim());
assert.ok(
  requestedCases.length > 0 && requestedCases.every((name) => name.length > 0),
  "--cases must contain at least one non-empty case name",
);
assert.ok(
  requestedCases.every((name) => defaultCases.includes(name)),
  `unknown --cases name (expected one of: ${defaultCases.join(", ")})`,
);
const wanted = new Set(requestedCases);

mkdirSync(join(repo, "work/assurance-proofs"), { recursive: true });
const work = mkdtempSync(join(repo, "work/assurance-proofs/jest-expo-check-"));
const project = join(work, "input 🎸");
const scratch = join(work, "scratch");
mkdirSync(project);
mkdirSync(scratch);
const npmEnv = {
  npm_config_cache: join(work, "npm-cache"),
  npm_config_userconfig: join(work, "user.npmrc"),
  npm_config_globalconfig: join(work, "global.npmrc"),
  npm_config_update_notifier: "false",
};
const rustProof = await noRustProof(repo);
const portable = (path) => relative(repo, path) || ".";
const sha256 = (path) =>
  createHash("sha256").update(readFileSync(path)).digest("hex");
const writeJson = (path, value) =>
  writeFileSync(path, JSON.stringify(value, null, 2) + "\n");

async function runCommand(command, args, cwd, expected = 0, extraEnv = {}) {
  const child = await runProcess(command, args, cwd, extraEnv, 180000);
  assert.equal(child.timedOut, false, `${command} timed out`);
  assert.equal(child.overflow, false, `${command} overflowed output`);
  assert.equal(
    child.status,
    expected,
    `${command} ${args.join(" ")}\n${child.stdout}\n${child.stderr}`,
  );
  return child;
}

function sanitize(value) {
  return JSON.parse(
    JSON.stringify(value)
      .replaceAll(work, "<work>")
      .replaceAll(project, "<project>"),
  );
}

function copyBaseProject(dependencyRoot) {
  mkdirSync(join(project, "src"), { recursive: true });
  mkdirSync(join(project, "tests"), { recursive: true });
  for (const path of baseFiles)
    writeFileSync(join(project, path), projectBytes[path]);
  if (!existsSync(join(project, "node_modules"))) {
    cpSync(
      join(dependencyRoot, "node_modules"),
      join(project, "node_modules"),
      {
        recursive: true,
        verbatimSymlinks: true,
      },
    );
  }
}

function removeIfPresent(path) {
  if (existsSync(path)) unlinkSync(path);
}

function resetProject(dependencyRoot) {
  removeIfPresent(join(project, "src/control.ts"));
  removeIfPresent(join(project, "tests/control.test.tsx"));
  removeIfPresent(join(project, "conditional-environment.cjs"));
  removeIfPresent(join(project, "tests/load-failure.test.tsx"));
  copyBaseProject(dependencyRoot);
}

function fixtureVersions(root) {
  const names = [
    "jest",
    "jest-expo",
    "expo",
    "react-native",
    "@react-native/jest-preset",
    "babel-preset-expo",
    "react",
    "react-test-renderer",
    "@testing-library/react-native",
    "typescript",
  ];
  return Object.fromEntries(
    names.map((name) => [
      name,
      JSON.parse(
        readFileSync(join(root, "node_modules", name, "package.json"), "utf8"),
      ).version,
    ]),
  );
}

function jestArgs(
  testPath,
  {
    reporter = true,
    environment = true,
    config = "jest.config.cjs",
    jestBin = "node_modules/jest/bin/jest.js",
  } = {},
) {
  const args = [
    nodeCommand,
    jestBin,
    "--config",
    config,
    "--runInBand",
    "--runTestsByPath",
    testPath,
    "--reporters=default",
  ];
  if (reporter) args.push("--reporters={seshatReporter}");
  if (environment) args.push("--env={seshatEnvironment}");
  return args;
}

function configFor({
  source,
  test,
  workers = 1,
  testArgs = jestArgs(test),
  timeoutMs = 60000,
  extraCapture = [],
  cwd = ".",
  typecheckProject = "tsconfig.json",
  typecheckBinary = "node_modules/typescript/bin/tsc",
  coverageDirectory = "coverage",
  coverageReport = "coverage/coverage-final.json",
  coverageSource = source,
}) {
  const coverageArgs = [
    ...testArgs,
    "--coverage",
    "--coverageProvider=babel",
    "--coverageReporters=json",
    `--coverageDirectory=${coverageDirectory}`,
    "--collectCoverageFrom",
    coverageSource,
  ];
  return {
    source: { include: [source] },
    capture: [
      "package.json",
      "package-lock.json",
      "tsconfig.json",
      "babel.config.cjs",
      "jest.config.cjs",
      "src",
      "tests",
      "node_modules",
      ...extraCapture,
    ],
    workers,
    setups: [
      {
        name: "jest-expo",
        runner: "jest",
        cwd,
        timeoutMs,
        typecheck: [
          nodeCommand,
          typecheckBinary,
          "--project",
          typecheckProject,
        ],
        test: testArgs,
        coverage: { command: coverageArgs, report: coverageReport },
      },
    ],
  };
}

function writeControl(
  body,
  extraFiles = {},
  source = "export const ready = 1 === 1;\n",
) {
  const test = `import {ready} from '../src/control';\n${body}\n`;
  writeFileSync(join(project, "src/control.ts"), source);
  writeFileSync(join(project, "tests/control.test.tsx"), test);
  for (const [path, content] of Object.entries(extraFiles))
    writeFileSync(join(project, path), content);
  return { source, test, extraFiles };
}

function assertUnchanged(expectedControl = null) {
  for (const [path, bytes] of Object.entries(fixtureBytes)) {
    assert.deepEqual(
      readFileSync(join(fixture, path)),
      bytes,
      `fixture changed: ${path}`,
    );
  }
  for (const [path, bytes] of Object.entries(projectBytes)) {
    assert.deepEqual(
      readFileSync(join(project, path)),
      bytes,
      `project changed: ${path}`,
    );
  }
  if (expectedControl) {
    assert.equal(
      readFileSync(join(project, "src/control.ts"), "utf8"),
      expectedControl.source,
    );
    assert.equal(
      readFileSync(join(project, "tests/control.test.tsx"), "utf8"),
      expectedControl.test,
    );
    for (const [path, content] of Object.entries(
      expectedControl.extraFiles ?? {},
    )) {
      assert.equal(
        readFileSync(join(project, path), "utf8"),
        content,
        `project changed: ${path}`,
      );
    }
  }
  assert.deepEqual(readdirSync(scratch), [], "Seshat scratch was not cleaned");
}

function stableMutation(result) {
  const mutation = result.mutation ?? result;
  return mutation.outcomes.map(
    ({ id, path, localId, offset, original, replacement, verdict }) => ({
      id,
      path,
      localId,
      offset,
      original,
      replacement,
      verdict,
    }),
  );
}

function assertNormal(result, workers, sourcePath = "src/status.tsx") {
  assert.deepEqual(result.diagnostics.runnerVersions[0].importFailureObserver, {
    state: "inactive",
    reason: "runner",
  });
  assert.equal(result.complete, true, JSON.stringify(result));
  const setup = result.setups[0];
  assert.deepEqual(setup.typecheck, {
    state: "passed",
    reusedFrom: "compilerStrictness",
  });
  assert.equal(setup.baseline.state, "passed");
  assert.equal(setup.baseline.report.passed, 3);
  assert.equal(setup.baseline.report.failed, 0);
  assert.equal(setup.baseline.report.errors, 0);
  assert.equal(setup.baseline.report.timeouts, 0);
  assert.equal(setup.coverage.state, "passed");
  assert.equal(setup.coverage.report.passed, 3);
  assert.equal(setup.coverage.report.errors, 0);
  assert.equal(setup.coverage.report.timeouts, 0);
  assert.deepEqual(
    result.sources.map((source) => ({
      path: source.path,
      complete: source.result.complete,
      functions: source.result.functions.map(
        ({ name, complexity, coverage, covered, total, crap, status }) => ({
          name,
          complexity,
          coverage,
          covered,
          total,
          crap,
          status,
        }),
      ),
      problems: source.result.problems,
    })),
    [
      {
        path: sourcePath,
        complete: true,
        functions: [
          {
            complexity: 2,
            coverage: 1,
            covered: 3,
            total: 3,
            crap: 2,
            name: "classify",
            status: "measured",
          },
          {
            complexity: 1,
            coverage: 1,
            covered: 1,
            total: 1,
            crap: 1,
            name: "isPositive",
            status: "measured",
          },
          {
            complexity: 1,
            coverage: 1,
            covered: 1,
            total: 1,
            crap: 1,
            name: "statusCard",
            status: "measured",
          },
        ],
        problems: [],
      },
    ],
  );
  assert.equal(result.mutation.complete, true);
  assert.equal(result.mutation.planned, 4);
  assert.equal(result.mutation.killed, 3);
  assert.equal(result.mutation.survived, 1);
  assert.equal(result.mutation.score, 75);
  assert.deepEqual(
    result.mutation.outcomes.map((outcome) => outcome.verdict),
    ["killed", "killed", "survived", "killed"],
  );
  assert.equal(result.mutation.workersUsed, workers);
  assert.equal(result.mutation.workerBaselineJobs, workers - 1);
  assert.equal(result.mutation.workerBaselines.length, workers - 1);
  assert.ok(
    result.mutation.workerBaselines.every(
      (row) => row.state === "passed" && row.report.passed === 3,
    ),
  );
  assert.equal(result.pseudoTesting.planned, 3);
  assert.equal(result.pseudoTesting.checked, 3);
  // Both mutation phases share the worker copies, so each worker baseline runs once.
  assert.equal(result.pseudoTesting.workerBaselineJobs, 0);
  // The compiler findings helper stands in for the separate tsc job.
  assert.equal(result.jobsAttempted, 10 + (workers - 1));
}

function assertControl(result, expected) {
  const setup = result.setups[0];
  assert.equal(setup.typecheck.state, expected.typecheck ?? "passed");
  if (expected.baseline === "passed") {
    assert.equal(setup.baseline.state, "passed");
    assert.equal(setup.baseline.report.passed, 1);
    assert.equal(setup.coverage.state, "passed");
    assert.equal(setup.coverage.report.passed, 1);
  } else {
    assert.equal(setup.baseline.state, expected.baseline);
    assert.equal(setup.coverage.state, "not-run");
  }
  assert.equal(result.mutation.planned, 1);
  const complete =
    expected.verdict === "killed" || expected.verdict === "survived";
  assert.equal(result.complete, complete);
  assert.equal(
    result.mutation.score,
    complete ? (expected.verdict === "killed" ? 100 : 0) : null,
  );
  assert.equal(result.mutation.unresolved, complete ? 0 : 1);
  assert.equal(result.mutation.outcomes[0].verdict, expected.verdict);
  if (expected.mutantState) {
    const mutant = result.mutation.outcomes[0].setups[0];
    assert.equal(mutant.state, expected.mutantState);
  }
}

const dependencyRoot = values.deps
  ? resolve(values.deps)
  : join(work, "fixture-install");
if (!values.deps) {
  mkdirSync(dependencyRoot);
  for (const path of ["package.json", "package-lock.json"])
    writeFileSync(join(dependencyRoot, path), fixtureBytes[path]);
  await runCommand(
    npm,
    [...npmArgs, "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
    dependencyRoot,
    0,
    { ...rustProof.env, ...npmEnv },
  );
}
assert.ok(
  statSync(join(dependencyRoot, "node_modules")).isDirectory(),
  "fixture dependencies are missing",
);
const environment = {
  node: process.version,
  tools: fixtureVersions(dependencyRoot),
};
assert.ok(
  ["57.0.5", "57.0.6"].includes(environment.tools["jest-expo"]),
  "Jest/Expo proof requires jest-expo 57.0.5 or 57.0.6",
);
assert.deepEqual(environment.tools, {
  jest: "29.7.0",
  "jest-expo": environment.tools["jest-expo"],
  expo: "57.0.20",
  "react-native": "0.86.3",
  "@react-native/jest-preset": "0.86.3",
  "babel-preset-expo": "57.0.10",
  react: "19.2.3",
  "react-test-renderer": "19.2.3",
  "@testing-library/react-native": "13.3.3",
  typescript: "6.0.3",
});
// Preserve the selected dependency versions in declarations and lock diagnostics.
for (const path of ["package.json", "package-lock.json"]) {
  projectBytes[path] = readFileSync(join(dependencyRoot, path));
}

let cli;
let cliEvidence;
if (tarballArg) {
  const tarball = realpathSync(resolve(tarballArg));
  assert.ok(statSync(tarball).isFile(), "CLI tarball is missing");
  const consumer = join(work, "cli-consumer");
  mkdirSync(consumer);
  writeJson(join(consumer, "package.json"), {
    name: "seshat-jest-expo-consumer",
    private: true,
  });
  await runCommand(
    npm,
    [
      ...npmArgs,
      "install",
      "--offline",
      "--ignore-scripts",
      "--no-audit",
      "--no-fund",
      "--save-dev",
      "--save-exact",
      "--cache",
      npmEnv.npm_config_cache,
      "--userconfig",
      npmEnv.npm_config_userconfig,
      "--globalconfig",
      npmEnv.npm_config_globalconfig,
      tarball,
    ],
    consumer,
    0,
    { ...rustProof.env, ...npmEnv },
  );
  const executable = process.platform === "win32" ? "seshat.exe" : "seshat";
  const scope = join(consumer, "node_modules/@binary-balance");
  const packageName = readdirSync(scope).find((name) =>
    name.startsWith("seshat-"),
  );
  assert.ok(packageName, "npm did not install a native Seshat payload");
  cli = realpathSync(join(scope, packageName, "bin", executable));
  cliEvidence = { source: "tarball", tarballSha256: sha256(tarball) };
} else {
  cli = realpathSync(resolve(cliArg));
  assert.ok(statSync(cli).isFile(), "CLI executable is missing");
  cliEvidence = { source: "executable" };
}
const version = (
  await runCommand(cli, ["--version"], repo, 0, rustProof.env)
).stdout.trim();
const expectedVersion = tarballArg
  ? JSON.parse(readFileSync(join(dirname(cli), "..", "package.json"), "utf8"))
      .version
  : sourceVersion;
assert.equal(version, `seshat ${expectedVersion}`);
cliEvidence = { ...cliEvidence, version, binarySha256: sha256(cli) };

copyBaseProject(dependencyRoot);
const configPath = join(project, "seshat.json");
const results = {
  version: 1,
  environment,
  cli: cliEvidence,
  dependencies: { versions: environment.tools },
  noConsumingRust: rustProof.evidence,
  work: portable(work),
  requestedCases,
  runs: {},
};
const resultPath = process.env.SESHAT_PROOF_OUTPUT;
const save = () => {
  const output = sanitize(results);
  writeJson(join(work, "result.json"), output);
  if (resultPath) writeJson(resultPath, output);
};
const shouldRun = (name) => wanted.has(name);

async function check(name, config, expected, control = null) {
  resetProject(dependencyRoot);
  const expectedControl = control
    ? writeControl(control.body, control.extraFiles ?? {}, control.source)
    : null;
  writeJson(configPath, config);
  const execution = await runProcess(
    cli,
    [
      "check",
      "--config",
      configPath,
      "--scratch",
      scratch,
      "--json",
      "--no-progress",
    ],
    project,
    rustProof.env,
    600000,
  );
  assert.equal(execution.timedOut, false, `${name} timed out running Seshat`);
  assert.equal(execution.overflow, false, `${name} overflowed Seshat output`);
  const report = JSON.parse(execution.stdout);
  const expectedStatus = expected.status ?? (report.complete ? 0 : 2);
  assert.equal(
    execution.status,
    expectedStatus,
    `${name}: ${execution.stdout}\n${execution.stderr}`,
  );
  results.runs[name] = {
    config,
    execution: {
      status: execution.status,
      signal: execution.signal,
      stderr: execution.stderr,
    },
    report: sanitize(report),
  };
  save();
  if (expected.assert) expected.assert(report.result, report);
  assertUnchanged(expectedControl);
  console.log(
    `${name}: exit ${execution.status}, complete=${report.complete}, score=${report.result?.mutation?.score ?? null}`,
  );
  return report;
}

const normal = configFor({
  source: "src/status.tsx",
  test: "tests/status.test.tsx",
  workers: 1,
});
// The repeat and worker-2 checks compare against the first run. Include that
// prerequisite for a focused invocation so each accepted case is standalone.
if (
  shouldRun("normal-1") ||
  shouldRun("normal-repeat") ||
  shouldRun("normal-2")
) {
  const report = await check("normal-1", normal, {
    assert: (value) => assertNormal(value, 1),
  });
  results.normalDefinition = stableMutation(report.result.mutation);
}
if (shouldRun("normal-repeat")) {
  const report = await check("normal-repeat", normal, {
    assert: (value) => assertNormal(value, 1),
  });
  assert.deepEqual(
    report.result.sources,
    results.runs["normal-1"].report.result.sources,
  );
  assert.deepEqual(
    stableMutation(report.result.mutation),
    results.normalDefinition,
  );
}
if (shouldRun("normal-2")) {
  const parallel = configFor({
    source: "src/status.tsx",
    test: "tests/status.test.tsx",
    workers: 2,
  });
  const report = await check("normal-2", parallel, {
    assert: (value) => assertNormal(value, 2),
  });
  assert.deepEqual(
    stableMutation(report.result.mutation),
    results.normalDefinition,
  );
}

if (shouldRun("npm-wrapper")) {
  const wrapped = configFor({
    source: "src/status.tsx",
    test: "tests/status.test.tsx",
    // The fixture's npm script already supplies --config jest.config.cjs.
    testArgs: [
      npm,
      ...npmArgs,
      "test",
      "--",
      ...jestArgs("tests/status.test.tsx").slice(4),
    ],
  });
  await check("npm-wrapper", wrapped, {
    assert: (value) => assertNormal(value, 1),
  });
}

if (shouldRun("nested-root")) {
  mkdirSync(join(project, "runner/src"), { recursive: true });
  mkdirSync(join(project, "runner/tests"), { recursive: true });
  for (const path of [
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "babel.config.cjs",
  ]) {
    writeFileSync(join(project, "runner", path), projectBytes[path]);
  }
  writeFileSync(
    join(project, "runner/src/status.tsx"),
    fixtureBytes["src/status.tsx"],
  );
  writeFileSync(
    join(project, "runner/tests/status.test.tsx"),
    fixtureBytes["tests/status.test.tsx"],
  );
  writeFileSync(
    join(project, "runner/jest.config.cjs"),
    `module.exports = {
  preset: 'jest-expo',
  rootDir: __dirname,
  testMatch: ['<rootDir>/tests/**/*.test.tsx'],
  maxWorkers: 1,
};
`,
  );
  const nested = configFor({
    source: "runner/src/status.tsx",
    test: "runner/tests/status.test.tsx",
    testArgs: jestArgs("runner/tests/status.test.tsx", {
      config: "runner/jest.config.cjs",
    }),
    typecheckProject: "runner/tsconfig.json",
    coverageReport: "runner/coverage/coverage-final.json",
    coverageSource: "src/status.tsx",
    extraCapture: ["runner"],
  });
  await check("nested-root", nested, {
    assert: (value) => assertNormal(value, 1, "runner/src/status.tsx"),
  });
}

const controls = [
  [
    "assertion-kill",
    "test('assertion',()=>expect(ready).toBe(true));",
    "killed",
  ],
  // Jest adds the assertion-count error at test_done, without a failure event.
  [
    "expect-assertions",
    "test('assertions',()=>{expect.assertions(2);expect(ready).toBe(true);expect(1).toBe(1);});",
    "killed",
  ],
  // Jest replaces errors named AssertionError (node:assert, chai) at test_done.
  [
    "assertion-error",
    "test('assertion error',()=>{if(!ready)throw Object.assign(Error('not ready'),{name:'AssertionError'});});",
    "killed",
  ],
  [
    "survivor",
    "test('survivor',()=>expect(typeof ready).toBe('boolean'));",
    "survived",
  ],
  [
    "before-all",
    "beforeAll(()=>{if(!ready)throw Error('setup');});test('blocked',()=>{});",
    "execution-error",
  ],
  [
    "after-all",
    "afterAll(()=>{if(!ready)throw Error('cleanup');});test('passes',()=>{});",
    "execution-error",
  ],
  [
    "before-each",
    "beforeEach(()=>{if(!ready)throw Error('setup');});test('blocked',()=>{});",
    "killed",
  ],
  [
    "after-each",
    "afterEach(()=>{if(!ready)throw Error('cleanup');});test('passes',()=>{});",
    "killed",
  ],
  [
    "mixed-assertion-hook",
    "afterEach(()=>{if(!ready)throw Error('cleanup');});test('assertion',()=>expect(ready).toBe(true));",
    "killed",
  ],
  [
    "mixed-suite-hook",
    "afterEach(()=>{if(!ready)throw Error('cleanup');});afterAll(()=>{if(!ready)throw Error('suite cleanup');});test('assertion',()=>expect(ready).toBe(true));",
    "execution-error",
  ],
  [
    "import-failure",
    "if(!ready)throw Error('load');test('blocked',()=>{});",
    "execution-error",
  ],
  [
    "test-timeout",
    "test('timeout',()=>ready?Promise.resolve():new Promise(()=>{}),25);",
    "timed-out",
  ],
  [
    "hook-timeout",
    "beforeEach(()=>ready?Promise.resolve():new Promise(()=>{}),25);test('blocked',()=>{});",
    "timed-out",
  ],
];

if (shouldRun("automatic-cleanup")) {
  const config = configFor({
    source: "src/session.ts",
    test: "tests/automatic-cleanup.test.tsx",
  });
  await check("automatic-cleanup", config, {
    assert: (value) => {
      const extreme = value.pseudoTesting.outcomes.find(
        (row) => row.name === "start",
      );
      assert.ok(extreme, JSON.stringify(value.pseudoTesting));
      assert.equal(extreme.verdict, "killed");
      const job = extreme.setups[0];
      assert.equal(job.exit, 1);
      assert.equal(job.report.complete, true);
      assert.equal(job.report.failed, 1);
      assert.equal(job.report.errors, 1);
      assert.equal(job.report.testHookErrors, 1);
      assert.equal(value.complete, true);
      assert.equal(value.pseudoTesting.complete, true);
      assert.equal(
        value.pseudoTesting.outcomes.find((row) => row.name === "isPositive")
          .verdict,
        "killed",
      );
      assert.equal(value.mutation.complete, true);
      assert.ok(value.mutation.outcomes.length > 0);
      assert.ok(
        value.mutation.outcomes.every((row) =>
          ["killed", "survived"].includes(row.verdict),
        ),
      );
      assert.equal(value.mutation.diagnostics.unresolvedBreakdown.notRun, 0);
    },
  });
}

if (shouldRun("mixed-load-hook")) {
  const config = configFor({
    source: "src/control.ts",
    test: "tests/control.test.tsx",
    testArgs: [
      ...jestArgs("tests/control.test.tsx"),
      "tests/load-failure.test.tsx",
    ],
  });
  await check(
    "mixed-load-hook",
    config,
    {
      assert: (value) => {
        assert.equal(value.setups[0].baseline.state, "passed");
        assert.equal(value.setups[0].baseline.report.passed, 2);
        assert.equal(value.complete, false);
        assert.equal(value.mutation.score, null);
        assert.deepEqual(
          value.mutation.outcomes.map((row) => row.verdict),
          ["execution-error", "survived"],
        );
        assert.equal(value.mutation.notRun, 0);
        assert.equal(
          value.mutation.diagnostics.unresolvedBreakdown.executionError,
          1,
        );
        const job = value.mutation.outcomes[0].setups[0];
        assert.equal(job.exit, 1);
        assert.equal(job.report.failed, 1);
        assert.equal(job.report.testHookErrors, 1);
        assert.ok(job.report.errors > job.report.testHookErrors);
      },
    },
    {
      source: "export const ready = 1 === 1;\nexport const later = 2 === 2;\n",
      body: "afterEach(()=>{if(!ready)throw Error('cleanup');});test('assertion',()=>expect(ready).toBe(true));",
      extraFiles: {
        "tests/load-failure.test.tsx":
          "import {ready} from '../src/control';\nif(!ready)throw Error('file load failed');test('loaded',()=>{});\n",
      },
    },
  );
}
if (shouldRun("before-all-timeout")) {
  const config = configFor({
    source: "src/control.ts",
    test: "tests/control.test.tsx",
  });
  await check(
    "before-all-timeout",
    config,
    {
      assert: (value) => {
        // Jest copies the timeout onto each test without an event; the next mutant must still run.
        assert.deepEqual(
          value.mutation.outcomes.map((row) => row.verdict),
          ["timed-out", "survived"],
        );
        const job = value.mutation.outcomes[0].setups[0];
        assert.equal(job.exit, 1);
        assert.equal(job.report.failed, 2);
        assert.equal(job.report.errors, 0);
        assert.equal(job.report.timeouts, 1);
      },
    },
    {
      source: "export const ready = 1 === 1;\nexport const later = 2 === 2;\n",
      body: "beforeAll(()=>ready?Promise.resolve():new Promise(()=>{}),25);test('blocked',()=>{});test('also blocked',()=>{});",
    },
  );
}
for (const [name, body, verdict] of controls) {
  if (!shouldRun(name)) continue;
  const config = configFor({
    source: "src/control.ts",
    test: "tests/control.test.tsx",
    workers: 1,
  });
  const report = await check(
    name,
    config,
    {
      assert: (value) =>
        assertControl(value, {
          baseline: "passed",
          verdict,
          mutantState:
            verdict === "killed"
              ? "failed"
              : name === "survivor"
                ? "passed"
                : verdict === "timed-out"
                  ? "timed-out"
                  : "execution-error",
        }),
    },
    { body },
  );
  if (name === "assertion-kill")
    assert.equal(report.result.mutation.score, 100);
  if (name === "survivor") assert.equal(report.result.mutation.score, 0);
}

const missingEvents = configFor({
  source: "src/control.ts",
  test: "tests/control.test.tsx",
  testArgs: [
    ...jestArgs("tests/control.test.tsx", { environment: false }),
    "--env=./conditional-environment.cjs",
  ],
  extraCapture: ["conditional-environment.cjs"],
});
const conditionalEnvironment = `const {createRequire}=require('node:module');
const {join}=require('node:path');
const {writeFileSync}=require('node:fs');
const {createHash}=require('node:crypto');
const projectRequire=createRequire(join(process.cwd(),'package.json'));
const Base=projectRequire(projectRequire('jest-expo/jest-preset').testEnvironment);
module.exports=class ConditionalEnvironment extends Base {
  constructor(config,context){super(config,context);this.file=context.testPath;this.omit=process.env.SESHAT_EXECUTION_ID.includes('-mutant-');this.evidence={version:2,executionId:process.env.SESHAT_EXECUTION_ID,file:this.file,hookFailures:0,testHookErrors:0,passed:0,failed:0,unattributedErrors:0,timeouts:0,retries:0};}
  async handleTestEvent(event,state){await super.handleTestEvent?.(event,state);if(event.name==='test_done')this.evidence[event.test.errors.length?'failed':'passed']++;if(event.name==='run_finish'&&!this.omit){const key=createHash('sha256').update(this.file).digest('hex');writeFileSync(process.env.SESHAT_RECEIPT+'.events-'+key,JSON.stringify(this.evidence),{flag:'wx'});}}
};\n`;
if (shouldRun("missing-events")) {
  await check(
    "missing-events",
    missingEvents,
    {
      assert: (value) =>
        assertControl(value, {
          baseline: "passed",
          verdict: "execution-error",
          mutantState: "execution-error",
        }),
    },
    {
      body: "test('passes',()=>expect(ready).toBe(true));",
      extraFiles: { "conditional-environment.cjs": conditionalEnvironment },
    },
  );
}

const missingReceipt = configFor({
  source: "src/control.ts",
  test: "tests/control.test.tsx",
  testArgs: jestArgs("tests/control.test.tsx"),
});
if (shouldRun("missing-receipt")) {
  await check(
    "missing-receipt",
    missingReceipt,
    {
      assert: (value) =>
        assertControl(value, {
          baseline: "passed",
          verdict: "execution-error",
          mutantState: "execution-error",
        }),
    },
    {
      body: "const proc=(globalThis as {process?:{env?:Record<string,string|undefined>,exit?:(code:number)=>void}}).process;if(proc?.env?.SESHAT_EXECUTION_ID?.includes('-mutant-'))proc.exit?.(0);test('passes',()=>expect(ready).toBe(true));",
    },
  );
}

if (shouldRun("retry-eventually-passes")) {
  const config = configFor({
    source: "src/control.ts",
    test: "tests/control.test.tsx",
    workers: 1,
  });
  const report = await check(
    "retry-eventually-passes",
    config,
    {
      assert: (value) =>
        assertControl(value, {
          baseline: "passed",
          verdict: "execution-error",
          mutantState: "execution-error",
        }),
    },
    {
      body: "jest.retryTimes(1);let attempts=0;test('retry',()=>{attempts++;if(!ready&&attempts===1)throw Error('retry once');expect(true).toBe(true);});",
    },
  );
  assert.equal(report.result.mutation.outcomes[0].setups[0].report.passed, 1);
  // The retry, plus the file and run count mismatches from its extra failed attempt.
  assert.equal(report.result.mutation.outcomes[0].setups[0].report.errors, 3);
}

if (shouldRun("retry-baseline")) {
  const config = configFor({
    source: "src/control.ts",
    test: "tests/control.test.tsx",
    workers: 1,
  });
  await check(
    "retry-baseline",
    config,
    {
      assert: (value) =>
        assertControl(value, {
          baseline: "execution-error",
          verdict: "unassessed",
        }),
    },
    {
      body: "jest.retryTimes(1);let attempts=0;test('retry',()=>{attempts++;if(attempts===1)throw Error('retry once');expect(ready).toBe(true);});",
    },
  );
}

delete results.normalDefinition;
results.checks = {
  requested: requestedCases.length,
  completed: Object.keys(results.runs).length,
};
results.originalsPreserved = true;
assert.deepEqual(results.requestedCases, requestedCases);
save();
console.log(
  `Jest/Expo installed-command evidence: ${results.checks.completed} checks; ${join(work, "result.json")}`,
);
// Success keeps the result; dependency copies and scratch are large and
// reproducible. A failure exits before this and keeps everything.
for (const path of [
  join(project, "node_modules"),
  join(work, "fixture-install", "node_modules"),
  join(work, "cli-consumer", "node_modules"),
  join(work, "npm-cache"),
  scratch,
])
  rmSync(path, { recursive: true, force: true, maxRetries: 3 });
