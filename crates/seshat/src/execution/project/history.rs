use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Config {
    #[serde(default = "default_window")]
    commit_window: u32,
}

fn default_window() -> u32 {
    100
}

pub struct Ranking {
    window: u32,
    evidence: Result<Evidence, &'static str>,
}

struct Evidence {
    commit: String,
    examined: u32,
    changes: HashMap<String, u32>,
}

struct CasePaths {
    deadline: Instant,
    directory_names: HashMap<PathBuf, Option<HashSet<OsString>>>,
}

impl Config {
    pub(super) fn validate(&self) -> Result<(), String> {
        if !(1..=10_000).contains(&self.commit_window) {
            return Err("historyRanking.commitWindow must be between 1 and 10000".into());
        }
        Ok(())
    }

    pub(super) fn read(&self, root: &Path, sources: &[(PathBuf, String)]) -> Ranking {
        Ranking {
            window: self.commit_window,
            evidence: read_history(root, sources, self.commit_window),
        }
    }
}

// The wall-clock budget for every Git command of one lookup.
#[cfg(not(test))]
const LOOKUP_BUDGET: Duration = Duration::from_secs(5);
// Windows tests share one process launch lock, and some hold it for a whole
// test, so waiting for it can use up a 5-second budget (#355).
#[cfg(test)]
const LOOKUP_BUDGET: Duration = Duration::from_secs(60);

fn read_history(
    root: &Path,
    sources: &[(PathBuf, String)],
    window: u32,
) -> Result<Evidence, &'static str> {
    let deadline = Instant::now() + LOOKUP_BUDGET;
    let run = |args: &[&str]| git(root, args, deadline);
    let unavailable = "no Git working tree with a readable HEAD";
    let (found, info) = run(&[
        "rev-parse",
        "--is-inside-work-tree",
        "--is-shallow-repository",
        "--verify",
        "HEAD",
    ])?;
    if !found {
        return Err(unavailable);
    }
    let mut lines = std::str::from_utf8(&info).map_err(|_| unavailable)?.lines();
    let (Some("true"), Some(shallow @ ("true" | "false")), Some(commit)) =
        (lines.next(), lines.next(), lines.next())
    else {
        return Err(unavailable);
    };
    if !is_commit_id(commit) {
        return Err(unavailable);
    }

    // The oldest diff in a shallow window also needs its parent tree.
    let (listed, commits) = run(&[
        "rev-list",
        "--first-parent",
        &format!("--max-count={}", window + 1),
        commit,
        "--",
    ])?;
    let failed = "Git could not read the commit window";
    let commits = std::str::from_utf8(&commits).map_err(|_| failed)?.lines();
    let count = commits.clone().count() as u32;
    if !listed || count == 0 || count > window + 1 {
        return Err(failed);
    }
    if shallow == "true" && count <= window {
        // A shallow boundary on another branch can leave this first-parent chain complete.
        let oldest = commits.last().filter(|id| is_commit_id(id)).ok_or(failed)?;
        let (read, contents) = run(&["cat-file", "commit", oldest])?;
        if !read {
            return Err(failed);
        }
        let is_root = contents
            .split(|byte| *byte == b'\n')
            .nth(1)
            .is_some_and(|header| header.starts_with(b"author "));
        if !is_root {
            return Err("shallow Git history lacks the requested commits and their parent");
        }
    }

    let mut case_paths = CasePaths {
        deadline,
        directory_names: HashMap::new(),
    };
    let (tree, project_prefix) = project_tree(root, commit, &mut case_paths)?;
    // Git treats an explicit relative prefix as raw text, including the separator.
    let relative = project_prefix.map_or_else(
        || "--relative".into(),
        |prefix| format!("--relative={prefix}/"),
    );
    let (listed, paths) = run(&[
        "log",
        "--first-parent",
        "--diff-merges=first-parent",
        "--root",
        &relative,
        "--no-follow",
        "--no-show-signature",
        "--no-notes",
        "--no-decorate",
        "--no-color",
        "--format=",
        "--name-only",
        "-z",
        "-O/dev/null",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        &format!("--max-count={window}"),
        commit,
        "--",
    ])?;
    if !listed {
        return Err(failed);
    }
    let source_paths = history_paths(root, sources, &tree, &mut case_paths)?;
    let mut changes: HashMap<_, _> = source_paths
        .iter()
        .map(|(_, path)| (path.as_str(), 0))
        .collect();
    for path in git_paths(&paths) {
        if let Some(count) = changes.get_mut(path) {
            *count += 1;
        }
    }
    let changes = source_paths
        .iter()
        .map(|(report_path, git_path)| (report_path.clone(), changes[git_path.as_str()]))
        .collect();
    lookup_time_left(deadline)?;
    Ok(Evidence {
        commit: commit.to_owned(),
        examined: count.min(window),
        changes,
    })
}

