use super::*;

    #[test]
    fn plain_jest_receipts_require_verified_environment_versions() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0",
            "runner":"jest","jest":"29.7.0","actual":{"jest":"29.7.0"},
            "environment":{"kind":"plain","name":"jest-environment-node","version":"29.7.0"}});
        for name in ["jest-environment-node", "jest-environment-jsdom"] {
            let mut receipt = base.clone();
            receipt["environment"]["name"] = json!(name);
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_ok());
        }
        for (field, value) in [
            ("kind", json!("custom")),
            ("name", json!("custom")),
            ("version", json!("30.0.0")),
            ("version", json!("29.7.0-rc.1")),
            ("version", Value::Null),
        ] {
            let mut receipt = base.clone();
            receipt["environment"][field] = value;
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_err());
        }
        for field in ["jest", "actual"] {
            let mut receipt = base.clone();
            receipt[field] = Value::Null;
            assert!(validate_runner_receipt(&receipt, &Runner::Jest, "current").is_err());
        }
    }

    #[test]
    fn jest_expo_receipts_accept_only_verified_versions() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0",
            "runner":"jest","jest":"29.7.0","expo":"57.0.5",
            "actual":{"jest":"29.7.0","jest-expo":"57.0.5"}});
        for version in ["57.0.5", "57.0.6"] {
            let mut receipt = base.clone();
            receipt["actual"]["jest-expo"] = json!(version);
            receipt["expo"] = json!(version);
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Jest, "current"),
                Ok(())
            );
        }
        for version in [
            "57.0.4",
            "57.0.7",
            "57.1.0",
            "58.0.0",
            "57.0.6-rc.1",
            "57.0.6+build",
            "057.0.6",
            "57.0",
            "",
        ] {
            for actual in [true, false] {
                let mut receipt = base.clone();
                let component = if actual {
                    receipt["actual"]["jest-expo"] = json!(version);
                    "jest-expo"
                } else {
                    receipt["expo"] = json!(version);
                    "cwd jest-expo"
                };
                assert_eq!(
                    validate_runner_receipt(&receipt, &Runner::Jest, "current").unwrap_err(),
                    format!(
                        "unsupported {component} version {version:?}; supported: 57.0.5, 57.0.6"
                    )
                );
            }
        }
        for actual in [true, false] {
            let mut receipt = base.clone();
            let component = if actual {
                receipt["actual"]["jest-expo"] = Value::Null;
                "jest-expo"
            } else {
                receipt["expo"] = Value::Null;
                "cwd jest-expo"
            };
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Jest, "current").unwrap_err(),
                format!("runner receipt has missing or invalid {component} version")
            );
        }
    }

    #[test]
    fn receipt_versions_preserve_identity_and_format_validation() {
        let base = json!({"version":1,"executionId":"current","node":"24.20.0"});
        for node in ["24.20.0", "24.20.1", "24.21.0", "24.22.0", "24.99.99"] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert!(validate_runner_receipt(&receipt, &Runner::Node, "current").is_ok());
            for (runner, fields) in [
                (
                    Runner::Jest,
                    json!({"runner":"jest","jest":"29.7.0","expo":"57.0.5",
                    "actual":{"jest":"29.7.0","jest-expo":"57.0.5"}}),
                ),
                (
                    Runner::Vitest,
                    json!({"runner":"vitest","vitest":"5.0.0","actual":{"vitest":"5.0.0"}}),
                ),
            ] {
                let mut observed = receipt.clone();
                observed
                    .as_object_mut()
                    .unwrap()
                    .extend(fields.as_object().unwrap().clone());
                assert!(validate_runner_receipt(&observed, &runner, "current").is_ok());
                let package = if matches!(runner, Runner::Jest) {
                    "jest"
                } else {
                    "vitest"
                };
                observed["actual"][package] = json!("99.0.0");
                let error = validate_runner_receipt(&observed, &runner, "current").unwrap_err();
                assert!(
                    error.contains("99.0.0") && error.contains("supported:"),
                    "{error}"
                );
                observed["actual"][package] = Value::Null;
                assert!(
                    validate_runner_receipt(&observed, &runner, "current")
                        .unwrap_err()
                        .contains("missing or invalid")
                );
            }
        }
        for node in ["23.99.0", "24.19.99", "25.0.0"] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Node, "current").unwrap_err(),
                format!("unsupported Node.js version {node:?}; supported: >=24.20.0 <25")
            );
        }
        let vitest = |actual: &str, reported: &str| {
            let mut receipt = base.clone();
            receipt["runner"] = json!("vitest");
            receipt["vitest"] = json!(reported);
            receipt["actual"] = json!({"vitest":actual});
            validate_runner_receipt(&receipt, &Runner::Vitest, "current")
        };
        for version in ["5.0.0", "5.0.3", "5.1.0", "5.99.99"] {
            assert!(vitest(version, version).is_ok(), "{version}");
        }
        for version in ["4.1.11", "6.0.0", "5.1.0-beta.1", "5.0", "05.0.0", ""] {
            assert_eq!(
                vitest(version, "5.0.0").unwrap_err(),
                format!("unsupported Vitest version {version:?}; supported: >=5.0.0 <6")
            );
            assert_eq!(
                vitest("5.0.0", version).unwrap_err(),
                format!("unsupported reported Vitest version {version:?}; supported: >=5.0.0 <6")
            );
        }
        let browser = |projects: Value| {
            let mut receipt = base.clone();
            receipt["runner"] = json!("vitest");
            receipt["vitest"] = json!("5.0.0");
            receipt["actual"] = json!({"vitest":"5.0.0"});
            receipt["browser"] = projects;
            validate_runner_receipt(&receipt, &Runner::Vitest, "current")
        };
        let chromium = json!({"provider":"playwright","name":"chromium",
            "version":"153.0.8010.12","isolate":true});
        assert!(browser(json!([chromium])).is_ok());
        // The version is recorded, not checked.
        let mut unknown = chromium.clone();
        unknown["version"] = Value::Null;
        assert!(browser(json!([unknown])).is_ok());
        for (projects, error) in [
            (
                json!([]),
                "unsupported Vitest browser setup: 0 browser instances; supported: 1",
            ),
            (
                json!([chromium, chromium]),
                "unsupported Vitest browser setup: 2 browser instances; supported: 1",
            ),
            (json!({}), "runner receipt has invalid browser projects"),
        ] {
            assert_eq!(browser(projects).unwrap_err(), error);
        }
        for isolate in [json!(false), Value::Null, json!("true")] {
            let mut project = chromium.clone();
            project["isolate"] = isolate.clone();
            assert_eq!(
                browser(json!([project])).unwrap_err(),
                format!("unsupported Vitest browser setup: isolate {isolate}; supported: true")
            );
        }
        for node in [
            "",
            "24.20",
            "24.20.0.1",
            "24.20.0-rc.1",
            "24.20.0+build",
            "024.20.0",
            "24.+20.0",
            "24.020.0",
            "24.20.-1",
            "24.20.4294967296",
        ] {
            let mut receipt = base.clone();
            receipt["node"] = json!(node);
            assert!(
                validate_runner_receipt(&receipt, &Runner::Node, "current")
                    .unwrap_err()
                    .contains("missing or invalid")
            );
        }
        for (field, value, expected) in [
            (
                "node",
                json!("25.0.0"),
                "unsupported Node.js version \"25.0.0\"; supported: >=24.20.0 <25",
            ),
            (
                "node",
                Value::Null,
                "runner receipt has missing or invalid Node.js version",
            ),
            (
                "node",
                json!(24),
                "runner receipt has missing or invalid Node.js version",
            ),
            (
                "version",
                json!(2),
                "runner receipt has invalid format version: expected 1",
            ),
            (
                "executionId",
                json!("old"),
                "runner receipt has wrong execution identity",
            ),
            (
                "runner",
                json!("jest"),
                "runner receipt does not match configured node runner",
            ),
        ] {
            let mut receipt = base.clone();
            receipt[field] = value;
            assert_eq!(
                validate_runner_receipt(&receipt, &Runner::Node, "current"),
                Err(expected.into())
            );
        }
    }

    #[test]
    fn supported_versions_come_from_the_adapter_data_file() {
        let supported = &*SUPPORTED_VERSIONS;
        assert_eq!(supported.jest, "29.7.0");
        assert_eq!(supported.jest_expo, ["57.0.5", "57.0.6"]);
        assert_eq!(supported.node, ">=24.20.0 <25");
        for (version, expected) in [
            ([24, 20, 0], true),
            ([24, 20, 1], true),
            ([24, 99, 99], true),
            ([23, 99, 0], false),
            ([24, 19, 99], false),
            ([25, 0, 0], false),
        ] {
            assert_eq!(supported.supports_node(version), expected, "{version:?}");
        }
        // One parser decides exact pins too, so non-canonical numbers are
        // not compared.
        for declared in ["029.7.0", "29.7.4294967296"] {
            assert_eq!(
                version_comparison(Some("29.7.0"), Some(declared)),
                "not-comparable"
            );
        }
    }
