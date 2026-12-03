// Run every check a contributor can run locally: `node check.mjs [rust|js]`.
// The Linux x64 package workflow runs it too. A script rather than a root
// package.json, which would change npm's prefix and Node's module type lookup
// for projects that proofs generate under work/.
import {spawnSync} from 'node:child_process';
import {dirname} from 'node:path';
import {fileURLToPath} from 'node:url';

const manifest = ['--manifest-path', 'crates/seshat/Cargo.toml'];
const checks = {
  rust: [
    ['cargo', 'fmt', '--all', ...manifest, '--', '--check'],
    ['cargo', 'clippy', '--locked', '--all-targets', ...manifest, '--', '-D', 'warnings'],
    ['cargo', 'test', '--locked', ...manifest],
  ],
  // Patterns pick up new test files; each file runs in its own process.
  js: [[process.execPath, '--test', 'benchmarks/proofs/*.test.{mjs,cjs}', 'packaging/*.test.{mjs,cjs}']],
};

const selected = process.argv.slice(2);
for (const name of selected) {
  if (!Object.hasOwn(checks, name)) throw new Error(`usage: node check.mjs [${Object.keys(checks).join('|')}]`);
}
const commands = (selected.length ? selected : Object.keys(checks)).flatMap(name => checks[name]);
for (const [command, ...args] of commands) {
  console.log(`> ${[command, ...args].join(' ')}`);
  const result = spawnSync(command, args, {cwd: dirname(fileURLToPath(import.meta.url)), stdio: 'inherit'});
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
