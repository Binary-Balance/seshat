// Trusted, quiescent local projects only. This is source isolation, not a sandbox.
mod collection;
pub(crate) use collection::SUPPORTED_VERSIONS;
pub use collection::{
    Assessment, CompilerStrictness, Diagnostics, FindingState, InferredAnySummary, MutantOutcome,
    MutantSetup, MutationReport, PseudoTestingReport, RunnerVersion, SetupCheck, SourceAttribution,
    UnresolvedBreakdown,
};
#[cfg(test)]
pub use collection::{Check, OperatorCount, SetupSelection};
pub use history::Ranking;
mod history;
mod selection;

#[cfg(test)]
type FileIoHook = (PathBuf, bool, Box<dyn FnOnce()>);

#[cfg(test)]
thread_local! {
    static FILE_IO_HOOK: std::cell::RefCell<Option<FileIoHook>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn file_io_hook(path: &Path, opened: bool) {
    let callback = FILE_IO_HOOK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(expected, after_open, _)| {
            path_key(expected) == path_key(path) && *after_open == opened
        }) {
            slot.take().map(|(_, _, callback)| callback)
        } else {
            None
        }
    });
    if let Some(callback) = callback {
        callback();
    }
}
use super::files::{RegularFile, is_link};
use crate::analysis::{Analysis, MutationOperator, default_mutation_operators};
use glob::{MatchOptions, Pattern};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, symlink};

#[cfg(windows)]
use std::os::windows::fs::{symlink_dir, symlink_file};

// Capture and report boundaries validate before paths become JSON identities.
pub(super) fn validate_path(path: &Path) -> Result<(), String> {
    path.to_str()
        .ok_or_else(|| format!("path is not valid UTF-8: {path:?}"))?;
    #[cfg(windows)]
    for component in path.components() {
        if let std::path::Component::Normal(name) = component {
            let name = name.to_str().unwrap();
            let base = name
                .split('.')
                .next()
                .unwrap()
                .trim_end_matches(' ')
                .to_ascii_uppercase();
            let device = matches!(
                base.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ) || ["COM", "LPT"].iter().any(|prefix| {
                base.strip_prefix(prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            });
            // Verbatim paths can create names that ordinary Node/Win32 paths reinterpret.
            if device
                || name.ends_with(['.', ' '])
                || name.contains(['<', '>', ':', '"', '|', '?', '*'])
                || name.chars().any(|c| c <= '\u{1f}')
            {
                return Err(format!(
                    "path is not representable as an ordinary Windows path: {path:?}"
                ));
            }
        }
    }
    Ok(())
}

// Reject existing output links before removing stale evidence or reading data.
fn independent_file(path: &Path) -> Result<bool, String> {
    RegularFile::open(path, false)?
        .independent()
        .map_err(|e| e.to_string())
}

pub(super) fn regular_path(root: &Path, path: &Path, missing_ok: bool) -> Result<(), String> {
    validate_path(root)?;
    validate_path(path)?;
    let root_type = fs::symlink_metadata(root)
        .map_err(|e| e.to_string())?
        .file_type();
    if !root_type.is_dir() {
        return Err("captured root is no longer a real directory".into());
    }
    let relative = relative_path(root, path).ok_or("path escapes captured project")?;
    let mut current = root.to_path_buf();
    let components = relative.components().collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err("non-normal path in captured project".into());
        }
        current.push(component.as_os_str());
        let final_component = index + 1 == components.len();
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if is_link(&metadata) || (!final_component && !metadata.is_dir()) {
                    return Err(format!("unsafe path: {}", relative.display()));
                }
                if final_component && (!metadata.is_file() || !independent_file(&current)?) {
                    return Err(format!(
                        "expected independent regular file: {}",
                        relative.display()
                    ));
                }
            }
            Err(error) if missing_ok && error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(());
            }
            Err(error) => return Err(format!("{}: {error}", relative.display())),
        }
    }
    Ok(())
}

fn stable_path(path: &Path) -> String {
    let path = comparable_path(path);
    let value = path.to_str().expect("validated UTF-8 path");
    #[cfg(windows)]
    {
        value.replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        value.to_owned()
    }
}

