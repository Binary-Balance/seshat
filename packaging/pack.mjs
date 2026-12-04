// Maintainer-only local pack. No install hooks, downloads or publication.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  statSync,
  symlinkSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { arch, release, version as osVersion } from "node:os";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { packNpm } from "./npm.mjs";
import {
  muslNotices,
  muslRuntimeInputs,
  portableMuslLinkMap,
  staticMuslElf,
} from "./musl.mjs";
import { packageVersion, windowsSdkInfo } from "./metadata.mjs";
import { nativeTarget } from "./targets.mjs";
import {
  createPackWork,
  finishPack,
  ownedPackWork,
} from "./repeat-pack-evidence.mjs";
import {
  assertArchiveNotice,
  loadRuntimeNoticeAssets,
  renderRuntimeNotice,
  validateRustToolchain,
} from "./runtime-notice-check.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "..");
const cargoManifest = join(repo, "crates/seshat/Cargo.toml");
const runtimeNoticeDirectory = join(here, "runtime-notices", "rust-1.98.1");
const version = packageVersion(readFileSync(cargoManifest, "utf8"));
const nativeMusl =
  process.argv.length === 3 && process.argv[2] === "--native-musl";
const nativeArm64 =
  process.argv.length === 3 && process.argv[2] === "--native-arm64";
const nativeMacos =
  process.argv.length === 3 && process.argv[2] === "--native-macos";
const nativeWindows =
  process.argv.length === 3 && process.argv[2] === "--native-windows";
// The fifth mode takes no flag: it links linux-x64 against pinned Debian 11 glibc packages.
const debianX64 = !nativeMusl && !nativeArm64 && !nativeMacos && !nativeWindows;
assert.ok(
  process.argv.length === 3,
  "usage: node packaging/pack.mjs <Debian archive directory> | --native-musl | --native-arm64 | --native-macos | --native-windows",
);
assert.ok(
  !debianX64 || !process.argv[2].startsWith("-"),
  `unknown pack mode: ${process.argv[2]}`,
);
if (nativeMusl) {
  assert.equal(process.platform, "linux", "native musl mode requires Linux");
  assert.ok(
    ["x64", "arm64"].includes(process.arch),
    "native musl mode requires x64 or ARM64",
  );
  assert.equal(
    readFileSync("/etc/alpine-release", "utf8").trim(),
    "3.24.2",
    "native musl mode requires Alpine 3.24.2",
  );
  assert.equal(
    process.report.getReport().header.glibcVersionRuntime,
    undefined,
  );
  assert.ok(
    process.report
      .getReport()
      .sharedObjects.some((path) => /\/ld-musl-[^/]+\.so\.1$/.test(path)),
    "positive musl runtime evidence is required",
  );
} else if (nativeArm64) {
  assert.equal(process.platform, "linux", "native ARM64 mode requires Linux");
  assert.equal(
    process.arch,
    "arm64",
    "native ARM64 mode must run on an ARM64 host",
  );
  assert.equal(
    execFileSync("uname", ["-m"], { encoding: "utf8" }).trim(),
    "aarch64",
    "native ARM64 mode requires aarch64",
  );
  const osRelease = readFileSync("/etc/os-release", "utf8");
  assert.equal(
    osRelease.match(/^ID=(.+)$/m)?.[1],
    "ubuntu",
    "native ARM64 mode requires Ubuntu",
  );
  assert.equal(
    osRelease.match(/^VERSION_ID="?([^"\n]+)"?$/m)?.[1],
    "22.04",
    "native ARM64 mode requires Ubuntu 22.04",
  );
  assert.equal(
    process.report.getReport().header.glibcVersionRuntime,
    "2.35",
    "native ARM64 mode requires glibc 2.35",
  );
} else if (nativeMacos) {
  assert.equal(process.platform, "darwin", "native macOS mode requires macOS");
  assert.ok(
    ["x64", "arm64"].includes(process.arch),
    `unsupported native macOS CPU: ${process.arch}`,
  );
  const machine = execFileSync("uname", ["-m"], { encoding: "utf8" }).trim();
  const expectedMachine = process.arch === "arm64" ? "arm64" : "x86_64";
  assert.equal(
    machine,
    expectedMachine,
    "native macOS mode requires a matching native architecture",
  );
  // Native Intel lacks this key; omit sysctl -i so other probe failures still reject the pack.
  const translatedProbe = spawnSync(
    "sysctl",
    ["-n", "sysctl.proc_translated"],
    { encoding: "utf8" },
  );
  const translatedError = (translatedProbe.stderr ?? "").trim();
  const absentKey =
    translatedProbe.status !== 0 && /unknown oid/i.test(translatedError);
  const translated =
    translatedProbe.status === 0
      ? translatedProbe.stdout.trim()
      : absentKey
        ? "0"
        : null;
  assert.equal(
    translated,
    "0",
    "native macOS mode must not run through Rosetta",
  );
} else if (nativeWindows) {
  assert.equal(
    process.platform,
    "win32",
    "native Windows mode requires Windows",
  );
  assert.equal(process.arch, "x64", "native Windows mode is x64 only");
  assert.equal(
    process.env.RUNNER_OS,
    "Windows",
    "native Windows mode requires the Windows runner",
  );
  assert.equal(
    Number(release().match(/\b10\.0\.(\d+)\b/)?.[1]),
    20348,
    "native Windows mode requires Windows Server 2022 build 20348",
  );
} else {
  assert.equal(
    process.platform,
    "linux",
    "the Debian archive mode requires Linux",
  );
  assert.equal(process.arch, "x64", "the Debian archive mode is x64 only");
}
const archives = debianX64 ? resolve(process.argv[2]) : null;
const targetConfig = nativeMusl
  ? nativeTarget(`linux-${process.arch}-musl`)
  : nativeArm64
    ? { ...nativeTarget("linux-arm64"), glibcCeiling: "2.35" }
    : nativeMacos
      ? {
          ...nativeTarget(`darwin-${process.arch}`),
          machoArch: process.arch === "arm64" ? "arm64" : "x86_64",
          minimumMacos: "15.0",
        }
      : nativeWindows
        ? { ...nativeTarget("win32-x64"), peMachine: 0x8664 }
        : { ...nativeTarget("linux-x64"), glibcCeiling: "2.31" };
