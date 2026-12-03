import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { installTarball } from "./diagnostics-overhead.mjs";

for (const nativeOnly of [true, false]) {
  test(
    `installs a ${nativeOnly ? "native-only" : "combined"} archive and records its package`,
    {
      skip:
        process.platform === "win32" &&
        "fixture executable requires a Unix shebang",
    },
    (t) => {
      const root = fs.mkdtempSync(
        join(tmpdir(), "seshat-diagnostics-install-"),
      );
      t.after(() => fs.rmSync(root, { recursive: true, force: true }));
      const stage = join(root, "package");
      fs.mkdirSync(join(stage, "bin"), { recursive: true });
      const name = nativeOnly
        ? `@binary-balance/seshat-${process.platform}-${process.arch}`
        : "@binary-balance/seshat";
      const manifest = {
        name,
        version: "0.0.0-fixture",
        os: [process.platform],
        cpu: [process.arch],
        ...(nativeOnly ? {} : { bin: { seshat: "bin/seshat" } }),
      };
      fs.writeFileSync(join(stage, "package.json"), JSON.stringify(manifest));
      const buildMetadata = {
        package: name,
        dependencies: [{ name: "fixture", version: "1.0.0" }],
      };
      fs.writeFileSync(
        join(stage, "BUILD.json"),
        JSON.stringify(buildMetadata),
      );
      const executableBytes =
        '#!/usr/bin/env node\nconsole.log("seshat 0.0.0-fixture");\n';
      fs.writeFileSync(join(stage, "bin/seshat"), executableBytes, {
        mode: 0o755,
      });
      const tarball = join(root, "fixture.tgz");
      execFileSync("tar", ["-czf", tarball, "-C", root, "package"]);

      const installed = installTarball(
        "baseline",
        tarball,
        join(root, "install"),
      );
      const consumer = join(installed.root, "consumer");
      assert.equal(
        fs.existsSync(join(consumer, "node_modules/@binary-balance/seshat")),
        !nativeOnly,
      );
      assert.equal(
        fs.existsSync(join(consumer, "node_modules/.bin/seshat")),
        !nativeOnly,
      );
      assert.equal(
        installed.executable,
        fs.realpathSync(join(consumer, "node_modules", name, "bin/seshat")),
      );
      assert.equal(installed.artifact.version, "seshat 0.0.0-fixture");
      assert.deepEqual(installed.artifact.package, manifest);
      assert.deepEqual(
        installed.artifact.buildMetadata.metadata,
        buildMetadata,
      );
      assert.equal(installed.artifact.buildMetadata.cargoDependencies.count, 1);
      assert.equal(
        installed.artifact.installedBinary.sha256,
        createHash("sha256").update(executableBytes).digest("hex"),
      );
    },
  );
}
