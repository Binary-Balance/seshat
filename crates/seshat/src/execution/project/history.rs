use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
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

pub(super) struct Ranking {
    window: u32,
    evidence: Result<Evidence, &'static str>,
}

struct Evidence {
    commit: String,
    examined: u32,
    changes: HashMap<String, u32>,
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

fn read_history(
    root: &Path,
    sources: &[(PathBuf, String)],
    window: u32,
) -> Result<Evidence, &'static str> {
    let deadline = Instant::now() + Duration::from_secs(5);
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
    if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(unavailable);
    }

    // The oldest diff in a shallow window also needs its parent tree.
    let (listed, count) = run(&[
        "rev-list",
        "--first-parent",
        "--count",
        &format!("--max-count={}", window + 1),
        commit,
        "--",
    ])?;
    let failed = "Git could not read the commit window";
    let count: u32 = std::str::from_utf8(&count)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|count| listed && *count > 0 && *count <= window + 1)
        .ok_or(failed)?;
    if shallow == "true" && count <= window {
        return Err("shallow Git history lacks the requested commits and their parent");
    }

    let (listed, paths) = run(&[
        "log",
        "--first-parent",
        "--diff-merges=first-parent",
        "--root",
        "--relative",
        "--no-follow",
        "--no-show-signature",
        "--no-notes",
        "--no-decorate",
        "--no-color",
        "--format=",
        "--name-only",
        "-z",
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
    let mut changes: HashMap<_, _> = sources
        .iter()
        .map(|(path, _)| (super::stable_path(path), 0))
        .collect();
    for bytes in paths.split(|byte| *byte == 0) {
        if let Ok(path) = std::str::from_utf8(bytes)
            && let Some(count) = changes.get_mut(path)
        {
            *count += 1;
        }
    }
    Ok(Evidence {
        commit: commit.to_owned(),
        examined: count.min(window),
        changes,
    })
}

fn git(root: &Path, args: &[&str], deadline: Instant) -> Result<(bool, Vec<u8>), &'static str> {
    let mut command = Command::new("git");
    command
        .args(["--no-pager", "--no-replace-objects"])
        .args(args)
        .current_dir(super::comparable_path(root))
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
        "GIT_SHALLOW_FILE",
        "GIT_GRAFT_FILE",
        "GIT_NAMESPACE",
    ] {
        command.env_remove(name);
    }
    let timeout = deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err("Git history lookup timed out");
    }
    let (result, stdout) = super::super::job::run_with_stdout(&mut command, timeout)
        .map_err(|_| "Git is unavailable or could not be started")?;
    if result["timedOut"] == true {
        return Err("Git history lookup timed out");
    }
    if result["outputTruncated"] == true {
        return Err("Git history output exceeded the capture limit");
    }
    if result["cancelled"] == true
        || ["error", "cleanupError", "pipeError"]
            .iter()
            .any(|key| !result[key].is_null())
    {
        return Err("Git history lookup did not complete");
    }
    Ok((result["exit"] == 0, stdout))
}

impl Ranking {
    pub(super) fn present(self, result: &mut Value) {
        let evidence = match self.evidence {
            Ok(evidence) => evidence,
            Err(reason) => {
                result["historyRanking"] =
                    json!({"state":"skipped","commitWindow":self.window,"reason":reason});
                return;
            }
        };
        result["historyRanking"] = json!({"state":"ranked","commitWindow":self.window,
            "commit":evidence.commit,"commitsExamined":evidence.examined});
        if let Some(sources) = result["sources"].as_array_mut() {
            for source in sources.iter_mut() {
                let path = source["path"].as_str().expect("source rows have paths");
                source["changedCommits"] = json!(evidence.changes[path]);
            }
            sources.sort_by(|left, right| {
                right["changedCommits"]
                    .as_u64()
                    .cmp(&left["changedCommits"].as_u64())
                    .then_with(|| left["path"].as_str().cmp(&right["path"].as_str()))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::project::{
        AssessmentMode, CapturedProject, comparable_path, tests::Fixture,
    };
    use std::fs;

    #[test]
    fn history_ranking_uses_the_repository_without_changing_the_assessment() {
        fn git(root: &Path, args: &[&str]) -> String {
            #[cfg(windows)]
            let _lock = crate::execution::platform::test_spawn_lock()
                .lock()
                .unwrap();
            let output = std::process::Command::new("git")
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
        let config_path = fixture.project.join("seshat.json");
        let assess = |config: &Value| {
            fs::write(&config_path, serde_json::to_vec(config).unwrap()).unwrap();
            CapturedProject::capture(&config_path, &fixture.scratch, Some(AssessmentMode::Crap))
                .unwrap()
                .assess(AssessmentMode::Crap, false)
                .unwrap()
        };
        let baseline = assess(&fixture.config);
        assert_eq!(baseline["complete"], true, "{baseline}");
        assert!(baseline.get("historyRanking").is_none());
        let mut config = fixture.config.clone();
        config["historyRanking"] = json!({});
        let skipped = assess(&config);
        assert_eq!(skipped["historyRanking"]["state"], "skipped");
        assert_eq!(skipped["historyRanking"]["commitWindow"], 100);
        for key in ["complete", "jobsAttempted", "sources"] {
            assert_eq!(skipped[key], baseline[key]);
        }

        let calc = "project/src/calc.ts";
        let render = "project/src/nested/render.tsx";
        fs::rename(repository.join(render), repository.join("draft.tsx")).unwrap();
        git(repository, &["init", "--initial-branch=main"]);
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

        let ranked = assess(&config);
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
        assert_eq!(assess(&config)["sources"], ranked["sources"]);

        config["historyRanking"]["commitWindow"] = json!(1);
        let tied = assess(&config);
        assert_eq!(tied["historyRanking"]["commitsExamined"], 1);
        for (actual, expected) in tied["sources"]
            .as_array()
            .unwrap()
            .iter()
            .zip(baseline["sources"].as_array().unwrap())
        {
            assert_eq!(actual["path"], expected["path"]);
            assert_eq!(actual["changedCommits"], 0);
        }

        // A shallow boundary's own diff is unavailable, but its tree can serve as a parent.
        git(
            repository,
            &["clone", "--no-local", "--depth=2", ".", "shallow"],
        );
        let captured = fixture.capture().unwrap();
        let shallow_project = repository.join("shallow/project");
        for (window, state) in [(1, "ranked"), (2, "skipped")] {
            let settings: Config = serde_json::from_value(json!({"commitWindow":window})).unwrap();
            let mut result = json!({});
            settings
                .read(&shallow_project, &captured.sources)
                .present(&mut result);
            assert_eq!(result["historyRanking"]["state"], state);
        }
        drop(captured);
        fixture.assert_clean();
    }
}