if (targetConfig.libc === "glibc")
  assert.ok(
    process.report.getReport().header.glibcVersionRuntime,
    "glibc is required",
  );
mkdirSync(join(repo, "work"), { recursive: true });
const ownership = process.env.SESHAT_PACK_OWNERSHIP
  ? JSON.parse(process.env.SESHAT_PACK_OWNERSHIP)
  : createPackWork(join(repo, "work"));
const work = ownedPackWork(ownership);
if (process.env.SESHAT_PACK_RESULT) {
  writeFileSync(
    `${resolve(process.env.SESHAT_PACK_RESULT)}.work.json`,
    JSON.stringify(ownership, null, 2) + "\n",
  );
}
console.error(`Pack work: ${work}`);
const target = join(work, "target");
// Keep Cargo build scheduling serial; the repeat proof still checks actual bytes.
const env = {
  ...process.env,
  CARGO_BUILD_JOBS: "1",
  CARGO_TARGET_DIR: target,
  ...(nativeMacos
    ? { MACOSX_DEPLOYMENT_TARGET: targetConfig.minimumMacos }
    : {}),
};
// Keep linker metadata out of release bytes; cc needs the linker flag forwarded.
const buildIdRustflags = ["-C", "link-arg=-Wl,--build-id=none"];
// Caller flags must not override the release target's deliberate settings.
delete env.RUSTFLAGS;
delete env.CARGO_ENCODED_RUSTFLAGS;
const run = (command, args) =>
  execFileSync(command, args, {
    cwd: repo,
    env,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  });
const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const runtimeNotices = loadRuntimeNoticeAssets(runtimeNoticeDirectory);
const rustcVersion = run("rustc", ["--version"]).trim();
const rustcVerbose = run("rustc", ["-vV"]);
validateRustToolchain(runtimeNotices.provenance, {
  versionOutput: rustcVersion,
  verboseOutput: rustcVerbose,
});
const additionalNotices = nativeMusl
  ? muslNotices(join(here, "runtime-notices"))
  : null;
