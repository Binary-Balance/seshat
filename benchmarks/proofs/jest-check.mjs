// Plain Jest: resolved environments, coverage locations, verdict parity and rejection controls.
import assert from "node:assert/strict";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { npmCommand } from "../../packaging/npm.mjs";
import { runProcess } from "./process.mjs";
import {
  assertScratchEmpty,
  removeAfterSuccess,
  repo,
  sanitize,
  sha256,
  targetBinary,
  workDirectory,
  writeEvidence,
} from "./proof-support.mjs";

const [npm, ...npmArgs] = npmCommand();
const { values } = parseArgs({
  options: { cli: { type: "string" }, deps: { type: "string" } },
});
const cli = resolve(
  values.cli ??
    process.env.SESHAT_CLI_BINARY ??
    targetBinary("seshat", "debug"),
);
const fixture = join(repo, "examples/jest");
const work = workDirectory("jest-check");
const project = join(work, "input 🎸"),
  scratch = join(work, "scratch");
cpSync(fixture, project, {
  recursive: true,
  filter: (path) =>
    !["node_modules", "coverage"].includes(path.split(/[\\/]/).pop()),
});
mkdirSync(scratch);
if (values.deps)
  cpSync(
    join(resolve(values.deps), "node_modules"),
    join(project, "node_modules"),
    { recursive: true, verbatimSymlinks: true },
  );
