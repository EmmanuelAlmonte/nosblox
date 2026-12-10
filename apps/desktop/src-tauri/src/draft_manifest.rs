//! Local syntax and metadata preflight only. Never resolves any field into a resource.
use nosblox_core::{catalog::Package, util::valid_hash};
use serde_json::Value;

const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum Finding {
    TooLarge,
    JsonObject,
    License,
    ArtifactHash,
    ArtifactSource,
    RuntimeDownloads,
    Unresolved,
    ManifestFields,
}

#[tauri::command]
pub fn draft_manifest_check(text: String) -> Vec<&'static str> {
    check(&text)
        .into_iter()
        .map(|finding| match finding {
            Finding::TooLarge => "too-large",
            Finding::JsonObject => "json-object",
            Finding::License => "license",
            Finding::ArtifactHash => "artifact-hash",
            Finding::ArtifactSource => "artifact-source",
            Finding::RuntimeDownloads => "runtime-downloads",
            Finding::Unresolved => "unresolved",
            Finding::ManifestFields => "manifest-fields",
        })
        .collect()
}

fn check(text: &str) -> Vec<Finding> {
    if text.len() > MAX_BYTES {
        return vec![Finding::TooLarge];
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return vec![Finding::JsonObject];
    };
    if !value.is_object() {
        return vec![Finding::JsonObject];
    }

    // Named feedback for these few actual requirements; the existing parser is
    // the only path to a pass, and its dynamic diagnostics stay local to Rust.
    let mut findings = Vec::new();
    if !value["license"].as_str().is_some_and(|s| !s.is_empty()) {
        findings.push(Finding::License);
    }
    if let Some(artifacts) = value["artifacts"].as_array() {
        if artifacts
            .iter()
            .filter(|a| a.is_object())
            .any(|a| !a["sha256"].as_str().is_some_and(valid_hash))
        {
            findings.push(Finding::ArtifactHash);
        }
        if artifacts.iter().filter(|a| a.is_object()).any(|a| {
            !a["source_url"]
                .as_str()
                .is_some_and(|s| s.starts_with("https://"))
        }) {
            findings.push(Finding::ArtifactSource);
        }
    }
    if findings.is_empty() {
        if let Err(err) = Package::from_value(value) {
            findings.push(match err.code {
                "INVALID_RUNTIME_DOWNLOADS" => Finding::RuntimeDownloads,
                "UNRESOLVED" => Finding::Unresolved,
                _ => Finding::ManifestFields,
            });
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_manifest_preflight_checks_structure_and_only_returns_fixed_findings() {
        let pinned = include_str!("../../../../manifests/bo2rust.json");
        assert!(check(pinned).is_empty());
        assert_eq!(check("secret raw text"), vec![Finding::JsonObject]);
        assert_eq!(check("[]"), vec![Finding::JsonObject]);
        assert_eq!(
            check(&"🦀".repeat(MAX_BYTES / 4 + 1)),
            vec![Finding::TooLarge]
        );

        let mut value: Value = serde_json::from_str(pinned).unwrap();
        value.as_object_mut().unwrap().remove("license");
        value["artifacts"] = serde_json::json!([{"source_url":"file:///private/value"}]);
        assert_eq!(
            check(&value.to_string()),
            vec![
                Finding::License,
                Finding::ArtifactHash,
                Finding::ArtifactSource
            ]
        );
        let mut value: Value = serde_json::from_str(pinned).unwrap();
        value["runtimeDownloads"] = true.into();
        assert_eq!(check(&value.to_string()), vec![Finding::RuntimeDownloads]);
        value["runtimeDownloads"] = false.into();
        value["version"] = "UNRESOLVED".into();
        assert_eq!(check(&value.to_string()), vec![Finding::Unresolved]);
        value["version"] = "private example".into();
        value["unrecognized"] = "not echoed".into();
        assert_eq!(check(&value.to_string()), vec![Finding::ManifestFields]);
    }
}