const runtimeNotice = Buffer.concat([
  renderRuntimeNotice(runtimeNotices),
  ...(additionalNotices ? [additionalNotices.text] : []),
]);
const runtimeLicenseText = (path) => {
  const asset = runtimeNotices.files.find((file) => file.path === path);
  assert.ok(asset, `runtime notice asset is missing: ${path}`);
  return asset.data.toString("utf8");
};
const toolInfo = (command, identity) => {
  const result = spawnSync(command, [], {
    encoding: "utf8",
    maxBuffer: 128 * 1024,
  });
  const output = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim();
  const version = output.match(identity)?.[0] ?? null;
  assert.ok(
    !result.error && output && version,
    `${command} is unavailable or is not the expected MSVC tool: ${result.error?.message ?? output}`,
  );
  return { command, version, status: result.status };
};
const msvcIdentity =
  /^Microsoft \(R\) C\/C\+\+ Optimizing Compiler Version .+ for x64\b/m;
const linkerIdentity = /^Microsoft \(R\) Incremental Linker Version \S+/m;
function peInfo(bytes) {
  assert.equal(
    bytes.subarray(0, 2).toString("ascii"),
    "MZ",
    "expected PE DOS header",
  );
  const peOffset = bytes.readUInt32LE(0x3c);
  assert.equal(
    bytes.subarray(peOffset, peOffset + 4).toString("ascii"),
    "PE\0\0",
    "expected PE signature",
  );
  const machine = bytes.readUInt16LE(peOffset + 4);
  const sections = bytes.readUInt16LE(peOffset + 6);
  const optional = peOffset + 24;
  const magic = bytes.readUInt16LE(optional);
  assert.equal(magic, 0x20b, "expected PE32+ binary");
  const optionalSize = bytes.readUInt16LE(peOffset + 20);
  const sectionStart = optional + optionalSize;
  const sectionTable = Array.from({ length: sections }, (_, index) => {
    const offset = sectionStart + index * 40;
    return {
      virtualSize: bytes.readUInt32LE(offset + 8),
      virtualAddress: bytes.readUInt32LE(offset + 12),
      rawSize: bytes.readUInt32LE(offset + 16),
      rawAddress: bytes.readUInt32LE(offset + 20),
    };
  });
  const rvaOffset = (rva) => {
    const section = sectionTable.find(
      (value) =>
        rva >= value.virtualAddress &&
        rva < value.virtualAddress + Math.max(value.virtualSize, value.rawSize),
    );
    return section ? section.rawAddress + rva - section.virtualAddress : null;
  };
  const importDirectory = optional + 112 + 8;
  const importRva = bytes.readUInt32LE(importDirectory);
  const imports = [];
  if (importRva) {
    const importsOffset = rvaOffset(importRva);
    assert.ok(
      importsOffset !== null,
      "PE import directory is outside sections",
    );
    for (
      let offset = importsOffset, index = 0;
      index < 4096;
      offset += 20, index++
    ) {
      const descriptor = [0, 1, 2, 3, 4].map((item) =>
        bytes.readUInt32LE(offset + item * 4),
      );
      if (descriptor.every((value) => value === 0)) break;
      const nameOffset = rvaOffset(descriptor[3]);
      assert.ok(nameOffset !== null, "PE import name is outside sections");
      const end = bytes.indexOf(0, nameOffset);
      assert.ok(end > nameOffset, "PE import name is not terminated");
      imports.push(bytes.subarray(nameOffset, end).toString("ascii"));
    }
  }
  assert.ok(imports.length, "PE import directory is empty");
  return { machine, magic, imports: [...new Set(imports)].sort() };
}
const sourceCommit = () => run("git", ["rev-parse", "HEAD"]).trim();
const glibcPackages = debianX64
  ? [
      {
        file: "libc6.deb",
        sha256:
          "05f7264da867b37f4c5ce49266b558ea1e81e05a9464f623152fca70f3550282",
      },
      {
        file: "libc6-dev.deb",
        sha256:
          "e7f7b45d9c5cfcf37609f0b6efd3c645272c812144703af89dfd32218fcb0fd3",
      },
      {
        file: "libgcc-s1.deb",
        sha256:
          "e478f2709d8474165bb664de42e16950c391f30eaa55bc9b3573281d83a29daf",
      },
    ]
  : [];
