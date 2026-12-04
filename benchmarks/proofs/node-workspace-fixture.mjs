import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  realpathSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";

export const NODE_COMPARE_SOURCE =
  "export const adult = (age: number) => age >= 18;\n";
export const NODE_COMPARE_OFFSET = Buffer.byteLength(
  NODE_COMPARE_SOURCE.slice(0, NODE_COMPARE_SOURCE.indexOf(">=")),
);
export const NODE_RULES_SOURCE = "export const answer = () => 42;\n";

export const NODE_WORKSPACE_INPUT_PATHS = [
  "package.json",
  "tsconfig.json",
  "src",
  "packages",
  "node_modules/@seshat/rules",
  "tests",
];
export const NODE_WORKSPACE_INPUT_SHA256 =
  "653ef36d6390f8fdee150758411ad04f74aa4d68579ac369467ea5d6a66a8110";

export const NODE_WORKSPACE_EXPECTED = {
  name: "node-workspace",
  sourceMetrics: {
    "packages/rules/index.ts": [[1, 1, 1, 1]],
    "src/compare.ts": [[1, 1, 1, 1]],
  },
  mutants: [
    {
      id: 0,
      localId: 0,
      offset: NODE_COMPARE_OFFSET,
      path: "src/compare.ts",
      original: ">=",
      replacement: ">",
      verdict: "killed",
    },
    {
      id: 1,
      localId: 1,
      offset: NODE_COMPARE_OFFSET,
      path: "src/compare.ts",
      original: ">=",
      replacement: "<",
      verdict: "killed",
    },
  ],
  score: 100,
  tests: 1,
};

function writeJson(path, value) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

export function writeNodeWorkspace(project) {
  mkdirSync(join(project, "src"), { recursive: true });
  mkdirSync(join(project, "packages/rules"), { recursive: true });
  mkdirSync(join(project, "tests"), { recursive: true });
  mkdirSync(join(project, "node_modules/@seshat"), { recursive: true });
  writeJson(join(project, "package.json"), {
    name: "seshat-diagnostics-workspace",
    private: true,
    type: "module",
    workspaces: ["packages/*"],
  });
  writeJson(join(project, "packages/rules/package.json"), {
    name: "@seshat/rules",
    version: "0.0.0",
    private: true,
    type: "module",
    exports: "./index.ts",
  });
  writeJson(join(project, "tsconfig.json"), {
    compilerOptions: {
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      target: "ES2022",
      module: "NodeNext",
      moduleResolution: "NodeNext",
      allowImportingTsExtensions: true,
    },
    include: ["src/**/*.ts", "packages/**/*.ts"],
  });
  writeFileSync(join(project, "packages/rules/index.ts"), NODE_RULES_SOURCE);
  writeFileSync(join(project, "src/compare.ts"), NODE_COMPARE_SOURCE);
  assert.equal(
    readFileSync(join(project, "src/compare.ts"), "utf8"),
    NODE_COMPARE_SOURCE,
  );
  writeFileSync(
    join(project, "tests/check.mjs"),
    [
      "import {test} from 'node:test';",
      "import assert from 'node:assert/strict';",
      "import {adult} from '../src/compare.ts';",
      "import {answer} from '@seshat/rules';",
      "test('workspace rules', () => {",
      "  assert.deepEqual([adult(17), adult(18), adult(19)], [false, true, true]);",
      "  assert.equal(answer(), 42);",
      "});",
    ].join("\n") + "\n",
  );
  symlinkSync(
    "../../packages/rules",
    join(project, "node_modules/@seshat/rules"),
  );
  assert.equal(
    readlinkSync(join(project, "node_modules/@seshat/rules")),
    "../../packages/rules",
  );
}

export function nodeWorkspaceSeshatConfig({
  collector,
  compiler,
  nodeCommand,
  workers,
}) {
  const test = [
    nodeCommand,
    "--test",
    "--test-concurrency=1",
    "--test-reporter={seshatReporter}",
    "tests/check.mjs",
  ];
  return {
    workers,
    source: { include: ["src/**/*.ts", "packages/**/*.ts"] },
    capture: [
      "package.json",
      "tsconfig.json",
      "src",
      "packages",
      "node_modules",
      "tests",
    ],
    setups: [
      {
        name: "node-workspace",
        runner: "node",
        cwd: ".",
        timeoutMs: 60000,
        typecheck: [nodeCommand, compiler, "--project", "tsconfig.json"],
        test,
        coverage: {
          command: [nodeCommand, collector, "tests/check.mjs"],
          report: "coverage/coverage-final.json",
        },
      },
    ],
  };
}

export function hashBytes(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

export function hashFile(path) {
  return hashBytes(readFileSync(path));
}

export function canonical(value) {
  return JSON.stringify(value, (_, item) => {
    if (!item || typeof item !== "object" || Array.isArray(item)) return item;
    return Object.fromEntries(
      Object.entries(item).sort(([left], [right]) => left.localeCompare(right)),
    );
  });
}

export function hashJson(value) {
  return hashBytes(Buffer.from(canonical(value)));
}

export function walkInputs(root, paths) {
  const rows = [];
  const visit = (relativePath) => {
    const path = join(root, relativePath);
    const info = lstatSync(path);
    if (info.isSymbolicLink()) {
      rows.push({
        path: relativePath,
        kind: "symlink",
        target: readlinkSync(path),
      });
      return;
    }
    if (info.isDirectory()) {
      for (const entry of readdirSync(path).sort())
        visit(join(relativePath, entry));
      return;
    }
    rows.push({
      path: relativePath,
      kind: "file",
      bytes: info.size,
      sha256: hashFile(path),
    });
  };
  for (const path of paths) visit(path);
  return rows.sort((left, right) => left.path.localeCompare(right.path));
}

export function snapshotInputs(project, paths = NODE_WORKSPACE_INPUT_PATHS) {
  const files = walkInputs(project, paths);
  return { files, sha256: hashJson(files) };
}

// Find what an offline npm install of a Seshat tarball put in the consumer.
// A native-only archive installs its platform package without a .bin link.
export function installedSeshat(consumer) {
  const scope = join(consumer, "node_modules/@binary-balance");
  const nativeName = existsSync(scope)
    ? readdirSync(scope).find((name) =>
        /^seshat-(linux|darwin|win32)-/.test(name),
      )
    : null;
  const packageName = nativeName
    ? `@binary-balance/${nativeName}`
    : "@binary-balance/seshat";
  const packageRoot = join(consumer, "node_modules", packageName);
  const linkedExecutable = join(consumer, "node_modules/.bin/seshat");
  const executable = realpathSync(
    existsSync(linkedExecutable)
      ? linkedExecutable
      : join(
          packageRoot,
          "bin",
          process.platform === "win32" ? "seshat.exe" : "seshat",
        ),
  );
  assert.ok(
    statSync(executable).isFile(),
    `Seshat executable missing: ${executable}`,
  );
  const packageFiles = walkInputs(consumer, [`node_modules/${packageName}`]);
  return {
    packageRoot,
    executable,
    installedPackage: {
      bytes: packageFiles.reduce((total, file) => total + (file.bytes ?? 0), 0),
      files: packageFiles.length,
      sha256: hashJson(packageFiles),
    },
  };
}
