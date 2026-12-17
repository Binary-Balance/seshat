// With typecheckMutants, the real compiler rejects type-invalid operator
// mutants as compile-error; without it they keep their runtime verdicts.
// A typecheck command that fails on the original stops the run instead.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { parseArgs } from "node:util";
import {
  repo,
  targetBinary,
  typescriptCompiler,
  workDirectory,
  writeEvidence,
} from "./proof-support.mjs";

const { values } = parseArgs({ options: { cli: { type: "string" } } });
const binary = resolve(
  values.cli ??
    process.env.SESHAT_CLI_BINARY ??
    targetBinary("seshat", "debug"),
);
const work = workDirectory("typecheck-mutants");
const project = join(work, "input"),
  scratch = join(work, "scratch");
mkdirSync(project);
mkdirSync(scratch);
const compilerOptions = {
  strict: true,
  noEmit: true,
  target: "ES2022",
  module: "NodeNext",
  moduleResolution: "NodeNext",
};
// Not captured, so only tsc reads it. It makes "dep" a string where the
// captured fallback is a number.
const outside = join(work, "outside.ts");
writeFileSync(outside, 'export const dep = "one";\n');
const inputs = {
  "package.json": '{"type":"module"}',
  "tsconfig.json": JSON.stringify({ files: ["subject.ts"], compilerOptions }),
  // The missing comma is an error to tsc, though the file still parses.
  "syntax.json": `{"files":["subject.ts"] "compilerOptions":${JSON.stringify(compilerOptions)}}`,
  "outside.json": JSON.stringify({
    files: ["uses-dep.ts"],
    compilerOptions: {
      ...compilerOptions,
      paths: { dep: [outside, "./dep.ts"] },
    },
  }),
  // tsc cannot write build information or a trace below a file.
  "incremental.json": JSON.stringify({
    files: ["subject.ts"],
    compilerOptions: {
      ...compilerOptions,
      incremental: true,
      tsBuildInfoFile: "package.json/cache",
    },
  }),
  "trace.json": JSON.stringify({
    files: ["subject.ts"],
    compilerOptions: { ...compilerOptions, generateTrace: "package.json" },
  }),
  "uses-dep.ts":
    'import { dep } from "dep";\nexport const count: number = dep;\n',
  "dep.ts": "export const dep = 1;\n",
  "subject.ts": `export interface User { name: string }
export function label(user?: User) { return user?.name; }
export function join(left: string, right: string) { return left + right; }
export function userName(user: User | null) { return user && user.name; }
export function enabled(): true { return true; }
export function adult(age: number) { return age >= 18; }
`,
  "test.mjs": `import {test} from 'node:test';
import assert from 'node:assert/strict';
import {label, join, userName, enabled, adult} from './subject.ts';
test('label', () => assert.equal(label({name:'a'}), 'a'));
test('join', () => assert.equal(join('a', 'b'), 'ab'));
test('userName', () => { assert.equal(userName(null), null); assert.equal(userName({name:'b'}), 'b'); });
test('enabled', () => assert.equal(enabled(), true));
test('adult', () => { assert.equal(adult(18), true); assert.equal(adult(17), false); });
`,
};
for (const [path, source] of Object.entries(inputs))
  writeFileSync(join(project, path), source);
