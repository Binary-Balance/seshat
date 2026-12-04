use super::{Amount, Assessment, FindingState, QualityCheck, State, Thresholds, json};
use crate::coverage::{InferredAny, InferredAnyFindings};

fn findings(rows: &Option<Vec<InferredAny>>) -> &[InferredAny] {
    rows.as_deref().unwrap_or_default()
}

fn count_check(
    metric: &'static str,
    limit: u64,
    total: Result<Option<u64>, String>,
) -> QualityCheck {
    let (actual, state, error) = match total {
        Ok(Some(actual)) => (
            Some(Amount::Count(actual)),
            if actual > limit {
                State::Failed
            } else {
                State::Passed
            },
            None,
        ),
        Ok(None) => (None, State::NotApplicable, None),
        Err(error) => (None, State::Incomplete, Some(error)),
    };
    QualityCheck {
        metric,
        setup: None,
        limit: Amount::Count(limit),
        actual,
        state,
        error,
    }
}

// Paths and setup names appear in errors as JSON strings.
fn escape_total(result: Option<&Assessment>) -> Result<Option<u64>, String> {
    let sources = result.ok_or("missing selected source")?.sources();
    let mut total = 0;
    for source in sources {
        let measured = source
            .result
            .as_ref()
            .map_err(|_| format!("missing syntax findings for {}", json!(source.path)))?;
        let rows = measured
            .functions
            .iter()
            .map(|function| &function.type_safety)
            .chain([&measured.type_safety.unowned]);
        for row in rows {
            total += [
                row.explicit_any,
                row.ts_ignore,
                row.ts_expect_error,
                row.ts_nocheck,
            ]
            .into_iter()
            .map(u64::from)
            .sum::<u64>();
        }
    }
    Ok((!sources.is_empty()).then_some(total))
}

// Collection gives every row one finding per setup, in configuration order,
// and the same state within a source.
fn inferred_total(result: &Assessment, index: usize) -> Result<Option<u64>, String> {
    let setup = &result.setups()[index];
    let name = json!(setup.name);
    let summary = setup.inferred_any.as_ref();
    if summary.is_none_or(|summary| summary.state != FindingState::Known) {
        return Err(format!(
            "inferred any unavailable for setup {name}: {}",
            json!(summary.and_then(|summary| summary.error.as_ref()))
        ));
    }
    let mut total = 0;
    let mut applicable = false;
    for source in result.sources() {
        let path = json!(source.path);
        let measured = source.result.as_ref().ok();
        // A package may be absent from one program, but selected source must be measured somewhere.
        let Some(measured) = measured.filter(|measured| {
            findings(&measured.type_safety.inferred_any)
                .iter()
                .any(|finding| finding.count().is_some())
        }) else {
            return Err(format!(
                "selected source {path} has no known inferred-any findings in any setup"
            ));
        };
        let rows = measured
            .functions
            .iter()
            .map(|function| &function.inferred_any)
            .chain([&measured.type_safety.inferred_any]);
        for row in rows {
            match &findings(row)[index].findings {
                InferredAnyFindings::Known(locations) => {
                    applicable = true;
                    total += locations.len() as u64;
                }
                InferredAnyFindings::Unavailable(state) if state == "not-in-program" => {}
                InferredAnyFindings::Unavailable(_) => {
                    return Err(format!(
                        "unknown inferred-any findings for {path} in setup {name}"
                    ));
                }
            }
        }
    }
    Ok(applicable.then_some(total))
}

