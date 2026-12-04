// Maintainer-only repeat pack proof. Successful proof evidence requires every comparison to pass.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  closeSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { arch, release, version as osVersion } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runNpm } from "./npm.mjs";
import { windowsSdkInfo } from "./metadata.mjs";
import {
  createPackWork,
  retainRepeatFailure,
} from "./repeat-pack-evidence.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "..");
assert.equal(
  process.argv.length,
  3,
  "usage: SESHAT_REPEAT_OUTPUT=path node packaging/repeat-pack.mjs <Debian archive directory> | --native-musl | --native-arm64 | --native-macos | --native-windows",
);
assert.ok(
  !process.argv[2].startsWith("-") ||
    [
      "--native-musl",
      "--native-arm64",
      "--native-macos",
      "--native-windows",
    ].includes(process.argv[2]),
  `unknown pack mode: ${process.argv[2]}`,
);
const output = process.env.SESHAT_REPEAT_OUTPUT;
assert.ok(output, "SESHAT_REPEAT_OUTPUT is required");
const outputPath = resolve(output);
const packArgs = [process.argv[2]];
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const tarCommand = process.platform === "win32" ? "tar.exe" : "tar";
const run = (command, args) =>
  execFileSync(command, args, { cwd: repo, encoding: "utf8" }).trim();
const probe = (command, args = [], identity = null) => {
  const result = spawnSync(command, args, {
    cwd: repo,
    encoding: "utf8",
    maxBuffer: 128 * 1024,
  });
  const text = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim();
  const version = identity
    ? (text.match(identity)?.[0] ?? null)
    : text.split(/\r?\n/, 1)[0];
  assert.ok(
    !result.error && text && version,
    `${command} is unavailable or is not the expected MSVC tool: ${result.error?.message ?? text}`,
  );
  return { command, version, status: result.status };
};
const msvcIdentity =
  /^Microsoft \(R\) C\/C\+\+ Optimizing Compiler Version .+ for x64\b/m;
const linkerIdentity = /^Microsoft \(R\) Incremental Linker Version \S+/m;
const sourceCommit = run("git", ["rev-parse", "HEAD"]);
assert.equal(
  run("git", ["status", "--porcelain"]),
  "",
  "repeat proof requires a clean source tree",
);
const attempts = join(dirname(outputPath), "repeat-pack-attempts");
mkdirSync(attempts, { recursive: true });
const failureDirectory = mkdtempSync(join(attempts, "attempt-"));
const ownedWork = [];
const recordOwnership = () =>
  writeFileSync(
    join(failureDirectory, "owned-work.json"),
    JSON.stringify(
      { pid: process.pid, attempt: failureDirectory, ownedWork },
      null,
      2,
    ) + "\n",
  );
recordOwnership();
const nativeWindows = packArgs[0] === "--native-windows";

const inputHashes = !packArgs[0].startsWith("--")
  ? ["libc6.deb", "libc6-dev.deb", "libgcc-s1.deb"].map((file) => ({
      file,
      sha256: sha256(readFileSync(join(resolve(packArgs[0]), file))),
    }))
  : [];
mkdirSync(join(repo, "work"), { recursive: true });
const work = failureDirectory;
const toolchain = {
  node: process.version,
  npm: runNpm(["--version"], work).trim(),
  rustc: run("rustc", ["--version"]),
  cargo: run("cargo", ["--version"]),
};
if (nativeWindows) {
  toolchain.msvc = probe("cl.exe", [], msvcIdentity);
  toolchain.linker = probe("link.exe", [], linkerIdentity);
  toolchain.sdk = windowsSdkInfo();
}
const host =
  process.platform === "win32"
    ? {
        platform: process.platform,
        architecture: arch(),
        release: release(),
        version: osVersion(),
        runner: process.env.RUNNER_OS ?? null,
        image: process.env.ImageOS ?? null,
        imageVersion: process.env.ImageVersion ?? null,
      }
    : {
        system: run("uname", ["-s"]),
        release: run("uname", ["-r"]),
        machine: run("uname", ["-m"]),
      };
const uname = process.platform === "win32" ? null : host;
const glibc =
  process.platform === "linux"
    ? process.report.getReport().header.glibcVersionRuntime
    : null;

const results = [];
let inspected = [];
let comparisons = null;