if (debianX64) {
  const sysroot = join(work, "sysroot");
  mkdirSync(sysroot);
  for (const pkg of glibcPackages) {
    const path = resolve(archives, pkg.file);
    assert.equal(sha256(readFileSync(path)), pkg.sha256, pkg.file);
    run("dpkg-deb", ["-x", path, sysroot]);
  }
  // Absolute Debian development links would otherwise select host libraries.
  for (const entry of readdirSync(sysroot, {
    recursive: true,
    withFileTypes: true,
  })) {
    if (!entry.isSymbolicLink()) continue;
    const path = join(entry.parentPath, entry.name),
      link = readlinkSync(path);
    if (!isAbsolute(link)) continue;
    unlinkSync(path);
    symlinkSync(relative(dirname(path), join(sysroot, link)), path);
  }
  env.CARGO_ENCODED_RUSTFLAGS = [
    "-C",
    `link-arg=--sysroot=${sysroot}`,
    "-C",
    `link-arg=-B${sysroot}/usr/lib/x86_64-linux-gnu/`,
    "-C",
    `link-arg=-L${sysroot}/lib/x86_64-linux-gnu`,
    ...buildIdRustflags,
  ].join("\x1f");
} else if (targetConfig.os === "linux") {
  env.CARGO_ENCODED_RUSTFLAGS = buildIdRustflags.join("\x1f");
}
// The explicit target keeps older-library flags away from host build scripts.
const triple = targetConfig.triple;
const cargoBuildArgs = [
  "build",
  "--release",
  "--locked",
  "--offline",
  "--target",
  triple,
  "--manifest-path",
  cargoManifest,
  "--bins",
];
if (nativeWindows)
  cargoBuildArgs.splice(
    1,
    0,
    "--config",
    'target.x86_64-pc-windows-msvc.rustflags=["-C","target-feature=+crt-static","-C","link-arg=/Brepro"]',
  );
run("cargo", cargoBuildArgs);
const mapPath = join(work, "seshat.map");
if (nativeMusl) {
  assert.equal(
    rustcVerbose.match(/^host: (.+)$/m)?.[1],
    triple,
    "native musl toolchain target mismatch",
  );
  run("cargo", [
    "rustc",
    "--release",
    "--locked",
    "--offline",
    "--target",
    triple,
    "--manifest-path",
    cargoManifest,
    "--bin",
    "seshat",
    "--",
    "-C",
    "link-arg=-Wl,-Map," + mapPath,
  ]);
}
const metadata = JSON.parse(
  run("cargo", [
    "metadata",
    "--locked",
    "--offline",
    "--format-version",
    "1",
    "--manifest-path",
    cargoManifest,
  ]),
);
assert.equal(
  metadata.packages.find((p) => p.id === metadata.resolve.root).version,
  version,
);
const binary = join(target, triple, `release/${targetConfig.executable}`);
assert.equal(run(binary, ["--version"]).trim(), `seshat ${version}`);
const bytes = readFileSync(binary);
if (nativeMacos) {
  const fileType = run("file", ["-b", binary]);
  assert.match(
    fileType,
    new RegExp(`Mach-O 64-bit executable ${targetConfig.machoArch}`),
  );
} else if (nativeWindows) {
  const pe = peInfo(bytes);
  assert.equal(
    pe.machine,
    targetConfig.peMachine,
    "expected x64 PE machine 0x8664",
  );
  assert.ok(
    pe.imports.every((name) => !/^(MSVCP|VCRUNTIME)/i.test(name)),
    `unexpected Visual C++ runtime import: ${pe.imports.join(", ")}`,
  );
} else {
  assert.equal(
    bytes.subarray(0, 4).toString("hex"),
    "7f454c46",
    "expected ELF",
  );
  assert.equal(bytes[4], 2, "expected 64-bit ELF");
  assert.equal(bytes[5], 1, "expected little-endian ELF");
  assert.equal(
    bytes.readUInt16LE(18),
    targetConfig.elfMachine,
    `expected ${targetConfig.cpu} ELF`,
  );
}

