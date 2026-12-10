import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { isAbsolute } from "node:path";

function fileCoverage(modules, context, identitiesComplete, reason) {
  const fallback = { version: 1, complete: false, files: [] };
  try {
    const paths = JSON.parse(readFileSync(process.env.SESHAT_SOURCES, "utf8"));
    const coverage = context.config.coverage;
    if (
      !identitiesComplete ||
      !modules.length ||
      reason === "interrupted" ||
      context.version.split(".")[0] !== "5" ||
      new Set(modules.map((module) => module.project)).size !== 1 ||
      !Array.isArray(paths) ||
      !paths.every((path) => typeof path === "string" && isAbsolute(path)) ||
      new Set(paths).size !== paths.length ||
      coverage?.enabled !== true ||
      coverage.provider !== "istanbul" ||
      coverage.instrumenter ||
      coverage.customProviderModule ||
      coverage.autoAttachSubprocess ||
      coverage.ignoreClassMethods?.length
    )
      return fallback;
    paths.sort();
    // Compared once per test file: scanning the list for each entry grows
    // with files times sources.
    const candidates = JSON.stringify(paths),
      known = new Set(paths);
    const files = [];
    for (const module of modules) {
      const config = module.project.config,
        evidence = module.meta().seshatFileCoverage;
      if (
        config.isolate !== true ||
        !["forks", "threads"].includes(config.pool) ||
        config.browser?.enabled ||
        config.coverage?.instrumenter ||
        config.coverage?.ignoreClassMethods?.length ||
        !evidence ||
        evidence.executionId !== process.env.SESHAT_EXECUTION_ID ||
        evidence.file !== module.moduleId ||
        evidence.complete !== true ||
        JSON.stringify(evidence.candidates) !== candidates ||
        !Array.isArray(evidence.sources)
      )
        return fallback;
      const seen = new Set();
      for (const source of evidence.sources) {
        if (
          !known.has(source.path) ||
          seen.has(source.path) ||
          typeof source.hit !== "boolean" ||
          typeof source.static !== "boolean"
        )
          return fallback;
        seen.add(source.path);
      }
      files.push({
        file: module.moduleId,
        // A source the file loaded but never ran decides nothing, and
        // listing each one grows with test files times sources.
        sources: evidence.sources
          .filter((source) => source.hit || source.static)
          .sort((a, b) => compare(a.path, b.path)),
      });
    }
    return {
      version: 1,
      complete: true,
      files: files.sort((a, b) => compare(a.file, b.file)),
    };
  } catch {
    return fallback;
  }
}

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

function resolvedMaxWorkers(modules) {
  const projects = [
    ...new Set(modules.map((module) => module.project).filter(Boolean)),
  ];
  const values = projects.map((project) => project.config?.maxWorkers);
  if (
    !values.length ||
    values.some((value) => !Number.isSafeInteger(value) || value < 1)
  )
    return undefined;
  return values.every((value) => value === values[0]) ? values[0] : undefined;
}

// Vitest's browser client can miss its ready signal after a failed first
// websocket attempt, in the page or in a test file's frame, and the job then
// waits with no test file running (vitest-dev/vitest#10166). This file exists
// while a browser run has no test file in progress (in any project, as a Node
// project's file can run alongside), so a job stopped with it present was
// waiting on Vitest, not on the code. Vitest queues a file before importing it,
// so a mutant that hangs while loading still removes it. One that hangs in the
// cleanup after a file ends, such as unmounting components, looks like a stall:
// it is retried and never counted, so a kill can be missed but not invented.
const waiting = () => `${process.env.SESHAT_RECEIPT}.browser-waiting`;

