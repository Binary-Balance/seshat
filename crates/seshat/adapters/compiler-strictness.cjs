const fs = require("node:fs");
const path = require("node:path");

const [contextPath, receipt] = process.argv.slice(2);
const context = JSON.parse(fs.readFileSync(contextPath, "utf8"));
const diagnosticText = (error) =>
  String(error.message)
    .slice(0, 4000)
    .split(context.root)
    .join("<captured-project>");
let result = {
  state: "unknown",
  compilerVersion: null,
  config: null,
  configSource: null,
  options: null,
  disabled: null,
  unsupported: [],
  enabledBypassOptions: null,
  error: null,
};

// The only command lines the helper stands in for: --noEmit and a project
// argument, as written. tsc validates, writes or exits under other options
// (a locale it rejects is TS6048), so any other argument is left to tsc,
// including one this TypeScript does not know or parses differently.
function plainCommandLine(args) {
  for (let index = 0; index < args.length; index++) {
    if (args[index] === "--project" || args[index] === "-p") index++;
    else if (args[index] !== "--noEmit") return false;
  }
  return true;
}

// Options a tsconfig can set under which tsc does work this program never
// attempts, even with noEmit: it writes build information for an incremental
// or composite project (TS5033), writes trace files, or watches and never
// exits (TypeScript 5.0 accepts watch in a tsconfig).
const tscOnlyWork = [
  "incremental",
  "composite",
  "tsBuildInfoFile",
  "generateTrace",
  "watch",
];
// An existing file outside the captured project was kept from TypeScript.
// tsc reads it, so its program can differ from the one checked here.
let withheldFile = false;

function withhold(ts, filename) {
  withheldFile ||= ts.sys.fileExists(filename);
  return false;
}

function isInside(directory, filename) {
  const relative = path.relative(directory, path.resolve(filename));
  return (
    relative !== ".." &&
    !relative.startsWith(`..${path.sep}`) &&
    !path.isAbsolute(relative)
  );
}

// Records the compiler and its effective strictness options in result as it
// goes, so a failure leaves what was learnt before it.
function readStrictness() {
  const script = fs.realpathSync(path.resolve(context.compiler));
  const packageRoot = path.dirname(path.dirname(script));
  const packageJson = JSON.parse(
    fs.readFileSync(path.join(packageRoot, "package.json"), "utf8"),
  );
  if (packageJson.name !== "typescript")
    throw new Error("compiler command is not the installed TypeScript package");
  const ts = require(path.join(packageRoot, "lib", "typescript.js"));
  result.compilerVersion = ts.version;
  if (
    !Array.isArray(ts.optionDeclarations) ||
    typeof ts.getStrictOptionValue !== "function"
  ) {
    throw new Error(
      "installed TypeScript does not expose strictness option metadata",
    );
  }
  const diagnostics = [];
  const captured = (filename) =>
    isInside(context.root, filename) || withhold(ts, filename);
  const fileExists = (filename) =>
    captured(filename) && ts.sys.fileExists(filename);
  const readFile = (filename) =>
    captured(filename) ? ts.sys.readFile(filename) : undefined;
  const parsed = ts.parseCommandLine(context.args, readFile);
  let fileNames = parsed.fileNames;
  let projectReferences;
  diagnostics.push(...parsed.errors);
  if (parsed.options.watch || parsed.options.build)
    throw new Error(
      "watch and build commands are not supported for strictness reporting",
    );
  let config;
  if (parsed.options.project) {
    if (parsed.fileNames.length)
      throw new Error("project cannot be combined with source file arguments");
    // tsc tests the argument as written. Resolving it first would drop a
    // separator after a file name, which tsc rejects (TS5058).
    config = parsed.options.project;
    if (ts.sys.directoryExists(config))
      config = path.join(config, "tsconfig.json");
    if (!ts.sys.fileExists(config))
      throw new Error(`project configuration ${config} does not exist`);
    config = path.resolve(config);
    result.configSource = "project";
  } else if (!parsed.fileNames.length) {
    config = ts.findConfigFile(process.cwd(), fileExists);
    if (!config)
      throw new Error("no captured tsconfig.json was found from setup cwd");
    result.configSource = "search";
  } else {
    // TS 6 rejects direct files beside a config unless --ignoreConfig is explicit.
    const supportsIgnoreConfig = ts.optionDeclarations.some(
      (option) => option.name === "ignoreConfig",
    );
    if (
      supportsIgnoreConfig &&
      !parsed.options.ignoreConfig &&
      ts.findConfigFile(process.cwd(), fileExists)
    ) {
      throw new Error(
        "direct source arguments require --ignoreConfig when a tsconfig.json is present",
      );
    }
    result.configSource = "command-line";
  }
  let options = parsed.options;
  if (config) {
    result.config = path
      .relative(context.root, config)
      .split(path.sep)
      .join("/");
    if (result.config.startsWith("../") || path.isAbsolute(result.config)) {
      throw new Error("configuration is outside the captured project");
    }
    const host = {
      ...ts.sys,
      fileExists,
      readFile,
      onUnRecoverableConfigFileDiagnostic: (diagnostic) =>
        diagnostics.push(diagnostic),
    };
    const configured = ts.getParsedCommandLineOfConfigFile(
      config,
      options,
      host,
    );
    if (configured) {
      options = configured.options;
      fileNames = configured.fileNames;
      projectReferences = configured.projectReferences;
      // As tsc reports them: with the file's own syntax errors, which
      // configured.errors leaves out.
      diagnostics.push(...ts.getConfigFileParsingDiagnostics(configured));
    }
  }
  if (diagnostics.length) {
    throw new Error(
      diagnostics
        .map((diagnostic) =>
          ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
        )
        .join("\n"),
    );
  }
  const names = new Set([
    "strict",
    ...ts.optionDeclarations
      .filter((option) => option.strictFlag)
      .map((option) => option.name),
    "alwaysStrict",
    "noUncheckedIndexedAccess",
    "exactOptionalPropertyTypes",
    "noImplicitOverride",
    "noPropertyAccessFromIndexSignature",
    "noCheck",
    "skipLibCheck",
  ]);
  const effective = {};
  for (const name of names) {
    const declaration = ts.optionDeclarations.find(
      (option) => option.name === name,
    );
    if (!declaration) {
      effective[name] = null;
      result.unsupported.push(name);
    } else if (ts.computedOptions?.[name]) {
      effective[name] = ts.computedOptions[name].computeValue(options);
    } else if (name === "strict" || declaration.strictFlag) {
      effective[name] = ts.getStrictOptionValue(options, name);
    } else {
      effective[name] = options[name] === true;
    }
    if (effective[name] !== null && typeof effective[name] !== "boolean") {
      throw new Error(
        `installed TypeScript returned an unknown default for ${name}`,
      );
    }
  }
  result.options = effective;
  result.disabled = [...names].filter(
    (name) =>
      !["noCheck", "skipLibCheck"].includes(name) && effective[name] === false,
  );
  result.enabledBypassOptions = ["noCheck", "skipLibCheck"].filter(
    (name) => effective[name] === true,
  );
  result.state = "known";
  return { ts, packageRoot, options, fileNames, projectReferences };
}