const notices = [
  "Windows launch argument and path handling is adapted from Rust 1.98.1, " +
    "library/std/src/sys/{args,process,path}/windows.rs. " +
    "Copyright The Rust Project Developers. Licensed MIT OR Apache-2.0. " +
    "The Rust copyright inventory and licence texts follow below.",
];
const dependencies = metadata.packages
  .filter((p) => p.source)
  .sort((a, b) => a.name.localeCompare(b.name));
for (const dependency of dependencies) {
  const directory = dirname(dependency.manifest_path);
  const files = readdirSync(directory)
    .filter(
      (name) =>
        /^(licen[cs]e|copying|notice|copyright|unlicense)/i.test(name) &&
        statSync(join(directory, name)).isFile(),
    )
    .sort();
  notices.push(
    `${dependency.name} ${dependency.version}\nDeclared licence: ${dependency.license}\n`,
  );
  if (files.length) {
    for (const file of files)
      notices.push(`${file}\n${readFileSync(join(directory, file), "utf8")}`);
  } else {
    // These published Oxc crates omit the root licence. Never guess for another revision.
    const index =
      dependency.name === "oxc_index" && dependency.version === "5.0.0";
    assert.ok(
      index ||
        (dependency.name.startsWith("oxc_") &&
          dependency.version === "0.148.0"),
      `missing licence: ${dependency.name} ${dependency.version}`,
    );
    const vcs = JSON.parse(
      readFileSync(join(directory, ".cargo_vcs_info.json"), "utf8"),
    );
    assert.equal(
      vcs.git.sha1,
      index
        ? "8e09fe324eb6df02f56e4eacdfac958930300380"
        : "894c8f9cd89508391b01eb26a4b5ac2b846ab39b",
    );
    notices.push(readFileSync(join(here, "OXC-LICENSE"), "utf8"));
  }
  if (dependency.name === "siphasher") {
    assert.equal(dependency.version, "1.0.3", "unexpected siphasher revision");
    assert.ok(
      files.includes("COPYING"),
      "siphasher COPYING attribution is missing",
    );
    notices.push(
      `LICENSE-MIT (siphasher declared MIT option)\n${runtimeLicenseText("licenses/MIT.txt")}`,
    );
    notices.push(
      `LICENSE-APACHE-2.0 (siphasher declared Apache-2.0 option)\n${runtimeLicenseText("licenses/Apache-2.0.txt")}`,
    );
  }
}
const noticeText = Buffer.concat([
  Buffer.from(notices.join("\n\n"), "utf8"),
  Buffer.from("\n\n", "utf8"),
  runtimeNotice,
]);
const noticeString = noticeText.toString("utf8");
if (
  dependencies.some(
    ({ name }) => name === "unicode-segmentation" || name === "unicode-width",
  )
) {
  assert.match(
    noticeString,
    /\nCOPYRIGHT\n/,
    "expected COPYRIGHT in dependency notices",
  );
}
if (dependencies.some(({ name }) => name === "memchr")) {
  assert.match(
    noticeString,
    /\nUNLICENSE\n/,
    "expected UNLICENSE in dependency notices",
  );
}
const pe = nativeWindows ? peInfo(bytes) : null;
const versions =
  targetConfig.os === "linux"
    ? run("readelf", ["-W", "--version-info", binary])
    : "";
const dynamic = nativeMacos
  ? run("otool", ["-L", binary])
  : nativeWindows
    ? null
    : run("readelf", ["-W", "-d", binary]);
const nativeLibraries = nativeWindows
  ? pe.imports
  : nativeMacos
    ? [...dynamic.matchAll(/^\s+([^\s]+) \(/gm)].map((match) => match[1])
    : [...dynamic.matchAll(/Shared library: \[([^\]]+)\]/g)].map(
        (match) => match[1],
      );