fn comparable_path(path: &Path) -> PathBuf {
    // Windows canonicalize returns an extended-length path, while Node coverage reporters
    // normally emit the same file with its ordinary drive prefix.
    #[cfg(windows)]
    {
        let Some(value) = path.to_str() else {
            return path.to_path_buf();
        };
        if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = value.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn path_key(path: &Path) -> String {
    let value = stable_path(path);
    #[cfg(windows)]
    {
        value.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        value
    }
}

fn same_component(left: &std::path::Component<'_>, right: &std::path::Component<'_>) -> bool {
    #[cfg(windows)]
    {
        match (left.as_os_str().to_str(), right.as_os_str().to_str()) {
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => left == right,
        }
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn has_path_prefix(path: &Path, prefix: &Path) -> bool {
    let mut path = path.components();
    let mut prefix = prefix.components();
    loop {
        match prefix.next() {
            None => return true,
            Some(expected) => match path.next() {
                Some(actual) if same_component(&actual, &expected) => {}
                _ => return false,
            },
        }
    }
}

fn relative_path(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = comparable_path(root);
    let path = comparable_path(path);
    if !has_path_prefix(&path, &root) {
        return None;
    }
    let prefix_length = root.components().count();
    Some(
        path.components()
            .skip(prefix_length)
            .fold(PathBuf::new(), |mut relative, component| {
                relative.push(component.as_os_str());
                relative
            }),
    )
}

fn within(root: &Path, path: &Path) -> bool {
    relative_path(root, path).is_some()
}

fn same_path_identity(left: &str, right: &str) -> bool {
    path_key(Path::new(left)) == path_key(Path::new(right))
}

fn create_link(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    let target = target.as_ref();
    let link = link.as_ref();
    #[cfg(unix)]
    {
        symlink(target, link)
    }
    #[cfg(windows)]
    {
        // Windows link APIs require native separators even when the project stores relative
        // paths with `/` separators.
        let target = target.to_str().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "link target is not valid UTF-8",
            )
        })?;
        let native_target = PathBuf::from(target.replace('/', "\\"));
        let target_for_kind = if native_target.is_absolute() {
            native_target.clone()
        } else {
            link.parent().unwrap_or(Path::new(".")).join(&native_target)
        };
        let result = if fs::metadata(&target_for_kind).is_ok_and(|metadata| metadata.is_dir()) {
            symlink_dir(&native_target, link)
        } else {
            symlink_file(&native_target, link)
        };
        result?;
        if target_for_kind.exists() {
            fs::canonicalize(link).map(|_| ())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    source: SourceScope,
    capture: Vec<String>,
    setups: Vec<Setup>,
    #[serde(default = "default_workers")]
    workers: usize,
    #[serde(default)]
    thresholds: Thresholds,
    #[serde(default = "default_mutation_operators", rename = "mutationOperators")]
    mutation_operators: Vec<MutationOperator>,
    #[serde(default = "default_test_selection", rename = "testSelection")]
    test_selection: bool,
    #[serde(default, rename = "countTimeoutsAsKilled")]
    count_timeouts_as_killed: bool,
    #[serde(default, rename = "historyRanking")]
    history_ranking: Option<history::Config>,
}

fn default_test_selection() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Thresholds {
    pub max_crap: Option<f64>,
    pub max_cognitive_complexity: Option<f64>,
    pub min_mutation_score: Option<f64>,
    pub max_inferred_any: Option<u64>,
    pub max_type_escapes: Option<u64>,
}

fn default_workers() -> usize {
    1
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceScope {
    include: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    name: String,
    runner: Runner,
    cwd: String,
    test: Vec<String>,
    #[serde(default)]
    typecheck: Option<Vec<String>>,
    // Runs `typecheck` against each operator mutant before its tests.
    #[serde(default, rename = "typecheckMutants")]
    typecheck_mutants: bool,
    coverage: CoverageCommand,
    #[serde(default = "default_timeout", rename = "timeoutMs")]
    timeout_ms: u64,
    #[serde(
        default = "default_mutant_timeout_factor",
        rename = "mutantTimeoutFactor"
    )]
    mutant_timeout_factor: f64,
    // Equal to the default timeoutMs, so default mutant limits are unchanged.
    #[serde(default = "default_timeout", rename = "mutantTimeoutMinMs")]
    mutant_timeout_min_ms: u64,
}

fn default_timeout() -> u64 {
    30_000
}

fn default_mutant_timeout_factor() -> f64 {
    5.0
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Runner {
    Node,
    Jest,
    Vitest,
}

impl Runner {
    fn label(&self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Jest => "jest",
            Self::Vitest => "vitest",
        }
    }

    // Where this runner's own arguments start in a direct command, or None for any
    // other command: `node --test`, `jest`, `node …/jest/bin/jest.js`, `vitest` or
    // `node …/vitest/vitest.{mjs,js}`. Selection, run diagnostics and compiler
    // findings share this so they agree on what a runner command is.
    fn arguments_start(&self, args: &[String]) -> Option<usize> {
        let program = args.first()?;
        match self {
            Self::Node => (is_node(program) && args.get(1)? == "--test").then_some(2),
            Self::Jest | Self::Vitest if program_name(program)? == self.label() => Some(1),
            Self::Jest => (is_node(program)
                && Path::new(args.get(1)?).ends_with("jest/bin/jest.js"))
            .then_some(2),
            Self::Vitest => {
                let script = Path::new(args.get(1)?);
                (is_node(program)
                    && matches!(script.file_name()?.to_str()?, "vitest.mjs" | "vitest.js")
                    && script.parent()?.file_name()? == "vitest")
                    .then_some(2)
            }
        }
    }
}

// A program's file name, lower-cased and without one `.exe` suffix, because
// Windows program names are case-insensitive.
fn program_name(program: &str) -> Option<String> {
    let name = Path::new(program)
        .file_name()?
        .to_str()?
        .to_ascii_lowercase();
    Some(match name.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => name,
    })
}

fn is_node(program: &str) -> bool {
    program_name(program).is_some_and(|name| matches!(name.as_str(), "node" | "nodejs"))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CoverageCommand {
    command: Vec<String>,
    report: String,
}

fn relative(value: &str, allow_root: bool) -> Result<(), String> {
    if allow_root && value == "." {
        return Ok(());
    }
    if value.is_empty()
        || value.contains(['\\', ':'])
        || value.chars().any(char::is_control)
        || value
            .split('/')
            .any(|part| matches!(part, "" | "." | ".." | ".git"))
    {
        return Err(format!(
            "expected a project-relative path with / separators: {value:?}"
        ));
    }
    Ok(())
}

fn patterns(values: &[String]) -> Result<Vec<Pattern>, String> {
    values
        .iter()
        .map(|value| {
            relative(value, false)?;
            // Brace expansion and negation look valid to other glob libraries but
            // are literals here. Reject them rather than silently changing scope.
            if value.contains(['{', '}']) || value.starts_with('!') {
                return Err(format!("unsupported source pattern: {value}"));
            }
            Pattern::new(value).map_err(|e| format!("invalid source pattern {value:?}: {e}"))
        })
        .collect()
}

impl Config {
    fn validate_mode(&self, mode: AssessmentMode) -> Result<(), String> {
        if mode != AssessmentMode::Crap && self.setups.iter().any(|setup| setup.typecheck.is_none())
        {
            return Err("check/mutate require an explicit typecheck command in every setup".into());
        }
        Ok(())
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let config: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("seshat.json: {e}"))?;
        if let Some(history) = &config.history_ranking {
            history.validate()?;
        }
        for (index, operator) in config.mutation_operators.iter().enumerate() {
            if config.mutation_operators[..index].contains(operator) {
                return Err("mutationOperators must not contain duplicates".into());
            }
        }
        if config
            .thresholds
            .max_crap
            .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("thresholds.maxCrap must be a finite number >= 0".into());
        }
        if config
            .thresholds
            .max_cognitive_complexity
            .is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("thresholds.maxCognitiveComplexity must be a finite number >= 0".into());
        }
        if config
            .thresholds
            .min_mutation_score
            .is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v))
        {
            return Err(
                "thresholds.minMutationScore must be a finite percentage from 0 to 100".into(),
            );
        }
        if config.workers == 0 {
            return Err("workers must be a positive integer".into());
        }
        if config.source.include.is_empty() || config.capture.is_empty() || config.setups.is_empty()
        {
            return Err(
                "source.include, capture and setups must each contain at least one entry".into(),
            );
        }
        patterns(&config.source.include)?;
        patterns(&config.source.exclude)?;
        for (i, entry) in config.capture.iter().enumerate() {
            relative(entry, false)?;
            validate_path(Path::new(entry))?;
            if entry.contains(['*', '?', '[', ']', '{', '}']) {
                return Err(format!(
                    "capture entries are literal files or directories: {entry}"
                ));
            }
            if config.capture[..i].iter().any(|previous| {
                has_path_prefix(Path::new(entry), Path::new(previous))
                    || has_path_prefix(Path::new(previous), Path::new(entry))
            }) {
                return Err(format!("overlapping capture entry: {entry}"));
            }
        }
        let mut names = BTreeSet::new();
        let mut reports = BTreeSet::new();
        for setup in &config.setups {
            if setup.timeout_ms == 0 {
                return Err(format!("{}.timeoutMs must be positive", setup.name));
            }
            if setup.mutant_timeout_factor <= 0.0 {
                return Err(format!(
                    "{}.mutantTimeoutFactor must be positive",
                    setup.name
                ));
            }
            if setup.mutant_timeout_min_ms == 0 {
                return Err(format!(
                    "{}.mutantTimeoutMinMs must be positive",
                    setup.name
                ));
            }
            if setup.name.trim().is_empty()
                || setup.name.chars().any(char::is_control)
                || !names.insert(&setup.name)
            {
                return Err(
                    "setup names must be non-empty and unique, without control characters".into(),
                );
            }
            relative(&setup.cwd, true)?;
            relative(&setup.coverage.report, false)?;
            validate_path(Path::new(&setup.cwd))?;
            validate_path(Path::new(&setup.coverage.report))?;
            super::validate_command(&setup.test, &format!("{}.test", setup.name))?;
            if let Some(args) = &setup.typecheck {
                super::validate_command(args, &format!("{}.typecheck", setup.name))?;
            } else if setup.typecheck_mutants {
                return Err(format!(
                    "{}.typecheckMutants requires typecheck",
                    setup.name
                ));
            }
            super::validate_command(
                &setup.coverage.command,
                &format!("{}.coverage.command", setup.name),
            )?;
            let cwd = if setup.cwd == "." {
                Path::new("")
            } else {
                Path::new(&setup.cwd)
            };
            if !reports.insert(path_key(&cwd.join(&setup.coverage.report))) {
                return Err("setups must have distinct coverage report destinations".into());
            }
        }
        Ok(config)
    }
}

struct OwnedDirectory(PathBuf);

impl OwnedDirectory {
    fn create(parent: &Path) -> Result<Self, String> {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        validate_path(parent)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        // Unix temporary parents can contain symlinks, which guarded IO rejects.
        // Keep Windows spelling: verbatim prefixes change PathBuf join semantics.
        #[cfg(unix)]
        let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
        // Concurrent calls can observe the same clock value, especially on Windows.
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("capture-{}-{stamp}-{id}", std::process::id()));
        Self::create_path(path)
    }

    fn create_path(path: PathBuf) -> Result<Self, String> {
        validate_path(&path)?;
        // create, never create_dir_all: a collision must not adopt someone else's directory.
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder
            .create(&path)
            .map_err(|e| format!("create capture: {e}"))?;
        Ok(Self(path))
    }

    fn close(mut self) -> Result<(), String> {
        fs::remove_dir_all(&self.0).map_err(|e| format!("cleanup {}: {e}", self.0.display()))?;
        self.0.clear();
        Ok(())
    }
}

impl Drop for OwnedDirectory {
    fn drop(&mut self) {
        if self.0.as_os_str().is_empty() {
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("capture cleanup failed for {}: {error}", self.0.display());
        }
    }
}

#[derive(Clone, Copy)]
enum Entry {
    File,
    Directory,
    Link,
}

