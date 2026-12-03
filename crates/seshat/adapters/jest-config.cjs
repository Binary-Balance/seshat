// Resolve the environment before Jest replaces it with Seshat's evidence adapter.
const { spawnSync } = require("node:child_process");
const { createRequire } = require("node:module");
const { join } = require("node:path");
const { realpathSync: realpath } = require("node:fs");
const {
  executingVersions,
  packageVersionAtPath,
  selectedPackageVersion,
} = require("./jest-reporter.cjs");
// Seshat writes this beside the adapters; it also holds the versions Rust checks.
const supported = require("./supported-versions.json");

// npm and other Node wrappers inherit the preload; discovery belongs to Jest itself.
if (
  !process.env.SESHAT_JEST_ENVIRONMENT &&
  executingVersions(process.argv[1], []).jest
) {
  const started = performance.now();
  const adapter = realpath(join(__dirname, "jest-expo-environment.cjs"));
  const args = process.argv.slice(1);
  let replaced = 0;
  const original = [];
  for (let index = 0; index < args.length; index++) {
    const argument = args[index];
    const match = /^(--env|--testEnvironment)(?:=(.*))?$/.exec(argument);
    if (match) {
      const value = match[2] ?? args[++index];
      if (realpath(value) !== adapter)
        throw Error("Seshat requires its Jest environment override");
      replaced++;
      // Keep the option boundary: --reporters can otherwise consume later test paths.
      original.push("--showConfig");
    } else original.push(argument);
  }
  if (replaced !== 1)
    throw Error("Seshat requires exactly one Jest environment override");
  const env = { ...process.env };
  delete env.NODE_OPTIONS;
  const result = spawnSync(process.execPath, original, {
    cwd: process.cwd(),
    env,
    encoding: "utf8",
    timeout: 15000,
    maxBuffer: 1024 * 1024,
  });
  if (result.error || result.status !== 0)
    throw Error(
      `Seshat could not resolve Jest configuration: ${result.error?.message ?? result.stderr}`,
    );
  let resolved;
  try {
    resolved = JSON.parse(result.stdout);
  } catch {
    throw Error("Seshat received invalid Jest configuration");
  }
  if (resolved.version !== supported.jest || resolved.configs?.length !== 1)
    throw Error(`Seshat supports one Jest ${supported.jest} project`);
  const config = resolved.configs[0];
  if (
    packageVersionAtPath(config.runner, "jest-runner") !== supported.jest ||
    packageVersionAtPath(config.testRunner, "jest-circus") !== supported.jest
  )
    throw Error(`Seshat requires Jest runner and Circus ${supported.jest}`);
  const expo = selectedPackageVersion([{ config }], "jest-expo");
  let environment;
  if (expo) {
    const projectRequire = createRequire(join(process.cwd(), "package.json"));
    const preset = projectRequire("jest-expo/jest-preset");
    if (
      !supported.jestExpo.includes(expo) ||
      realpath(config.testEnvironment) !==
        realpath(projectRequire.resolve(preset.testEnvironment))
    )
      throw Error("Seshat requires the verified Expo environment");
    environment = { kind: "expo", path: config.testEnvironment };
  } else {
    const name = ["jest-environment-node", "jest-environment-jsdom"].find(
      (name) =>
        packageVersionAtPath(config.testEnvironment, name) === supported.jest,
    );
    if (!name)
      throw Error(
        `Seshat supports jest-environment-node or jest-environment-jsdom ${supported.jest}`,
      );
    if (resolved.globalConfig.coverageProvider !== "babel")
      throw Error("Seshat plain Jest requires Babel coverage");
    if (
      !config.transform?.length ||
      config.transform.some(
        ([, path]) =>
          packageVersionAtPath(path, "babel-jest") !== supported.jest,
      )
    )
      throw Error(`Seshat plain Jest requires babel-jest ${supported.jest}`);
    environment = {
      kind: "plain",
      name,
      version: supported.jest,
      path: config.testEnvironment,
    };
  }
  process.env.SESHAT_JEST_ENVIRONMENT = JSON.stringify(environment);
  process.env.SESHAT_JEST_CONFIG_MS = String(performance.now() - started);
}
