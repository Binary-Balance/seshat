import js from "@eslint/js";
import { defineConfig, includeIgnoreFile } from "eslint/config";
import globals from "globals";
import { fileURLToPath } from "node:url";

// check.mjs runs ESLint from the repository root, so file patterns are
// relative to it. ESLint's defaults already parse .cjs files as CommonJS and
// .mjs and .js files as modules.
const repository = fileURLToPath(new URL("../..", import.meta.url));
const browserSetup = "crates/seshat/adapters/vitest-browser-setup.mjs";

export default defineConfig([
  // Prettier reads the same two files, so both tools check the same files.
  includeIgnoreFile(`${repository}.gitignore`),
  includeIgnoreFile(`${repository}.prettierignore`),
  js.configs.recommended,
  // ({id, ...row}) => row omits properties on purpose.
  { rules: { "no-unused-vars": ["error", { ignoreRestSiblings: true }] } },
  {
    files: ["**/*.{js,mjs}"],
    ignores: [browserSetup],
    languageOptions: { globals: globals.nodeBuiltin },
  },
  { files: ["**/*.cjs"], languageOptions: { globals: globals.node } },
  // Runs in the browser page, not in Node.
  { files: [browserSetup], languageOptions: { globals: globals.browser } },
]);
