import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {existsSync, readFileSync, statSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {packageFiles, readArchiveBuild, repeatArtifacts, repeatPassed} from './repeat-proof.mjs';
import {
  brokenReleaseNpmCases, failuresOf, runnerCases, selfCheckLifecycle, selfCheckLifecycleFailures,
  selfCheckPublicExamples, selfCheckReleaseChecks, selfCheckRunner, validateLifecycle, validatePublicExamples,
  validateReleaseNpm, validateRunner,
} from './release-consumer-summary.mjs';

const selfCheck = process.argv[2] === '--self-check';
assert.ok(selfCheck || process.argv.length === 3,
  'usage: node benchmarks/proofs/macos-package-summary.mjs <artifact directory> | --self-check');

const cliScenarios = value => Number(value?.checks?.['installed-cli-regression']?.stdout?.match(/CLI passed: (\d+) scenarios/)?.[1] ?? NaN) || null;
const statuses = value => Object.fromEntries(Object.entries(value?.checks ?? {}).map(([name, check]) => [name, check.status]));
const sha256 = value => createHash('sha256').update(value).digest('hex');
const hashFile = path => sha256(readFileSync(path));

function validate({preflight, packed, build, npm, standalone, jestExpo, vitest, lifecycle, repeat, publicExamples}, parseErrors = {}, artifactDirectory = null, artifacts = {}) {
  const failures = Object.entries(parseErrors).map(([name, message]) => `${name}: invalid JSON (${message})`);
  const fail = message => failures.push(message);
  const retainedPackageBuild = artifactDirectory && artifacts.tarball?.file
    ? readArchiveBuild(join(artifactDirectory, artifacts.tarball.file)) : null;
  if (!preflight) fail('preflight result missing');
  else if (preflight.validation?.passed !== true) fail('preflight validation failed');
  if (!packed) fail('package result missing');
  else {
    if (!packed.tarballSha256 || !packed.binary || !packed.standalone?.sha256) fail('package hashes missing');
    if (packed.tarballSha256 !== packed.standalone?.sha256) fail('package npm and standalone hashes differ');
    if (artifactDirectory) {
      const cpu = preflight?.candidate?.cpu;
      for (const name of [`seshat-macos-${cpu}.tgz`, `seshat-macos-${cpu}-standalone.tar.gz`]) {
        if (!existsSync(join(artifactDirectory, name))) fail(`artifact missing: ${name}`);
      }
      if (!artifacts.tarball?.sha256) fail('npm tarball hash missing');
      if (packed.tarballSha256 && artifacts.tarball?.sha256 && artifacts.tarball.sha256 !== packed.tarballSha256) {
        fail('npm tarball hash differs from package evidence');
      }
      if (!artifacts.standalone?.sha256) fail('standalone archive hash missing');
      if (packed.standalone?.sha256 && artifacts.standalone?.sha256 && artifacts.standalone.sha256 !== packed.standalone.sha256) {
        fail('standalone archive hash differs from package evidence');
      }
      if (artifacts.tarball?.sha256 !== artifacts.standalone?.sha256) fail('npm and standalone artifact hashes differ');
    }
  }
  if (!repeat) fail('repeat pack result missing');
  else if (!repeatPassed(repeat, {
    sourceCommit: preflight?.provenance?.sourceCommit,
    expectedTarget: preflight?.candidate?.target,
    expectedPlatform: preflight?.environment?.platform, expectedArch: preflight?.environment?.architecture?.node,
    expectedMachine: preflight?.environment?.architecture?.unameMachine, inputMode: '--native-macos',
    expectedToolchain: {
      node: preflight?.environment?.node?.version, npm: preflight?.environment?.npm?.version,
      rustc: preflight?.environment?.toolchain?.rust?.rustc?.version,
      cargo: preflight?.environment?.toolchain?.rust?.cargo?.version,
    },
    packed, build, npm, standalone, artifacts, requireArtifacts: Boolean(artifactDirectory), retainedBuild: retainedPackageBuild,
  })) fail('repeat pack reproducibility proof failed');
  if (!build) fail('BUILD.json missing');
  else {
    if (!build.binarySha256) fail('BUILD.json binary hash missing');
    if (packed && build.binarySha256 !== packed.binary) fail('BUILD.json binary hash differs from package metadata');
    if (!/^[\w-]+-apple-darwin$/.test(build.target ?? '')) fail('BUILD.json target is not macOS');
    if (artifactDirectory && !existsSync(join(artifactDirectory, 'BUILD.json'))) fail('artifact missing: BUILD.json');
  }
  if (!npm) fail('npm result missing');
  else if (validateReleaseNpm(npm, {packed, artifacts, artifactDirectory,
    nativeName: `@binary-balance/seshat-darwin-${preflight?.candidate?.cpu ?? 'unknown'}`}, fail)) {
    if (!/^\w+-apple-darwin$/.test(npm.build?.target ?? '')) fail('release npm build target is not macOS');
    validatePublicExamples(publicExamples, 'node-launcher', fail);
  } else {
    if (Object.keys(npm.checks ?? {}).length !== 14) fail('npm proof did not retain 14 macOS checks');
    if (npm.checks?.['installed-cli-regression']?.status !== 0) fail('npm installed CLI check failed');
    if (cliScenarios(npm) !== 85) fail('npm proof did not retain 85 CLI scenarios');
    if (packed && npm.build?.binarySha256 !== packed.binary) fail('npm binary hash differs from package metadata');
    if (!/^\w+-apple-darwin$/.test(npm.build?.target ?? '')) fail('npm build target is not macOS');
  }
  if (!standalone) fail('standalone result missing');
  else {
    for (const name of ['installed-cli', 'installed-parallel']) {
      if (standalone.checks?.[name]?.status !== 0) fail(`standalone ${name} check failed`);
    }
    if (standalone.cliScenarios !== 85) fail('standalone proof did not retain 85 CLI scenarios');
    if (Object.keys(standalone.parallelChecks ?? {}).length !== 11) fail('standalone proof did not retain 11 parallel controls');
    if (packed?.standalone?.sha256 !== standalone.archiveSha256) fail('standalone archive hash differs from package metadata');
    if (packed && standalone.build?.binarySha256 !== packed.binary) fail('standalone binary hash differs from package metadata');
    if (!/^\w+-apple-darwin$/.test(standalone.build?.target ?? '')) fail('standalone build target is not macOS');
  }
  validateRunner('Jest/Expo', jestExpo, runnerCases.jestExpo, packed, artifacts, fail);
  validateRunner('Vitest', vitest, runnerCases.vitest, packed, artifacts, fail);
  validateLifecycle(lifecycle, fail);
  if (lifecycle && artifactDirectory && !existsSync(join(artifactDirectory, 'lifecycle.log'))) fail('artifact missing: lifecycle.log');
  return failures;
}

function selfCheckSummary() {
  const binaryHash = 'b'.repeat(64);
  const archiveHash = 'c'.repeat(64);
  const checks = selfCheckReleaseChecks();
  const base = {
    preflight: {candidate: {cpu: 'arm64', target: 'aarch64-apple-darwin'}, validation: {passed: true}, provenance: {sourceCommit: 'a'.repeat(40)}, environment: {
      platform: 'darwin', architecture: {node: 'arm64', unameMachine: 'arm64'},
      node: {version: 'v24.20.0'}, npm: {version: '11.0.0'},
      toolchain: {rust: {rustc: {version: 'rustc 1.98.1'}, cargo: {version: 'cargo 1.98.1'}}},
    }},
    packed: {version: '0.2.0', tarballSha256: archiveHash, binary: binaryHash, binaryBytes: 1, standalone: {sha256: archiveHash, bytes: 2}},
    build: {target: 'aarch64-apple-darwin', rust: 'rustc 1.98.1', binarySha256: binaryHash, binaryBytes: 1},
    npm: {kind: 'seshat-release-npm-install', schemaVersion: 1, version: '0.2.0',
      build: {target: 'aarch64-apple-darwin', rust: 'rustc 1.98.1', binarySha256: binaryHash, binaryBytes: 1,
        package: '@binary-balance/seshat-darwin-arm64', packageVersion: '0.2.0'},
      entryArchive: {name: '@binary-balance/seshat', version: '0.2.0'},
      nativeArchive: {name: '@binary-balance/seshat-darwin-arm64', version: '0.2.0'},
      nativeNotices: {hasCopyright: true, hasUnlicense: true}, checks},
    standalone: {
      archiveSha256: archiveHash, archiveBytes: 2, cliScenarios: 85,
      build: {target: 'aarch64-apple-darwin', rust: 'rustc 1.98.1', binarySha256: binaryHash, binaryBytes: 1},
      checks: {'installed-cli': {status: 0}, 'installed-parallel': {status: 0}},
      parallelChecks: Object.fromEntries(Array.from({length: 11}, (_, index) => [`case-${index}`, {}])),
    },
    jestExpo: selfCheckRunner(runnerCases.jestExpo, binaryHash, archiveHash),
    vitest: selfCheckRunner(runnerCases.vitest, binaryHash, archiveHash),
    lifecycle: selfCheckLifecycle,
    publicExamples: selfCheckPublicExamples('node-launcher'),
  };
  const repeat = {
    schemaVersion: 1, sourceCommit: 'a'.repeat(40),
    host: {platform: 'darwin', arch: 'arm64', uname: {system: 'Darwin', release: '24.6.0', machine: 'arm64'}, glibc: null},
    toolchain: {node: 'v24.20.0', npm: '11.0.0', rustc: 'rustc 1.98.1', cargo: 'cargo 1.98.1'},
    input: {mode: '--native-macos', archives: []},
    runs: Array.from({length: 2}, () => ({
      binary: {sha256: binaryHash, bytes: 1}, build: {sha256: '1'.repeat(64), bytes: 3},
      npmArchive: {sha256: archiveHash, bytes: 2}, standaloneArchive: {sha256: archiveHash, bytes: 2}, files: packageFiles,
    })),
    comparisons: Object.fromEntries(repeatArtifacts.map(name => [name, {hash: true, bytes: true, passed: true}])),
    validation: {passed: true, reason: 'two clean packer invocations produced identical native binary and archive bytes'},
  };
  const artifacts = {tarball: {sha256: archiveHash, bytes: 2}, standalone: {sha256: archiveHash, bytes: 2}};
  assert.deepEqual(validate({...base, repeat}, {}, null, artifacts), []);
  assert.match(validate({...base, standalone: {...base.standalone, cliScenarios: 82}}).join('\n'), /standalone proof did not retain 85 CLI scenarios/);
  assert.match(validate({...base, npm: null}).join('\n'), /npm result missing/);
  assert.match(validate({...base, vitest: null}).join('\n'), /Vitest result missing/);
  const partial = structuredClone(base);
  delete partial.jestExpo.runs['before-all'];
  assert.match(validate(partial).join('\n'), /Jest\/Expo result is partial/);
  const failed = structuredClone(base);
  failed.standalone.checks['installed-parallel'].status = 1;
  assert.match(validate(failed).join('\n'), /standalone installed-parallel check failed/);
  for (const [breakLifecycle, expected] of selfCheckLifecycleFailures) {
    const broken = structuredClone(base);
    breakLifecycle(broken.lifecycle);
    assert.match(validate(broken).join('\n'), expected);
  }
  for (const [broken, failure] of brokenReleaseNpmCases) {
    assert.match(validate({...base, npm: broken(base.npm)}).join('\n'), failure);
  }
  const wrongArchive = structuredClone(base);
  wrongArchive.jestExpo.cli.tarballSha256 = 'changed';
  assert.match(validate(wrongArchive, {}, null, artifacts).join('\n'), /Jest\/Expo tarball hash differs/);
  assert.match(validate({...base, repeat: null}).join('\n'), /repeat pack result missing/);
  assert.match(validate({...base, repeat: {...repeat, runs: [repeat.runs[0]]}}).join('\n'), /repeat pack reproducibility proof failed/);
  assert.match(validate({...base, repeat: {...repeat, runs: undefined}}).join('\n'), /repeat pack reproducibility proof failed/);
  assert.match(validate({...base, repeat: {...repeat, sourceCommit: '0'.repeat(40)}}).join('\n'), /repeat pack reproducibility proof failed/);
  const missingProvenance = structuredClone(base);
  delete missingProvenance.preflight.provenance;
  assert.match(validate({...missingProvenance, repeat: {...repeat, sourceCommit: '0'.repeat(40)}}).join('\n'), /repeat pack reproducibility proof failed/);
  const missingEnvironment = structuredClone(base);
  delete missingEnvironment.preflight.environment.node.version;
  assert.match(validate({...missingEnvironment, repeat}).join('\n'), /repeat pack reproducibility proof failed/);
  const contradictoryCompiler = {...base, repeat: {...repeat, toolchain: {...repeat.toolchain, rustc: 'rustc 0.0.0'}}};
  assert.match(validate(contradictoryCompiler).join('\n'), /repeat pack reproducibility proof failed/);
  const contradictoryBuild = {...base, repeat, npm: {...base.npm, build: {...base.npm.build, rust: 'rustc 0.0.0'}}};
  assert.match(validate(contradictoryBuild).join('\n'), /repeat pack reproducibility proof failed/);
  assert.match(validate({...base, repeat, packed: {...base.packed, binary: '0'.repeat(64)}}).join('\n'), /repeat pack reproducibility proof failed/);
  assert.match(validate({...base, repeat}, {}, null, {tarball: {sha256: '0'.repeat(64), bytes: 2}, standalone: {sha256: archiveHash, bytes: 2}}).join('\n'), /repeat pack reproducibility proof failed/);
  console.log('macOS package summary self-check passed');
}

if (selfCheck) {
  selfCheckSummary();
} else {
  const directory = resolve(process.argv[2]);
  const parseErrors = {};
  const read = name => {
    const path = join(directory, name);
    if (!existsSync(path)) return null;
    try {
      return JSON.parse(readFileSync(path, 'utf8'));
    } catch (error) {
      parseErrors[name] = error.message;
      return null;
    }
  };
  const preflight = read('preflight.json');
  const packed = read('package-result.json');
  const npm = read('npm-package.json');
  const publicExamples = read('public-consumer-examples.json');
  const standalone = read('standalone.json');
  const jestExpo = read('jest-expo-check.json');
  const vitest = read('vitest-check.json');
  const build = read('BUILD.json');
  const lifecycle = read('lifecycle.json');
  const repeat = read('repeat-pack.json');
  const artifacts = {};
  for (const [key, name] of [['tarball', `seshat-macos-${preflight?.candidate?.cpu ?? 'unknown'}.tgz`], ['standalone', `seshat-macos-${preflight?.candidate?.cpu ?? 'unknown'}-standalone.tar.gz`]]) {
    const path = join(directory, name);
    if (existsSync(path) && statSync(path).isFile()) artifacts[key] = {file: name, sha256: hashFile(path), bytes: statSync(path).size};
  }
  const releaseCpu = preflight?.candidate?.cpu ?? 'unknown';
  for (const [key, name] of [['entry', 'seshat-entry.tgz'], ['releaseNative', `seshat-darwin-${releaseCpu}-release.tgz`]]) {
    const path = join(directory, name);
    if (existsSync(path) && statSync(path).isFile()) artifacts[key] = {file: name, sha256: hashFile(path), bytes: statSync(path).size};
  }
  const retainedBuild = artifacts.tarball?.file
    ? readArchiveBuild(join(directory, artifacts.tarball.file)) : null;
  const failures = validate({preflight, packed, build, npm, standalone, jestExpo, vitest, lifecycle, repeat, publicExamples}, parseErrors, directory, artifacts);
  const cpu = preflight?.candidate?.cpu ?? 'unknown';
  const buildPath = join(directory, 'BUILD.json');
  const buildArtifact = build && existsSync(buildPath) ? {
    file: 'BUILD.json', sha256: sha256(readFileSync(buildPath)), bytes: statSync(buildPath).size,
  } : null;
  const portablePackage = packed && artifacts.tarball && artifacts.standalone && {...packed,
    tarball: `seshat-macos-${cpu}.tgz`,
    proofBinary: null,
    tarballSha256: artifacts.tarball.sha256,
    standalone: {...packed.standalone, path: `seshat-macos-${cpu}-standalone.tar.gz`, sha256: artifacts.standalone.sha256, bytes: artifacts.standalone.bytes},
  };
  const summary = {
    schemaVersion: 1,
    kind: `seshat-macos-${cpu}-package-proof`,
    sourceCommit: process.env.GITHUB_SHA ?? preflight?.provenance?.sourceCommit ?? null,
    testedCommit: process.env.GITHUB_SHA ?? preflight?.provenance?.sourceCommit ?? null,
    pullRequestHead: preflight?.provenance?.pullRequestHead ?? null,
    runner: preflight?.candidate?.runner ?? null,
    os: preflight?.candidate?.os ?? 'macOS 15',
    osVersion: preflight?.environment?.os?.productVersion ?? null,
    architecture: cpu,
    node: '24.20.0',
    rust: '1.98.1',
    deploymentTarget: preflight?.environment?.deploymentTarget ?? null,
    sdk: preflight?.environment?.toolchain?.sdk?.version ?? null,
    clang: preflight?.environment?.toolchain?.clang?.version ?? null,
    preflight: preflight ? {environment: preflight.environment, validation: preflight.validation, provenance: preflight.provenance} : null,
    artifacts: packed ? {
      build: buildArtifact,
      npmTarball: artifacts.tarball ?? null,
      entryArchive: artifacts.entry ?? null,
      releaseNativeArchive: artifacts.releaseNative ?? null,
      standalone: artifacts.standalone ?? null,
      binary: {sha256: packed.binary, bytes: packed.binaryBytes},
    } : null,
    npm: npm ? {build: npm.build, tarballSha256: packed?.tarballSha256 ?? null, cliScenarios: cliScenarios(npm), checks: statuses(npm), entryArchive: npm.entryArchive, nativeArchive: npm.nativeArchive} : null,
    publicExamples: publicExamples ? {cli: publicExamples.cli, examples: publicExamples.examples, thresholds: publicExamples.thresholds, validation: publicExamples.validation} : null,
    standalone: standalone ? {build: standalone.build, archiveSha256: standalone.archiveSha256, archiveBytes: standalone.archiveBytes, cliScenarios: standalone.cliScenarios, checks: statuses(standalone)} : null,
    runners: {
      jestExpo: jestExpo ? {environment: jestExpo.environment, cli: jestExpo.cli, dependencies: jestExpo.dependencies, noConsumingRust: jestExpo.noConsumingRust, checks: jestExpo.checks, originalsPreserved: jestExpo.originalsPreserved} : null,
      vitest: vitest ? {environment: vitest.environment, cli: vitest.cli, dependencies: vitest.dependencies, noConsumingRust: vitest.noConsumingRust, checks: vitest.checks, originalsPreserved: vitest.originalsPreserved} : null,
    },
    lifecycle: lifecycle ? {cases: Object.keys(lifecycle).filter(name => name !== 'completed').length, completed: lifecycle.completed === true, passed: failuresOf(fail => validateLifecycle(lifecycle, fail)).length === 0} : null,
    repeatPack: repeat ? {
      sourceCommit: repeat.sourceCommit,
      host: repeat.host,
      toolchain: repeat.toolchain,
      input: repeat.input,
      runs: repeat.runs,
      comparisons: repeat.comparisons,
      validation: repeat.validation,
    } : null,
    validation: {package: Boolean(packed && portablePackage), npm: Boolean(npm), publicExamples: Boolean(publicExamples), standalone: Boolean(standalone), jestExpo: Boolean(jestExpo), vitest: Boolean(vitest), lifecycle: Boolean(lifecycle), repeatPack: Boolean(repeat && repeatPassed(repeat, {
      sourceCommit: preflight?.provenance?.sourceCommit,
      expectedTarget: preflight?.candidate?.target,
      expectedPlatform: preflight?.environment?.platform, expectedArch: preflight?.environment?.architecture?.node,
      expectedMachine: preflight?.environment?.architecture?.unameMachine, inputMode: '--native-macos',
      expectedToolchain: {
        node: preflight?.environment?.node?.version, npm: preflight?.environment?.npm?.version,
        rustc: preflight?.environment?.toolchain?.rust?.rustc?.version,
        cargo: preflight?.environment?.toolchain?.rust?.cargo?.version,
      },
      packed, build, npm, standalone, artifacts, requireArtifacts: true, retainedBuild,
    })), passed: failures.length === 0, failures},
    limits: 'Native macOS 15 proof on the selected GitHub-hosted CPU runner. It does not establish support for older macOS versions, Rosetta execution, the other CPU architecture, signing, notarization or public release distribution.',
  };
  writeFileSync(join(directory, 'summary.json'), JSON.stringify(summary, null, 2) + '\n');
  if (portablePackage) writeFileSync(join(directory, 'package-result.json'), JSON.stringify(portablePackage, null, 2) + '\n');
  if (failures.length) {
    console.error(failures.join('\n'));
    process.exitCode = 1;
  } else {
    console.log(`Wrote ${join(directory, 'summary.json')}`);
  }
}