pub(super) fn checks(result: Option<&Assessment>, limits: Thresholds) -> Vec<QualityCheck> {
    let mut checks = Vec::new();
    if let Some(limit) = limits.max_inferred_any {
        let setups = result.map_or(&[][..], Assessment::setups);
        if setups.is_empty() {
            checks.push(count_check(
                "maxInferredAny",
                limit,
                Err("missing inferred-any setups".into()),
            ));
        }
        for (index, setup) in setups.iter().enumerate() {
            let total = inferred_total(result.unwrap(), index);
            let mut check = count_check("maxInferredAny", limit, total);
            check.setup = Some(setup.name.clone());
            checks.push(check);
        }
    }
    if let Some(limit) = limits.max_type_escapes {
        checks.push(count_check("maxTypeEscapes", limit, escape_total(result)));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::super::{array, evaluate};
    use super::*;
    use crate::{
        analysis::TypeSafety,
        coverage::{CoverageResult, CoverageStatus, FunctionCoverage},
        execution::{
            AssessmentMode, InferredAnySummary, MutationReport, PseudoTestingReport, SetupCheck,
            SourceAttribution,
        },
    };

    fn inferred(setup: &str, count: Option<usize>) -> InferredAny {
        InferredAny {
            setup: setup.into(),
            findings: match count {
                Some(count) => InferredAnyFindings::Known(vec![json!({}); count]),
                None => InferredAnyFindings::Unavailable("not-in-program".into()),
            },
        }
    }

    fn findings(one: Option<usize>, two: usize) -> Option<Vec<InferredAny>> {
        Some(vec![
            inferred("one", one),
            inferred("two", Some(two)),
            inferred("unused", None),
        ])
    }

    fn sources() -> Vec<SourceAttribution> {
        let syntax = TypeSafety {
            explicit_any: 1,
            ts_ignore: 1,
            ts_expect_error: 1,
            ts_nocheck: 1,
            type_assertions: 99,
            double_assertions: 99,
            non_null_assertions: 99,
        };
        let functions = [1, 2]
            .into_iter()
            .map(|count| {
                let mut row = if count == 2 {
                    FunctionCoverage::example("f", CoverageStatus::ComplexityOnly, None)
                } else {
                    FunctionCoverage::example("f", CoverageStatus::Measured, Some(1.0))
                };
                row.type_safety = syntax;
                row.inferred_any = findings(Some(count), count);
                row
            })
            .collect();
        let mut a = CoverageResult::example(functions);
        a.type_safety.unowned = syntax;
        a.type_safety.inferred_any = findings(Some(3), 3);
        let mut b = CoverageResult::example(Vec::new());
        b.type_safety.unowned = syntax;
        b.type_safety.inferred_any = findings(None, 4);
        vec![
            SourceAttribution {
                path: "a.ts".into(),
                result: Ok(a),
            },
            SourceAttribution {
                path: "b.ts".into(),
                result: Ok(b),
            },
        ]
    }

    fn setups() -> Vec<SetupCheck> {
        ["one", "two", "unused"]
            .into_iter()
            .map(|name| {
                let mut setup = SetupCheck::example(name);
                setup.inferred_any = Some(InferredAnySummary {
                    state: FindingState::Known,
                    ..InferredAnySummary::default()
                });
                setup
            })
            .collect()
    }

    fn assess(sources: Vec<SourceAttribution>, setups: Vec<SetupCheck>) -> Assessment {
        let extreme = MutationReport::example(Vec::new(), true, None);
        Assessment::example(AssessmentMode::Check, sources, setups).with_phases(
            PseudoTestingReport::example(extreme),
            MutationReport::example(Vec::new(), true, Some(75.0)),
        )
    }

    fn fixture() -> Assessment {
        assess(sources(), setups())
    }

    #[test]
    fn totals_include_all_rows_and_unowned_source_without_summing_setups() {
        for mode in [
            AssessmentMode::Check,
            AssessmentMode::Crap,
            AssessmentMode::Mutate,
        ] {
            for (inferred, escapes, status) in [(10, 16, 0), (9, 16, 1), (10, 15, 1)] {
                let limits = Thresholds {
                    max_inferred_any: Some(inferred),
                    max_type_escapes: Some(escapes),
                    ..Thresholds::default()
                };
                let (value, rendered, code) = evaluate(Some(mode), Ok(fixture()), Some(limits));
                assert_eq!(code, status);
                assert_eq!(value["complete"], true);
                let checks = array(&value["quality"]["checks"]);
                assert_eq!(checks[0]["actual"], 6);
                assert_eq!(checks[1]["actual"], 10);
                assert_eq!(checks[2]["state"], "not-applicable");
                assert!(checks[2]["actual"].is_null());
                assert_eq!(checks[3]["actual"], 16);
                assert_eq!(checks[0]["state"], "passed");
                assert_eq!(
                    checks[1]["state"],
                    if inferred < 10 { "failed" } else { "passed" }
                );
                assert_eq!(
                    checks[3]["state"],
                    if escapes < 16 { "failed" } else { "passed" }
                );
                assert_eq!(value["result"], fixture().json());
                assert!(rendered.contains("maxInferredAny, setup \"two\""));
            }
        }
    }

    #[test]
    fn unknown_compiler_blocks_only_requested_inferred_checks_and_preserves_evidence() {
        let result = || {
            let mut setups = setups();
            setups[1].inferred_any = Some(InferredAnySummary {
                error: Some("compiler unavailable".into()),
                ..InferredAnySummary::default()
            });
            assess(sources(), setups)
        };
        for limits in [
            Thresholds::default(),
            Thresholds {
                max_type_escapes: Some(16),
                ..Thresholds::default()
            },
        ] {
            let (value, _, code) =
                evaluate(Some(AssessmentMode::Check), Ok(result()), Some(limits));
            assert_eq!(code, 0);
            assert_eq!(value["complete"], true);
        }
        let limits = Thresholds {
            max_inferred_any: Some(0),
            min_mutation_score: Some(100.0),
            ..Thresholds::default()
        };
        let (value, rendered, code) =
            evaluate(Some(AssessmentMode::Check), Ok(result()), Some(limits));
        assert_eq!(code, 2);
        assert_eq!(value["complete"], false);
        assert_eq!(value["quality"]["state"], "incomplete");
        assert!(
            array(&value["quality"]["checks"])
                .iter()
                .all(|check| check["state"] == "incomplete" && check["actual"].is_null())
        );
        let expected = result().json();
        assert_eq!(value["result"]["sources"], expected["sources"]);
        assert_eq!(value["result"]["mutation"], expected["mutation"]);
        assert!(rendered.contains("compiler unavailable"));
    }

    #[test]
    fn missing_unknown_and_unmeasured_source_cannot_pass_as_zero() {
        let limits = Thresholds {
            max_inferred_any: Some(100),
            ..Thresholds::default()
        };
        // Collection gives a source's rows one state per setup, so the
        // rows' JSON shape can no longer be malformed; these states can occur.
        let unknown_function = || {
            let mut sources = sources();
            let measured = sources[0].result.as_mut().unwrap();
            measured.functions[0].inferred_any.as_mut().unwrap()[0] = InferredAny {
                setup: "one".into(),
                findings: InferredAnyFindings::Unavailable("unknown".into()),
            };
            assess(sources, setups())
        };
        let unmeasured_source = || {
            let mut sources = sources();
            let measured = sources[1].result.as_mut().unwrap();
            measured.type_safety.inferred_any.as_mut().unwrap()[1] = inferred("two", None);
            assess(sources, setups())
        };
        for (case, result) in [
            ("unknown function findings", unknown_function()),
            ("source not in any program", unmeasured_source()),
            ("no setups", assess(sources(), Vec::new())),
        ] {
            let (value, _, code) = evaluate(Some(AssessmentMode::Crap), Ok(result), Some(limits));
            assert_eq!(code, 2, "accepted {case}");
            assert_eq!(value["quality"]["state"], "incomplete");
            assert!(
                value["result"]["error"]
                    .as_str()
                    .is_some_and(|error| !error.is_empty())
            );
        }
    }

    #[test]
    fn zero_counts_pass_and_existing_incompleteness_takes_precedence() {
        let mut empty = CoverageResult::example(Vec::new());
        empty.type_safety.inferred_any = Some(vec![inferred("one", Some(0))]);
        let mut setup = SetupCheck::example("one");
        setup.inferred_any = Some(InferredAnySummary {
            state: FindingState::Known,
            ..InferredAnySummary::default()
        });
        let result = assess(
            vec![SourceAttribution {
                path: "empty.ts".into(),
                result: Ok(empty),
            }],
            vec![setup],
        );
        let limits = Thresholds {
            max_type_escapes: Some(0),
            max_inferred_any: Some(0),
            ..Thresholds::default()
        };
        let (value, _, code) = evaluate(Some(AssessmentMode::Crap), Ok(result), Some(limits));
        assert_eq!(code, 0);
        assert!(
            array(&value["quality"]["checks"])
                .iter()
                .all(|check| check["state"] == "passed" && check["actual"] == 0)
        );
        let (value, _, code) = evaluate(
            Some(AssessmentMode::Crap),
            Err("original failure".into()),
            Some(limits),
        );
        assert_eq!(code, 2);
        assert_eq!(value["result"]["error"], "original failure");
        assert!(
            array(&value["quality"]["checks"])
                .iter()
                .all(|check| check["state"] == "incomplete" && check["actual"].is_null())
        );
    }
}
