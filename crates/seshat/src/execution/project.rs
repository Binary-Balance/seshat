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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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

fn regular_path(root: &Path, path: &Path, missing_ok: bool) -> Result<(), String> {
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
        remove(&self.0).map_err(|e| format!("cleanup {}: {e}", self.0.display()))?;
        self.0.clear();
        Ok(())
    }
}

// On Windows, files of a browser that has just been stopped can stay locked
// after its processes have gone, and removal fails with "in use" (32). std
// retries that without sleeping, which is too short: in #306 every timed lock
// had cleared 33-36 ms later, so the limit is generous. "Not empty" (145) is
// retried too, because Windows removes a deleted file only once its last
// handle closes. It was seen once on #306; its cause there is not known.
fn remove(path: &Path) -> std::io::Result<()> {
    // Timed from the first failure: removing a large copy can itself take seconds.
    let mut failed = None;
    loop {
        match fs::remove_dir_all(path) {
            Err(error)
                if cfg!(windows)
                    && matches!(error.raw_os_error(), Some(32 | 145))
                    && failed.get_or_insert_with(Instant::now).elapsed()
                        < Duration::from_secs(2) =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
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
mod tests;
