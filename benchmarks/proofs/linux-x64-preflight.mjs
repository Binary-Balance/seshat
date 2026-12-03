import { linuxPreflight, runPreflight } from "./unix-preflight.mjs";

runPreflight(
  linuxPreflight({
    name: "linux-x64",
    label: "Linux x64",
    runner: "ubuntu-22.04",
    architecture: "x64",
    unameMachine: "x86_64",
    rustHost: "x86_64-unknown-linux-gnu",
    kernelFloor: { major: 6, minor: 8 },
    floorCandidate: {
      minimumUserspace: "Debian 11 / glibc 2.31",
      kernelFloor: "6.8 family",
    },
    selfCheck: {
      environment: {
        kernel: { release: "6.8.0-test", meetsCandidateFloor: true },
      },
      failures: [
        [
          (report) => {
            report.environment.kernel.release = "6.7.0-test";
            report.environment.kernel.meetsCandidateFloor = false;
          },
          "kernel",
        ],
      ],
    },
  }),
);
