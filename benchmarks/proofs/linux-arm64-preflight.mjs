import { linuxPreflight, runPreflight } from "./unix-preflight.mjs";

runPreflight(
  linuxPreflight({
    name: "linux-arm64",
    label: "Linux ARM64",
    runner: "ubuntu-22.04-arm",
    architecture: "arm64",
    unameMachine: "aarch64",
    rustHost: "aarch64-unknown-linux-gnu",
  }),
);
