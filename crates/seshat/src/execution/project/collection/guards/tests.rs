use super::*;

    #[cfg(unix)]
    #[test]
    fn report_paths_reject_non_utf8_before_reading() {
        use std::os::unix::ffi::OsStringExt;
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let path = directory
            .0
            .join(std::ffi::OsString::from_vec(b"report-\xff.json".to_vec()));
        // Reject before lookup, including on filesystems that cannot create this name.
        assert!(
            validate_coverage_report(&directory.0, &path)
                .unwrap_err()
                .contains("not valid UTF-8")
        );
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_rejects_verbatim_only_file_identity() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = fs::canonicalize(&directory.0).unwrap();
        let source = root.join("NUL.ts");
        fs::write(&source, "export const value = 1;").unwrap();
        let raw = source.to_str().unwrap();
        let report = root.join("coverage.json");
        fs::write(
            &report,
            serde_json::to_vec(&json!({(raw): {"path": raw}})).unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(&root, &report)
                .unwrap_err()
                .contains("ordinary Windows path")
        );
        fs::remove_file(source).unwrap();
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_normalizes_validated_file_identities() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy().into_owned();
        let dotted = root
            .join("src/./subject 🎸.ts")
            .to_string_lossy()
            .into_owned();
        let mut aliases = vec![raw.clone(), dotted];
        if cfg!(windows) {
            aliases.push(raw.replace('\\', "/"));
            aliases.push(raw.to_ascii_uppercase());
            aliases.push(format!(r"\\?\{}", comparable_path(&source).display()));
        }
        let report_path = root.join("coverage.json");
        let identity = stable_path(&fs::canonicalize(&source).unwrap());
        for alias in aliases {
            fs::write(
                &report_path,
                serde_json::to_vec(&json!({(alias.clone()): {"path": alias}})).unwrap(),
            )
            .unwrap();
            let normalized = validate_coverage_report(root, &report_path).unwrap();
            assert_eq!(normalized.get(&identity).unwrap()["path"], identity);
        }
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_relative_escaping_and_linked_sources() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/subject.ts");
        fs::write(&source, "export const value = 1;\n").unwrap();
        create_link(Path::new("src/subject.ts"), root.join("linked.ts")).unwrap();
        create_link(Path::new("src"), root.join("linked-parent")).unwrap();
        fs::hard_link(&source, root.join("hard.ts")).unwrap();
        let report_path = root.join("coverage.json");
        for path in [
            PathBuf::from("src/subject.ts"),
            root.join("../outside.ts"),
            root.join("src/../src/subject.ts"),
            root.join("linked.ts"),
            root.join("linked-parent/subject.ts"),
            root.join("hard.ts"),
        ] {
            let name = path.to_string_lossy();
            fs::write(
                &report_path,
                serde_json::to_vec(&json!({
                    (name.as_ref()): {"path": name}
                }))
                .unwrap(),
            )
            .unwrap();
            assert!(
                validate_coverage_report(root, &report_path).is_err(),
                "{}",
                path.display()
            );
        }
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_dotted_alias_collisions() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/subject.ts");
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy();
        let alias = root.join("src/./subject.ts");
        let alias = alias.to_string_lossy();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({
                (raw.as_ref()): {"path": raw}, (alias.as_ref()): {"path": alias}
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(root, &report_path)
                .unwrap_err()
                .contains("duplicate normalized")
        );
        directory.close().unwrap();
    }

    #[test]
    fn coverage_report_rejects_mismatched_file_identity() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject.ts");
        let other = root.join("src").join("other.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        fs::write(&other, "export const value = 2;\n").unwrap();
        let source_path = source.to_string_lossy().into_owned();
        let other_path = other.to_string_lossy().into_owned();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({(source_path): {"path": other_path}})).unwrap(),
        )
        .unwrap();
        let error = validate_coverage_report(root, &report_path).unwrap_err();
        assert!(error.contains("mismatched file identity"));
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_report_accepts_runner_paths_without_verbatim_prefix() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let root_verbatim = PathBuf::from(format!(r"\\?\{}", root.display()));
        let raw = source.to_string_lossy().into_owned();
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({(raw.clone()): {"path": raw.clone()}})).unwrap(),
        )
        .unwrap();
        let normalized = validate_coverage_report(&root_verbatim, &report_path).unwrap();
        let identity = stable_path(&fs::canonicalize(&source).unwrap());
        assert_eq!(normalized.get(&identity).unwrap()["path"], identity);
        directory.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn coverage_report_rejects_colliding_normalized_identities() {
        let directory = OwnedDirectory::create(&std::env::temp_dir()).unwrap();
        let root = &directory.0;
        let source = root.join("src").join("subject 🎸.ts");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&source, "export const value = 1;\n").unwrap();
        let raw = source.to_string_lossy().into_owned();
        let slash = raw.replace('\\', "/");
        let report_path = root.join("coverage.json");
        fs::write(
            &report_path,
            serde_json::to_vec(&json!({
                (raw.clone()): {"path": raw},
                (slash.clone()): {"path": slash},
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(
            validate_coverage_report(root, &report_path)
                .unwrap_err()
                .contains("duplicate normalized")
        );
        directory.close().unwrap();
    }
