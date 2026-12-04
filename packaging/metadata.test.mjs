import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { runInNewContext } from "node:vm";
import { createHash } from "node:crypto";
import {
  loadRuntimeNoticeAssets,
  renderRuntimeNotice,
} from "./runtime-notice-check.mjs";
import { muslNotices, staticMuslElf } from "./musl.mjs";
import { packageVersion, windowsSdkInfo } from "./metadata.mjs";
import { assertArchiveExecutable } from "./npm.mjs";
import { nativeTargets } from "./targets.mjs";
import { nodeVersion, rustVersion } from "./toolchain.mjs";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repository = {
  type: "git",
  url: "git+https://github.com/Binary-Balance/seshat.git",
};
const entryDescription =
  "A native CLI for TypeScript and TSX complexity analysis and mutation testing.";
const packageDirectories = [
  "seshat",
  "linux-x64",
  "linux-arm64",
  "darwin-x64",
  "darwin-arm64",
  "win32-x64",
  "linux-x64-musl",
  "linux-arm64-musl",
];
const tarCommand = process.platform === "win32" ? "tar.exe" : "tar";

test("package version belongs to [package], regardless of dependency ordering", () => {
  const dependency = '[dependencies.fixture]\nversion = "9.9.9"\n';
  const own = `[package] # release crate\nname = "seshat"\n  version = '0.1.0' # own version\n`;
  for (const manifest of [dependency + own, own + dependency]) {
    assert.equal(packageVersion(manifest), "0.1.0");
    assert.equal(packageVersion(manifest.replaceAll("\n", "\r\n")), "0.1.0");
  }
  for (const manifest of [
    dependency,
    '[package]\nname = "seshat"\n' + dependency,
    "[package]\nversion.workspace = true\n" + dependency,
  ]) {
    assert.throws(
      () => packageVersion(manifest),
      /missing \[package\]|declare a literal version/,
    );
  }
});

test("the toolchain files pin exact Node and Rust versions", () => {
  assert.match(nodeVersion, /^\d+\.\d+\.\d+$/);
  assert.match(rustVersion, /^\d+\.\d+\.\d+$/);
});

test("the standalone launcher selects the same native packages as packaging", () => {
  const launcher = readFileSync(
    join(repo, "packages/seshat/bin/seshat.mjs"),
    "utf8",
  );
  // Evaluate the targets literal rather than match its layout, which Prettier owns.
  const literal = launcher.match(/^const targets = (\{.*?^\});$/ms)[1];
  const rows = Object.entries(runInNewContext(`(${literal})`)).map(
    ([key, { name: packageName, executable }]) => ({
      key,
      packageName,
      executable,
    }),
  );
  assert.deepEqual(
    rows,
    nativeTargets.map(({ key, packageName, executable }) => ({
      key,
      packageName,
      executable,
    })),
  );
});

