use super::super::super::mutation_report::{Equivalence, MutantKind};
use super::super::MutationKind;
use super::*;
use crate::execution::project::{
    FILE_IO_HOOK, stable_path,
    tests::{Fixture, swap_during_io},
};
use serde_json::json;
use std::fs;

#[test]
fn zero_coverage_setup_resolves_before_a_stop() {
    let fixture = Fixture::new();
    let mut captured = fixture.capture().unwrap();
    captured
        .sources
        .retain(|(path, _)| path == Path::new("src/calc.ts"));
    let mut second = captured.config.setups[0].clone();
    second.name = "second".into();
    captured.config.setups.push(second);
    captured.test_selection = vec![
        Ok(selection::SetupEvidence::unexecuted(1)),
        Err("disabled".into()),
    ];
    let facts = first_source_facts(&captured);
    let mutant = first_operator_mutant(&captured, &facts);
    // A stop before the second setup's job must keep the first setup's verified skip.
    let result = captured.run_mutant(
        facts[0].as_ref().unwrap(),
        &mutant,
        &MutantJob {
            evidence: Path::new("receipts"),
            switching: false,
            mutant_timeouts: &[],
            stopped: &AtomicBool::new(true),
        },
    );
    assert_eq!(result.states, [TestState::Passed]);
    assert_eq!(result.jobs, 0);
    assert!(result.restoration_error.is_none());
    let rows: Vec<_> = result.setups.into_iter().map(MutantSetup::json).collect();
    assert_eq!(rows[0]["state"], "no-coverage");
    assert_eq!(rows[0]["jobsAttempted"], 0);
    assert_eq!(rows[1]["state"], "not-run");
    drop(captured);
    fixture.assert_clean();
}

#[test]
fn declared_zero_coverage_mutants_still_run_their_tests() {
    let fixture = Fixture::new();
    let mut captured = fixture.capture().unwrap();
    captured
        .sources
        .retain(|(path, _)| path == Path::new("src/calc.ts"));
    captured.config.setups[0].test = vec![
        "node".into(),
        "-e".into(),
        r#"
            require('fs').writeFileSync(process.env.SESHAT_RECEIPT, JSON.stringify({version:1,
                executionId:process.env.SESHAT_EXECUTION_ID, node:process.versions.node,
                complete:true, passed:1, failed:0, errors:0}));
        "#
        .into(),
    ];
    captured.test_selection = vec![Ok(selection::SetupEvidence::unexecuted(1))];
    let facts = first_source_facts(&captured);
    let evidence = captured.prepare_evidence().unwrap();
    for (declared, jobs, selection) in [
        (
            false,
            0,
            json!({"mode":"no-coverage","reason":"verified-zero-coverage"}),
        ),
        (
            true,
            1,
            json!({"mode":"full","reason":"declared-equivalent"}),
        ),
    ] {
        let mut mutant = first_operator_mutant(&captured, &facts);
        if let MutantKind::Operator { equivalence, .. } = &mut mutant.kind {
            *equivalence = declared.then(|| Equivalence {
                start: 0,
                end: 1,
                reason: "r".into(),
            });
        }
        let mut result = captured.run_mutant(
            facts[0].as_ref().unwrap(),
            &mutant,
            &MutantJob {
                evidence: &evidence.0,
                switching: false,
                mutant_timeouts: &[30_000],
                stopped: &AtomicBool::new(false),
            },
        );
        assert_eq!(result.states, [TestState::Passed]);
        assert!(result.restoration_error.is_none());
        let row = result.setups.remove(0).json();
        assert_eq!(result.jobs, jobs, "{row}");
        assert_eq!(row["selection"], selection);
    }
    evidence.close().unwrap();
    drop(captured);
    fixture.assert_clean();
}

fn first_source_facts(captured: &CapturedProject) -> Vec<Result<Analysis, String>> {
    let (path, source) = &captured.sources[0];
    vec![Analysis::inspect(&stable_path(path), source)]
}

// The planner's first operator mutant, as the scheduler would run it.
fn first_operator_mutant(captured: &CapturedProject, facts: &[Result<Analysis, String>]) -> Mutant {
    captured
        .plan_mutation(facts, MutationKind::Operators { switching: false })
        .mutants
        .remove(0)
}

#[test]
fn mutation_restoration_rejects_concurrent_path_swaps() {
    for (parent, opened) in [(true, false), (false, false), (true, true), (false, true)] {
        let fixture = Fixture::new();
        let mut captured = fixture.capture().unwrap();
        let index = captured
            .sources
            .iter()
            .position(|(path, _)| path == Path::new("src/calc.ts"))
            .unwrap();
        captured
            .replace_source(index, Some("mutated".into()))
            .unwrap();
        let outside = fixture._directory.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("calc.ts"), "outside original").unwrap();
        let path = captured.directory.0.join("src/calc.ts");
        swap_during_io(
            &path,
            &if parent {
                outside.clone()
            } else {
                outside.join("calc.ts")
            },
            parent,
            opened,
        );
        let _ = captured.replace_source(index, None);
        assert_eq!(
            fs::read_to_string(outside.join("calc.ts")).unwrap(),
            "outside original",
            "restoration overwrote outside file"
        );
        assert!(
            FILE_IO_HOOK.with(|slot| slot.borrow().is_none()),
            "swap hook did not run"
        );
        drop(captured);
        fixture.assert_clean();
    }
}

#[test]
fn restoration_checks_link_count_on_the_opened_file() {
    let fixture = Fixture::new();
    let mut captured = fixture.capture().unwrap();
    let path = captured.directory.0.join(&captured.sources[0].0);
    let outside = fixture._directory.0.join("outside.ts");
    fs::write(&outside, "outside original").unwrap();
    let swapped_path = path.clone();
    let target = outside.clone();
    FILE_IO_HOOK.with(|slot| {
        *slot.borrow_mut() = Some((
            fs::canonicalize(&path).unwrap(),
            false,
            Box::new(move || {
                fs::remove_file(&swapped_path).unwrap();
                fs::hard_link(target, swapped_path).unwrap();
            }),
        ));
    });
    assert!(captured.replace_source(0, None).is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "outside original");
    assert!(FILE_IO_HOOK.with(|slot| slot.borrow().is_none()));
    drop(captured);
    fixture.assert_clean();
}
