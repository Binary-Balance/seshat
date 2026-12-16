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
const inputs = {
  "package.json": '{"type":"module"}',
  "tsconfig.json": JSON.stringify({
    files: ["subject.ts"],
    compilerOptions: {
      strict: true,
      noEmit: true,
      target: "ES2022",
      module: "NodeNext",
      moduleResolution: "NodeNext",
    },
  }),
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
// tsc rejects the first locale (TS6048) after the parsing the compiler
// findings helper shares with it, so the helper cannot stand in for tsc.
const cases = ["en_US.UTF-8", undefined, "en"].flatMap((locale) =>
  [false, true].map((typecheckMutants) => ({ locale, typecheckMutants })),
);
for (const { locale, typecheckMutants } of cases) {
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
        typecheck: [
          process.execPath,
          typescriptCompiler,
          "--project",
          "tsconfig.json",
          ...(locale ? ["--locale", locale] : []),
        ],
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
  if (locale === "en_US.UTF-8") {
    assert.equal(child.status, 2, child.stdout + child.stderr);
    assert.equal(typecheck.exit, 1);
    assert.match(typecheck.diagnostic, /TS6048/);
    assert.equal(mutation.complete, false);
    assert.equal(mutation.compileErrors, 0);
    assert.ok(mutation.outcomes.every((row) => row.verdict === "unassessed"));
    results.push({ locale, typecheckMutants, typecheck: "failed" });
    console.log(
      `locale=${locale} typecheckMutants=${typecheckMutants}: original typecheck failed`,
    );
    continue;
  }
  assert.equal(child.status, 0, child.stdout + child.stderr);
  assert.equal(typecheck.state, "passed");
  // The helper stands in only for the plain command, and only when no
  // mutant's rejection depends on it.
  assert.equal(
    typecheck.reusedFrom,
    locale || typecheckMutants ? undefined : "compilerStrictness",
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
    locale,
    typecheckMutants,
    typecheck: typecheck.reusedFrom ?? "ran",
    verdicts,
    compileErrors: mutation.compileErrors,
    score: mutation.score,
    mutationWallMs: mutation.mutationWallMs,
    jobsAttempted: mutation.jobsAttempted,
  });
  console.log(
    `locale=${locale} typecheckMutants=${typecheckMutants}: ${JSON.stringify(verdicts)}`,
  );
}
writeEvidence(join(work, "result.json"), results);
console.log(
  `Typecheck mutant proof passed. Results: ${relative(repo, join(work, "result.json"))}`,
);