test("both Windows SDK probes use numeric directory ordering and preserve the selected SDK", () => {
  const root = mkdtempSync(join(tmpdir(), "seshat-sdk-"));
  try {
    const library = join(root, "Lib");
    mkdirSync(library);
    for (const name of [
      "10.0.9",
      "10.0.19041",
      "10.0.19041.10",
      "10.0.19041.9",
      "10.0.junk",
      "10.0.99999-preview",
    ]) {
      mkdirSync(join(library, name));
    }
    writeFileSync(join(library, "99.0.0"), "not a directory");
    assert.deepEqual(windowsSdkInfo({ WindowsSdkDir: root + "/" }), {
      directory: root,
      version: "10.0.19041.10",
      ucrtVersion: null,
    });
    assert.deepEqual(
      windowsSdkInfo({
        WindowsSdkDir: root,
        WindowsSDKVersion: "10.0.9\\",
        UCRTVersion: "10.0.9",
      }),
      { directory: root, version: "10.0.9", ucrtVersion: "10.0.9" },
    );
    assert.equal(
      windowsSdkInfo({ WindowsSdkDir: join(root, "missing") }).version,
      null,
    );
    const empty = join(root, "empty");
    mkdirSync(join(empty, "Lib"), { recursive: true });
    mkdirSync(join(empty, "Lib/10.bad"));
    assert.equal(windowsSdkInfo({ WindowsSdkDir: empty }).version, null);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("layout-only inspection describes metadata without creating archives", () => {
  const output = mkdtempSync(
    join(tmpdir(), "seshat metadata & %SESHAT_NPM_PATH%=test-"),
  );
  try {
    execFileSync(
      process.execPath,
      [
        join(repo, "packaging/release.mjs"),
        "--output",
        output,
        "--layout-only",
      ],
      { cwd: repo, stdio: "ignore" },
    );
    const report = JSON.parse(
      readFileSync(join(output, "release.json"), "utf8"),
    );
    assert.equal(report.mode, "layout-only");
    assert.equal(report.entry.archive, null);
    assert.ok(report.native.every((target) => target.archive === null));
    assert.ok(!readdirSync(output).some((name) => name.endsWith(".tgz")));
    for (const directory of packageDirectories) {
      const stage = join(output, directory);
      const manifest = JSON.parse(
        readFileSync(join(stage, "package.json"), "utf8"),
      );
      assert.equal(manifest.engines.node, ">=24.20.0 <25");
      assert.deepEqual(
        manifest.repository,
        repository,
        `${directory}: staged metadata`,
      );
      const expectedDescription =
        directory === "seshat"
          ? entryDescription
          : `Native Seshat payload for ${directory}`;
      assert.equal(
        manifest.description,
        expectedDescription,
        `${directory}: staged description`,
      );
      const stagedReadme = readFileSync(join(stage, "README.md"), "utf8");
      if (directory === "seshat") {
        const normalizedReadme = stagedReadme.replace(/\s+/g, " ");
        for (const fragment of [
          "A native code-assurance tool for TypeScript and TSX, written in Rust.",
          "Seshat needs Node `>=24.20.0 <25`",
          "npm install --save-dev @binary-balance/seshat",
          "npx @binary-balance/seshat mutate",
          "Linux x64/ARM64 with glibc or musl, macOS x64/ARM64 and Windows x64",
          "configuration guide",
          "report format",
          "platform support matrix",
          "CRAP uses complexity and branch coverage",
        ])
          assert.ok(
            normalizedReadme.includes(fragment),
            `${directory}: README is missing ${fragment}`,
          );
      } else {
        assert.equal(
          stagedReadme,
          `# Seshat native payload\n\nTarget: ${directory}.\nConsumers normally install \`@binary-balance/seshat\`, which selects this payload for matching hosts.\n`,
          `${directory}: README content`,
        );
      }
    }
  } finally {
    rmSync(output, { recursive: true, force: true });
  }
});

const version = packageVersion(
  readFileSync(join(repo, "crates/seshat/Cargo.toml"), "utf8"),
);
const sourceCommit = execFileSync("git", ["rev-parse", "HEAD"], {
  cwd: repo,
  encoding: "utf8",
}).trim();
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const triples = {
  "linux-x64": "x86_64-unknown-linux-gnu",
  "linux-arm64": "aarch64-unknown-linux-gnu",
  "darwin-x64": "x86_64-apple-darwin",
  "darwin-arm64": "aarch64-apple-darwin",
  "win32-x64": "x86_64-pc-windows-msvc",
  "linux-x64-musl": "x86_64-unknown-linux-musl",
  "linux-arm64-musl": "aarch64-unknown-linux-musl",
};
const runtime = loadRuntimeNoticeAssets(
  join(repo, "packaging/runtime-notices/rust-1.98.1"),
);
const noticeBytes = Buffer.concat([
  Buffer.from("Synthetic dependency notice fixture\n\n"),
  renderRuntimeNotice(runtime),
]);
const archiveFile = (archive, path) =>
  execFileSync(tarCommand, ["-xOf", archive, `package/${path}`], {
    maxBuffer: 16 * 1024 * 1024,
  });
const archiveFiles = (archive) =>
  execFileSync(tarCommand, ["-tf", archive], { encoding: "utf8" })
    .trim()
    .split(/\r?\n/)
    .filter((path) => !path.endsWith("/"))
    .map((path) => path.replace(/^package\//, ""))
    .sort();

// A minimal ELF64 static PIE fixture exercises staging without pretending it is native build evidence.
function staticElf(machine) {
  const bytes = Buffer.alloc(64 + 56 + 16);
  bytes.write("7f454c460201", 0, "hex");
  bytes.writeUInt16LE(3, 16);
  bytes.writeUInt16LE(machine, 18);
  bytes.writeBigUInt64LE(64n, 32);
  bytes.writeUInt16LE(56, 54);
  bytes.writeUInt16LE(1, 56);
  bytes.writeUInt32LE(2, 64);
  bytes.writeBigUInt64LE(120n, 72);
  bytes.writeBigUInt64LE(16n, 96);
  return bytes;
}

test("static musl ELF validation permits static PIE and rejects runtime dependencies", () => {
  const bytes = staticElf(62);
  assert.deepEqual(staticMuslElf(bytes, 62), { interpreter: null, needed: [] });
  assert.throws(() => staticMuslElf(bytes, 183), /machine/);
  bytes.writeBigInt64LE(1n, 120);
  assert.throws(() => staticMuslElf(bytes, 62), /DT_NEEDED/);
  bytes.writeUInt32LE(3, 64);
  assert.throws(() => staticMuslElf(bytes, 62), /PT_INTERP/);
});

const supportedKeys = Object.keys(triples).filter(
  (key) => process.platform !== "win32" || key === "win32-x64",
);

function nativeFixture(root, key = supportedKeys[0]) {
  const binary = join(root, `${key} binary &= %SESHAT_RELEASE_PATH%`);
  const notices = join(root, `${key} notices &= %SESHAT_RELEASE_PATH%.txt`);
  const info = join(root, `${key} BUILD &= %SESHAT_RELEASE_PATH%.json`);
  const musl = key.endsWith("-musl");
  const additional = musl
    ? muslNotices(join(repo, "packaging/runtime-notices"))
    : null;
  const noticesBytes = Buffer.concat([
    noticeBytes,
    ...(additional ? [additional.text] : []),
  ]);
  const bytes = musl
    ? staticElf(key.includes("arm64") ? 183 : 62)
    : Buffer.from(`synthetic ${key} binary`);
  const build = {
    schemaVersion: 1,
    package: `@binary-balance/seshat-${key}`,
    packageVersion: version,
    target: triples[key],
    sourceCommit,
    cargoLockSha256: sha256(
      readFileSync(join(repo, "crates/seshat/Cargo.lock")),
    ),
    rust: runtime.provenance.toolchain.rustcBuild,
    binarySha256: sha256(bytes),
    binaryBytes: bytes.length,
    dependencyInventoryScope: "synthetic fixture inventory",
    dependencies: [{ name: "fixture", version: "1.0.0", license: "MIT" }],
    nativeLibraries: musl ? [] : ["synthetic library"],
    ...(musl
      ? {
          glibcSymbols: [],
          linkage: {
            kind: "static-musl",
            elf: staticMuslElf(bytes, key.includes("arm64") ? 183 : 62),
            muslVersion: additional.provenance.musl.version,
            notices: additional.metadata,
            mapSha256: "a".repeat(64),
            runtimeInputs: [
              ...(key.includes("arm64")
                ? ["crt1.o", "crtbegin.o", "crtend.o"]
                : ["rcrt1.o", "crtbeginS.o", "crtendS.o"]),
              "crti.o",
              "libc.a",
              "libunwind.a",
              "crtn.o",
            ].map((name) => ({
              path: "self-contained/" + name,
              bytes: 1,
              sha256:
                additional.provenance.auditedRuntimeInputs[triples[key]][
                  "self-contained/" + name
                ],
            })),
          },
        }
      : {}),
    runtimeNotices: {
      format: runtime.provenance.format,
      formatVersion: runtime.provenance.formatVersion,
      rustcVersion: runtime.provenance.toolchain.rustcVersion,
      rustcBuild: runtime.provenance.toolchain.rustcBuild,
      rustCommit: runtime.provenance.toolchain.rustCommit,
      noticeSha256: sha256(noticesBytes),
      noticeBytes: noticesBytes.length,
      assets: runtime.files.map(({ path, bytes, sha256 }) => ({
        path,
        bytes,
        sha256,
      })),
    },
  };
  writeFileSync(binary, bytes);
  writeFileSync(notices, noticesBytes);
  writeFileSync(info, JSON.stringify(build, null, 2) + "\n");
  return {
    binary,
    notices,
    info,
    build,
    args: [
      "--binary",
      `${key}=${binary}`,
      "--notices",
      `${key}=${notices}`,
      "--build-info",
      `${key}=${info}`,
    ],
  };
}

function release(output, args = [], env = process.env) {
  return spawnSync(
    process.execPath,
    [join(repo, "packaging/release.mjs"), "--output", output, ...args],
    { cwd: repo, env, encoding: "utf8", maxBuffer: 4 * 1024 * 1024 },
  );
}

function succeeds(child) {
  assert.ifError(child.error);
  assert.equal(child.status, 0, child.stderr);
  return JSON.parse(child.stdout);
}

test("packed entry and native archives contain all required files and preserve input bytes", () => {
  const root = mkdtempSync(
    join(tmpdir(), "seshat packed &= %SESHAT_RELEASE_PATH%-"),
  );
  try {
    const fixtures = Object.fromEntries(
      supportedKeys.map((key) => [key, nativeFixture(root, key)]),
    );
    const lockfile = readFileSync(
      join(repo, "crates/seshat/Cargo.lock"),
      "utf8",
    ).replaceAll("\r\n", "\n");
    for (const [key, contents] of [
      ["linux-x64", lockfile],
      ["win32-x64", lockfile.replaceAll("\n", "\r\n")],
    ]) {
      if (!fixtures[key]) continue;
      fixtures[key].build.cargoLockSha256 = sha256(contents);
      writeFileSync(
        fixtures[key].info,
        JSON.stringify(fixtures[key].build, null, 2) + "\n",
      );
    }
    const output = join(root, "release &= %SESHAT_RELEASE_PATH%");
    const report = succeeds(
      release(
        output,
        Object.values(fixtures).flatMap((fixture) => fixture.args),
      ),
    );
    assert.equal(report.mode, "packed");
    const entry = join(output, report.entry.archive.file);
    assert.deepEqual(archiveFiles(entry), [
      "LICENSE",
      "README.md",
      "bin/seshat.mjs",
      "package.json",
    ]);
    const entryManifest = JSON.parse(archiveFile(entry, "package.json"));
    assert.deepEqual(entryManifest, {
      name: "@binary-balance/seshat",
      version,
      description: entryDescription,
      license: "MIT",
      repository,
      type: "module",
      engines: { node: ">=24.20.0 <25" },
      bin: { seshat: "bin/seshat.mjs" },
      files: ["bin/seshat.mjs", "README.md", "LICENSE"],
      optionalDependencies: Object.fromEntries(
        Object.keys(triples).map((key) => [
          `@binary-balance/seshat-${key}`,
          version,
        ]),
      ),
    });
    assertArchiveExecutable(entry, "bin/seshat.mjs");
    assert.deepEqual(
      archiveFile(entry, "bin/seshat.mjs"),
      readFileSync(join(repo, "packages/seshat/bin/seshat.mjs")),
    );
    for (const target of report.native) {
      if (!target.archive) {
        assert.equal(process.platform, "win32");
        assert.notEqual(target.key, "win32-x64");
        continue;
      }
      const fixture = fixtures[target.key];
      const archive = join(output, target.archive.file);
      const binary = `bin/${target.key === "win32-x64" ? "seshat.exe" : "seshat"}`;
      const files = [
        "BUILD.json",
        "LICENSE",
        "README.md",
        "THIRD_PARTY_NOTICES.txt",
        binary,
        "package.json",
      ].sort();
      assert.deepEqual(archiveFiles(archive), files);
      if (target.os[0] !== "win32") assertArchiveExecutable(archive, binary);
      const manifest = JSON.parse(archiveFile(archive, "package.json"));
      const [os, cpu] = target.key.split("-");
      assert.deepEqual(
        { ...manifest, files: [...manifest.files].sort() },
        {
          name: `@binary-balance/seshat-${target.key}`,
          version,
          description: `Native Seshat payload for ${target.key}`,
          license: "MIT",
          repository,
          engines: { node: ">=24.20.0 <25" },
          os: [os],
          cpu: [cpu],
          ...(os === "linux"
            ? { libc: [target.key.endsWith("-musl") ? "musl" : "glibc"] }
            : {}),
          files: files.filter((path) => path !== "package.json"),
        },
      );
      assert.deepEqual(
        archiveFile(archive, binary),
        readFileSync(fixture.binary),
      );
      assert.deepEqual(
        archiveFile(archive, "BUILD.json"),
        readFileSync(fixture.info),
      );
      assert.deepEqual(
        archiveFile(archive, "THIRD_PARTY_NOTICES.txt"),
        readFileSync(fixture.notices),
      );
      assert.equal(readFileSync(archive).length, target.archive.bytes);
      assert.equal(
        `sha512-${createHash("sha512").update(readFileSync(archive)).digest("base64")}`,
        target.archive.integrity,
      );
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("packed releases reject missing or mismatched provenance before creating output", () => {
  const root = mkdtempSync(join(tmpdir(), "seshat metadata-errors-"));
  try {
    const fixture = nativeFixture(root);
    const output = join(root, "release");
    for (const option of ["--build-info", "--notices"]) {
      const args = fixture.args.filter(
        (_, index, values) =>
          values[index] !== option && values[index - 1] !== option,
      );
      const child = release(output, args);
      assert.notEqual(child.status, 0);
      assert.match(child.stderr, new RegExp(`${option} is required`));
      assert.equal(existsSync(output), false);
    }
    for (const [field, value] of [
      ["schemaVersion", 2],
      ["package", "wrong"],
      ["packageVersion", "9.9.9"],
      ["target", "wrong"],
      ["sourceCommit", "a".repeat(40)],
      ["cargoLockSha256", "b".repeat(64)],
      ["rust", "wrong"],
      ["binarySha256", "b".repeat(64)],
      ["binaryBytes", 0],
      ["dependencyInventoryScope", null],
      ["dependencies", []],
      ["nativeLibraries", []],
      ["runtimeNotices", null],
    ]) {
      writeFileSync(
        fixture.info,
        JSON.stringify({ ...fixture.build, [field]: value }),
      );
      const child = release(output, fixture.args);
      assert.notEqual(child.status, 0, field);
      assert.equal(existsSync(output), false, field);
    }
    for (const field of [
      "noticeSha256",
      "noticeBytes",
      "rustCommit",
      "assets",
    ]) {
      writeFileSync(
        fixture.info,
        JSON.stringify({
          ...fixture.build,
          runtimeNotices: { ...fixture.build.runtimeNotices, [field]: null },
        }),
      );
      const child = release(output, fixture.args);
      assert.notEqual(child.status, 0, field);
      assert.match(
        child.stderr,
        new RegExp(`runtimeNotices ${field} mismatch`),
      );
      assert.equal(existsSync(output), false);
    }
    writeFileSync(fixture.info, "{}");
    assert.notEqual(release(output, fixture.args).status, 0);
    const layout = succeeds(
      release(output, [...fixture.args, "--layout-only"]),
    );
    assert.equal(layout.mode, "layout-only");
    assert.equal(layout.native[0].archive, null);
    assert.equal(
      readFileSync(join(output, supportedKeys[0], "BUILD.json"), "utf8"),
      "{}",
    );
    const bareLayout = join(root, "binary-only-layout");
    succeeds(
      release(bareLayout, [
        "--layout-only",
        "--binary",
        `linux-x64=${fixture.binary}`,
      ]),
    );
    assert.equal(existsSync(join(bareLayout, "linux-x64/BUILD.json")), false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("reruns and partial target sets cannot reuse stale output or overwrite external manifests", () => {
  const root = mkdtempSync(join(tmpdir(), "seshat stale-release-"));
  try {
    const fixture = nativeFixture(root);
    const output = join(root, "release");
    const report = succeeds(release(output, fixture.args));
    assert.ok(
      report.native
        .filter((target) => target.key !== supportedKeys[0])
        .every((target) => target.archive === null),
    );
    const archive = join(
      output,
      report.native.find((target) => target.key === supportedKeys[0]).archive
        .file,
    );
    const original = readFileSync(archive);
    for (const args of [[], ["--layout-only"], fixture.args]) {
      const child = release(output, args);
      assert.notEqual(child.status, 0);
      assert.match(child.stderr, /new or empty directory/);
      assert.deepEqual(readFileSync(archive), original);
    }
    const empty = join(root, "empty");
    mkdirSync(empty);
    const existingManifest = join(root, "old-release.json");
    writeFileSync(existingManifest, "preserve me");
    assert.match(
      release(empty, ["--manifest", existingManifest]).stderr,
      /manifest already exists/,
    );
    assert.match(
      release(empty, [], {
        ...process.env,
        SESHAT_RELEASE_OUTPUT: existingManifest,
      }).stderr,
      /manifest already exists/,
    );
    assert.equal(readFileSync(existingManifest, "utf8"), "preserve me");
    assert.deepEqual(readdirSync(empty), []);
    assert.match(
      release(empty, ["--manifest", join(empty, "seshat/package.json")]).stderr,
      /must not overwrite/,
    );
    succeeds(release(empty, ["--layout-only"]));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test(
  "musl staging rejects missing notices, changed runtime inputs and invented linkage",
  { skip: process.platform === "win32" },
  () => {
    const root = mkdtempSync(join(tmpdir(), "seshat-musl-evidence-"));
    try {
      const fixture = nativeFixture(root, "linux-x64-musl");
      const output = join(root, "release");
      for (const linkage of [
        undefined,
        { ...fixture.build.linkage, notices: null },
        { ...fixture.build.linkage, runtimeInputs: [] },
        {
          ...fixture.build.linkage,
          runtimeInputs: fixture.build.linkage.runtimeInputs.map((row) => ({
            ...row,
            sha256: "a".repeat(64),
          })),
        },
      ]) {
        writeFileSync(
          fixture.info,
          JSON.stringify({ ...fixture.build, linkage }),
        );
        assert.notEqual(release(output, fixture.args).status, 0);
        assert.equal(existsSync(output), false);
      }
      writeFileSync(fixture.notices, noticeBytes);
      writeFileSync(
        fixture.info,
        JSON.stringify({
          ...fixture.build,
          runtimeNotices: {
            ...fixture.build.runtimeNotices,
            noticeSha256: sha256(noticeBytes),
            noticeBytes: noticeBytes.length,
          },
        }),
      );
      const child = release(output, fixture.args);
      assert.notEqual(child.status, 0);
      assert.match(child.stderr, /additional musl notices are missing/);
      assert.equal(existsSync(output), false);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  },
);

// Native CI supplies the two real packaging routes after building its payload.
const [nativeArchive, releaseArchive] = process.argv.slice(2);
test(
  "native pack and release archives have equivalent manifests and file contents",
  { skip: !nativeArchive },
  () => {
    assert.ok(
      releaseArchive,
      "provide both the native pack and release archives",
    );
    const native = JSON.parse(archiveFile(nativeArchive, "package.json"));
    const staged = JSON.parse(archiveFile(releaseArchive, "package.json"));
    assert.deepEqual(
      { ...native, files: [...native.files].sort() },
      { ...staged, files: [...staged.files].sort() },
    );
    if (native.os[0] !== "win32") {
      assertArchiveExecutable(nativeArchive, "bin/seshat");
      assertArchiveExecutable(releaseArchive, "bin/seshat");
    }
    const files = archiveFiles(nativeArchive);
    assert.deepEqual(files, archiveFiles(releaseArchive));
    for (const path of files.filter((path) => path !== "package.json")) {
      assert.deepEqual(
        archiveFile(nativeArchive, path),
        archiveFile(releaseArchive, path),
        path,
      );
    }
  },
);

test("manifest aliases cannot overwrite a packed archive", () => {
  const root = mkdtempSync(join(tmpdir(), "seshat manifest-alias-"));
  try {
    const output = join(root, "output");
    const alias = join(root, "alias");
    mkdirSync(output);
    symlinkSync(
      output,
      alias,
      process.platform === "win32" ? "junction" : "dir",
    );
    const child = release(output, [
      "--manifest",
      join(alias, `binary-balance-seshat-${version}.tgz`),
    ]);
    assert.notEqual(
      child.status,
      0,
      "an aliased manifest must not overwrite an archive",
    );
    assert.match(
      child.stderr,
      /must not overwrite a staged package or archive/,
    );
    assert.deepEqual(
      readdirSync(output),
      [],
      "reject the collision before staging",
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test(
  "Windows rejects packed Unix payloads before writes while allowing layout inspection",
  { skip: process.platform !== "win32" },
  () => {
    const root = mkdtempSync(join(tmpdir(), "seshat-unsupported-staging-"));
    try {
      for (const key of Object.keys(triples).filter(
        (key) => key !== "win32-x64",
      )) {
        const fixture = nativeFixture(root, key);
        const output = join(root, key);
        const child = release(output, fixture.args);
        assert.notEqual(child.status, 0);
        assert.match(
          child.stderr,
          /packing Unix native payloads on Windows is unsupported/,
        );
        assert.equal(existsSync(output), false);
        const report = succeeds(
          release(output, [...fixture.args, "--layout-only"]),
        );
        assert.equal(report.mode, "layout-only");
        assert.ok(report.native.every((target) => target.archive === null));
      }
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  },
);
