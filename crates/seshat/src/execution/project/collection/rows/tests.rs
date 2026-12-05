use super::*;

#[test]
fn setup_rows_keep_their_report_shape() {
    let mut setup = SetupCheck::not_run("unit", true);
    setup.typecheck = Check::Reused;
    assert_eq!(
        setup.json(),
        json!({"name":"unit","compilerStrictness":null,"inferredAny":null,
                "typecheck":{"state":"passed","reusedFrom":"compilerStrictness"},
                "baseline":{"state":"not-run"},"coverage":{"state":"not-run"},
                "selection":{"state":"not-run"},
                "timings":{"compilerStrictnessMs":null,"typecheckMs":null,
                    "baselineMs":null,"coverageMs":null},
                "mutantTimeoutMs":null,"uncappedMutantTimeoutMs":null})
    );
}