fn is_commit_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn project_tree(
    root: &Path,
    commit: &str,
    case_paths: &mut CasePaths,
) -> Result<(Vec<u8>, Option<String>), &'static str> {
    let deadline = case_paths.deadline;
    let failed = "Git could not read the project tree";
    let (listed, tree) = git(
        root,
        &["ls-tree", "--name-only", "-r", "-z", commit, "--"],
        deadline,
    )?;
    if !listed {
        return Err(failed);
    }
    if !tree.is_empty() {
        return Ok((tree, None));
    }

    // Git's default relative lookup uses the live directory spelling, even for a case alias.
    let (listed, prefix) = git(root, &["rev-parse", "--show-prefix"], deadline)?;
    let prefix = std::str::from_utf8(&prefix)
        .map_err(|_| failed)?
        .trim_end_matches(['\n', '\r']);
    if !listed {
        return Err(failed);
    }
    if prefix.is_empty() {
        return Ok((tree, None));
    }
    let prefix = prefix.strip_suffix('/').ok_or(failed)?;
    let project = Path::new(prefix);
    let repository = root.ancestors().nth(project.iter().count()).ok_or(failed)?;
    let (listed, directories) = git(
        repository,
        &["ls-tree", "--name-only", "-r", "-d", "-z", commit, "--"],
        deadline,
    )?;
    if !listed {
        return Err(failed);
    }
    let mut candidates = git_paths(&directories).filter(|path| path.eq_ignore_ascii_case(prefix));
    if let Some(candidate) = candidates.next()
        && candidates.next().is_none()
        && case_paths.matches(repository, project, Path::new(candidate))?
    {
        let (listed, tree) = git(
            repository,
            &[
                "ls-tree",
                "--name-only",
                "-r",
                "-z",
                &format!("{commit}:{candidate}"),
                "--",
            ],
            deadline,
        )?;
        if !listed {
            return Err(failed);
        }
        return Ok((tree, Some(candidate.into())));
    }
    Ok((tree, None))
}

fn git_paths(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|path| std::str::from_utf8(path).ok())
}

fn history_paths(
    root: &Path,
    sources: &[(PathBuf, String)],
    tree: &[u8],
    case_paths: &mut CasePaths,
) -> Result<Vec<(String, String)>, &'static str> {
    let tracked: HashSet<_> = git_paths(tree).collect();
    let mut aliases = HashMap::new();
    for &path in &tracked {
        aliases
            .entry(path.to_ascii_lowercase())
            .and_modify(|alias| *alias = None)
            .or_insert(Some(path));
    }
    sources
        .iter()
        .map(|(path, _)| {
            lookup_time_left(case_paths.deadline)?;
            let report = super::stable_path(path);
            // Match aliases to HEAD spelling so case-only renames keep distinct histories.
            let mut git = report.as_str();
            if !tracked.contains(git)
                && let Some(Some(candidate)) = aliases.get(&report.to_ascii_lowercase())
                && case_paths.matches(root, path, Path::new(candidate))?
            {
                git = candidate;
            }
            let git = git.to_owned();
            Ok((report, git))
        })
        .collect()
}

impl CasePaths {
    fn matches(
        &mut self,
        root: &Path,
        report: &Path,
        tracked: &Path,
    ) -> Result<bool, &'static str> {
        let mut parent = root.to_path_buf();
        for (left, right) in report.iter().zip(tracked.iter()) {
            if left != right {
                lookup_time_left(self.deadline)?;
                if !parent.join(left).exists() || !parent.join(right).exists() {
                    return Ok(false);
                }
                // Reuse names when several sources share the same configured directory alias.
                let names = match self.directory_names.entry(parent.clone()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        entry.insert(read_directory_names(&parent, self.deadline)?)
                    }
                };
                if names
                    .as_ref()
                    .is_none_or(|names| names.contains(left) && names.contains(right))
                {
                    return Ok(false);
                }
            }
            parent.push(left);
        }
        Ok(true)
    }
}