if (nativeMacos) {
  assert.ok(
    nativeLibraries.includes("/usr/lib/libSystem.B.dylib"),
    "expected libSystem.B.dylib",
  );
  assert.ok(
    nativeLibraries.every(
      (path) =>
        path.startsWith("/usr/lib/") ||
        path.startsWith("/System/Library/") ||
        path.startsWith("@"),
    ),
    `unexpected macOS dynamic library: ${nativeLibraries.join(", ")}`,
  );
  const loadCommands = run("otool", ["-l", binary]);
  const minimum =
    loadCommands.match(
      /cmd LC_BUILD_VERSION[\s\S]*?\n\s*minos\s+([0-9.]+)/,
    )?.[1] ??
    loadCommands.match(
      /cmd LC_VERSION_MIN_MACOSX[\s\S]*?\n\s*version\s+([0-9.]+)/,
    )?.[1];
  assert.equal(
    minimum,
    targetConfig.minimumMacos,
    `expected macOS minimum ${targetConfig.minimumMacos}`,
  );
}
let linkage;
if (nativeMusl) {
  const libraryDirectory = run("rustc", [
    "--print",
    "target-libdir",
    "--target",
    triple,
  ]).trim();
  const map = readFileSync(mapPath, "utf8");
  const runtimeInputs = muslRuntimeInputs(
    map,
    libraryDirectory,
    additionalNotices.provenance.auditedRuntimeInputs[triple],
  );
  // Keep disposable build paths out of retained metadata and repeat comparisons.
  const portableMap = portableMuslLinkMap(map, {
    libraryDirectory,
    work,
    repo,
  });
  writeFileSync(mapPath, portableMap);
  linkage = {
    kind: "static-musl",
    elf: staticMuslElf(bytes, targetConfig.elfMachine),
    muslVersion: additionalNotices.provenance.musl.version,
    notices: additionalNotices.metadata,
    runtimeInputs,
    mapSha256: sha256(portableMap),
  };
}
const build = {
  schemaVersion: 1,
  package: targetConfig.packageName,
  packageVersion: version,
  target: targetConfig.triple,
  ...(nativeArm64
    ? { cpu: targetConfig.cpu, glibcCeiling: targetConfig.glibcCeiling }
    : {}),
  ...(nativeMacos
    ? {
        cpu: targetConfig.cpu,
        minimumMacos: targetConfig.minimumMacos,
        deploymentTarget: env.MACOSX_DEPLOYMENT_TARGET,
        sdk: run("xcrun", ["--sdk", "macosx", "--show-sdk-version"]).trim(),
        clang: run("clang", ["--version"]).split("\n", 1)[0],
      }
    : {}),
  ...(nativeWindows
    ? {
        cpu: targetConfig.cpu,
        peMachine: `0x${pe.machine.toString(16)}`,
        peFormat: "PE32+",
        imports: pe.imports,
        nativeLibraries: pe.imports,
        crtStatic: true,
        rustflags: ["-C target-feature=+crt-static", "-C link-arg=/Brepro"],
        msvc: toolInfo("cl.exe", msvcIdentity),
        linker: toolInfo("link.exe", linkerIdentity),
        cargo: run("cargo", ["--version"]).trim(),
        sdk: windowsSdkInfo(),
        os: {
          platform: process.platform,
          architecture: arch(),
          release: release(),
          version: osVersion(),
          runner: process.env.RUNNER_OS ?? null,
          image: process.env.ImageOS ?? null,
          imageVersion: process.env.ImageVersion ?? null,
        },
      }
    : {}),
  ...(nativeMusl ? { cpu: process.arch, linkage } : {}),
  rust: rustcVersion,
  runtimeNotices: {
    format: runtimeNotices.provenance.format,
    formatVersion: runtimeNotices.provenance.formatVersion,
    rustcVersion: runtimeNotices.provenance.toolchain.rustcVersion,
    rustcBuild: runtimeNotices.provenance.toolchain.rustcBuild,
    rustCommit: runtimeNotices.provenance.toolchain.rustCommit,
    noticeSha256: sha256(noticeText),
    noticeBytes: noticeText.length,
    assets: runtimeNotices.files.map(({ path, bytes, sha256 }) => ({
      path,
      bytes,
      sha256,
    })),
  },
  dependencyInventoryScope:
    "Cargo.lock source/build inventory; includes proc-macro, build-only, and target-specific packages and is not an exact linked-runtime subset",
  binarySha256: sha256(bytes),
  binaryBytes: bytes.length,
  cargoLockSha256: sha256(readFileSync(join(repo, "crates/seshat/Cargo.lock"))),
  sourceCommit: sourceCommit(),
  ...(nativeMacos
    ? { machoArchitecture: targetConfig.machoArch }
    : nativeWindows
      ? {}
      : {
          glibcSymbols: [
            ...new Set(
              [...versions.matchAll(/Name: (GLIBC_[\d.]+)/g)].map(
                (match) => match[1],
              ),
            ),
          ].sort(),
        }),
  nativeLibraries,
  dependencies: dependencies.map(({ name, version, license }) => ({
    name,
    version,
    license,
  })),
  glibcPackages,
};
if (targetConfig.libc === "glibc") {
  assert.ok(build.glibcSymbols.length, "expected versioned glibc requirements");
  for (const version of build.glibcSymbols) {
    const [major, minor] = version.slice(6).split(".").map(Number);
    const [ceilingMajor, ceilingMinor] = targetConfig.glibcCeiling
      .split(".")
      .map(Number);
    assert.ok(
      major < ceilingMajor || (major === ceilingMajor && minor <= ceilingMinor),
      `host glibc leaked into package: ${version}`,
    );
  }
}
const stage = join(work, "package");
mkdirSync(join(stage, "bin"), { recursive: true });
const packagedBinary = `bin/${targetConfig.executable}`;
copyFileSync(binary, join(stage, packagedBinary));
if (!nativeWindows) chmodSync(join(stage, packagedBinary), 0o755);
const packageManifest = {
  name: targetConfig.packageName,
  version,
  description: `Native Seshat payload for ${targetConfig.key}`,
  license: "MIT",
  repository: {
    type: "git",
    url: "git+https://github.com/Binary-Balance/seshat.git",
  },
  engines: { node: ">=24.20.0 <25" },
  os: [targetConfig.os],
  cpu: [targetConfig.cpu],
  ...(targetConfig.libc ? { libc: [targetConfig.libc] } : {}),
  files: [
    packagedBinary,
    "BUILD.json",
    "LICENSE",
    "README.md",
    "THIRD_PARTY_NOTICES.txt",
  ],
};
writeFileSync(
  join(stage, "package.json"),
  JSON.stringify(packageManifest, null, 2) + "\n",
);
writeFileSync(
  join(stage, "README.md"),
  `# Seshat native payload\n\nTarget: ${targetConfig.key}.\nConsumers normally install \`@binary-balance/seshat\`, which selects this payload for matching hosts.\n`,
);
copyFileSync(join(repo, "LICENSE"), join(stage, "LICENSE"));
writeFileSync(join(stage, "BUILD.json"), JSON.stringify(build, null, 2) + "\n");
writeFileSync(join(stage, "THIRD_PARTY_NOTICES.txt"), noticeText);
const packed = packNpm(stage, work, nativeWindows ? null : packagedBinary);
assert.deepEqual(
  packed.files.map((f) => f.path).sort(),
  [
    "BUILD.json",
    "LICENSE",
    "README.md",
    "THIRD_PARTY_NOTICES.txt",
    packagedBinary,
    "package.json",
  ].sort(),
);
const tarball = join(work, packed.filename);
assertArchiveNotice(tarball, noticeText);
const tarballSha256 = sha256(readFileSync(tarball));
const result = {
  packageName: targetConfig.packageName,
  version,
  target: targetConfig.triple,
  tarball,
  tarballSha256,
  proofBinary: join(
    target,
    triple,
    `release/seshat-proofs${nativeWindows ? ".exe" : ""}`,
  ),
  ...(nativeWindows
    ? {
        consoleHelper: join(
          target,
          triple,
          "release/windows-console-helper.exe",
        ),
        binaryName: targetConfig.executable,
      }
    : {}),
  binary: build.binarySha256,
  binaryBytes: bytes.length,
  binaryPath: binary,
  packageStage: stage,
  packedBytes: packed.size,
  unpackedBytes: packed.unpackedSize,
  integrity: packed.integrity,
  files: packed.files,
  notice: { sha256: sha256(noticeText), bytes: noticeText.length },
  // The standalone route deliberately reuses npm's deterministic payload. Its verifier strips package/ before running it.
  standalone: { path: tarball, sha256: tarballSha256, bytes: packed.size },
};
finishPack(ownership, result, process.env.SESHAT_PACK_RESULT);
console.log(JSON.stringify(result, null, 2));
