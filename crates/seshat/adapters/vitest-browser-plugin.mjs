// Vitest browser mode ignores `test.runner` (#159), so this plugin adds the
// evidence setup file to the page instead. The page has no process.env, so the
// job identity travels through `provide`.
import { fileURLToPath } from "node:url";
import childProcess from "node:child_process";
import { errorMonitor } from "node:events";
import { writeFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { createServer } from "node:net";

const setup = fileURLToPath(
  new URL("./vitest-browser-setup.mjs", import.meta.url),
);
let tracking = false;

function trackDetachedProcesses() {
  if (tracking || process.platform === "win32" || !process.env.SESHAT_RECEIPT)
    return;
  tracking = true;
  const pids = [],
    spawn = childProcess.spawn;
  const record = () =>
    writeFileSync(
      process.env.SESHAT_RECEIPT + ".browser-processes",
      JSON.stringify(pids),
    );
  record();
  // Playwright detaches Unix browsers; they can still write profiles after Vitest dies.
  childProcess.spawn = (...args) => {
    const child = spawn(...args),
      options = Array.isArray(args[1]) ? args[2] : args[1];
    if (options?.detached && child.pid) {
      pids.push(child.pid);
      record();
    }
    return child;
  };
  syncBuiltinESMExports();
}

// Vitest's browser server has a fixed default port, 63315, and Vite only moves
// on from a port that is in use. Windows reserves port ranges that differ from
// machine to machine and refuses them with EACCES, the likely cause of #366.
// So ask the operating system for a free port. Port 0 would not do: Vitest
// replaces it with its default.
// shortcut: another process can take the port before Vitest binds it, and Vite
// then tries the next one, which may be reserved; hold the port open if seen.
const freePort = (host) =>
  new Promise((resolve) => {
    const probe = createServer();
    // No port is no worse than before: Vitest then uses its default.
    probe.once("error", () => resolve(undefined));
    probe.listen(0, host, () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });

export default {
  name: "seshat-vitest-browser",
  config: async (config) => {
    const browser = config.test?.browser?.enabled;
    if (browser) trackDetachedProcesses();
    // Vitest has already merged its command-line options into this config.
    const api = config.test?.api;
    // Vitest replaces a port of 0 with its default, so 0 is not a choice.
    const chosen = typeof api === "number" ? api : api?.port;
    const port =
      browser && !chosen ? await freePort(api?.host ?? "localhost") : undefined;
    return {
      // Seshat's evidence directory is outside the project, where Vite's
      // server.fs.strict refuses to serve files unless allowed.
      server: { fs: { allow: [setup] } },
      test: {
        setupFiles: [setup],
        provide: { seshatExecutionId: process.env.SESHAT_EXECUTION_ID },
        ...(port ? { api: { port } } : {}),
      },
    };
  },
  // Vitest prints only "listen EACCES" and the address, in output Seshat cuts
  // short, so say what it means here. The monitor only watches: an ordinary
  // listener would also swallow every later server error.
  configureServer(server) {
    server.httpServer?.on(errorMonitor, (error) => {
      if (error.code !== "EACCES" || error.syscall !== "listen") return;
      const family = String(error.address).includes(":") ? "ipv6" : "ipv4";
      console.error(
        `Seshat: Vitest could not listen on port ${error.port}: the operating system refused it (EACCES).` +
          (process.platform === "win32"
            ? ` Windows has probably reserved the port; \`netsh int ${family} show excludedportrange protocol=tcp\` lists the reserved ranges.`
            : "") +
          " Set `test.api.port` in the Vitest config to a port the system allows.",
      );
    });
  },
  // Seshat passes the plugin to every Vitest job, so a config shared with Node
  // mode loads it there too. Only browser projects get the version, which tells
  // the setup file to wrap the runner and lets it name the version on failure.
  configureVitest: ({ vitest, project }) => {
    if (project.config.browser.enabled)
      project.provide("seshatBrowserVitest", vitest.version);
  },
};