// The four type-invalid cases from issue 217, then a type-valid control.
const runtime = {
  "?.": "survived",
  "+": "killed",
  "&&": "killed",
  true: "killed",
  ">=": "killed",
};
const results = [];
// The helper stands in for tsc only when the command holds nothing but
// --noEmit and a project argument and tsc could not differ from it. tsc
// fails each command with an exit outside the checks the two share.
const both = [false, true];
const tsconfig = (...options) => ["--project", "tsconfig.json", ...options];
const commands = [
  // A locale tsc rejects after parsing its arguments.
  { args: tsconfig("--locale", "en_US.UTF-8"), exit: 1, diagnostic: /TS6048/ },
  { args: tsconfig(), reused: true },
  { args: tsconfig("--locale", "en") },
  // With mutant typechecking tsc always runs, as the commands above show,
  // so the rest only need the mode that could leave them to the helper.
  // Any other option runs tsc, however harmless.
  { args: tsconfig("--pretty", "false"), modes: [false] },
  { args: ["--noEmit", "-p", "./"], reused: true, modes: [false] },
  // tsc alone fails these: tsconfig options that make it write, a separator
  // after a file, a configuration syntax error and a file only it can read.
  {
    args: ["--project", "incremental.json"],
    exit: 2,
    diagnostic: /TS5033/,
    modes: [false],
  },
  { args: ["--project", "trace.json"], exit: 1, modes: [false] },
  {
    args: ["--project", "tsconfig.json/"],
    exit: 1,
    diagnostic: /TS5058/,
    modes: [false],
  },
  {
    args: ["--project", "syntax.json"],
    exit: 2,
    diagnostic: /TS1005/,
    modes: [false],
  },
  {
    args: ["--project", "outside.json"],
    exit: 2,
    diagnostic: /TS2322/,
    modes: [false],
  },
];
const cases = commands.flatMap(({ modes = both, ...command }) =>
  modes.map((typecheckMutants) => ({ ...command, typecheckMutants })),
);
for (const { args, exit, diagnostic, reused, typecheckMutants } of cases) {
  const label = `tsc ${args.join(" ")} typecheckMutants=${typecheckMutants}`;
  const config = {
    source: { include: ["subject.ts"] },
    capture: Object.keys(inputs),
    // A second worker would typecheck its own copy and hide a wrongly
    // credited original.
    workers: 1,
    setups: [
      {
        name: "node",
        runner: "node",
        cwd: ".",
        timeoutMs: 30000,
        typecheckMutants,
        typecheck: [process.execPath, typescriptCompiler, ...args],
        test: [
          process.execPath,
          "--test",
          "--test-concurrency=1",
          "--test-reporter={seshatReporter}",
          "test.mjs",
        ],
        coverage: {
          command: [
            process.execPath,
            join(repo, "benchmarks/proofs/collect-node.mjs"),
            "test.mjs",
          ],
          report: "coverage/final.json",
        },
      },
    ],
  };
  const configPath = join(project, "seshat.json");
  writeFileSync(configPath, JSON.stringify(config));
  const child = spawnSync(
    binary,
    ["mutate", "--config", configPath, "--scratch", scratch, "--json"],
    { encoding: "utf8", timeout: 300000 },
  );
  assert.ifError(child.error);
  const report = JSON.parse(child.stdout),
    mutation = report.result.mutation,
    typecheck = report.result.setups[0].typecheck;
  if (exit) {
    assert.equal(child.status, 2, child.stdout + child.stderr);
    assert.equal(typecheck.exit, exit);
    if (diagnostic) assert.match(typecheck.diagnostic, diagnostic);
    assert.equal(mutation.complete, false);
    assert.equal(mutation.compileErrors, 0);
    assert.equal(mutation.outcomes.length, 6);
    assert.ok(mutation.outcomes.every((row) => row.verdict === "unassessed"));
    results.push({
      args,
      typecheckMutants,
      typecheck: "failed",
    });
    console.log(`${label}: original typecheck failed`);
    continue;
  }
  assert.equal(child.status, 0, child.stdout + child.stderr);
  assert.equal(typecheck.state, "passed");
  // The helper stands in only when no mutant's rejection depends on it.
  assert.equal(
    typecheck.reusedFrom,
    reused && !typecheckMutants ? "compilerStrictness" : undefined,
  );
  assert.equal(mutation.complete, true);
  const verdicts = {};
  for (const row of mutation.outcomes)
    (verdicts[row.original] ??= []).push(row.verdict);
  for (const [original, verdict] of Object.entries(runtime)) {
    const expected =
      typecheckMutants && original !== ">=" ? "compile-error" : verdict;
    assert.ok(verdicts[original]?.length, `no ${original} mutant planned`);
    assert.ok(
      verdicts[original].every((actual) => actual === expected),
      `${original}: ${verdicts[original]}`,
    );
  }
  assert.equal(mutation.compileErrors, typecheckMutants ? 4 : 0);
  assert.equal(mutation.score, typecheckMutants ? 100 : (5 * 100) / 6);
  const extreme = report.result.pseudoTesting.outcomes;
  assert.ok(
    extreme.length > 0 &&
      extreme.every((row) => row.verdict !== "compile-error"),
  );
  results.push({
    args,
    typecheckMutants,
    typecheck: typecheck.reusedFrom ?? "ran",
    verdicts,
    compileErrors: mutation.compileErrors,
    score: mutation.score,
    mutationWallMs: mutation.mutationWallMs,
    jobsAttempted: mutation.jobsAttempted,
  });
  console.log(`${label}: ${JSON.stringify(verdicts)}`);
}
writeEvidence(join(work, "result.json"), results);
console.log(
  `Typecheck mutant proof passed. Results: ${relative(repo, join(work, "result.json"))}`,
);
