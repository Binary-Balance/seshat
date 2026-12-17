import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { after, test } from "node:test";
import {
  existsSync,
  linkSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import reporter from "../../crates/seshat/adapters/node-reporter.mjs";
import { repo } from "./proof-support.mjs";

const adapters = join(repo, "crates/seshat/adapters");
const work = mkdtempSync(join(tmpdir(), "seshat-node-file-coverage-"));
after(() => rmSync(work, { recursive: true, force: true }));
const write = (name, contents) => writeFileSync(join(work, name), contents);
const require = createRequire(import.meta.url);
const { createInstrumenter } = require("istanbul-lib-instrument");
const sources = ["body", "cleanup", "late", "cold"].map((name) =>
  join(work, `${name}.mjs`),
);
write("package.json", JSON.stringify({ private: true, type: "module" }));
write("sources.json", JSON.stringify(sources));
const prepared = {};
for (const path of sources) {
  const source = "export function value() { return 1; }\n";
  writeFileSync(path, source);
  const tool = createInstrumenter({ esModules: true });
  prepared[pathToFileURL(path).href] = tool.instrumentSync(source, path);
}
write(
  "instrument.mjs",
  `import {registerHooks} from 'node:module';
const prepared=${JSON.stringify(prepared)};
registerHooks({load(url,context,next){return Object.hasOwn(prepared,url)
  ? {format:'module',shortCircuit:true,source:prepared[url]} : next(url,context);}});`,
);
write("plain.mjs", "console.log('plain only');\n");
let runNumber = 0;
function run(
  code,
  {
    other,
    options = [],
    helper = true,
    selection = "1",
    istanbul = true,
    loadSource,
    limit = 32 * 1024 * 1024,
    coverage = true,
  } = {},
) {
  const receipt = join(work, `receipt-${++runNumber}.json`);
  write("a.test.mjs", code);
  const files = ["a.test.mjs"];
  if (other !== undefined) {
    write("b.test.mjs", other);
    files.push("b.test.mjs");
  }
  const env = {
    ...process.env,
    SESHAT_RECEIPT: receipt,
    SESHAT_EXECUTION_ID: `node-${runNumber}`,
    SESHAT_TEST_SELECTION: selection,
    SESHAT_TEST_EVIDENCE_LIMIT: String(limit),
    SESHAT_SOURCES: join(work, "sources.json"),
    ...(coverage
      ? { SESHAT_COVERAGE_REPORT: join(work, "coverage.json") }
      : {}),
    SESHAT_NODE_ISTANBUL: istanbul ? "1" : "0",
    NODE_OPTIONS: [
      `--import=${pathToFileURL(join(adapters, "node-load-observer.mjs")).href}`,
      ...(helper
        ? [
            `--import=${pathToFileURL(join(adapters, "node-file-coverage.mjs")).href}`,
          ]
        : []),
    ].join(" "),
  };
  delete env.SESHAT_NODE_TEST_PARENT;
  if (!coverage) delete env.SESHAT_COVERAGE_REPORT;
  delete env.NODE_TEST_CONTEXT;
  delete env.SESHAT_LOAD_CONTEXT;
  if (loadSource) {
    env.SESHAT_LOAD_CONTEXT = join(work, `load-${runNumber}.json`);
    writeFileSync(
      env.SESHAT_LOAD_CONTEXT,
      JSON.stringify({
        executionId: env.SESHAT_EXECUTION_ID,
        sources: [{ source: loadSource, sites: [[1, 0, 1, 200]] }],
      }),
    );
  }
  const child = spawnSync(
    process.execPath,
    [
      "--import",
      pathToFileURL(join(work, "instrument.mjs")).href,
      "--test",
      ...options,
      `--test-reporter=${pathToFileURL(join(adapters, "node-reporter.mjs")).href}`,
      ...files,
    ],
    {
      cwd: work,
      env,
      encoding: "utf8",
      timeout: 12000,
      maxBuffer: 1024 * 1024,
    },
  );
  assert.ifError(child.error);
  assert.ok(
    child.status === 0 || child.status === 1,
    child.stdout + child.stderr,
  );
  const result = JSON.parse(readFileSync(receipt, "utf8"));
  // The tests each file ran are kept out of the receipt, in their own file.
  for (const key of ["testFiles", "tests", "files", "fileCoverage"])
    assert.equal(key in result, false, key);
  if (existsSync(`${receipt}.test-evidence`)) {
    result.testEvidence = JSON.parse(
      readFileSync(`${receipt}.test-evidence`, "utf8"),
    );
    assert.equal(result.testEvidence.version, 1);
    assert.equal(result.testEvidence.executionId, env.SESHAT_EXECUTION_ID);
  }
  return { child, receipt, result };
}
const prelude =
  "import {test} from 'node:test';import {value} from './body.mjs';\n";

test("unknown collectors retain their globals and fall back without attribution", () => {
  const { result } = run(
    "import {test} from 'node:test';import assert from 'node:assert/strict';test('unmodified globals',()=>assert.equal(globalThis.__coverage__,undefined));",
    { istanbul: false },
  );
  assert.deepEqual([result.passed, result.failed, result.errors], [1, 0, 0]);
  assert.equal(result.testEvidence.fileCoverage.complete, false);
});

test("a collector can revoke attribution after a noncanonical source load", () => {
  const { result } = run(
    prelude +
      "test('revoked',()=>{value();process.env.SESHAT_NODE_ISTANBUL='0';});",
  );
  assert.deepEqual([result.passed, result.failed, result.errors], [1, 0, 0]);
  assert.equal(result.testEvidence.fileCoverage.complete, false);
});

test("real concurrent identities belong to entry files and retain duplicate ancestry", () => {
  write(
    "shared.mjs",
    "import {test} from 'node:test';import {value} from './body.mjs';export function shared(){test('duplicate',()=>value());}",
  );
  const { result, child } = run(
    `import {test,describe,after} from 'node:test';
import {shared} from './shared.mjs';import {value} from './body.mjs';import {value as cleanup} from './cleanup.mjs';
describe('outer',()=>{shared();test('duplicate',()=>value());});
test('parent',{concurrency:true},async t=>{await Promise.all([t.test('duplicate',()=>value()),t.test('duplicate',()=>value())]);});
after(()=>cleanup());`,
    { other: prelude + "test('other',()=>value());" },
  );
  assert.equal(child.status, 0);
  assert.deepEqual([result.passed, result.failed, result.errors], [6, 0, 0]);
  assert.deepEqual(result.testEvidence.files, [
    {
      file: join(work, "a.test.mjs"),
      tests: [
        '["outer","duplicate"]',
        '["outer","duplicate"]',
        '["parent","duplicate"]',
        '["parent","duplicate"]',
        '["parent"]',
      ],
    },
    { file: join(work, "b.test.mjs"), tests: ['["other"]'] },
  ]);
  assert.equal(
    result.testEvidence.fileCoverage.complete,
    true,
    JSON.stringify(result),
  );
  assert.deepEqual(
    result.testEvidence.fileCoverage.files[0].sources,
    [sources[0], sources[1]].map((path) => ({
      path,
      hit: true,
      static: false,
    })),
  );
  assert.deepEqual(result.testEvidence.fileCoverage.files[1].sources, [
    { path: sources[0], hit: true, static: false },
  ]);
});

test("structured ancestry distinguishes names containing separators", () => {
  const { result } = run(`import {describe,test} from 'node:test';
describe('a > b',()=>test('c',()=>{}));describe('a',()=>test('b > c',()=>{}));`);
  assert.deepEqual(result.testEvidence.files[0].tests, [
    '["a > b","c"]',
    '["a","b > c"]',
  ]);
});

test("empty wrappers, suites, skipped and todo declarations are not executions", () => {
  const empty = run("// no tests").result;
  assert.deepEqual([empty.passed, empty.failed, empty.errors], [0, 0, 0]);
  assert.equal(empty.testEvidence, undefined);
  const skipped = run(
    "import {describe,test} from 'node:test';describe('suite',()=>{test.skip('skip',()=>{});test.todo('todo');});",
  ).result;
  assert.deepEqual([skipped.passed, skipped.failed, skipped.errors], [0, 0, 0]);
  assert.deepEqual(skipped.testEvidence.files, [
    { file: join(work, "a.test.mjs"), tests: [] },
  ]);
  assert.equal(skipped.testEvidence.fileCoverage.complete, false);
});

test("assertion failures retain identities while hook failures remain errors", () => {
  const assertion = run(
    prelude + "test('assertion',()=>{value();throw Error('assertion');});",
  ).result;
  assert.deepEqual(
    [assertion.passed, assertion.failed, assertion.errors],
    [0, 1, 0],
  );
  assert.deepEqual(assertion.testEvidence.files, [
    { file: join(work, "a.test.mjs"), tests: ['["assertion"]'] },
  ]);
  const hook = run(
    prelude +
      "import {before} from 'node:test';before(()=>{throw Error('setup');});test('never entered',()=>value());",
  ).result;
  assert.equal(hook.failed, 0);
  assert.ok(hook.errors > 0);
  assert.equal(hook.testEvidence, undefined);
});

test("failed subtests count their parent tests but not suite summaries", () => {
  const code = `import {describe,test} from 'node:test';
describe('suite',()=>test('parent',async t=>{
  await t.test('child',async t=>{
    await t.test('leaf',()=>{throw Error('failed');});
  });
}));`;
  const selected = run(code, { coverage: false }).result;
  const full = run(code, { selection: "0", coverage: false }).result;
  for (const result of [selected, full])
    assert.deepEqual([result.passed, result.failed, result.errors], [0, 3, 0]);
  assert.deepEqual(selected.testEvidence.files[0].tests, [
    '["suite","parent","child","leaf"]',
    '["suite","parent","child"]',
    '["suite","parent"]',
  ]);
});

test("a cancelled subtest still makes the job an execution error", () => {
  const { result } = run(
    prelude +
      `test('parent',async t=>{
      const controller=new AbortController();
      const child=t.test('unfinished',{signal:controller.signal},()=>new Promise(resolve=>setTimeout(resolve,50)));
      controller.abort();
      await child;
    });`,
  );
  assert.ok(result.errors > 0);
  assert.equal(result.testEvidence, undefined);
});

test("runner timeout errors keep the existing verdict and disable identities", () => {
  const { result, child } = run(
    prelude +
      "test('timeout',{timeout:10},()=>new Promise(resolve=>setTimeout(resolve,100)));",
  );
  assert.equal(child.status, 1);
  assert.deepEqual([result.passed, result.failed, result.errors], [0, 0, 1]);
  assert.equal(result.testEvidence, undefined);
});

test("fatal-import attribution composes with the helper without inventing a test", () => {
  const source = join(work, "fatal.mjs");
  writeFileSync(
    source,
    "export function boom(){throw new Error('fatal import');}boom();\n",
  );
  const { result, child } = run("import './fatal.mjs';", {
    loadSource: source,
  });
  assert.equal(child.status, 1);
  assert.deepEqual([result.passed, result.failed, result.errors], [0, 1, 0]);
  assert.equal(result.moduleFailures.length, 1);
  assert.equal(result.moduleFailures[0].source, source);
  assert.equal(result.testEvidence, undefined);
});

test("late imports and cleanup are included; early calls force static fallback", () => {
  const late = run(
    "import {test} from 'node:test';test('late',async()=>{(await import('./late.mjs')).value();});",
  ).result;
  assert.deepEqual(late.testEvidence.fileCoverage.files[0].sources, [
    { path: sources[2], hit: true, static: false },
  ]);
  const module = run(prelude + "value();test('module',()=>{});").result;
  assert.deepEqual(module.testEvidence.fileCoverage.files[0].sources, [
    { path: sources[0], hit: false, static: true },
  ]);
  const exit = run(
    prelude + "process.on('exit',()=>value());test('exit cleanup',()=>{});",
  ).result;
  assert.deepEqual(exit.testEvidence.fileCoverage.files[0].sources, [
    { path: sources[0], hit: true, static: false },
  ]);
});

for (const [name, code] of [
  [
    "reset then reincrement",
    `value();globalThis.__coverage__[${JSON.stringify(sources[0])}].f[0]=0;value();value();`,
  ],
  ["replace root", "value();globalThis.__coverage__={};"],
  [
    "delete late source",
    `const late=await import('./late.mjs');late.value();delete globalThis.__coverage__[${JSON.stringify(sources[2])}];`,
  ],
  [
    "delete root at exit",
    "process.on('exit',()=>{delete globalThis.__coverage__;});value();",
  ],
  [
    "source execution after an application exit wrapper",
    `const emit=process.emit;process.emit=function(event,...args){const result=Reflect.apply(emit,this,[event,...args]);if(event==='exit')value();return result;};`,
  ],
  [
    "delete root after an application exit wrapper",
    `const emit=process.emit;process.emit=function(event,...args){const result=Reflect.apply(emit,this,[event,...args]);if(event==='exit')delete globalThis.__coverage__;return result;};`,
  ],
]) {
  test(`${name} disables selection without changing a passing verdict`, () => {
    const { result, child } = run(
      prelude + `test('integrity',async()=>{${code}});`,
    );
    assert.equal(child.status, 0);
    assert.deepEqual([result.passed, result.failed, result.errors], [1, 0, 0]);
    assert.deepEqual(result.testEvidence.fileCoverage, {
      version: 1,
      complete: false,
      files: [],
    });
  });
}

test("missing helper and unsupported isolation fall back with ordinary verdicts", () => {
  const missing = run(prelude + "test('ok',()=>value());", {
    helper: false,
  }).result;
  assert.equal(missing.passed, 1);
  assert.equal(missing.errors, 0);
  assert.deepEqual(missing.testEvidence.fileCoverage, {
    version: 1,
    complete: false,
    files: [],
  });
  const isolation = run(prelude + "test('ok',()=>value());", {
    options: ["--test-isolation=none"],
  }).result;
  assert.deepEqual(
    [isolation.passed, isolation.failed, isolation.errors],
    [1, 0, 0],
  );
  assert.equal(isolation.testEvidence, undefined);
});

test("ordinary programs and test descendants do not start an extra harness", () => {
  const receipt = join(work, "plain-receipt.json");
  const child = spawnSync(process.execPath, ["plain.mjs"], {
    cwd: work,
    encoding: "utf8",
    timeout: 12000,
    env: {
      ...process.env,
      NODE_TEST_CONTEXT: "child-v8",
      SESHAT_EXECUTION_ID: "plain",
      SESHAT_RECEIPT: receipt,
      SESHAT_SOURCES: join(work, "sources.json"),
      SESHAT_COVERAGE_REPORT: join(work, "coverage.json"),
      SESHAT_TEST_SELECTION: "1",
      SESHAT_NODE_TEST_PARENT: JSON.stringify({ pid: 1, executionId: "plain" }),
      NODE_OPTIONS: `--import=${pathToFileURL(join(adapters, "node-file-coverage.mjs")).href}`,
    },
  });
  assert.ifError(child.error);
  assert.equal(child.status, 0, child.stderr);
  assert.equal(child.stdout, "plain only\n");
  assert.equal(
    readdirSync(work).some((name) =>
      name.startsWith("plain-receipt.json.events-"),
    ),
    false,
  );
  const nested =
    run(`import {test} from 'node:test';import {spawnSync} from 'node:child_process';
test('descendant',()=>{const r=spawnSync(process.execPath,['plain.mjs'],{encoding:'utf8'});
if(r.status!==0||r.stdout!=='plain only\\n')throw Error(r.stdout+r.stderr);});`).result;
  assert.deepEqual([nested.passed, nested.failed, nested.errors], [1, 0, 0]);
  assert.equal(nested.testEvidence.fileCoverage.complete, true);
});

test("a descendant loading assessed code invalidates attribution before exit", () => {
  write(
    "consumer.mjs",
    "import {value} from './body.mjs';process.on('message',()=>{});process.send({value:value()});",
  );
  const { result } =
    run(`import {test} from 'node:test';import {fork} from 'node:child_process';
import {once} from 'node:events';import assert from 'node:assert/strict';
test('descendant',async()=>{
  const child=fork('./consumer.mjs');
  const exited=once(child,'exit');
  try {
    const [message]=await Promise.race([once(child,'message'),exited]);
    assert.deepEqual(message,{value:1});
  } finally {
    child.kill();
    await exited;
  }
});`);
  assert.deepEqual([result.passed, result.failed, result.errors], [1, 0, 0]);
  assert.equal(result.testEvidence.fileCoverage.complete, false);
});

test("a fork and its worker can both invalidate attribution", () => {
  write(
    "threaded.mjs",
    `import './body.mjs';
import {Worker} from 'node:worker_threads';
new Worker(new URL('./body.mjs',import.meta.url));`,
  );
  const { child, result } =
    run(`import {test} from 'node:test';import {fork} from 'node:child_process';
import {once} from 'node:events';import assert from 'node:assert/strict';
test('threads',async()=>{
  const [code]=await once(fork('./threaded.mjs'),'exit');
  assert.equal(code,0);
});`);
  assert.equal(child.status, 0, child.stdout + child.stderr);
  assert.equal(result.testEvidence.fileCoverage.complete, false);
});

{
  const post =
    "import {parentPort} from 'node:worker_threads';parentPort.postMessage(1);";
  // Only the worker calls the assessed code.
  write("worker.mjs", "import {value} from './body.mjs';value();" + post);
  write("idle.mjs", "import './worker.mjs';setInterval(()=>{},1000);");
  write("quiet.mjs", post);
  // A limit row must show that its worker ran the assessed call in that run.
  const ran = join(work, "ran");
  write(
    "bare.mjs",
    "import {value} from './body.mjs';import {writeFileSync} from 'node:fs';value();writeFileSync(new URL('./ran',import.meta.url),'');",
  );
  // The same from a worker's own --require script, ending before its imports.
  write(
    "call.cjs",
    `if(!require('node:worker_threads').isMainThread){
  require('./body.mjs').value();
  require('node:fs').writeFileSync(require('node:path').join(__dirname,'ran'),'');
  process.exit(0);
}`,
  );
  const head = `import {test} from 'node:test';import assert from 'node:assert/strict';
import {fork} from 'node:child_process';import {once} from 'node:events';
import {register} from 'node:module';import {Worker} from 'node:worker_threads';
`;
  const code = (
    worker,
    options = "",
    end = "assert.deepEqual(await exited,[0]);",
    type = "Worker",
  ) =>
    head +
    `class InternalWorker extends Worker {}
test('worker',async()=>{
  const worker=new ${type}(new URL('./${worker}',import.meta.url)${options});
  const exited=once(worker,'exit');
  assert.deepEqual(await once(worker,'message'),[1]);
  ${end}
});`;
  // Node's loader thread starts a worker, with or without Seshat's environment.
  const stripped = ",{env:{},execArgv:[]}";
  // Node runs no --import preload in a classic eval worker.
  const evaluated = `"import('node:url').then(url=>import(url.pathToFileURL('bare.mjs')))",{eval:true}`;
  for (const [name, worker] of [
    ["hooks", "new URL('./bare.mjs',import.meta.url)"],
    ["bare-hooks", `new URL('./bare.mjs',import.meta.url)${stripped}`],
    ["eval-hooks", evaluated],
    [
      "quick-hooks",
      "new URL('./empty.cjs',import.meta.url),{execArgv:['--require','./call.cjs']}",
    ],
  ])
    write(
      `${name}.mjs`,
      `import {once} from 'node:events';import {Worker} from 'node:worker_threads';
export async function initialize(){
  const [code]=await once(new Worker(${worker}),'exit');
  if(code!==0)throw Error('worker failed');
}`,
    );
  // Held before its imports, so that it cannot reach the preload and report
  // itself however late the hook terminates it.
  write(
    "hold.cjs",
    "Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0);",
  );
  write(
    "stop-hooks.mjs",
    `import {writeFileSync} from 'node:fs';import {Worker} from 'node:worker_threads';
export async function initialize(){
  const worker=new Worker(new URL('./bare.mjs',import.meta.url),{execArgv:['--require','./hold.cjs']}),id=worker.threadId;
  await worker.terminate();
  if(id>0)writeFileSync(new URL('./ran',import.meta.url),'');
}`,
  );
  const hooked = (name) =>
    head + `test('loader',()=>{register('./${name}.mjs',import.meta.url);});`;
  // A fork's --require script starts a worker before Seshat's imports run.
  const bare = "require('node:path').join(__dirname,'bare.mjs')";
  for (const [name, worker, rest = ""] of [
    ["early", bare],
    ["bare-early", bare + stripped],
    ["eval-early", evaluated],
    // The worker inherits this script and ends in it.
    [
      "quick-early",
      bare.replace("bare.mjs", "empty.cjs"),
      "require('./call.cjs');",
    ],
  ])
    write(
      `${name}.cjs`,
      `const {Worker,isMainThread}=require('node:worker_threads');
if(isMainThread)new Worker(${worker}).on('exit',code=>{process.exitCode=code;});${rest}`,
    );
  write("empty.cjs", "");
  write(
    "starter.mjs",
    `import {Worker} from 'node:worker_threads';
new Worker(new URL('./bare.mjs',import.meta.url),{env:{}});`,
  );
  const forked = (script, options = "") =>
    head +
    `test('fork',async()=>{
  assert.deepEqual(await once(fork('./${script}',[]${options}),'exit'),[0,null]);
});`;
  const early = (name) =>
    forked("empty.cjs", `,{execArgv:['--require','./${name}.cjs']}`);

  for (const [name, body] of [
    ["exits", code("worker.mjs")],
    ["is terminated", code("idle.mjs", "", "await worker.terminate();")],
    ["outlives the tests", code("idle.mjs", "", "worker.unref();")],
    ["lacks the environment", code("worker.mjs", ",{env:{}}")],
    ["lacks the preloads", code("worker.mjs", ",{execArgv:[]}")],
    // From the main thread this looks like a worker without the environment.
    ["loads no assessed code", code("quiet.mjs")],
    [
      "is a subclass named InternalWorker",
      code("worker.mjs", ",{env:{}}", undefined, "InternalWorker"),
    ],
    [
      "starts in an exit listener",
      head +
        `test('worker',()=>{process.on('exit',()=>{
  new Worker(new URL('./worker.mjs',import.meta.url),{env:{}});
});});`,
    ],
    [
      "starts behind a read-only stack formatter",
      head +
        `test('worker',()=>{process.on('exit',()=>{
  Object.defineProperty(Error,'prepareStackTrace',{value:()=>'',writable:false});
  new Worker(new URL('./worker.mjs',import.meta.url),{env:{}});
});});`,
    ],
    // The main thread sees only Node's loader thread. The worker reports itself.
    ["starts in a loader hook", hooked("hooks")],
  ]) {
    test(`a worker thread that ${name} fails the coverage job by name`, () => {
      const { child, result } = run(body);
      assert.doesNotMatch(child.stdout + child.stderr, /EEXIST/);
      assert.match(
        result.adapterError,
        /^Seshat worker-coverage-unsupported: /,
      );
      assert.deepEqual(
        [result.passed, result.failed, result.errors],
        [1, 0, 1],
      );
      assert.notEqual(result.testEvidence?.fileCoverage?.complete, true);
    });
  }
  test("a worker thread is left alone without test selection", () => {
    const { child, result } = run(code("worker.mjs"), { selection: "0" });
    assert.equal(child.status, 0, child.stdout + child.stderr);
    assert.deepEqual([result.passed, result.failed, result.errors], [1, 0, 0]);
    assert.equal(result.adapterError, undefined);
  });

  for (const [name, body] of [
    ["lacks the environment", forked("starter.mjs")],
    ["starts in a --require script", early("early")],
  ]) {
    test(`a fork's worker thread that ${name} invalidates attribution`, () => {
      const { child, result } = run(body);
      assert.equal(child.status, 0, child.stdout + child.stderr);
      assert.deepEqual(
        [result.passed, result.failed, result.errors],
        [1, 0, 0],
      );
      assert.equal(result.testEvidence.fileCoverage.complete, false);
    });
  }

  // Known limits, pinned so that a change shows. Seshat watches worker starts
  // from the test's main thread, and from a fork once its preload has loaded
  // there. These start elsewhere and never run the preload themselves.
  for (const [name, body] of [
    ["without the environment in a loader hook", hooked("bare-hooks")],
    ["evaluated in a loader hook", hooked("eval-hooks")],
    [
      "that ends in its own --require script in a loader hook",
      hooked("quick-hooks"),
    ],
    ["terminated before its imports in a loader hook", hooked("stop-hooks")],
    [
      "without the environment in a fork's --require script",
      early("bare-early"),
    ],
    ["evaluated in a fork's --require script", early("eval-early")],
    ["that ends in a fork's --require script", early("quick-early")],
  ]) {
    test(`a worker thread ${name} goes unseen`, () => {
      rmSync(ran, { force: true });
      const { child, result } = run(body);
      assert.equal(child.status, 0, child.stdout + child.stderr);
      assert.equal(existsSync(ran), true, "the worker must have run");
      assert.equal(result.adapterError, undefined);
      assert.equal(result.testEvidence.fileCoverage.complete, true);
    });
  }

  // Ordinary setups keep selection: Node's own loader thread is no worker.
  write(
    "register.mjs",
    "import {register} from 'node:module';register('data:text/javascript,');globalThis.registered=true;",
  );
  write(
    "register.cjs",
    "require('node:module').register('data:text/javascript,');globalThis.registered=true;",
  );
  const loads =
    prelude +
    "import assert from 'node:assert/strict';import {fork} from 'node:child_process';import {once} from 'node:events';";
  for (const [name, body, options] of [
    [
      "registered in a test",
      prelude +
        "import {register} from 'node:module';test('loader',()=>{register('data:text/javascript,');value();});",
    ],
    [
      "registered behind a read-only stack formatter and no stack limit",
      prelude +
        `import {register} from 'node:module';test('loader',()=>{
  Object.defineProperty(Error,'prepareStackTrace',{value:()=>'',writable:false});
  Error.stackTraceLimit=0;register('data:text/javascript,');value();
});`,
    ],
    ...[
      ["--import", "register.mjs"],
      ["--require", "register.cjs"],
    ].map(([flag, script]) => [
      `registered by a ${flag} script that a fork inherits`,
      loads +
        `test('loader',async()=>{
  assert.equal(globalThis.registered,true);value();
  assert.deepEqual(await once(fork('./plain.mjs',[],{stdio:'ignore'}),'exit'),[0,null]);
});`,
      [flag, `./${script}`],
    ]),
  ]) {
    test(`Node's loader thread, ${name}, keeps attribution`, () => {
      const { child, result } = run(body, { options });
      assert.equal(child.status, 0, child.stdout + child.stderr);
      assert.deepEqual(
        [result.passed, result.failed, result.errors],
        [1, 0, 0],
      );
      assert.equal(result.adapterError, undefined);
      assert.deepEqual(result.testEvidence.fileCoverage.files[0].sources, [
        { path: sources[0], hit: true, static: false },
      ]);
    });
  }
}

test("baseline jobs record identities without coverage data, disabled jobs nothing", () => {
  const code = prelude + "test('baseline',()=>value());";
  assert.deepEqual(run(code, { coverage: false }).result.testEvidence, {
    version: 1,
    executionId: `node-${runNumber}`,
    files: [{ file: join(work, "a.test.mjs"), tests: ['["baseline"]'] }],
  });
  assert.equal(run(code, { selection: "0" }).result.testEvidence, undefined);
});

test("required child evidence write failures remain infrastructure errors", () => {
  const { result, child } =
    run(`import {test} from 'node:test';import {mkdirSync} from 'node:fs';
test('blocked evidence',()=>mkdirSync(process.env.SESHAT_RECEIPT+'.events-node-'+process.pid+'.json'));`);
  assert.equal(child.status, 1);
  assert.equal(result.failed, 0);
  assert.ok(result.errors > 0);
  assert.equal(result.testEvidence, undefined);
});

test("identities of any size stay out of the receipt", () => {
  // Over 16 KiB of names, which the receipt used to drop (#388).
  const code = `import {test} from 'node:test';for(let i=0;i<100;i++)test('long '+i+'x'.repeat(200),()=>{});`;
  const { result, receipt } = run(code);
  assert.equal(result.passed, 100);
  assert.equal(result.errors, 0);
  assert.equal(result.testEvidence.files[0].tests.length, 100);
  assert.equal(result.testEvidence.fileCoverage.complete, true);
  assert.ok(Buffer.byteLength(readFileSync(receipt)) < 1024);
  // A child's coverage record over the limit turns selection off, and says why.
  const limited = run(code, { limit: 100 }).result;
  assert.deepEqual([limited.passed, limited.errors], [100, 0]);
  assert.equal(limited.testEvidence, undefined);
  assert.equal(limited.testEvidenceError, "too-large");
});

test("unsafe, stale, duplicate, malformed and late-invalid child records cause fallback", async () => {
  const file = join(work, "unit.test.mjs");
  const oldEnv = { ...process.env };
  try {
    for (const kind of [
      "valid",
      "stale",
      "duplicate",
      "symlink",
      "hardlink",
      "oversized",
      "malformed",
      "late-invalid",
    ]) {
      const receipt = join(work, `unit-${kind}.json`),
        proof = `${receipt}.events-node-111.json`;
      Object.assign(process.env, {
        SESHAT_RECEIPT: receipt,
        SESHAT_EXECUTION_ID: "unit",
        SESHAT_SOURCES: join(work, "sources.json"),
        SESHAT_TEST_SELECTION: "1",
        SESHAT_TEST_EVIDENCE_LIMIT: "16384",
        SESHAT_COVERAGE_REPORT: join(work, "coverage.json"),
      });
      const value = {
        version: 1,
        executionId: kind === "stale" ? "old" : "unit",
        file,
        pid: 111,
        parentPid: process.pid,
        coverage: { complete: true, sources: [] },
      };
      const contents =
        kind === "malformed"
          ? "{"
          : kind === "oversized"
            ? "x".repeat(16385)
            : JSON.stringify(value);
      const target = join(work, `target-${kind}.json`);
      if (kind === "symlink" || kind === "hardlink") {
        writeFileSync(target, contents);
        if (kind === "symlink") symlinkSync(target, proof);
        else linkSync(target, proof);
      } else writeFileSync(proof, contents);
      if (kind === "duplicate")
        writeFileSync(
          `${receipt}.events-node-112.json`,
          JSON.stringify({ ...value, pid: 112 }),
        );
      if (kind === "late-invalid")
        writeFileSync(`${receipt}.events-node-111.invalid`, "unit");
      const events = [
        {
          type: "test:pass",
          data: {
            entryFile: file,
            file,
            name: "ok",
            testId: 1,
            parentId: 0,
            nesting: 0,
            details: { type: "test" },
          },
        },
        {
          type: "test:summary",
          data: {
            entryFile: file,
            file,
            success: true,
            counts: {
              tests: 1,
              passed: 1,
              failed: 0,
              cancelled: 0,
              skipped: 0,
              todo: 0,
              suites: 0,
            },
          },
        },
        { type: "test:summary", data: { success: true } },
      ];
      await Array.fromAsync(reporter(events));
      const result = JSON.parse(readFileSync(receipt, "utf8"));
      assert.deepEqual(
        [result.passed, result.failed, result.errors],
        [1, 0, 0],
        kind,
      );
      assert.equal(
        result.testEvidenceError,
        kind === "oversized" ? "too-large" : undefined,
        kind,
      );
      if (kind !== "oversized") {
        const selection = JSON.parse(
          readFileSync(`${receipt}.test-evidence`, "utf8"),
        );
        assert.equal(selection.fileCoverage.complete, kind === "valid", kind);
      }
      assert.equal(
        existsSync(`${receipt}.test-evidence`),
        kind !== "oversized",
      );
    }
  } finally {
    for (const key of Object.keys(process.env))
      if (!(key in oldEnv)) delete process.env[key];
    Object.assign(process.env, oldEnv);
  }
});
