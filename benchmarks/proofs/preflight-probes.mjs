// Tool probes shared by the host preflights.
import { spawnSync } from "node:child_process";

export function firstLine(value) {
  return (
    String(value ?? "")
      .trim()
      .split(/\r?\n/, 1)[0] || null
  );
}

export function probe(command, args = ["--version"]) {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    maxBuffer: 128 * 1024,
  });
  const text = `${result.stdout ?? ""}${result.stderr ?? ""}`.trim();
  return {
    available: result.status === 0 && Boolean(text),
    version: firstLine(text),
    text,
    status: result.status ?? null,
    error: result.error?.code ?? null,
  };
}

export function publicProbe(result) {
  return { available: result.available, version: result.version };
}