fn walk(
    root: &Path,
    relative: &Path,
    scope_only: bool,
    entries: &mut BTreeMap<PathBuf, Entry>,
) -> Result<(), String> {
    // Keep traversal stack usage independent of input directory depth.
    let mut pending = vec![relative.to_path_buf()];
    while let Some(relative) = pending.pop() {
        super::check_cancellation()?;
        if relative.components().any(|part| {
            part.as_os_str()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
                || scope_only && part.as_os_str() == "node_modules"
        }) {
            continue;
        }
        let path = root.join(&relative);
        validate_path(&path)?;
        let metadata =
            fs::symlink_metadata(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let kind = metadata.file_type();
        let entry = if is_link(&metadata) {
            Entry::Link
        } else if kind.is_dir() {
            Entry::Directory
        } else if kind.is_file() {
            Entry::File
        } else {
            return Err(format!("unsupported filesystem entry: {}", path.display()));
        };
        if !relative.as_os_str().is_empty() {
            entries.insert(relative.clone(), entry);
        }
        if matches!(entry, Entry::Directory) {
            let mut children = fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .map(|entry| entry.map(|e| e.file_name()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            children.sort();
            pending.extend(children.into_iter().rev().map(|child| relative.join(child)));
        }
    }
    Ok(())
}

fn no_link_parents(root: &Path, relative: &Path) -> Result<(), String> {
    let mut path = root.to_path_buf();
    for part in relative.parent().unwrap_or(Path::new("")).components() {
        path.push(part);
        if is_link(&fs::symlink_metadata(&path).map_err(|e| e.to_string())?) {
            return Err(format!(
                "capture entry has a symbolic-link parent: {}",
                relative.display()
            ));
        }
    }
    Ok(())
}

fn source_paths(root: &Path, config: &Config) -> Result<Vec<PathBuf>, String> {
    let include = patterns(&config.source.include)?;
    let exclude = patterns(&config.source.exclude)?;
    let options = MatchOptions {
        case_sensitive: !cfg!(windows),
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let mut entries = BTreeMap::new();
    // Start at literal prefixes, so src/**/*.ts never scans unrelated project data.
    let mut prefixes: Vec<PathBuf> = config
        .source
        .include
        .iter()
        .map(|pattern| {
            pattern
                .split('/')
                .take_while(|part| !part.contains(['*', '?', '[']))
                .collect()
        })
        .collect();
    prefixes.sort();
    let mut visited = Vec::<PathBuf>::new();
    for prefix in prefixes {
        if visited
            .iter()
            .any(|parent| has_path_prefix(&prefix, parent))
        {
            continue;
        }
        match fs::symlink_metadata(root.join(&prefix)) {
            Ok(_) => {
                no_link_parents(root, &prefix)?;
                walk(root, &prefix, true, &mut entries)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("source prefix {}: {error}", prefix.display())),
        }
        visited.push(prefix);
    }
    let mut matched = vec![false; include.len()];
    let mut selected = Vec::new();
    for (path, kind) in entries {
        if matches!(kind, Entry::Directory) {
            continue;
        }
        let name = stable_path(&path);
        let mut included = false;
        for (i, pattern) in include.iter().enumerate() {
            if pattern.matches_with(&name, options) {
                included = true;
                matched[i] = true;
            }
        }
        if !included
            || exclude
                .iter()
                .any(|pattern| pattern.matches_with(&name, options))
        {
            continue;
        }
        if !matches!(kind, Entry::File) {
            return Err(format!(
                "selected source must not be a symbolic link: {name}"
            ));
        }
        if !name.ends_with(".ts")
            && !name.ends_with(".tsx")
            && !name.ends_with(".mts")
            && !name.ends_with(".cts")
        {
            return Err(format!("selected source must be TypeScript: {name}"));
        }
        if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
            return Err(format!(
                "exclude declaration-only source from assessment: {name}"
            ));
        }
        selected.push(path);
    }
    if let Some(i) = matched.iter().position(|matched| !matched) {
        return Err(format!(
            "source include matched no files: {}",
            config.source.include[i]
        ));
    }
    if selected.is_empty() {
        return Err("source scope is empty after exclusions".into());
    }
    Ok(selected)
}

fn load_config(path: &Path) -> Result<(PathBuf, Config), String> {
    validate_path(path)?;
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let parent = fs::canonicalize(
        path.parent()
            .ok_or("configuration has no project directory")?,
    )
    .map_err(|e| e.to_string())?;
    let path = parent.join(path.file_name().ok_or("configuration has no filename")?);
    validate_path(&path)?;
    let config = Config::parse(&RegularFile::open(&path, false)?.read(u64::MAX)?)?;
    Ok((path, config))
}

/// The report's `scope`: the configured source patterns, the selected files
/// and the setups.
pub struct Scope {
    include: Vec<String>,
    exclude: Vec<String>,
    pub files: Vec<String>,
    pub setups: Vec<Value>,
}

impl Scope {
    pub fn json(&self) -> Value {
        json!({"include":self.include,"exclude":self.exclude,"files":self.files,
            "setups":self.setups})
    }
}

pub struct CapturedProject {
    directory: OwnedDirectory,
    config: Config,
    sources: Vec<(PathBuf, String)>,
    history_ranking: Option<history::Ranking>,
    // Original sources stay immutable; only this one intended edit may differ on disk.
    active_edit: Option<(usize, String)>,
    // Switching keeps every selected source prepared and selects only the active mutant in env.
    prepared_sources: Option<Vec<String>>,
    active_mutant: Option<usize>,
    test_selection: Vec<Result<selection::SetupEvidence, selection::Unavailable>>,
    files: usize,
    bytes: u64,
    links: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AssessmentMode {
    Crap,
    Mutate,
    Check,
}

impl CapturedProject {
    pub(crate) fn take_history_ranking(&mut self) -> Option<history::Ranking> {
        self.history_ranking.take()
    }

    pub fn thresholds(&self) -> Thresholds {
        self.config.thresholds
    }

    pub fn scope(&self) -> Scope {
        Scope {
            include: self.config.source.include.clone(),
            exclude: self.config.source.exclude.clone(),
            files: self
                .sources
                .iter()
                .map(|(path, _)| stable_path(path))
                .collect(),
            setups: self
                .config
                .setups
                .iter()
                .map(|s| json!({"name":s.name,"runner":s.runner.label(),"cwd":s.cwd}))
                .collect(),
        }
    }

    // Reuse the checked execution copy, never reread the developer's checkout.
    fn copy_worker(&self) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        walk(&self.directory.0, Path::new(""), false, &mut entries)?;
        let directory = OwnedDirectory::create(self.directory.0.parent().unwrap())?;
        let mut copy = Self::populate(
            &self.directory.0,
            directory,
            self.config.clone(),
            entries,
            self.sources.iter().map(|(path, _)| path.clone()).collect(),
        )?;
        if copy.sources != self.sources {
            return Err("worker copy differs from analysed source".into());
        }
        copy.test_selection = self.test_selection.clone();
        Ok(copy)
    }

    pub fn capture(
        config_path: &Path,
        scratch: &Path,
        mode: Option<AssessmentMode>,
    ) -> Result<Self, String> {
        let (config_path, config) = load_config(config_path)?;
        if let Some(mode) = mode {
            config.validate_mode(mode)?;
        }
        let root = config_path
            .parent()
            .ok_or("configuration has no project directory")?;
        validate_path(scratch)?;
        let scratch = fs::canonicalize(scratch).map_err(|e| format!("scratch directory: {e}"))?;
        validate_path(&scratch)?;
        if !scratch.is_dir() || within(root, &scratch) {
            return Err("scratch must be an existing directory outside the project".into());
        }
        let selected = source_paths(root, &config)?;
        let mut entries = BTreeMap::new();
        for entry in &config.capture {
            no_link_parents(root, Path::new(entry))?;
            walk(root, Path::new(entry), false, &mut entries)?;
        }
        for source in &selected {
            if !matches!(entries.get(source), Some(Entry::File)) {
                return Err(format!(
                    "selected source omitted from capture: {}",
                    source.display()
                ));
            }
        }
        let directory = OwnedDirectory::create(&scratch)?;
        let mut project = Self::populate(root, directory, config, entries, selected)?;
        if let Some(history) = &project.config.history_ranking
            && mode.is_some()
        {
            project.history_ranking = Some(history.read(root, &project.sources));
        }
        Ok(project)
    }

    fn populate(
        root: &Path,
        directory: OwnedDirectory,
        config: Config,
        entries: BTreeMap<PathBuf, Entry>,
        selected: Vec<PathBuf>,
    ) -> Result<Self, String> {
        let mut files = 0;
        let mut bytes = 0;
        let mut links = Vec::new();
        // Create all real paths first. No destination parent can be a link during copying.
        for (relative, kind) in &entries {
            super::check_cancellation()?;
            let target = directory.0.join(relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            match kind {
                Entry::Directory => fs::create_dir_all(&target).map_err(|e| e.to_string())?,
                Entry::File => {
                    bytes += RegularFile::open(&root.join(relative), false)?.copy_to(&target)?;
                    files += 1;
                }
                Entry::Link => links.push(relative),
            }
        }
        for relative in &links {
            super::check_cancellation()?;
            let resolved = fs::canonicalize(root.join(relative))
                .map_err(|e| format!("resolve link {}: {e}", relative.display()))?;
            validate_path(&resolved)?;
            let local = relative_path(root, &resolved)
                .ok_or_else(|| format!("link escapes project: {}", relative.display()))?;
            let target = directory.0.join(local);
            if !target.exists() {
                return Err(format!(
                    "link target omitted from capture: {}",
                    relative.display()
                ));
            }
            create_link(&target, directory.0.join(relative)).map_err(|e| e.to_string())?;
        }
        for setup in &config.setups {
            let cwd = directory.0.join(&setup.cwd);
            let resolved = fs::canonicalize(&cwd).map_err(|_| {
                format!(
                    "setup {} working directory omitted from capture",
                    setup.name
                )
            })?;
            validate_path(&resolved)?;
            if !within(&directory.0, &resolved) || !resolved.is_dir() {
                return Err(format!(
                    "invalid captured working directory for setup {}",
                    setup.name
                ));
            }
        }
        let sources = selected
            .into_iter()
            .map(|path| {
                let source = String::from_utf8(
                    RegularFile::open(&directory.0.join(&path), false)?.read(u64::MAX)?,
                )
                .map_err(|e| format!("source {}: {e}", path.display()))?;
                Ok((path, source))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            directory,
            test_selection: vec![Err("attribution-unavailable".into()); config.setups.len()],
            config,
            sources,
            history_ranking: None,
            active_edit: None,
            prepared_sources: None,
            active_mutant: None,
            files,
            bytes,
            links: links.len(),
        })
    }

    pub fn inspect(self) -> Result<Value, String> {
        let mut complete = true;
        let sources: Vec<_> = self
            .sources
            .iter()
            .map(|(path, source)| {
                match Analysis::inspect_declared(
                    &stable_path(path),
                    source,
                    &self.config.mutation_operators,
                ) {
                    Ok(analysis) => json!({"path":stable_path(path),"analysis":analysis.json()}),
                    Err(error) => {
                        complete = false;
                        json!({"path":stable_path(path),"error":error})
                    }
                }
            })
            .collect();
        let setups: Vec<_> = self
            .config
            .setups
            .iter()
            .map(|setup| json!({"name":setup.name,"runner":setup.runner.label(),"cwd":setup.cwd}))
            .collect();
        let mut result = json!({"phase":"capture","complete":complete,"commandsRun":0,
            "capturedFiles":self.files,"capturedBytes":self.bytes,"rewrittenLinks":self.links,
            "sourceScope":self.config.source.include,"sourceExclusions":self.config.source.exclude,
            "sources":sources,"setups":setups});
        if let Err(error) = self.directory.close() {
            result["complete"] = json!(false);
            result["cleanupError"] = json!(error);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_commands_are_recognised_by_one_rule() {
        for (program, name) in [
            ("node", "node"),
            ("Node.EXE", "node"),
            ("/usr/bin/nodejs", "nodejs"),
            ("C:/tools/jest.exe", "jest"),
            ("vitest.exe.exe", "vitest.exe"),
        ] {
            assert_eq!(program_name(program).as_deref(), Some(name), "{program}");
        }
        let start = |runner: Runner, command: &[&str]| {
            let args: Vec<String> = command.iter().map(|arg| arg.to_string()).collect();
            runner.arguments_start(&args)
        };
        for (runner, command, expected) in [
            (Runner::Node, &["node", "--test", "a.test.js"][..], Some(2)),
            (Runner::Node, &["NODE.exe", "--test"], Some(2)),
            (Runner::Node, &["node", "a.test.js"], None),
            (Runner::Jest, &["jest", "--ci"], Some(1)),
            (Runner::Jest, &["Jest.EXE"], Some(1)),
            (
                Runner::Jest,
                &["node", "node_modules/jest/bin/jest.js"],
                Some(2),
            ),
            (Runner::Jest, &["nodejs", "jest/bin/jest.js"], Some(2)),
            (Runner::Jest, &["node", "bin/jest.js"], None),
            (
                Runner::Jest,
                &["node", "node_modules/other/bin/jest.js"],
                None,
            ),
            (Runner::Jest, &["npx", "jest"], None),
            (Runner::Vitest, &["vitest", "run"], Some(1)),
            (
                Runner::Vitest,
                &["node", "node_modules/vitest/vitest.mjs", "run"],
                Some(2),
            ),
            (
                Runner::Vitest,
                &["Node.exe", "node_modules/vitest/vitest.js"],
                Some(2),
            ),
            (
                Runner::Vitest,
                &["node", "node_modules/other/vitest.mjs"],
                None,
            ),
            (Runner::Vitest, &["jest"], None),
        ] {
            assert_eq!(start(runner, command), expected, "{command:?}");
        }
    }

    #[test]
    fn concurrent_capture_directories_have_distinct_paths() {
        let parent = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let barrier = std::sync::Barrier::new(8);
        let directories: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        (0..16)
                            .map(|_| OwnedDirectory::create(&parent.0).unwrap())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|thread| thread.join().unwrap())
                .collect()
        });
        let paths: BTreeSet<_> = directories.iter().map(|directory| &directory.0).collect();
        assert_eq!(paths.len(), 128);
        drop(directories);
        assert_eq!(fs::read_dir(&parent.0).unwrap().count(), 0);
    }

    #[test]
    fn coverage_suppressions_skip_pseudo_testing_but_keep_operator_mutations() {
        for kind in ["next", "file"] {
            let mut fixture = Fixture::new();
            fixture.config["source"]["include"] = json!(["src/calc.ts"]);
            let source = format!(
                "/* istanbul ignore {kind} */ export const below = (x: number): boolean => x < 1;\n"
            );
            fs::write(fixture.project.join("src/calc.ts"), &source).unwrap();
            let mut captured = fixture.capture().unwrap();
            captured.config.mutation_operators = vec![MutationOperator::Comparison];
            let receipt = r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,
                complete:true,passed:1,failed:0,errors:0}));"#;
            let setup = &mut captured.config.setups[0];
            setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            setup.test = vec!["node".into(), "-e".into(), receipt.into()];
            setup.coverage.command = vec![
                "node".into(),
                "-e".into(),
                format!(
                    r#"
                const fs = require('fs'), path = require('path'), report = {{}};
                if ({has_entry}) {{
                    const name = path.resolve('src/calc.ts');
                    report[name] = {{path:name,statementMap:{{}},s:{{}},branchMap:{{}},b:{{}}}};
                }}
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                {receipt}
            "#,
                    has_entry = kind == "next"
                ),
            ];
            let result = captured.assess(AssessmentMode::Check, false).unwrap();
            assert_eq!(result["complete"], true, "{kind}: {result}");
            let function = &result["sources"][0]["result"]["functions"][0];
            assert_eq!(function["status"], "suppressed");
            assert_eq!(function["coverage"], Value::Null);
            assert_eq!(function["pseudoTestStatus"], "not-applicable");
            assert_eq!(function["pseudoTestReason"], "coverage-suppressed");
            assert_eq!(result["pseudoTesting"]["planned"], 0);
            assert_eq!(result["mutation"]["planned"], 2);
            assert_eq!(result["mutation"]["jobsAttempted"], 2);
            assert_eq!(
                fs::read_to_string(fixture.project.join("src/calc.ts")).unwrap(),
                source
            );
            fixture.assert_clean();
        }
    }

    #[test]
    fn partial_suppression_keeps_operator_jobs_and_positive_coverage_pseudo_testing() {
        for covered in [false, true] {
            let mut fixture = Fixture::new();
            fixture.config["source"]["include"] = json!(["src/calc.ts"]);
            let source = "export function below(x: number) { /* istanbul ignore next */ void x; return x < 1; }\n";
            fs::write(fixture.project.join("src/calc.ts"), source).unwrap();
            let mut captured = fixture.capture().unwrap();
            captured.config.mutation_operators = vec![MutationOperator::Comparison];
            let receipt = r#"require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,
                complete:true,passed:1,failed:0,errors:0}));"#;
            let setup = &mut captured.config.setups[0];
            setup.typecheck = Some(vec!["node".into(), "-e".into(), "".into()]);
            setup.test = vec!["node".into(), "-e".into(), receipt.into()];
            setup.coverage.command = vec![
                "node".into(),
                "-e".into(),
                format!(
                    r#"
                const fs = require('fs'), path = require('path'), source = fs.readFileSync('src/calc.ts','utf8');
                const name = path.resolve('src/calc.ts'), start = source.indexOf('return');
                const loc = {{start:{{line:1,column:start}},end:{{line:1,column:start+13}}}};
                const report = {{[name]:{{path:name,statementMap:{{0:loc}},s:{{0:{hits}}},branchMap:{{}},b:{{}}}}}};
                fs.mkdirSync('coverage', {{recursive:true}});
                fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                {receipt}
            "#,
                    hits = usize::from(covered)
                ),
            ];
            let result = captured.assess(AssessmentMode::Check, false).unwrap();
            assert_eq!(result["complete"], true, "{result}");
            let function = &result["sources"][0]["result"]["functions"][0];
            assert_eq!(function["status"], "partially-suppressed");
            assert_eq!(function["crap"], Value::Null);
            assert_eq!(function["coverage"], usize::from(covered) as f64);
            assert_eq!(
                function["pseudoTested"],
                if covered { json!(true) } else { Value::Null }
            );
            assert_eq!(result["pseudoTesting"]["planned"], usize::from(covered));
            assert_eq!(result["mutation"]["planned"], 2);
            assert_eq!(result["mutation"]["jobsAttempted"], 2);
            assert_eq!(
                fs::read_to_string(fixture.project.join("src/calc.ts")).unwrap(),
                source
            );
            fixture.assert_clean();
        }
    }

    pub(super) struct Fixture {
        pub(super) _directory: OwnedDirectory,
        pub(super) project: PathBuf,
        pub(super) scratch: PathBuf,
        pub(super) config: Value,
    }

    impl Fixture {
        pub(super) fn new() -> Self {
            let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
            let project = directory.0.join("project");
            let scratch = directory.0.join("scratch");
            for path in [
                "src/nested",
                "packages/rules",
                "node_modules/@fixture",
                "tests",
                ".git",
            ] {
                fs::create_dir_all(project.join(path)).unwrap();
            }
            fs::create_dir(&scratch).unwrap();
            fs::write(
                project.join("package.json"),
                r#"{"type":"module","workspaces":["packages/*"]}"#,
            )
            .unwrap();
            fs::write(
                project.join("src/calc.ts"),
                "export const below = (value: number) => value < 3;\n",
            )
            .unwrap();
            fs::write(
                project.join("src/nested/render.tsx"),
                "export const render = () => <div />;\n",
            )
            .unwrap();
            fs::write(
                project.join("src/calc.test.ts"),
                "throw Error('not production source');\n",
            )
            .unwrap();
            fs::write(
                project.join("packages/rules/package.json"),
                r#"{"type":"module","name":"@fixture/rules","exports":"./index.ts"}"#,
            )
            .unwrap();
            fs::write(
                project.join("packages/rules/index.ts"),
                "export const answer = (): number => 42;\n",
            )
            .unwrap();
            fs::write(
                project.join("tests/check.mjs"),
                "// captured, not assessed\n",
            )
            .unwrap();
            fs::write(project.join(".git/config"), "must not copy\n").unwrap();
            create_link(
                "../../packages/rules",
                project.join("node_modules/@fixture/rules"),
            )
            .unwrap();
            let config = json!({
                "source":{"include":["src/**/*.ts","src/**/*.tsx","packages/**/*.ts"],"exclude":["**/*.test.ts"]},
                "capture":["package.json","src","packages","tests","node_modules"],
                "setups":[{"name":"unit","runner":"node","cwd":".",
                    "test":["node","-e","require('node:fs').writeFileSync('COMMAND-RAN', 'bad')"],
                    "coverage":{"command":["node","-e",r#"
                        const fs = require('fs'), path = require('path'), report = {};
                        for (const file of ['src/calc.ts','src/nested/render.tsx','packages/rules/index.ts']) {
                            const source = fs.readFileSync(file, 'utf8'), name = path.resolve(file);
                            const start = source.indexOf('=>') + 3, end = source.indexOf(';', start);
                            report[name] = {path:name,statementMap:{0:{start:{line:1,column:start},end:{line:1,column:end}}},s:{0:1},branchMap:{},b:{}};
                        }
                        fs.mkdirSync('coverage', {recursive:true});
                        fs.writeFileSync(process.env.SESHAT_COVERAGE_REPORT, JSON.stringify(report));
                        fs.writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,executionId:process.env.SESHAT_EXECUTION_ID,node:process.versions.node,complete:true,passed:1,failed:0,errors:0}));
                    "#],"report":"coverage/coverage-final.json"}}]
            });
            Self {
                _directory: directory,
                project,
                scratch,
                config,
            }
        }

        pub(super) fn capture(&self) -> Result<CapturedProject, String> {
            let path = self.project.join("seshat.json");
            fs::write(&path, serde_json::to_vec(&self.config).unwrap()).unwrap();
            CapturedProject::capture(&path, &self.scratch, None)
        }

        pub(super) fn assert_clean(&self) {
            assert_eq!(fs::read_dir(&self.scratch).unwrap().count(), 0);
            assert!(!self.project.join("COMMAND-RAN").exists());
        }
    }

    pub(super) fn swap_during_io(path: &Path, outside: &Path, parent: bool, opened: bool) {
        let replaced = if parent { path.parent().unwrap() } else { path }.to_path_buf();
        let outside = outside.to_path_buf();
        FILE_IO_HOOK.with(|slot| {
            *slot.borrow_mut() = Some((
                // Windows TEMP can use an 8.3 alias that canonical opens expand.
                fs::canonicalize(path).unwrap(),
                opened,
                Box::new(move || {
                    if let Err(error) = fs::rename(&replaced, replaced.with_extension("saved")) {
                        // Windows pins open files and their ancestors against replacement.
                        #[cfg(windows)]
                        if matches!(error.raw_os_error(), Some(5 | 32)) {
                            return;
                        }
                        panic!("swap failed: {error}");
                    }
                    create_link(outside, replaced).unwrap();
                }),
            ));
        });
    }

    #[test]
    fn capture_read_rejects_concurrent_path_swaps() {
        for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut fixture = Fixture::new();
            fixture.config["source"]["include"] = json!(["src/calc.ts"]);
            fixture.config["capture"] = json!(["src/calc.ts"]);
            let outside = fixture._directory.0.join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("calc.ts"), "export const escaped = true;\n").unwrap();
            let source = fixture.project.join("src/calc.ts");
            swap_during_io(
                &source,
                &if parent {
                    outside.clone()
                } else {
                    outside.join("calc.ts")
                },
                parent,
                opened,
            );
            let captured = fixture.capture();
            if let Ok(captured) = captured {
                assert!(
                    !captured
                        .sources
                        .iter()
                        .any(|(_, text)| text.contains("escaped")),
                    "capture read outside source"
                );
                drop(captured);
            }
            assert!(
                FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
                "swap hook did not run"
            );
            fixture.assert_clean();
        }
    }

    #[test]
    fn config_read_rejects_concurrent_path_swaps() {
        for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
            let fixture = Fixture::new();
            let config_path = fixture.project.join("seshat.json");
            fs::write(&config_path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
            let outside = fixture._directory.0.join("outside");
            fs::create_dir(&outside).unwrap();
            let mut outside_config = fixture.config.clone();
            outside_config["workers"] = json!(77);
            fs::write(
                outside.join("seshat.json"),
                serde_json::to_vec(&outside_config).unwrap(),
            )
            .unwrap();
            swap_during_io(
                &config_path,
                &if parent {
                    outside.clone()
                } else {
                    outside.join("seshat.json")
                },
                parent,
                opened,
            );
            if let Ok((_, config)) = load_config(&config_path) {
                assert_eq!(config.workers, 1, "read outside configuration");
            }
            assert!(
                FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
                "swap hook did not run"
            );
            fixture.assert_clean();
        }
    }

    #[test]
    fn workers_have_independent_files_and_rewritten_workspace_links() {
        let fixture = Fixture::new();
        let original = fixture.capture().unwrap();
        let first = original.copy_worker().unwrap();
        let second = original.copy_worker().unwrap();
        for copy in [&first, &second] {
            let link =
                fs::canonicalize(copy.directory.0.join("node_modules/@fixture/rules")).unwrap();
            assert_eq!(link, copy.directory.0.join("packages/rules"));
            assert_eq!(copy.sources, original.sources);
        }
        let source = Path::new("src/calc.ts");
        fs::write(first.directory.0.join(source), "worker-only change").unwrap();
        assert_eq!(
            fs::read(second.directory.0.join(source)).unwrap(),
            fs::read(original.directory.0.join(source)).unwrap()
        );
        create_link(
            &fixture.project,
            original.directory.0.join("escaped-output"),
        )
        .unwrap();
        assert!(original.copy_worker().is_err());
        for copy in [first, second, original] {
            copy.directory.close().unwrap();
        }
        fixture.assert_clean();
    }

    #[test]
    fn thresholds_are_optional_and_validated_before_capture() {
        let fixture = Fixture::new();
        for thresholds in [
            json!({}),
            json!({"maxCrap":0,"minMutationScore":100}),
            json!({"maxCrap":22.5,"minMutationScore":0}),
            json!({"maxCognitiveComplexity":0}),
            json!({"maxCognitiveComplexity":2.5}),
            json!({"maxCognitiveComplexity":null}),
            json!({"maxCrap":null,"minMutationScore":null}),
            json!({"maxInferredAny":0,"maxTypeEscapes":12}),
            json!({"maxInferredAny":null,"maxTypeEscapes":null}),
        ] {
            let mut config = fixture.config.clone();
            config["thresholds"] = thresholds;
            assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
        }
        for thresholds in [
            Value::Null,
            json!([]),
            json!({"maxCrap":-1}),
            json!({"maxCognitiveComplexity":-1}),
            json!({"maxCognitiveComplexity":"3"}),
            json!({"maxCognitiveComplexity":false}),
            json!({"maxCognitiveComplexity":[]}),
            json!({"minMutationScore":-0.1}),
            json!({"minMutationScore":100.1}),
            json!({"maxCrap":"30"}),
            json!({"minMutationScore":false}),
            json!({"maxCrap":[]}),
            json!({"maxCRAP":30}),
            json!({"maxInferredAny":-1}),
            json!({"maxInferredAny":1.5}),
            json!({"maxInferredAny":"3"}),
            json!({"maxTypeEscapes":-1}),
            json!({"maxTypeEscapes":1.0}),
            json!({"maxTypeEscapes":false}),
            json!({"maxTypeEscapes":[]}),
        ] {
            let mut config = fixture.config.clone();
            config["thresholds"] = thresholds;
            assert!(
                Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
                "accepted {config}"
            );
        }
        let raw = serde_json::to_string(&fixture.config).unwrap();
        for thresholds in [
            r#"{"maxCrap":1e999}"#,
            r#"{"maxCognitiveComplexity":1e999}"#,
            r#"{"maxCognitiveComplexity":NaN}"#,
            r#"{"maxCognitiveComplexity":1,"maxCognitiveComplexity":2}"#,
            r#"{"maxCrap":NaN}"#,
            r#"{"maxCrap":20,"maxCrap":30}"#,
            r#"{"maxInferredAny":1e999}"#,
            r#"{"maxInferredAny":1,"maxInferredAny":2}"#,
            r#"{"maxTypeEscapes":18446744073709551616}"#,
        ] {
            let raw = format!("{{\"thresholds\":{thresholds},{}", &raw[1..]);
            assert!(Config::parse(raw.as_bytes()).is_err());
        }
    }

    #[test]
    fn type_safety_limits_keep_declarations_out_of_assessment_source() {
        let fixture = Fixture::new();
        for name in ["types.d.ts", "types.d.mts", "types.d.cts"] {
            fs::write(
                fixture.project.join("src").join(name),
                "declare const value: any;\n",
            )
            .unwrap();
            let mut config = fixture.config.clone();
            config["source"]["include"] = json!([format!("src/{name}")]);
            config["thresholds"] = json!({"maxInferredAny":0,"maxTypeEscapes":0});
            let path = fixture.project.join("seshat.json");
            fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
            let error =
                CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap))
                    .err()
                    .unwrap();
            assert!(error.contains("exclude declaration-only source"), "{error}");
        }
        fixture.assert_clean();
    }

    #[test]
    fn timeout_scoring_is_opt_in_and_boolean() {
        let fixture = Fixture::new();
        let parse = |config: &Value| Config::parse(&serde_json::to_vec(config).unwrap());
        assert!(!parse(&fixture.config).unwrap().count_timeouts_as_killed);
        for enabled in [false, true] {
            let mut config = fixture.config.clone();
            config["countTimeoutsAsKilled"] = json!(enabled);
            assert_eq!(parse(&config).unwrap().count_timeouts_as_killed, enabled);
        }
        for invalid in [
            Value::Null,
            json!(0),
            json!(1),
            json!("true"),
            json!([]),
            json!({}),
        ] {
            let mut config = fixture.config.clone();
            config["countTimeoutsAsKilled"] = invalid;
            assert!(parse(&config).unwrap_err().contains("boolean"));
        }
    }

    #[test]
    fn mutant_time_limit_settings_are_optional_and_positive() {
        let fixture = Fixture::new();
        let parse = |key: &str, value: &Value| {
            let mut config = fixture.config.clone();
            config["setups"][0][key] = value.clone();
            Config::parse(&serde_json::to_vec(&config).unwrap())
        };
        let defaults = &Config::parse(&serde_json::to_vec(&fixture.config).unwrap())
            .unwrap()
            .setups[0];
        assert_eq!(defaults.mutant_timeout_factor, 5.0);
        assert_eq!(defaults.mutant_timeout_min_ms, 30_000);
        for factor in [json!(0.1), json!(1.5), json!(5)] {
            let setup = &parse("mutantTimeoutFactor", &factor).unwrap().setups[0];
            assert_eq!(setup.mutant_timeout_factor, factor.as_f64().unwrap());
        }
        let setup = &parse("mutantTimeoutMinMs", &json!(1)).unwrap().setups[0];
        assert_eq!(setup.mutant_timeout_min_ms, 1);
        for (key, invalid) in [
            ("mutantTimeoutFactor", json!(0)),
            ("mutantTimeoutFactor", json!(-1)),
            ("mutantTimeoutFactor", json!("5")),
            ("mutantTimeoutFactor", Value::Null),
            ("mutantTimeoutFactor", json!(true)),
            ("mutantTimeoutMinMs", json!(0)),
            ("mutantTimeoutMinMs", json!(-1)),
            ("mutantTimeoutMinMs", json!(1.5)),
            ("mutantTimeoutMinMs", json!("100")),
            ("mutantTimeoutMinMs", Value::Null),
        ] {
            assert!(parse(key, &invalid).is_err(), "accepted {key}: {invalid}");
        }
    }

    #[test]
    fn mutation_operator_configuration_is_explicit_and_validated() {
        let fixture = Fixture::new();
        let parse = |selection: Value| {
            let mut config = fixture.config.clone();
            config["mutationOperators"] = selection;
            Config::parse(&serde_json::to_vec(&config).unwrap())
        };
        assert_eq!(
            Config::parse(&serde_json::to_vec(&fixture.config).unwrap())
                .unwrap()
                .mutation_operators,
            default_mutation_operators()
        );
        for selection in [
            json!([]),
            json!(["comparison"]),
            json!(["logical", "arithmetic"]),
            json!(["boolean"]),
            json!(["statement"]),
            json!(["optional"]),
            json!(["comparison", "logical", "arithmetic", "boolean"]),
            json!([
                "comparison",
                "logical",
                "arithmetic",
                "boolean",
                "statement"
            ]),
        ] {
            assert!(parse(selection).is_ok());
        }
        for selection in [
            Value::Null,
            json!("logical"),
            json!([true]),
            json!(["Logical"]),
            json!(["unknown"]),
            json!(["logical", "logical"]),
            json!(["boolean", "boolean"]),
            json!(["statement", "statement"]),
            json!(["optional", "optional"]),
        ] {
            assert!(parse(selection).is_err());
        }
    }

    #[test]
    fn assessment_prerequisites_are_checked_before_capture_access() {
        let mut fixture = Fixture::new();
        let path = fixture.project.join("seshat.json");
        // Missing input proves mode validation happens before capture filesystem access.
        fixture.config["capture"] = json!(["missing"]);
        fs::write(&path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
        for mode in [AssessmentMode::Check, AssessmentMode::Mutate] {
            let error = CapturedProject::capture(&path, &fixture.scratch, Some(mode))
                .err()
                .unwrap();
            assert!(error.contains("require an explicit typecheck"), "{error}");
        }
        let error = CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap))
            .err()
            .unwrap();
        assert!(error.contains("missing"), "{error}");
        fixture.config["capture"] = json!(["src", "packages"]);
        fs::write(&path, serde_json::to_vec(&fixture.config).unwrap()).unwrap();
        drop(
            CapturedProject::capture(&path, &fixture.scratch, Some(AssessmentMode::Crap)).unwrap(),
        );
        fixture.assert_clean();
    }

    #[test]
    fn reporter_placeholders_are_arguments_only() {
        let fixture = Fixture::new();
        for pointer in [
            "/setups/0/test",
            "/setups/0/typecheck",
            "/setups/0/coverage/command",
        ] {
            for placeholder in ["{seshatReporter}", "{seshatEnvironment}"] {
                let mut config = fixture.config.clone();
                config["setups"][0]["typecheck"] = json!(["node", "-e", ""]);
                *config.pointer_mut(pointer).unwrap() = json!([format!("prefix/{placeholder}")]);
                let error = Config::parse(&serde_json::to_vec(&config).unwrap())
                    .err()
                    .unwrap();
                assert!(error.contains("not the program"), "{error}");
                *config.pointer_mut(pointer).unwrap() =
                    json!(["node", format!("--reporter={placeholder}")]);
                assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
            }
        }
        fixture.assert_clean();
    }

    #[test]
    fn configuration_rejects_ambiguity_before_capture() {
        let fixture = Fixture::new();
        assert!(Config::parse(&serde_json::to_vec(&fixture.config).unwrap()).is_ok());
        for workers in [json!(0), json!(-1), json!(1.5), json!("2"), Value::Null] {
            let mut config = fixture.config.clone();
            config["workers"] = workers;
            assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
        }
        let mutations: Vec<(&str, Value)> = vec![
            ("/typo", json!(true)),
            ("/capture", json!([])),
            ("/capture", json!(["src", "src/calc.ts"])),
            ("/capture", json!(["src/../packages"])),
            ("/capture", json!(["/tmp/project"])),
            ("/capture", json!(["src\\calc.ts"])),
            ("/capture", json!(["."])),
            ("/capture", json!([".git"])),
            ("/source/include", json!([])),
            ("/source/include", json!(["src/**bad"])),
            ("/source/include", json!(["src/*.{ts,tsx}"])),
            ("/source/exclude", json!(["!src/*.ts"])),
            ("/setups", json!([])),
            ("/setups/0/runner", json!("playwright")),
            ("/setups/0/test", json!("node --test")),
            ("/setups/0/test", json!([])),
            ("/setups/0/test", json!(["node", "bad\u{0000}arg"])),
            ("/setups/0/cwd", json!("../outside")),
            ("/setups/0/coverage/report", json!("../../original.ts")),
        ];
        for (pointer, value) in mutations {
            let mut config = fixture.config.clone();
            if pointer == "/typo" {
                config["typo"] = value;
            } else {
                *config.pointer_mut(pointer).unwrap() = value;
            }
            assert!(
                Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
                "accepted {config}"
            );
        }
        let raw = serde_json::to_string(&fixture.config).unwrap();
        for value in [
            json!([]),
            json!("tsc --noEmit"),
            json!(["node", "bad\u{0000}arg"]),
        ] {
            let mut config = fixture.config.clone();
            config["setups"][0]["typecheck"] = value;
            assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
        }
        let mut config = fixture.config.clone();
        config["setups"][0]["typecheckMutants"] = json!(true);
        config["setups"][0]
            .as_object_mut()
            .unwrap()
            .remove("typecheck");
        let error = Config::parse(&serde_json::to_vec(&config).unwrap())
            .err()
            .unwrap();
        assert!(
            error.contains("typecheckMutants requires typecheck"),
            "{error}"
        );
        config["setups"][0]["typecheck"] = json!(["node", "-e", ""]);
        assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
        config["setups"][0]["typecheckMutants"] = json!("yes");
        assert!(Config::parse(&serde_json::to_vec(&config).unwrap()).is_err());
        let duplicate = raw.replacen("\"capture\":", "\"capture\":[],\"capture\":", 1);
        assert!(Config::parse(duplicate.as_bytes()).is_err());
        let mut repeated = fixture.config.clone();
        repeated["setups"]
            .as_array_mut()
            .unwrap()
            .push(fixture.config["setups"][0].clone());
        assert!(Config::parse(&serde_json::to_vec(&repeated).unwrap()).is_err());
        repeated["setups"][1]["name"] = json!("another");
        assert!(Config::parse(&serde_json::to_vec(&repeated).unwrap()).is_err());
        fixture.assert_clean();
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_names_fail_before_capture_or_reporting() {
        use std::os::unix::ffi::OsStringExt;
        let mut fixture = Fixture::new();
        for byte in [0xfe, 0xff] {
            let mut name = b"value-".to_vec();
            name.push(byte);
            name.extend(b".ts");
            let path = fixture
                .project
                .join("src")
                .join(std::ffi::OsString::from_vec(name));
            if let Err(error) = fs::write(&path, "export const value = 1;") {
                // Some filesystems reject invalid bytes before a capture can encounter them.
                assert_eq!(error.raw_os_error(), Some(libc::EILSEQ));
                assert!(
                    load_config(&path)
                        .err()
                        .unwrap()
                        .contains("not valid UTF-8")
                );
                assert!(
                    OwnedDirectory::create(&path)
                        .err()
                        .unwrap()
                        .contains("not valid UTF-8")
                );
                assert!(
                    super::super::validated_slash_path(&path)
                        .unwrap_err()
                        .contains("not valid UTF-8")
                );
                fixture.assert_clean();
                return;
            }
        }
        assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
        fixture.assert_clean();
        fs::remove_dir_all(fixture.project.join("src")).unwrap();
        fixture.config["source"]["include"] = json!(["packages/**/*.ts"]);
        fixture.config["capture"] = json!(["packages"]);
        let invalid = std::ffi::OsString::from_vec(b"directory-\xff".to_vec());
        let scratch = fixture._directory.0.join(&invalid);
        fs::rename(&fixture.scratch, &scratch).unwrap();
        fixture.scratch = scratch;
        assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
        fixture.assert_clean();
        let project = fixture._directory.0.join("project-parent").join(invalid);
        fs::create_dir(project.parent().unwrap()).unwrap();
        fs::rename(&fixture.project, &project).unwrap();
        fixture.project = project;
        assert!(fixture.capture().err().unwrap().contains("not valid UTF-8"));
        let source = fixture.project.join("packages/rules/index.ts");
        assert!(
            super::super::validated_slash_path(&source)
                .unwrap_err()
                .contains("not valid UTF-8")
        );
        fixture.assert_clean();
    }

    #[test]
    fn git_case_variants_are_excluded_on_the_actual_filesystem() {
        let fixture = Fixture::new();
        let root = &fixture.project;
        // Probe this directory: macOS and Windows can both use case-sensitive storage.
        let aliases_git = root.join(".GIT/config").exists();
        if !aliases_git {
            fs::create_dir(root.join(".GIT")).unwrap();
            fs::write(root.join(".GIT/private.ts"), "must not copy").unwrap();
        }
        fs::create_dir_all(root.join("src/.GiT")).unwrap();
        fs::write(root.join("src/.GiT/private.ts"), "must not copy").unwrap();
        for scope_only in [true, false] {
            let mut entries = BTreeMap::new();
            walk(root, Path::new(""), scope_only, &mut entries).unwrap();
            assert!(!entries.keys().any(|path| path.components().any(|part| {
                part.as_os_str()
                    .to_str()
                    .unwrap()
                    .eq_ignore_ascii_case(".git")
            })));
            walk(root, Path::new(".GIT"), scope_only, &mut entries).unwrap();
            assert!(!entries.contains_key(Path::new(".GIT")));
        }
        let captured = fixture.capture().unwrap();
        assert!(!captured.directory.0.join("src/.GiT").exists());
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn unicode_names_remain_distinct_and_copies_are_private() {
        let fixture = Fixture::new();
        for name in ["value-🎸.ts", "value-�.ts"] {
            fs::write(
                fixture.project.join("src").join(name),
                "export const value = 1;",
            )
            .unwrap();
        }
        let captured = fixture.capture().unwrap();
        let files = captured.scope().files;
        for name in ["src/value-🎸.ts", "src/value-�.ts"] {
            assert!(files.iter().any(|file| file == name));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&captured.directory.0)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        // A collision must not adopt, truncate or clean up the existing directory.
        let marker = captured.directory.0.join("marker");
        fs::write(&marker, "owned").unwrap();
        assert!(OwnedDirectory::create_path(captured.directory.0.clone()).is_err());
        assert_eq!(fs::read_to_string(marker).unwrap(), "owned");
        drop(captured);
        fixture.assert_clean();
    }

    #[cfg(windows)]
    #[test]
    fn windows_literal_paths_reject_device_and_verbatim_only_names() {
        use std::os::windows::ffi::OsStringExt;
        let fixture = Fixture::new();
        let invalid = PathBuf::from(std::ffi::OsString::from_wide(&[0xd800]));
        assert!(
            validate_path(&invalid)
                .unwrap_err()
                .contains("not valid UTF-8")
        );
        for name in [
            "NUL.ts",
            "con",
            "aux.json",
            "PRN",
            "COM1.log",
            "lpt9",
            "COM¹",
            "LPT².txt",
            "CONIN$",
            "CONOUT$",
            "trailing.",
            "trailing ",
            "file:stream",
        ] {
            for pointer in ["/capture", "/setups/0/cwd", "/setups/0/coverage/report"] {
                let mut config = fixture.config.clone();
                *config.pointer_mut(pointer).unwrap() = if pointer == "/capture" {
                    json!([name])
                } else {
                    json!(name)
                };
                assert!(
                    Config::parse(&serde_json::to_vec(&config).unwrap()).is_err(),
                    "accepted {pointer}: {name}"
                );
            }
        }
        for name in ["COM10.ts", "NULL.ts", "普通 🎸.ts"] {
            assert!(validate_path(Path::new(name)).is_ok());
        }
        // Rust's verbatim path can create a real NUL.ts; Node's ordinary spelling is unsafe.
        let source = fs::canonicalize(fixture.project.join("src"))
            .unwrap()
            .join("NUL.ts");
        fs::write(&source, "export const value = 1;").unwrap();
        assert!(fs::metadata(&source).unwrap().is_file());
        assert!(
            fixture
                .capture()
                .err()
                .unwrap()
                .contains("ordinary Windows path")
        );
        fs::remove_file(source).unwrap();
        fixture.assert_clean();
    }

    #[cfg(windows)]
    #[test]
    fn windows_capture_inherits_acl_and_respects_denied_creation() {
        let _lock = super::super::platform::test_spawn_lock().lock().unwrap();
        let fixture = Fixture::new();
        let captured = fixture.capture().unwrap();
        let powershell = |path: &Path, script: &str| {
            let result = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .env("SESHAT_ACL_TEST_PATH", comparable_path(path))
                // CI runs under PowerShell 7; Windows PowerShell needs its own modules.
                .env_remove("PSModulePath")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        powershell(
            &captured.directory.0,
            r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            if ($acl.Access.Count -eq 0 -or @($acl.Access | Where-Object { -not $_.IsInherited }).Count -ne 0) { throw 'capture ACL did not inherit from scratch' }
        "#,
        );
        drop(captured);
        powershell(
            &fixture.scratch,
            r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
            $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($sid, 'CreateDirectories', 'Deny')
            $acl.AddAccessRule($rule)
            Set-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH -AclObject $acl
        "#,
        );
        let denied = OwnedDirectory::create(&fixture.scratch);
        powershell(
            &fixture.scratch,
            r#"
            $ErrorActionPreference = 'Stop'
            $acl = Get-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH
            $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
            $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($sid, 'CreateDirectories', 'Deny')
            $acl.RemoveAccessRuleSpecific($rule)
            Set-Acl -LiteralPath $env:SESHAT_ACL_TEST_PATH -AclObject $acl
        "#,
        );
        assert!(denied.err().unwrap().contains("create capture"));
        OwnedDirectory::create(&fixture.scratch)
            .unwrap()
            .close()
            .unwrap();
        fixture.assert_clean();
    }

    #[test]
    fn deep_capture_preserves_every_directory_and_source() {
        let fixture = Fixture::new();
        let mut relative = PathBuf::from("src");
        for _ in 0..128 {
            relative.push("d");
            fs::create_dir(fixture.project.join(&relative)).unwrap();
        }
        relative.push("deep.ts");
        fs::write(fixture.project.join(&relative), "export const value = 1;").unwrap();
        let captured = fixture.capture().unwrap();
        assert!(captured.sources.iter().any(|(path, _)| path == &relative));
        assert!(captured.directory.0.join(relative).is_file());
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn job_artifact_cleanup_preserves_other_jobs_and_failure_evidence() {
        use super::super::{CommandEvidence, job::JobOutcome};
        use crate::assessment::TestState;
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let receipt = directory.0.join("job.json");
        let observer = [
            directory.0.join("node-load-job.mjs"),
            directory.0.join("node-load-job.json"),
        ];
        let sidecars = [
            directory.0.join("job.json.load-1.json"),
            directory.0.join("job.json.events-hash"),
        ];
        let keep = [
            "other.json",
            "other.json.load-1.json",
            "node-load-other.mjs",
            "sources.json",
            "node-reporter.mjs",
        ];
        for path in [
            &receipt,
            &observer[0],
            &observer[1],
            &sidecars[0],
            &sidecars[1],
        ] {
            fs::write(path, "evidence").unwrap();
        }
        for name in keep {
            fs::write(directory.0.join(name), "keep").unwrap();
        }
        let receipt_json = json!({"complete":true});
        let evidence = |state| {
            let mut job = JobOutcome::example(None, false);
            job.diagnostic = Some("retained output".into());
            CommandEvidence::example(state, job, receipt_json.clone())
        };
        let mut outcome = evidence(TestState::Passed);
        outcome.job.as_mut().unwrap().cleanup_error = Some("process exit unconfirmed".into());
        outcome.clear_job_artifacts(&receipt, Some(&observer));
        assert!(receipt.exists() && observer[0].exists() && sidecars[0].exists());
        assert_eq!(
            outcome.job.as_ref().unwrap().cleanup_error.as_deref(),
            Some("process exit unconfirmed")
        );
        let mut outcome = evidence(TestState::Passed);
        outcome.clear_job_artifacts(&receipt, Some(&observer));
        outcome.clear_job_artifacts(&receipt, Some(&observer));
        assert!(
            !receipt.exists()
                && observer.iter().all(|p| !p.exists())
                && sidecars.iter().all(|p| !p.exists())
        );
        for name in keep {
            assert!(directory.0.join(name).exists());
        }
        assert!(!outcome.cleanup_failed());
        assert_eq!(outcome.receipt.as_ref(), Some(&receipt_json));
        assert_eq!(
            outcome.job.as_ref().unwrap().diagnostic.as_deref(),
            Some("retained output")
        );
        // An unexpected directory makes unlink fail without deleting its contents.
        fs::create_dir(&receipt).unwrap();
        for state in [
            TestState::Passed,
            TestState::Failed,
            TestState::TimedOut,
            TestState::Cancelled,
        ] {
            let mut outcome = evidence(state);
            outcome.clear_job_artifacts(&receipt, None);
            let job = outcome.job.as_ref().unwrap();
            assert!(
                job.cleanup_error
                    .as_deref()
                    .unwrap()
                    .contains("job artifacts")
            );
            assert_eq!(outcome.receipt.as_ref(), Some(&receipt_json));
            assert_eq!(job.diagnostic.as_deref(), Some("retained output"));
            assert_eq!(
                outcome.state,
                if matches!(state, TestState::Passed | TestState::Failed) {
                    TestState::ExecutionError
                } else {
                    state
                }
            );
        }
        directory.close().unwrap();
    }

    #[test]
    fn captured_bytes_and_workspace_links_do_not_alias_originals() {
        let fixture = Fixture::new();
        let external = fixture._directory.0.join("hard-linked-input.ts");
        fs::hard_link(fixture.project.join("src/calc.ts"), &external).unwrap();
        let captured = fixture.capture().unwrap();
        assert_eq!(
            captured
                .sources
                .iter()
                .map(|(path, _)| stable_path(path))
                .collect::<Vec<_>>(),
            [
                "packages/rules/index.ts",
                "src/calc.ts",
                "src/nested/render.tsx"
            ]
        );
        assert!(!captured.directory.0.join(".git").exists());
        assert!(!captured.directory.0.join("COMMAND-RAN").exists());
        let link = captured.directory.0.join("node_modules/@fixture/rules");
        assert!(within(
            &captured.directory.0,
            &fs::canonicalize(&link).unwrap()
        ));
        // Mutating both a copied file and a workspace dependency cannot write back.
        fs::write(captured.directory.0.join("src/calc.ts"), "changed\n").unwrap();
        fs::write(link.join("index.ts"), "changed\n").unwrap();
        assert!(fs::read_to_string(&external).unwrap().contains("value < 3"));
        assert!(
            fs::read_to_string(fixture.project.join("packages/rules/index.ts"))
                .unwrap()
                .contains("42")
        );
        // Analysis reads the captured immutable source bytes, not later mutable outputs.
        let report = captured.inspect().unwrap();
        assert_eq!(report["complete"], true);
        assert_eq!(report["commandsRun"], 0);
        assert_eq!(
            report["sources"][1]["analysis"]["mutants"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        fixture.assert_clean();
    }

    #[test]
    fn copied_workspace_resolves_with_real_node() {
        #[cfg(windows)]
        let _lock = super::super::platform::test_spawn_lock().lock().unwrap();
        let fixture = Fixture::new();
        let captured = fixture.capture().unwrap();
        let child = std::process::Command::new("node")
            .args([
                "--input-type=module",
                "-e",
                "import {answer} from '@fixture/rules'; if (answer() !== 42) process.exit(1);",
            ])
            .env_remove("NODE_OPTIONS")
            .current_dir(&captured.directory.0)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        drop(captured);
        fixture.assert_clean();
    }

    #[test]
    fn single_package_scope_does_not_require_workspace_capture() {
        let mut fixture = Fixture::new();
        fixture.config["source"]["include"] = json!(["src/**/*.ts", "src/**/*.tsx"]);
        fixture.config["capture"] = json!(["package.json", "src", "tests"]);
        let result = fixture.capture().unwrap().inspect().unwrap();
        assert_eq!(result["complete"], true);
        assert_eq!(result["rewrittenLinks"], 0);
        assert_eq!(result["sources"].as_array().unwrap().len(), 2);
        assert_eq!(result["sources"][0]["path"], "src/calc.ts");
        assert_eq!(result["sources"][1]["path"], "src/nested/render.tsx");
        fixture.assert_clean();
    }

    #[test]
    fn scope_cannot_silently_omit_selected_source() {
        for (include, exclude, capture) in [
            (json!(["src/**/*.ts"]), json!([]), json!(["package.json"])),
            (
                json!(["src/**/*.ts", "absent/**/*.ts"]),
                json!([]),
                json!(["src"]),
            ),
            (json!(["src/**/*.ts"]), json!(["**/*.ts"]), json!(["src"])),
        ] {
            let mut fixture = Fixture::new();
            fixture.config["source"]["include"] = include;
            fixture.config["source"]["exclude"] = exclude;
            fixture.config["capture"] = capture;
            assert!(fixture.capture().is_err());
            fixture.assert_clean();
        }
    }

    #[test]
    fn unsafe_links_fail_and_remove_partial_copies() {
        for kind in ["outside", "dangling", "cycle", "omitted"] {
            let mut fixture = Fixture::new();
            fs::create_dir(fixture.project.join("links")).unwrap();
            fixture.config["capture"]
                .as_array_mut()
                .unwrap()
                .push(json!("links"));
            let link = fixture.project.join("links/link");
            match kind {
                "outside" => {
                    let outside = fixture._directory.0.join("outside.txt");
                    fs::write(&outside, "untouched").unwrap();
                    create_link(&outside, &link).unwrap();
                }
                "dangling" => create_link(Path::new("absent"), &link).unwrap(),
                "cycle" => create_link(Path::new("link"), &link).unwrap(),
                "omitted" => {
                    fs::write(fixture.project.join("omitted.txt"), "not captured").unwrap();
                    create_link(Path::new("../omitted.txt"), &link).unwrap();
                }
                _ => unreachable!(),
            }
            assert!(fixture.capture().is_err(), "accepted {kind} link");
            fixture.assert_clean();
        }
    }

    #[test]
    fn selected_links_and_link_parents_are_rejected() {
        let mut fixture = Fixture::new();
        create_link(Path::new("calc.ts"), fixture.project.join("src/alias.ts")).unwrap();
        assert!(
            fixture
                .capture()
                .err()
                .unwrap()
                .contains("selected source must not")
        );
        fs::remove_file(fixture.project.join("src/alias.ts")).unwrap();
        create_link(Path::new("src"), fixture.project.join("alias")).unwrap();
        fixture.config["capture"]
            .as_array_mut()
            .unwrap()
            .push(json!("alias/calc.ts"));
        assert!(
            fixture
                .capture()
                .err()
                .unwrap()
                .contains("symbolic-link parent")
        );
        fixture.assert_clean();
    }

    #[test]
    fn invalid_setup_directory_and_nested_scratch_are_rejected() {
        let mut fixture = Fixture::new();
        fixture.config["setups"][0]["cwd"] = json!("not-captured");
        assert!(fixture.capture().is_err());
        fixture.assert_clean();
        fixture.config["setups"][0]["cwd"] = json!(".");
        fixture.scratch = fixture.project.join("scratch");
        fs::create_dir(&fixture.scratch).unwrap();
        assert!(
            fixture
                .capture()
                .err()
                .unwrap()
                .contains("outside the project")
        );
        fixture.assert_clean();
    }

    #[test]
    fn report_paths_reject_links_before_removal_or_reading() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        fs::write(root.join("original.json"), "{}").unwrap();
        fs::create_dir(root.join("reports")).unwrap();
        create_link(Path::new("original.json"), root.join("linked.json")).unwrap();
        create_link(Path::new("reports"), root.join("linked-parent")).unwrap();
        fs::hard_link(root.join("original.json"), root.join("hard.json")).unwrap();
        for relative in [
            "linked.json",
            "linked-parent/missing.json",
            "hard.json",
            "../outside.json",
        ] {
            for missing_ok in [true, false] {
                assert!(regular_path(root, &root.join(relative), missing_ok).is_err());
            }
        }
        assert!(regular_path(root, &root.join("reports/new.json"), true).is_ok());
        assert_eq!(
            fs::read_to_string(root.join("original.json")).unwrap(),
            "{}"
        );
        directory.close().unwrap();
    }
}
