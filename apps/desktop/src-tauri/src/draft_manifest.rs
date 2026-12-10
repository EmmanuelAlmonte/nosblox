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
pub fn draft_manifest_check(text: String) -> Value {
    match check(&text) {
        Ok(package) => serde_json::json!({ "findings": [], "preview": preview(&package) }),
        Err(findings) => {
            serde_json::json!({ "findings": finding_codes(findings), "preview": null })
        }
    }
}

fn finding_codes(findings: Vec<Finding>) -> Vec<&'static str> {
    findings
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

fn display_text(text: &str, limit: usize) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty()
        && text.chars().count() <= limit
        && !text.chars().any(|c| {
            c.is_control()
                || matches!(c, '<' | '>' | '/' | '\\' | '@' | '\u{061c}'
                | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        && !text.to_ascii_lowercase().contains("www."))
    .then_some(text)
}

fn preview(package: &Package) -> Option<Value> {
    let name = package.title.as_deref().unwrap_or(&package.id);
    Some(serde_json::json!({
        "name": display_text(name, 120)?,
        "version": display_text(&package.version, 64)?,
        "summary": package.summary.as_deref().and_then(|text| display_text(text, 280)),
    }))
}

fn check(text: &str) -> Result<Package, Vec<Finding>> {
    if text.len() > MAX_BYTES {
        return Err(vec![Finding::TooLarge]);
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Err(vec![Finding::JsonObject]);
    };
    if !value.is_object() {
        return Err(vec![Finding::JsonObject]);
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
    if !findings.is_empty() {
        return Err(findings);
    }
    Package::from_value(value).map_err(|err| {
        vec![match err.code {
            "INVALID_RUNTIME_DOWNLOADS" => Finding::RuntimeDownloads,
            "UNRESOLVED" => Finding::Unresolved,
            _ => Finding::ManifestFields,
        }]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_manifest_preflight_checks_structure_and_only_returns_fixed_findings() {
        let pinned = include_str!("../../../../manifests/bo2rust.json");
        assert!(check(pinned).is_ok());
        assert_eq!(
            check("secret raw text").unwrap_err(),
            vec![Finding::JsonObject]
        );
        assert_eq!(check("[]").unwrap_err(), vec![Finding::JsonObject]);
        assert_eq!(
            check(&"🦀".repeat(MAX_BYTES / 4 + 1)).unwrap_err(),
            vec![Finding::TooLarge]
        );

        let mut value: Value = serde_json::from_str(pinned).unwrap();
        value.as_object_mut().unwrap().remove("license");
        value["artifacts"] = serde_json::json!([{"source_url":"file:///private/value"}]);
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            vec![
                Finding::License,
                Finding::ArtifactHash,
                Finding::ArtifactSource
            ]
        );
        let mut value: Value = serde_json::from_str(pinned).unwrap();
        value["runtimeDownloads"] = true.into();
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            vec![Finding::RuntimeDownloads]
        );
        value["runtimeDownloads"] = false.into();
        value["version"] = "UNRESOLVED".into();
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            vec![Finding::Unresolved]
        );
        value["version"] = "private example".into();
        value["unrecognized"] = "not echoed".into();
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            vec![Finding::ManifestFields]
        );
    }

    #[test]
    fn draft_catalog_preview_projects_only_bounded_display_fields_after_validation() {
        let pinned = include_str!("../../../../manifests/bo2rust.json");
        let package = check(pinned).unwrap();
        let result = draft_manifest_check(pinned.into());
        assert_eq!(result["findings"], serde_json::json!([]));
        assert_eq!(
            result["preview"],
            serde_json::json!({
                "name": package.id, "version": package.version, "summary": null,
            })
        );
        let mut v2: Value = serde_json::from_str(pinned).unwrap();
        v2["schema_version"] = 2.into();
        v2["entry_kind"] = "engine".into();
        v2["title"] = "Example title".into();
        v2["summary"] = "A short story.".into();
        v2["licence_spdx"] = "MIT".into();
        v2["platforms"] = serde_json::json!(["windows", "macos"]);
        v2["repo"] = "https://example.invalid/package".into();
        let preview = |draft: &Value| draft_manifest_check(draft.to_string())["preview"].clone();
        assert_eq!(preview(&v2)["name"], "Example title");
        assert_eq!(preview(&v2)["summary"], "A short story.");
        v2["summary"] = "notes at https://example.invalid".into();
        assert_eq!(preview(&v2)["summary"], Value::Null);
        v2["version"] = "v".repeat(65).into();
        assert_eq!(preview(&v2), Value::Null);
        assert_eq!(
            draft_manifest_check("private invalid draft".into()),
            serde_json::json!({"findings":["json-object"],"preview":null})
        );
    }
}
