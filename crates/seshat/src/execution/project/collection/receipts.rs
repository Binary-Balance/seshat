// Runner receipt validation and the supported-version policy.
use crate::execution::project::Runner;
use serde::Deserialize;
use serde_json::Value;
use std::sync::LazyLock;

/// Parses a plain `major.minor.patch` version. Prereleases, build metadata and
/// non-canonical numbers such as `024` are rejected.
pub(super) fn stable_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|part| {
        part.parse::<u32>()
            .ok()
            .filter(|number| number.to_string() == part)
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

pub(super) const SUPPORTED_VERSIONS_JSON: &str =
    include_str!("../../../../adapters/supported-versions.json");

/// Runner and Node versions Seshat has verified. The Jest adapters read the
/// same file from beside them, so each version is written once.
pub(crate) static SUPPORTED_VERSIONS: LazyLock<SupportedVersions> = LazyLock::new(|| {
    serde_json::from_str(SUPPORTED_VERSIONS_JSON).expect("supported-versions.json is valid")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SupportedVersions {
    jest: String,
    jest_expo: Vec<String>,
    /// `>=minimum <major`, shown as written in messages.
    pub(crate) node: String,
}

impl SupportedVersions {
    pub(super) fn supports_node(&self, version: [u32; 3]) -> bool {
        let (minimum, below) = self
            .node
            .strip_prefix(">=")
            .and_then(|range| range.split_once(" <"))
            .and_then(|(minimum, below)| {
                Some((stable_version(minimum)?, below.parse::<u32>().ok()?))
            })
            .expect("supported Node range has the form >=x.y.z <major");
        version >= minimum && version[0] < below
    }
}

pub(super) fn validate_runner_receipt(
    report: &Value,
    runner: &Runner,
    id: &str,
) -> Result<(), String> {
    if report["version"] != 1 {
        return Err("runner receipt has invalid format version: expected 1".into());
    }
    if report["executionId"] != id {
        return Err("runner receipt has wrong execution identity".into());
    }
    let correct_runner = match runner {
        Runner::Node => report.get("runner").is_none(),
        Runner::Jest => report["runner"] == "jest",
        Runner::Vitest => report["runner"] == "vitest",
    };
    if !correct_runner {
        return Err(format!(
            "runner receipt does not match configured {} runner",
            runner.label()
        ));
    }
    let version = |value: &Value, component: &str, supported: &[String]| {
        let actual = value
            .as_str()
            .ok_or_else(|| format!("runner receipt has missing or invalid {component} version"))?;
        if !supported.iter().any(|version| version == actual) {
            return Err(format!(
                "unsupported {component} version {actual:?}; supported: {}",
                supported.join(", ")
            ));
        }
        Ok(())
    };
    let node = report["node"]
        .as_str()
        .ok_or("runner receipt has missing or invalid Node.js version")?;
    let supported = &*SUPPORTED_VERSIONS;
    let parsed =
        stable_version(node).ok_or("runner receipt has missing or invalid Node.js version")?;
    // Runner receipts and the load observer use the same supported Node range.
    if !supported.supports_node(parsed) {
        return Err(format!(
            "unsupported Node.js version {node:?}; supported: {}",
            supported.node
        ));
    }
    // The adapter uses Vitest internals, so other majors and prereleases stay
    // rejected until they are tested.
    let vitest = |value: &Value, component: &str| {
        let actual = value
            .as_str()
            .ok_or_else(|| format!("runner receipt has missing or invalid {component} version"))?;
        if !matches!(stable_version(actual), Some([5, _, _])) {
            return Err(format!(
                "unsupported {component} version {actual:?}; supported: >=5.0.0 <6"
            ));
        }
        Ok(())
    };
    match runner {
        Runner::Node => Ok(()),
        Runner::Jest => {
            // cwd-resolved versions alone do not establish which runner executed.
            let jest = std::slice::from_ref(&supported.jest);
            version(&report["actual"]["jest"], "Jest", jest)?;
            version(&report["jest"], "cwd Jest", jest)?;
            if report["environment"]["kind"] == "plain" {
                if !matches!(
                    report["environment"]["name"].as_str(),
                    Some("jest-environment-node" | "jest-environment-jsdom")
                ) {
                    return Err("unsupported plain Jest environment".into());
                }
                return version(&report["environment"]["version"], "Jest environment", jest);
            }
            version(
                &report["actual"]["jest-expo"],
                "jest-expo",
                &supported.jest_expo,
            )?;
            version(&report["expo"], "cwd jest-expo", &supported.jest_expo)
        }
        Runner::Vitest => {
            vitest(&report["actual"]["vitest"], "Vitest")?;
            vitest(&report["vitest"], "reported Vitest")?;
            browser_setup(&report["browser"])
        }
    }
}

/// Browser mode was proved with one browser instance and Vitest's default
/// isolation (#293). Node-mode receipts have no `browser` entry.
fn browser_setup(browser: &Value) -> Result<(), String> {
    let projects = match browser {
        Value::Null => return Ok(()),
        Value::Array(projects) => projects,
        _ => return Err("runner receipt has invalid browser projects".into()),
    };
    if projects.len() != 1 {
        return Err(format!(
            "unsupported Vitest browser setup: {} browser instances; supported: 1",
            projects.len()
        ));
    }
    if projects[0]["isolate"] != true {
        return Err(format!(
            "unsupported Vitest browser setup: isolate {}; supported: true",
            projects[0]["isolate"]
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