fn read_directory_names(
    parent: &Path,
    deadline: Instant,
) -> Result<Option<HashSet<OsString>>, &'static str> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Ok(None);
    };
    let mut names = HashSet::new();
    for entry in entries {
        lookup_time_left(deadline)?;
        let Ok(entry) = entry else { return Ok(None) };
        names.insert(entry.file_name());
    }
    Ok(Some(names))
}

fn lookup_time_left(deadline: Instant) -> Result<Duration, &'static str> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err("Git history lookup timed out");
    }
    Ok(timeout)
}

fn git(root: &Path, args: &[&str], deadline: Instant) -> Result<(bool, Vec<u8>), &'static str> {
    let mut command = Command::new("git");
    command
        .args(["--no-pager", "--no-replace-objects"])
        .args(args)
        .current_dir(super::comparable_path(root))
        // An empty graft filename disables legacy local history rewrites.
        .env("GIT_GRAFT_FILE", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0");
    // Use the repository containing the configured project, even inside a Git hook.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_PREFIX",
        "GIT_SHALLOW_FILE",
        "GIT_NAMESPACE",
    ] {
        command.env_remove(name);
    }
    let (result, stdout) =
        super::super::job::run_with_stdout(&mut command, lookup_time_left(deadline)?)
            .map_err(|_| "Git is unavailable or could not be started")?;
    if result.timed_out {
        return Err("Git history lookup timed out");
    }
    if result.output_truncated {
        return Err("Git history output exceeded the capture limit");
    }
    if !result.is_clean() {
        return Err("Git history lookup did not complete");
    }
    Ok((result.exit == Some(0), stdout))
}

