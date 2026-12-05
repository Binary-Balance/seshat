use super::super::tests::capture_artifact_checks;
use super::*;
use crate::analysis::default_mutation_operators;
use crate::execution::project::{AssessmentMode, create_link, tests::Fixture};
use serde_json::json;

#[test]
fn mutation_plan_preserves_analysis_ids_and_report_metadata() {
    let fixture = Fixture::new();
    let mut captured = fixture.capture().unwrap();
    captured.sources = vec![
        (
            "src/first.ts".into(),
            "export const first = (a: number, b: number) => [(a < b), (a === b)];".into(),
        ),
        ("src/broken.ts".into(), "export const broken = ;".into()),
        (
            "src/second.ts".into(),
            "export function second(a: number) { return a > 0; } boot();".into(),
        ),
    ];
    let facts: Vec<_> = captured
        .sources
        .iter()
        .map(|(path, source)| Analysis::inspect(&stable_path(path), source))
        .collect();
    assert!(facts[1].is_err());
    let progress = Progress {
        enabled: false,
        started: Instant::now(),
    };
    let mut workers = captured.prepare_workers(0, &progress);
    let (result, _) = captured.mutate(
        &MutationContext {
            facts: &facts,
            baselines: &[TestState::Passed],
            evidence: Path::new("unused"),
            progress: &progress,
            mutant_timeouts: &[],
        },
        false,
        MutationKind::Operators { switching: false },
        &mut workers,
    );
    let result = result.json();
    assert_eq!(result["planned"], 5);
    assert_eq!(result["jobsAttempted"], 0);
    assert_eq!(
        result["enabledOperators"],
        json!(default_mutation_operators())
    );
    assert_eq!(
        result["perOperator"],
        json!([
            {"operator":"<","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":2,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
            {"operator":"===","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":1,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
            {"operator":">","kind":"comparison","eligibleSites":1,"excludedSites":0,"planned":2,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0},
            {"operator":"expression-statement","kind":"statement","eligibleSites":0,"excludedSites":1,"planned":0,"equivalent":0,"compileErrors":0,"completed":0,"jobsAttempted":0,"executionMs":0.0}
        ])
    );
    let outcomes = result["outcomes"].as_array().unwrap();
    for (id, (source_index, local_id)) in [(0, 0), (0, 1), (0, 2), (2, 0), (2, 1)]
        .into_iter()
        .enumerate()
    {
        let row = &outcomes[id];
        let definition = &facts[source_index].as_ref().unwrap().json()["mutants"][local_id];
        assert_eq!(row["id"], id);
        assert_eq!(row["localId"], local_id);
        assert_eq!(row["path"], stable_path(&captured.sources[source_index].0));
        for key in ["kind", "offset", "original", "replacement"] {
            assert_eq!(row[key], definition[key], "mutant {id}: {key}");
        }
        assert_eq!(row["setups"], json!([{"name":"unit","state":"not-run"}]));
        assert_eq!(row["verdict"], "not-run");
    }
    drop(captured);
    fixture.assert_clean();
}

#[test]
fn live_timeout_counts_require_every_setup_to_resolve() {
    let progress = Progress {
        enabled: false,
        started: Instant::now(),
    };
    for (states, timed_out, counted) in [
        (vec![TestState::CountedTimeout, TestState::Passed], 0, 1),
        (vec![TestState::CountedTimeout, TestState::NotRun], 1, 0),
        (vec![TestState::CountedTimeout], 1, 0),
    ] {
        let mut live = MutationProgress {
            started: 1,
            ..MutationProgress::default()
        };
        live.update(&progress, 1, true, &states, 2, "mutation");
        assert_eq!(
            (live.timed_out, live.counted_timeouts, live.not_run),
            (timed_out, counted, 0)
        );
    }
}

#[test]
fn workers_follow_the_plan() {
    let fixture = Fixture::new();
    let captured = capture_artifact_checks(&fixture);
    let report = captured.assess(AssessmentMode::Mutate, false).unwrap();
    assert_eq!(report["complete"], true, "{report}");
    assert_eq!(report["mutation"]["planned"], 2);
    assert_eq!(report["mutation"]["workersUsed"], 2);
    assert_eq!(report["mutation"]["completed"], 2);
    fixture.assert_clean();
}

#[test]
fn an_invalid_link_fails_worker_preparation() {
    // A generated invalid link fails worker preparation without disk exhaustion.
    let fixture = Fixture::new();
    let captured = capture_artifact_checks(&fixture);
    create_link("missing", captured.directory.0.join("generated-link")).unwrap();
    let report = captured.assess(AssessmentMode::Mutate, false).unwrap();
    assert_eq!(report["complete"], false);
    assert_eq!(report["mutation"]["planned"], 2);
    assert_eq!(report["mutation"]["workersUsed"], 0);
    assert_eq!(report["mutation"]["notRun"], 2);
    assert!(report["mutation"]["score"].is_null());
    assert!(
        report["mutation"]["error"]
            .as_str()
            .unwrap()
            .contains("resolve link")
    );
    fixture.assert_clean();
}