export default class EvidenceReporter {
  onInit(context) {
    this.context = context;
    this.running = 0;
    this.started = false;
  }
  onTestRunStart(specifications) {
    this.browser = specifications.some(
      (spec) => spec.project.config.browser.enabled,
    );
    if (this.browser) writeFileSync(waiting(), "");
  }
  onTestModuleQueued(module) {
    if (!this.browser) return;
    if (module.project.config.browser.enabled) this.started = true;
    if (this.running++ === 0) rmSync(waiting(), { force: true });
  }
  onTestModuleEnd() {
    if (this.browser && --this.running === 0) writeFileSync(waiting(), "");
  }
  onTestRunEnd(modules, unhandled, reason) {
    // A run that ended was not left waiting, unless no browser test file ever
    // reached the page, as when Vitest's own connectTimeout ends it.
    if (this.started) rmSync(waiting(), { force: true });
    let passed = 0,
      failed = 0,
      errors = unhandled.length,
      timeouts = 0;
    // Each test file's executed test names.
    const tests = new Map();
    let identitiesComplete = true,
      adapterError;
    const browserVersions = new Map();
    const inspect = (items) => {
      // Verified Vitest 5 diagnostic. Unknown errors never become timeouts by exit code.
      timeouts += items.filter((e) =>
        /^(Test|Hook) timed out in \d+ms(?:\.| while waiting for )/.test(
          e.message ?? "",
        ),
      ).length;
    };
    inspect(unhandled);
    for (const module of modules) {
      const file = module.moduleId;
      const validFile = typeof file === "string" && isAbsolute(file);
      if (!validFile || tests.has(file)) identitiesComplete = false;
      else tests.set(file, []);
      for (const suite of [module, ...module.children.allSuites()]) {
        errors += suite.errors().length;
        inspect(suite.errors());
        // The browser setup file's own failure, which Vitest wraps as the cause of a
        // file import error. Command output is cut to 1,000 characters per stream,
        // which Vite's warnings can fill, so keep the message here.
        adapterError ??= suite
          .errors()
          .flatMap((e) => [e.message, e.cause?.message])
          .find((message) =>
            message?.startsWith?.("Seshat cannot record evidence"),
          );
      }
      for (const test of module.children.allTests()) {
        const result = test.result(),
          details = test.meta().seshat;
        const issues = result.errors ?? [];
        inspect(issues);
        if (
          details?.executionId === process.env.SESHAT_EXECUTION_ID &&
          details.entered === true &&
          ["passed", "failed"].includes(result.state)
        ) {
          const id = test.fullName;
          if (
            !validFile ||
            typeof id !== "string" ||
            !id.length ||
            test.module.moduleId !== file
          )
            identitiesComplete = false;
          else tests.get(file).push(id);
        }
        // Browser evidence comes from the page, so accept only the exact values the
        // adapters write. A partial or mistyped record is an error, never a default.
        const valid =
          details?.executionId === process.env.SESHAT_EXECUTION_ID &&
          details.entered === true &&
          details.unsupported === false &&
          details.beforeCleanup ===
            JSON.stringify(issues.map((e) => [e.name, e.message, e.stack]));
        // The version is only recorded, never checked, so a malformed one is recorded
        // as unknown rather than failing the run.
        if (valid && typeof details.browserVersion === "string")
          browserVersions.set(test.project, details.browserVersion);
        if (
          !valid ||
          test.diagnostic()?.retryCount ||
          test.diagnostic()?.repeatCount
        ) {
          errors++;
          continue;
        }
        if (result.state === "passed" && issues.length === 0) passed++;
        else if (result.state === "failed" && issues.length > 0) failed++;
        else errors++;
      }
    }
    const maxWorkers = resolvedMaxWorkers(modules);
    // One entry per browser project, as Vitest makes one per browser instance.
    // Seshat decides which setups it supports; Node-mode receipts have none.
    // defaultLaunch: Playwright starts its own browser build with a fresh profile,
    // as in the proof, not stock Chrome, a persistent profile or a remote browser.
    const browser = this.context.projects
      .filter((project) => project.config.browser.enabled)
      .map((project) => {
        const options = project.config.browser.provider?.options ?? {};
        return {
          provider: project.config.browser.provider?.name ?? null,
          name: project.config.browser.name ?? null,
          version: browserVersions.get(project) ?? null,
          isolate: project.config.isolate,
          headless: project.config.browser.headless,
          defaultLaunch: !(
            options.launchOptions?.channel ||
            options.launchOptions?.executablePath ||
            options.persistentContext ||
            options.connectOptions
          ),
        };
      });
    if (process.env.SESHAT_TEST_SELECTION === "1") {
      // The tests each file ran stay out of the receipt: a large suite's list
      // must not make the verdict unreadable. Failing to write it only turns
      // selection off.
      try {
        writeFileSync(
          `${process.env.SESHAT_RECEIPT}.test-evidence`,
          JSON.stringify({
            version: 1,
            executionId: process.env.SESHAT_EXECUTION_ID,
            files: [...tests.keys()]
              .sort()
              .map((file) => ({ file, tests: tests.get(file).sort() })),
            ...(process.env.SESHAT_COVERAGE_REPORT
              ? {
                  fileCoverage: fileCoverage(
                    modules,
                    this.context,
                    identitiesComplete && errors === 0 && timeouts === 0,
                    reason,
                  ),
                }
              : {}),
          }),
          { flag: "wx" },
        );
      } catch {
        /* Optional test evidence must not change the verdict. */
      }
    }
    writeFileSync(
      process.env.SESHAT_RECEIPT,
      JSON.stringify({
        version: 1,
        executionId: process.env.SESHAT_EXECUTION_ID,
        runner: "vitest",
        vitest: this.context.version,
        actual: { vitest: this.context.version },
        maxWorkers,
        node: process.versions.node,
        complete: modules.length > 0 && reason !== "interrupted",
        passed,
        failed,
        errors,
        timeouts,
        ...(adapterError ? { adapterError } : {}),
        ...(browser.length ? { browser } : {}),
      }),
      { flag: "wx" },
    );
  }
}