impl Ranking {
    /// The commits examined, or why ranking was skipped.
    pub(crate) fn examined(&self) -> Result<u32, &'static str> {
        self.evidence
            .as_ref()
            .map(|evidence| evidence.examined)
            .map_err(|reason| *reason)
    }

    /// How many examined commits changed each source; absent when skipped.
    pub(crate) fn changes(&self) -> Option<&HashMap<String, u32>> {
        self.evidence
            .as_ref()
            .ok()
            .map(|evidence| &evidence.changes)
    }

    /// The report's `historyRanking`.
    pub(crate) fn json(&self) -> Value {
        match &self.evidence {
            Ok(evidence) => json!({"state":"ranked","commitWindow":self.window,
                "commit":evidence.commit,"commitsExamined":evidence.examined}),
            Err(reason) => json!({"state":"skipped","commitWindow":self.window,"reason":reason}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::project::{
        AssessmentMode, CapturedProject, comparable_path, tests::Fixture,
    };

    fn git(root: &Path, args: &[&str]) -> String {
        #[cfg(windows)]
        let _lock = crate::execution::platform::test_spawn_lock()
            .lock()
            .unwrap();
        let mut command = Command::new("git");
        // Keep writes inside this fixture even when tests are run by a Git hook.
        command.env_clear();
        for key in ["PATH", "SystemRoot", "WINDIR", "TMP", "TEMP", "TMPDIR"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        let output = command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                comparable_path(&root.join("unused-git-config")),
            )
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args([
                "-c",
                "user.name=Seshat fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=unused-hooks",
            ])
            .args(args)
            .current_dir(comparable_path(root))
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    /// A project in a new Git repository with no commits, with
    /// `historyRanking` enabled in the returned config.
    fn repository_fixture() -> (Fixture, Value) {
        let mut fixture = Fixture::new();
        fixture.config["setups"][0]["test"] = json!([
            "node",
            "-e",
            r#"
            require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({
                version: 1, executionId: process.env.SESHAT_EXECUTION_ID,
                node: process.versions.node, complete: true, passed: 1, failed: 0, errors: 0
            }));
        "#
        ]);
        let repository = &fixture._directory.0;
        fs::remove_file(fixture.project.join(".git/config")).unwrap();
        fs::remove_dir(fixture.project.join(".git")).unwrap();
        git(repository, &["init", "--initial-branch=main"]);
        let mut config = fixture.config.clone();
        config["historyRanking"] = json!({});
        (fixture, config)
    }

    fn assess(fixture: &Fixture, config: &Value) -> Value {
        let config_path = fixture.project.join("seshat.json");
        fs::write(&config_path, serde_json::to_vec(config).unwrap()).unwrap();
        let mut project =
            CapturedProject::capture(&config_path, &fixture.scratch, Some(AssessmentMode::Crap))
                .unwrap();
        let ranking = project.take_history_ranking();
        let mut result = project
            .assess_with_strategy(AssessmentMode::Crap, false, false)
            .unwrap();
        if let Some(ranking) = ranking {
            result.rank(ranking);
        }
        result.json()
    }

    /// Commits a history whose first-parent chain has three commits:
    /// calc.ts changes in two, render.tsx in one (renamed on a merged
    /// topic branch) and index.ts in none. Returns the head and topic
    /// commits. Also configures a missing diff.orderFile, which every
    /// later lookup must ignore.
    fn commit_history(repository: &Path) -> (String, String) {
        let calc = "project/src/calc.ts";
        let render = "project/src/nested/render.tsx";
        fs::rename(repository.join(render), repository.join("draft.tsx")).unwrap();
        git(repository, &["add", "--force", "--", calc, "draft.tsx"]);
        git(repository, &["commit", "-m", "Initial sources"]);
        git(repository, &["checkout", "-b", "topic"]);
        let original = fs::read_to_string(repository.join(calc)).unwrap();
        fs::write(repository.join(calc), format!("{original}// edited\n")).unwrap();
        git(repository, &["mv", "--", "draft.tsx", render]);
        git(repository, &["add", "--", calc]);
        git(repository, &["commit", "-m", "Edit and rename sources"]);
        git(repository, &["checkout", "main"]);
        git(repository, &["merge", "--no-ff", "--no-edit", "topic"]);
        fs::write(repository.join("README.md"), "Another project's file.\n").unwrap();
        git(repository, &["add", "--force", "--", "README.md"]);
        git(repository, &["commit", "-m", "Unrelated change"]);
        let head = git(repository, &["rev-parse", "HEAD"]);
        let topic = git(repository, &["rev-parse", "topic"]);
        git(
            repository,
            &["config", "diff.orderFile", "missing-order-file"],
        );
        (head, topic)
    }

    #[test]
    fn history_ranking_is_skipped_without_changing_the_assessment() {
        let (fixture, config) = repository_fixture();
        let baseline = assess(&fixture, &fixture.config);
        assert_eq!(baseline["complete"], true, "{baseline}");
        assert!(baseline.get("historyRanking").is_none());
        let skipped = assess(&fixture, &config);
        assert_eq!(skipped["historyRanking"]["state"], "skipped");
        assert_eq!(skipped["historyRanking"]["commitWindow"], 100);
        for key in ["complete", "jobsAttempted", "sources"] {
            assert_eq!(skipped[key], baseline[key]);
        }
        fixture.assert_clean();
    }

    #[test]
    fn history_ranking_orders_sources_without_changing_their_results() {
        let (fixture, config) = repository_fixture();
        let baseline = assess(&fixture, &fixture.config);
        assert_eq!(baseline["complete"], true, "{baseline}");
        let repository = &fixture._directory.0;
        let (head, _) = commit_history(repository);
        let grafts = repository.join(".git/info/grafts");
        fs::write(&grafts, format!("{head}\n")).unwrap();

        let ranked = assess(&fixture, &config);
        assert_eq!(
            ranked["historyRanking"],
            json!({"state":"ranked","commitWindow":100,"commit":head,"commitsExamined":3})
        );
        assert_eq!(ranked["sources"][0]["path"], "src/calc.ts");
        assert_eq!(ranked["sources"][0]["changedCommits"], 2);
        assert_eq!(ranked["sources"][1]["path"], "src/nested/render.tsx");
        assert_eq!(ranked["sources"][1]["changedCommits"], 1);
        assert_eq!(ranked["sources"][2]["path"], "packages/rules/index.ts");
        assert_eq!(ranked["sources"][2]["changedCommits"], 0);
        for (ranked_index, baseline_index) in [(0, 1), (1, 2), (2, 0)] {
            assert_eq!(
                ranked["sources"][ranked_index]["result"],
                baseline["sources"][baseline_index]["result"]
            );
        }
        for key in ["complete", "jobsAttempted"] {
            assert_eq!(ranked[key], baseline[key]);
        }
        assert_eq!(assess(&fixture, &config)["sources"], ranked["sources"]);
        fixture.assert_clean();
    }

    #[test]
    fn history_ranking_follows_first_parents_past_a_shallow_merged_side() {
        let (fixture, config) = repository_fixture();
        let repository = &fixture._directory.0;
        let (_, topic) = commit_history(repository);
        let ranked = assess(&fixture, &config);
        assert_eq!(ranked["historyRanking"]["state"], "ranked", "{ranked}");

        // Only the merged side is shallow, so the first-parent chain can reach its root.
        let shallow_marker = repository.join(".git/shallow");
        fs::write(&shallow_marker, format!("{topic}\n")).unwrap();
        let side_shallow = assess(&fixture, &config);
        assert_eq!(side_shallow["historyRanking"], ranked["historyRanking"]);
        assert_eq!(side_shallow["sources"], ranked["sources"]);
        fixture.assert_clean();
    }

    #[test]
    fn history_ranking_examines_only_its_commit_window() {
        let (fixture, mut config) = repository_fixture();
        let baseline = assess(&fixture, &fixture.config);
        assert_eq!(baseline["complete"], true, "{baseline}");
        commit_history(&fixture._directory.0);
        config["historyRanking"]["commitWindow"] = json!(1);
        let tied = assess(&fixture, &config);
        assert_eq!(
            tied["historyRanking"]["commitsExamined"], 1,
            "{}",
            tied["historyRanking"]
        );
        for (actual, expected) in tied["sources"]
            .as_array()
            .unwrap()
            .iter()
            .zip(baseline["sources"].as_array().unwrap())
        {
            assert_eq!(actual["path"], expected["path"]);
            assert_eq!(actual["changedCommits"], 0);
        }
        fixture.assert_clean();
    }

    #[test]
    fn history_lookup_uses_a_shallow_boundary_tree_as_a_parent() {
        let (fixture, _) = repository_fixture();
        let repository = &fixture._directory.0;
        commit_history(repository);
        // A shallow boundary's own diff is unavailable, but its tree can serve as a parent.
        git(
            repository,
            &["clone", "--no-local", "--depth=2", ".", "shallow"],
        );
        let shallow_project = repository.join("shallow/project");
        let sources = [(PathBuf::from("src/calc.ts"), String::new())];
        for (window, state) in [(1, "ranked"), (2, "skipped")] {
            let settings: Config = serde_json::from_value(json!({"commitWindow":window})).unwrap();
            let ranking = settings.read(&shallow_project, &sources);
            assert_eq!(ranking.json()["state"], state);
        }
    }

    #[test]
    fn history_counts_changes_under_the_sources_own_spelling() {
        let (fixture, _) = repository_fixture();
        let alias = "SRC/calc.ts";
        // Only a case-insensitive file system can spell the source this way.
        if !fixture.project.join(alias).is_file() {
            return;
        }
        let repository = &fixture._directory.0;
        commit_history(repository);
        let directory = fixture.project.join("src");
        let intermediate = fixture.project.join("rename-in-progress");
        let settings: Config = serde_json::from_value(json!({})).unwrap();
        let verify_path = |project: &Path, source: &str| {
            let ranking = settings.read(project, &[(PathBuf::from(source), String::new())]);
            // Counted under the source's own path, however Git spells it.
            assert_eq!(ranking.changes().unwrap().get(source), Some(&2));
        };
        verify_path(&fixture.project, alias);
        fs::rename(&directory, &intermediate).unwrap();
        fs::rename(&intermediate, fixture.project.join("SRC")).unwrap();
        verify_path(&fixture.project, "src/calc.ts");
        verify_path(&fixture.project, alias);

        let temporary = repository.join("project-rename-in-progress");
        let renamed = repository.join("PROJECT");
        fs::rename(&fixture.project, &temporary).unwrap();
        fs::rename(&temporary, &renamed).unwrap();
        verify_path(&renamed, alias);
    }
}