function inspect(result) {
  const npmBytes = readFileSync(result.tarball);
  const standaloneBytes = readFileSync(result.standalone.path);
  const buildBytes = execFileSync(
    tarCommand,
    ["-xOf", result.tarball, "package/BUILD.json"],
    { maxBuffer: 2 * 1024 * 1024 },
  );
  const packageBytes = execFileSync(
    tarCommand,
    ["-xOf", result.tarball, "package/package.json"],
    { maxBuffer: 128 * 1024 },
  );
  const packageReadme = execFileSync(
    tarCommand,
    ["-xOf", result.tarball, "package/README.md"],
    { encoding: "utf8" },
  );
  const binaryBytes = execFileSync(
    tarCommand,
    ["-xOf", result.tarball, `package/bin/${result.binaryName ?? "seshat"}`],
    { maxBuffer: 32 * 1024 * 1024 },
  );
  const npm = { sha256: sha256(npmBytes), bytes: npmBytes.length };
  const standalone = {
    sha256: sha256(standaloneBytes),
    bytes: standaloneBytes.length,
  };
  const build = { sha256: sha256(buildBytes), bytes: buildBytes.length };
  const packageManifest = JSON.parse(packageBytes);
  const buildManifest = JSON.parse(buildBytes);
  const binary = { sha256: sha256(binaryBytes), bytes: binaryBytes.length };
  const targetKey = result.packageName.replace("@binary-balance/seshat-", "");
  assert.equal(
    result.tarballSha256,
    npm.sha256,
    "npm archive hash differs from pack metadata",
  );
  assert.deepEqual(result.standalone, {
    path: result.tarball,
    sha256: npm.sha256,
    bytes: npm.bytes,
  });
  assert.equal(
    buildManifest.binarySha256,
    result.binary,
    "BUILD.json binary hash differs from pack metadata",
  );
  assert.equal(
    buildManifest.sourceCommit,
    sourceCommit,
    "BUILD.json source commit differs from repeat proof",
  );
  assert.equal(
    buildManifest.package,
    result.packageName,
    "BUILD.json package differs from pack metadata",
  );
  assert.equal(
    buildManifest.packageVersion,
    result.version,
    "BUILD.json version differs from pack metadata",
  );
  assert.equal(
    packageManifest.name,
    result.packageName,
    "native package name differs from pack metadata",
  );
  assert.equal(
    packageManifest.version,
    result.version,
    "native package version differs from pack metadata",
  );
  assert.equal(
    packageManifest.description,
    `Native Seshat payload for ${targetKey}`,
    "native package description does not identify its target",
  );
  assert.equal(
    packageReadme,
    `# Seshat native payload\n\nTarget: ${targetKey}.\nConsumers normally install \`@binary-balance/seshat\`, which selects this payload for matching hosts.\n`,
    "native package README does not describe the consumer installation path",
  );
  assert.deepEqual(
    packageManifest.repository,
    { type: "git", url: "git+https://github.com/Binary-Balance/seshat.git" },
    "native package repository metadata differs from pack metadata",
  );
  assert.equal(
    packageManifest.bin,
    undefined,
    "native payload must not own the seshat npm bin",
  );
  assert.equal(
    packageManifest.dependencies,
    undefined,
    "native payload must not add runtime dependencies",
  );
  assert.equal(
    packageManifest.optionalDependencies,
    undefined,
    "native payload must not add optional dependencies",
  );
  assert.equal(
    packageManifest.scripts,
    undefined,
    "native payload must not run install scripts",
  );
  assert.deepEqual(binary, {
    sha256: result.binary,
    bytes: result.binaryBytes,
  });
  assert.equal(
    npm.sha256,
    standalone.sha256,
    "npm and standalone hashes differ within one pack",
  );
  assert.equal(
    npm.bytes,
    standalone.bytes,
    "npm and standalone sizes differ within one pack",
  );
  assert.ok(
    npmBytes.equals(standaloneBytes),
    "npm and standalone bytes differ within one pack",
  );
  return {
    binary,
    build,
    packageManifest,
    npmArchive: npm,
    standaloneArchive: standalone,
    files: result.files.map((file) => file.path).sort(),
  };
}

try {
  for (const index of [0, 1]) {
    const resultPath = join(work, `result-${index}.json`);
    const ownership = createPackWork(join(repo, "work"));
    ownedWork.push(ownership);
    recordOwnership();
    const logPath = join(work, `pack-${index}.log`);
    const log = openSync(logPath, "w");
    try {
      execFileSync(process.execPath, [join(here, "pack.mjs"), ...packArgs], {
        cwd: repo,
        env: {
          ...process.env,
          SESHAT_PACK_RESULT: resultPath,
          SESHAT_PACK_OWNERSHIP: JSON.stringify(ownership),
        },
        stdio: ["ignore", log, log],
      });
    } catch (error) {
      console.error(readFileSync(logPath, "utf8").slice(-8192));
      throw error;
    } finally {
      closeSync(log);
    }
    results.push(JSON.parse(readFileSync(resultPath, "utf8")));
  }

  inspected = results.map(inspect);
  const compare = (left, right) => ({
    hash: left.sha256 === right.sha256,
    bytes: left.bytes === right.bytes,
    passed: left.sha256 === right.sha256 && left.bytes === right.bytes,
  });
  comparisons = {
    binary: compare(inspected[0].binary, inspected[1].binary),
    build: compare(inspected[0].build, inspected[1].build),
    npmArchive: compare(inspected[0].npmArchive, inspected[1].npmArchive),
    standaloneArchive: compare(
      inspected[0].standaloneArchive,
      inspected[1].standaloneArchive,
    ),
  };
  assert.ok(
    Object.values(comparisons).every((value) => value.passed),
    "repeat pack outputs differ",
  );

  const proof = {
    schemaVersion: 1,
    sourceCommit,
    host:
      process.platform === "win32"
        ? {
            platform: process.platform,
            arch: process.arch,
            windows: host,
            glibc,
          }
        : { platform: process.platform, arch: process.arch, uname, glibc },
    toolchain,
    input: {
      mode: packArgs[0].startsWith("--") ? packArgs[0] : "debian-x64",
      archives: inputHashes,
    },
    runs: inspected,
    comparisons,
    validation: {
      passed: true,
      reason:
        "two clean packer invocations produced identical native binary and archive bytes",
    },
  };
  mkdirSync(dirname(outputPath), { recursive: true });
  writeFileSync(
    join(work, "repeat-pack.json"),
    JSON.stringify(proof, null, 2) + "\n",
  );
  writeFileSync(outputPath, JSON.stringify(proof, null, 2) + "\n");
  console.log(`Repeat pack proof passed: ${outputPath}`);
} catch (error) {
  retainRepeatFailure({
    failureDirectory,
    ownedWork,
    sourceCommit,
    host:
      process.platform === "win32"
        ? {
            platform: process.platform,
            arch: process.arch,
            windows: host,
            glibc,
          }
        : { platform: process.platform, arch: process.arch, uname, glibc },
    toolchain,
    input: {
      mode: packArgs[0].startsWith("--") ? packArgs[0] : "debian-x64",
      archives: inputHashes,
    },
    results,
    inspected,
    comparisons,
    error,
  });
  throw error;
}