else {
  const install = await runProcess(
    npm,
    [...npmArgs, "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
    project,
    {},
    180000,
  );
  assert.equal(
    install.timedOut || install.overflow,
    false,
    "dependency install exceeded its bounds",
  );
  assert.equal(install.status, 0, install.stdout + install.stderr);
}
assert.equal(
  existsSync(join(project, "node_modules/jest-expo")),
  false,
  "plain proof must have no Expo dependency",
);
const base = JSON.parse(readFileSync(join(project, "seshat.json"), "utf8"));
// A trailing test path must not become another value of Jest's variadic --reporters.
writeFileSync(
  join(project, "tests/other.test.ts"),
  "test('other file', () => expect(2).toBe(2));\n",
);
base.setups[0].test.push("tests/other.test.ts");
const coverageArgs = base.setups[0].coverage.command;
coverageArgs.splice(
  coverageArgs.findIndex((argument) =>
    argument.includes("{seshatEnvironment}"),
  ) + 1,
  0,
  "tests/other.test.ts",
);
const originalTests = readFileSync(
  join(project, "tests/rules.test.ts"),
  "utf8",
);
const source = readFileSync(join(project, "src/rules.ts"));
const evidence = {
  node: process.versions.node,
  platform: process.platform,
  arch: process.arch,
  cliSha256: sha256(readFileSync(cli)),
  cases: {},
};
function config(extra = {}) {
  writeFileSync(
    join(project, "jest.config.cjs"),
    `module.exports=${JSON.stringify({
      testMatch: ["<rootDir>/tests/*.test.ts"],
      transform: { "^.+\\.tsx?$": "babel-jest" },
      coverageProvider: "babel",
      ...extra,
    })};\n`,
  );
}
async function run(
  name,
  {
    switching = false,
    supported = true,
    complete = supported,
    setup = base,
  } = {},
) {
  writeFileSync(join(project, "seshat.json"), JSON.stringify(setup));
  const args = [
    "check",
    "--config",
    join(project, "seshat.json"),
    "--scratch",
    scratch,
    "--json",
    "--no-progress",
  ];
  if (switching) args.push("--experimental-switching");
  const child = await runProcess(cli, args, repo, {}, 180000);
  assert.equal(
    sha256(readFileSync(cli)),
    evidence.cliSha256,
    "proof executable changed during the run",
  );
  assert.equal(child.timedOut, false, `${name}: deadline`);
  assert.equal(child.overflow, false, `${name}: output limit`);
  assert.equal(
    child.status,
    complete ? 0 : 2,
    `${name}: ${child.stdout}\n${child.stderr}`,
  );
  const report = JSON.parse(child.stdout);
  assert.equal(report.complete, complete, name);
  if (!supported) {
    assert.equal(
      report.result.mutation.killed,
      0,
      "untrusted execution became a kill",
    );
    assert.ok(
      report.result.mutation.outcomes.every(
        (outcome) => outcome.verdict === "unassessed",
      ),
    );
  }
  assert.deepEqual(
    readFileSync(join(project, "src/rules.ts")),
    source,
    "original source changed",
  );
  assertScratchEmpty(scratch, "capture was not removed");
  evidence.cases[name] = sanitize(report, [[repo, "<repo>"]]);
  console.log(`${name}: exit ${child.status}, complete=${report.complete}`);
  return report;
}
function stable(report) {
  const result = report.result;
  return {
    functions: result.sources[0].result.functions.map(
      ({ name, coverage, covered, total, crap, status }) => ({
        name,
        coverage,
        covered,
        total,
        crap,
        status,
      }),
    ),
    mutation: result.mutation.outcomes.map(
      ({ original, replacement, verdict }) => ({
        original,
        replacement,
        verdict,
      }),
    ),
    extreme: result.pseudoTesting.outcomes.map(({ verdict }) => verdict),
  };
}
for (const environment of ["node", "jsdom"]) {
  config(environment === "node" ? {} : { testEnvironment: "jsdom" });
  writeFileSync(
    join(project, "tests/rules.test.ts"),
    originalTests +
      (environment === "node"
        ? "\ntest('uses the default node environment', () => expect('document' in globalThis).toBe(false));\n"
        : "\ntest('uses the configured DOM environment', () => { const element = document.createElement('div'); element.textContent = 'hello'; expect(element.textContent).toBe('hello'); });\n"),
  );
  const replacement = await run(`${environment}-replacement`);
  const switching = await run(`${environment}-switching`, { switching: true });
  assert.deepEqual(
    stable(replacement),
    stable(switching),
    "replacement/switching verdicts differ",
  );
  assert.deepEqual(stable(replacement).functions, [
    {
      name: "classify",
      coverage: 1,
      covered: 3,
      total: 3,
      crap: 2,
      status: "measured",
    },
    {
      name: "isPositive",
      coverage: 1,
      covered: 1,
      total: 1,
      crap: 1,
      status: "measured",
    },
  ]);
  for (const report of [replacement, switching]) {
    assert.equal(report.result.mutation.killed, 3);
    assert.equal(report.result.mutation.survived, 1);
    assert.equal(report.result.mutation.score, 75);
    assert.equal(report.result.pseudoTesting.killed, 2);
    assert.equal(report.result.jobsAttempted, report === switching ? 10 : 9);
    assert.equal(report.result.mutation.workerBaselineJobs, 0);
    for (const phase of ["baseline", "coverage"]) {
      const receipt = report.result.setups[0][phase].report;
      assert.equal(receipt.environment.name, `jest-environment-${environment}`);
      assert.equal(receipt.environment.version, "29.7.0");
      assert.deepEqual(receipt.actual, { jest: "29.7.0" });
      assert.equal(receipt.errors, 0);
    }
    assert.deepEqual(report.result.setups[0].selection, {
      state: "unavailable",
      reason: "missing-test-files",
    });
    for (const outcome of report.result.mutation.outcomes) {
      assert.equal(outcome.setups[0].selection.mode, "full");
      assert.equal(outcome.setups[0].jobsAttempted, 1);
    }
  }
}
writeFileSync(join(project, "tests/rules.test.ts"), originalTests);
config();
const npmSetup = structuredClone(base);
for (const command of [
  npmSetup.setups[0].test,
  npmSetup.setups[0].coverage.command,
]) {
  // The fixture's npm script already supplies --config jest.config.cjs.
  command.splice(0, 4, npm, ...npmArgs, "test", "--");
}
const wrapped = await run("npm-wrapper", { setup: npmSetup });
assert.equal(wrapped.result.mutation.killed, 3);
assert.equal(wrapped.result.mutation.survived, 1);
assert.equal(wrapped.result.pseudoTesting.killed, 2);
assert.equal(
  wrapped.result.setups[0].baseline.report.environment.name,
  "jest-environment-node",
);
// A setup exception that only resembles Jest's timeout message is an execution
// error with either timeout policy; a real hook timeout beside it still counts.
writeFileSync(
  join(project, "tests/rules.test.ts"),
  `import { classify, isPositive } from '../src/rules';
beforeAll(() => { if (classify(18) !== 'adult') throw new Error('Exceeded timeout of external API'); });
beforeAll(() => (isPositive(1) ? undefined : new Promise(() => {})), 25);
test('runs', () => {});
`,
);
for (const enabled of [false, true]) {
  const setup = structuredClone(base);
  setup.countTimeoutsAsKilled = enabled;
  const { result } = await run(`timeout-message-${enabled}`, {
    complete: false,
    setup,
  });
  assert.deepEqual(
    result.pseudoTesting.outcomes.map(({ name, verdict }) => [name, verdict]),
    [
      ["classify", "execution-error"],
      ["isPositive", "timed-out"],
    ],
  );
  for (const phase of [result.pseudoTesting, result.mutation]) {
    const verdicts = phase.outcomes.map((row) => row.verdict);
    assert.ok(verdicts.includes("execution-error"), verdicts.join());
    assert.ok(verdicts.includes("timed-out"), verdicts.join());
    for (const row of phase.outcomes) {
      const receipt = row.setups[0].report;
      if (row.verdict === "execution-error") {
        assert.equal(receipt.timeouts, 0);
        assert.ok(receipt.errors > 0);
      } else if (row.verdict === "timed-out") {
        assert.equal(receipt.timeouts, 1);
        assert.equal(receipt.errors, 0);
        assert.equal(row.countedAsKilled, enabled);
      } else assert.equal(row.verdict, "survived");
    }
    assert.equal(
      phase.countedTimeouts,
      enabled
        ? verdicts.filter((verdict) => verdict === "timed-out").length
        : 0,
    );
  }
}
writeFileSync(join(project, "tests/rules.test.ts"), originalTests);
for (const [name, extra] of [
  ["v8", { coverageProvider: "v8" }],
  [
    "custom-transform",
    { transform: { "^.+\\.tsx?$": "<rootDir>/transform.cjs" } },
  ],
  ["custom-environment", { testEnvironment: "<rootDir>/environment.cjs" }],
  [
    "multiple-projects",
    { projects: [{ displayName: "one" }, { displayName: "two" }] },
  ],
]) {
  writeFileSync(
    join(project, "transform.cjs"),
    'module.exports={process(){throw Error("unsupported")}};',
  );
  writeFileSync(
    join(project, "environment.cjs"),
    "module.exports=require('jest-environment-node').TestEnvironment;",
  );
  const setup = structuredClone(base);
  setup.capture.push("environment.cjs", "transform.cjs");
  config(extra);
  await run(name, { supported: false, setup });
}
config();
writeFileSync(
  join(project, "tests/rules.test.ts"),
  "/** @jest-environment node */\n" + originalTests,
);
await run("docblock-bypasses-evidence", { supported: false });
writeFileSync(
  join(project, "tests/rules.test.ts"),
  originalTests + "\ntest('baseline failure', () => expect(1).toBe(2));\n",
);
await run("failing-baseline", { supported: false });
writeFileSync(join(project, "tests/rules.test.ts"), originalTests);
for (const [name, relative] of [
  ["unsupported-jest", "jest"],
  ["unsupported-environment", "jest-environment-node"],
]) {
  const path = join(project, "node_modules", relative, "package.json");
  const original = readFileSync(path, "utf8");
  const value = JSON.parse(original);
  value.version = "30.0.0";
  writeFileSync(path, JSON.stringify(value));
  try {
    await run(name, { supported: false });
  } finally {
    writeFileSync(path, original);
  }
}
const output = resolve(
  process.env.SESHAT_PROOF_OUTPUT ?? join(work, "result.json"),
);
writeEvidence(output, evidence);
console.log(
  `Plain Jest checks passed: ${Object.keys(evidence.cases).length} cases; ${output}`,
);
removeAfterSuccess([join(project, "node_modules"), scratch]);