// Each captured source's expressions that TypeScript types as any.
function inferredAnySources({
  ts,
  packageRoot,
  options,
  fileNames,
  projectReferences,
}) {
  const major = Number(ts.versionMajorMinor.split(".")[0]);
  if (major < 5 || major >= 7 || typeof ts.isExpressionNode !== "function") {
    throw new Error("inferred any reporting supports TypeScript >=5.0 <7.0");
  }
  if (options.noCheck)
    throw new Error("inferred any reporting requires noCheck to be disabled");
  const host = ts.createCompilerHost(options);
  const readable = (filename) =>
    isInside(context.root, filename) ||
    isInside(packageRoot, filename) ||
    withhold(ts, filename);
  host.readFile = (filename) =>
    readable(filename) ? ts.sys.readFile(filename) : undefined;
  host.fileExists = (filename) =>
    readable(filename) && ts.sys.fileExists(filename);
  host.getSourceFile = (filename, languageVersion, onError) => {
    const text = host.readFile(filename);
    if (text === undefined) {
      onError?.(`cannot read captured compiler input ${filename}`);
      return undefined;
    }
    return ts.createSourceFile(filename, text, languageVersion, true);
  };
  const program = ts.createProgram({
    rootNames: fileNames,
    options,
    projectReferences,
    host,
  });
  const diagnostics = ts.getPreEmitDiagnostics(program);
  const errors = diagnostics.filter(
    (diagnostic) => diagnostic.category === ts.DiagnosticCategory.Error,
  );
  if (errors.length)
    throw new Error(
      errors
        .map((diagnostic) =>
          ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n"),
        )
        .join("\n"),
    );
  // tsc would repeat this check. Only stand in for it under noEmit, where tsc writes no
  // JavaScript or declarations that tests might load, and when tsc could not differ:
  // it fails on a diagnostic of any category, reads files withheld here and does
  // work of its own under some options.
  if (
    plainCommandLine(context.args) &&
    options.noEmit === true &&
    diagnostics.length === 0 &&
    !withheldFile &&
    !tscOnlyWork.some((name) => options[name])
  )
    result.typecheck = "passed";
  const checker = program.getTypeChecker();
  return context.sources.map((filename) => {
    const source = program.getSourceFile(path.resolve(context.root, filename));
    if (!source || source.isDeclarationFile)
      return { path: filename, state: "not-in-program", locations: null };
    const original = fs.readFileSync(source.fileName, "utf8");
    const strippedBom =
      original.startsWith("\uFEFF") && original.slice(1) === source.text;
    if (original !== source.text && !strippedBom)
      throw new Error(
        `compiler source differs from captured UTF-8 in ${filename}`,
      );
    const locations = [];
    const visit = (node) => {
      if (
        node.modifiers?.some(
          (modifier) => modifier.kind === ts.SyntaxKind.DeclareKeyword,
        ) ||
        (ts.isImportEqualsDeclaration(node) && node.isTypeOnly)
      )
        return;
      if (ts.isExpressionWithTypeArguments(node)) {
        const classBase =
          ts.isHeritageClause(node.parent) &&
          node.parent.token === ts.SyntaxKind.ExtendsKeyword &&
          ts.isClassLike(node.parent.parent);
        if (classBase || ts.isExpressionNode(node)) visit(node.expression);
        return;
      }
      if (
        ts.isTypeNode(node) ||
        ts.isJsxClosingElement(node) ||
        node.kind === ts.SyntaxKind.JsxNamespacedName
      )
        return;
      if (
        ts.isIdentifier(node) &&
        node.parent?.tagName === node &&
        /^[a-z]|-/.test(node.text)
      )
        return;
      const wrapper =
        ts.isParenthesizedExpression(node) ||
        ts.isAsExpression(node) ||
        ts.isTypeAssertionExpression(node) ||
        ts.isNonNullExpression(node) ||
        ts.isSatisfiesExpression(node);
      const propertyName =
        node.parent &&
        ts.isPropertyAccessExpression(node.parent) &&
        node.parent.name === node;
      const shorthand =
        node.parent &&
        ts.isShorthandPropertyAssignment(node.parent) &&
        node.parent.name === node;
      let importAlias = false;
      if (
        (ts.isQualifiedName(node) || ts.isIdentifier(node)) &&
        ts.isImportEqualsDeclaration(node.parent) &&
        node.parent.moduleReference === node
      ) {
        const resolver = checker.getEmitResolver();
        // Match TypeScript's alias elision, including unused aliases in scripts.
        const retained = options.preserveValueImports
          ? resolver.isValueAliasDeclaration(node.parent)
          : resolver.isReferencedAliasDeclaration(node.parent);
        importAlias =
          options.verbatimModuleSyntax ||
          retained ||
          (!ts.isExternalModule(source) &&
            resolver.isTopLevelValueImportEqualsWithEntityName(node.parent));
      }
      if (
        !wrapper &&
        !propertyName &&
        (ts.isExpressionNode(node) || shorthand || importAlias)
      ) {
        const type = checker.getTypeAtLocation(node);
        if (type.flags & ts.TypeFlags.Any) {
          // TypeScript also uses Any for suppressed errors and unresolved types.
          if (type.intrinsicName !== "any")
            throw new Error(
              `unresolved any type in ${filename} at ${node.getStart(source)}: ${node.getText(source).slice(0, 100)}`,
            );
          locations.push({ start: node.getStart(source), end: node.end });
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
    // Convert only recorded boundaries in one pass, avoiding quadratic UTF-8 prefix scans.
    const boundaries = [
      ...new Set(
        locations.flatMap((location) => [location.start, location.end]),
      ),
    ].sort((a, b) => a - b);
    const bytes = new Map();
    let previous = 0;
    let offset = strippedBom ? 3 : 0;
    for (const boundary of boundaries) {
      offset += Buffer.byteLength(source.text.slice(previous, boundary));
      bytes.set(boundary, offset);
      previous = boundary;
    }
    return {
      path: filename,
      state: "known",
      locations: locations.map((location) => ({
        start: bytes.get(location.start),
        end: bytes.get(location.end),
      })),
    };
  });
}

try {
  const compiler = readStrictness();
  if (context.sources) {
    const started = performance.now();
    result.inferredAny = {
      state: "unknown",
      sources: null,
      error: null,
      ms: null,
    };
    try {
      const sources = inferredAnySources(compiler);
      result.inferredAny = { state: "known", sources, error: null, ms: null };
    } catch (error) {
      result.inferredAny.error = diagnosticText(error);
    }
    result.inferredAny.ms = performance.now() - started;
  }
} catch (error) {
  result.error = diagnosticText(error);
}
fs.writeFileSync(receipt, JSON.stringify(result));
