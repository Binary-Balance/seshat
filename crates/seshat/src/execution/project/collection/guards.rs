// Report reads that reject links and paths outside the captured project.
use crate::execution::project::{
    regular_path, same_path_identity, stable_path, validate_path, within,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(super) fn read_report(root: &Path, path: &Path) -> Result<Value, String> {
    regular_path(root, path, false)?;
    crate::execution::read_json_report(path)
}

pub(super) fn validate_coverage_report(root: &Path, path: &Path) -> Result<Value, String> {
    let report = read_report(root, path)?;
    let entries = report
        .as_object()
        .ok_or("coverage report must be an Istanbul file map")?;
    let mut normalized = serde_json::Map::new();
    for (name, file) in entries {
        // Validate containment and file identity before normalizing coverage keys. Windows
        // runners can emit an ordinary path for a file Rust canonicalized with a verbatim prefix.
        let Some(entry_path) = file["path"].as_str() else {
            return Err(
                "coverage contains a path outside the captured project or a mismatched file identity".into(),
            );
        };
        validate_path(Path::new(name))?;
        validate_path(Path::new(entry_path))?;
        if !within(root, Path::new(name)) || !same_path_identity(name, entry_path) {
            return Err(
                "coverage contains a path outside the captured project or a mismatched file identity".into(),
            );
        }
        regular_path(root, Path::new(name), false)?;
        // Resolve spelling aliases only after rejecting links and non-normal paths.
        let canonical = fs::canonicalize(name).map_err(|e| e.to_string())?;
        validate_path(&canonical)?;
        let identity = stable_path(&canonical);
        let mut file = file.clone();
        file["path"] = json!(identity);
        if normalized.insert(identity, file).is_some() {
            return Err("coverage contains duplicate normalized file identities".into());
        }
    }
    Ok(Value::Object(normalized))
}

#[cfg(test)]
mod tests;
