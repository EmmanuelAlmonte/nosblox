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
        Ok((package, unique_members)) => serde_json::json!({
            "findings": [], "preview": preview(&package),
            "tipDeclarations": tip_declarations(&package, &text, unique_members),
        }),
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

fn tip_declarations(package: &Package, text: &str, unique_members: bool) -> Option<Vec<Value>> {
    if !unique_members {
        return None;
    }
    if package.tip_recipients.is_empty() {
        return Some(Vec::new());
    }
    // Reuse the existing pure declaration checks (max eight, valid public
    // points, no repeated key). Do not call the tip session or address resolver.
    crate::zap::tip_recipients(&package.id, text).ok()?;
    Some(
        package
            .tip_recipients
            .iter()
            .map(|recipient| {
                let key = &recipient.pubkey;
                serde_json::json!({
                    "keyHint": format!("{}…{}", &key[..8], &key[56..]),
                    "role": recipient.role,
                    "weight": recipient.weight,
                })
            })
            .collect(),
    )
}

// Raw structural colons count all members; the already parsed JSON value
// counts only surviving keys. Never preview an ambiguous tip declaration.
fn unique_members(text: &str, value: &Value) -> bool {
    fn member_count(value: &Value) -> usize {
        match value {
            Value::Object(fields) => {
                fields.len() + fields.values().map(member_count).sum::<usize>()
            }
            Value::Array(values) => values.iter().map(member_count).sum(),
            _ => 0,
        }
    }
    let (mut in_string, mut escaped) = (false, false);
    let colons = text
        .bytes()
        .filter(|&byte| {
            if escaped {
                escaped = false;
            } else if in_string && byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = !in_string;
            } else if !in_string && byte == b':' {
                return true;
            }
            false
        })
        .count();
    colons == member_count(value)
}

fn check(text: &str) -> Result<(Package, bool), Vec<Finding>> {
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
    let unique = value.get("tipRecipients").is_none() || unique_members(text, &value);
    Package::from_value(value)
        .map(|package| (package, unique))
        .map_err(|err| {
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

    fn v2_fixture(pinned: &str) -> Value {
        let mut v2: Value = serde_json::from_str(pinned).unwrap();
        v2["schema_version"] = 2.into();
        v2["entry_kind"] = "engine".into();
        v2["title"] = "Example title".into();
        v2["summary"] = "A short story.".into();
        v2["licence_spdx"] = "MIT".into();
        v2["platforms"] = serde_json::json!(["windows", "macos"]);
        v2["repo"] = "https://example.invalid/package".into();
        v2
    }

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
        let (package, _) = check(pinned).unwrap();
        let result = draft_manifest_check(pinned.into());
        assert_eq!(result["findings"], serde_json::json!([]));
        assert_eq!(
            result["preview"],
            serde_json::json!({
                "name": package.id, "version": package.version, "summary": null,
            })
        );
        let mut v2 = v2_fixture(pinned);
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

    #[test]
    fn draft_tip_preview_shows_only_unambiguous_short_public_declarations() {
        // Test-only public points for scalars 1 and 2.
        let first = "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798";
        let second = "c6047f9441ed7d6d3045406e95c07cd85c778e4b8cef3ca7abac09b95c709ee5";
        let pinned = include_str!("../../../../manifests/bo2rust.json");
        let mut value = v2_fixture(pinned);
        assert_eq!(
            draft_manifest_check(pinned.into())["tipDeclarations"],
            serde_json::json!([])
        );
        value["tipRecipients"] = serde_json::json!([
            {"pubkey":first, "weight":3, "role":"author"},
            {"pubkey":second, "weight":1, "role":"porter"},
        ]);
        let text = value.to_string();
        let output = draft_manifest_check(text.clone());
        assert_eq!(
            output["tipDeclarations"],
            serde_json::json!([
                {"keyHint":"79be667e…16f81798", "weight":3, "role":"author"},
                {"keyHint":"c6047f94…5c709ee5", "weight":1, "role":"porter"},
            ])
        );
        assert!(!output.to_string().contains(first));
        assert!(!output.to_string().contains(second));
        let ambiguous = text.replacen(r#""weight":3"#, r#""w\u0065ight":2,"weight":3"#, 1);
        let ambiguous = draft_manifest_check(ambiguous);
        assert_eq!(ambiguous["findings"], serde_json::json!([]));
        assert_eq!(ambiguous["tipDeclarations"], Value::Null);
        value["tipRecipients"][1]["pubkey"] = first.into();
        assert_eq!(
            draft_manifest_check(value.to_string())["tipDeclarations"],
            Value::Null
        );
        value["tipRecipients"][1]["pubkey"] = "0".repeat(64).into();
        assert_eq!(
            draft_manifest_check(value.to_string())["tipDeclarations"],
            Value::Null
        );
    }
}
