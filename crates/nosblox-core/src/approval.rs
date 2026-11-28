//! TV6: approval decisions from this run's hash-checked bytes, never stored reports.
use crate::{
    Result,
    deploy::{self, Plan},
    inspect::{self, Analysis, Format, Reason, Report},
    trust::{NativeArtifact, TrustStore},
    util,
};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

/// Stricter default pending Emma's review (verification-and-tips.md 2.10.10).
pub const EXTENDED_NAME_FLOOR: bool = true;
pub const REASONS: [&str; 8] = [
    "artifact-id",
    "native-code",
    "container",
    "native-name",
    "script-name",
    "partial-analysis",
    "content-not-read",
    "run-target",
];

pub fn name_reasons(path: &str) -> Vec<String> {
    let lower = path.to_ascii_lowercase();
    if (if EXTENDED_NAME_FLOOR {
        crate::ports::release::NATIVE_SUFFIXES.as_slice()
    } else {
        &[".exe", ".dll", ".asi"]
    })
    .iter()
    .any(|s| lower.ends_with(s))
    {
        vec!["native-name".into()]
    } else if EXTENDED_NAME_FLOOR
        && crate::catalog::SCRIPT_SUFFIXES
            .iter()
            .any(|s| lower.ends_with(s))
    {
        vec!["script-name".into()]
    } else {
        vec![]
    }
}

/// First matching row of the fail-closed table. Only same-run reports belong here.
pub fn content_reasons(bytes: Option<&[u8]>, report: Option<&Report>) -> Vec<String> {
    let (Some(bytes), Some(r)) = (bytes, report) else {
        return vec!["content-not-read".into()];
    };
    if r.schema_version != inspect::SCHEMA_VERSION
        || r.analyzer != inspect::ANALYZER
        || r.reason == Some(Reason::TooLarge)
    {
        return vec!["content-not-read".into()];
    }
    if matches!(
        r.format,
        Format::Pe | Format::Class | Format::Macho | Format::Elf
    ) {
        let mut reasons = vec!["native-code".into()];
        if r.analysis != Analysis::Full {
            reasons.push("partial-analysis".into());
        }
        return reasons;
    }
    if matches!(r.format, Format::Zip | Format::Sevenz) || r.members.is_some() {
        return vec!["container".into()];
    }
    if r.format == Format::Unknown {
        if bytes.starts_with(b"MZ") || bytes.starts_with(b"#!") {
            return vec!["native-code".into()];
        }
        if [b"\x1f\x8b".as_slice(), b"MSCF", b"Rar!\x1a\x07", b"BSA\0"]
            .iter()
            .any(|s| bytes.starts_with(s))
            || bytes.get(257..262) == Some(b"ustar")
        {
            return vec!["container".into()];
        }
        if r.analysis == Analysis::None
            && matches!(r.reason, Some(Reason::FormatNotAnalysed | Reason::Empty))
        {
            return vec![];
        }
    }
    vec!["content-not-read".into()]
}

#[derive(Clone, Debug, Default)]
pub struct Memo {
    entries: BTreeMap<String, (Report, Vec<String>)>,
    analyses: usize,
}
impl Memo {
    pub fn analyze(&mut self, bytes: &[u8], limits: &inspect::Limits) -> &Report {
        let hash = util::sha256(bytes);
        if !self.entries.contains_key(&hash) {
            let report = inspect::analyze_with("", bytes, limits);
            let decision = content_reasons(Some(bytes), Some(&report));
            self.entries.insert(hash.clone(), (report, decision));
            self.analyses += 1;
        }
        &self.entries[&hash].0
    }
    pub fn reasons(&self, hash: &str, size: u64) -> Vec<String> {
        self.entries
            .get(hash)
            .filter(|(r, _)| r.size == size)
            .map(|(_, reasons)| reasons.clone())
            .unwrap_or_else(|| vec!["content-not-read".into()])
    }
    pub fn analyses(&self) -> usize {
        self.analyses
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Required {
    #[serde(flatten)]
    pub artifact: NativeArtifact,
    pub approval: Vec<String>,
}

/// Whole set in source/write/kept order; floor entries can never be narrowed.
pub fn set(plan: &Plan, memo: &Memo) -> Result<Vec<Required>> {
    let mut out = Vec::new();
    for a in &plan.source_artifacts {
        if matches!(a.id.as_str(), "skycraft" | "skse64") {
            out.push(Required {
                artifact: NativeArtifact {
                    name: a.filename.clone(),
                    size: a.size.resolved()?,
                    sha256: a.sha256.clone(),
                    source: a.source_url.clone(),
                },
                approval: vec!["artifact-id".into()],
            });
        }
    }
    for file in deploy::plan_files(plan) {
        let mut reasons = name_reasons(file.path);
        if reasons.is_empty() && !deploy::pinned_empty(&file) {
            reasons = memo.reasons(file.sha256, file.size);
        }
        if !reasons.is_empty() {
            out.push(Required {
                artifact: deploy::file_artifact(plan, &file),
                approval: reasons,
            });
        }
    }
    Ok(out)
}

pub fn missing(data: &Path, plan: &Plan, memo: &Memo) -> Result<Vec<Required>> {
    let set = set(plan, memo)?;
    let store = TrustStore::new(data)?;
    let missing =
        store.missing_approvals(&set.iter().map(|r| r.artifact.clone()).collect::<Vec<_>>())?;
    let mut out = Vec::new();
    for artifact in missing {
        let mut approval = Vec::new();
        for reason in REASONS {
            if set.iter().any(|r| {
                r.artifact.sha256 == artifact.sha256 && r.approval.iter().any(|s| s == reason)
            }) {
                approval.push(reason.into());
            }
        }
        out.push(Required { artifact, approval });
    }
    Ok(out)
}

pub fn digest(missing: &[Required]) -> Result<String> {
    #[derive(Serialize)]
    struct Item<'a> {
        sha256: &'a str,
        size: u64,
        approval: &'a [String],
    }
    #[derive(Serialize)]
    struct Binding<'a> {
        schema_version: u32,
        analyzer: u32,
        native: Vec<Item<'a>>,
    }
    let mut sorted: Vec<_> = missing.iter().collect();
    sorted.sort_by_key(|r| &r.artifact.sha256);
    Ok(util::sha256(&serde_json::to_vec(&Binding {
        schema_version: 1,
        analyzer: inspect::ANALYZER,
        native: sorted
            .iter()
            .map(|r| Item {
                sha256: &r.artifact.sha256,
                size: r.artifact.size,
                approval: &r.approval,
            })
            .collect(),
    })?))
}

pub fn require(data: &Path, plan: &Plan, memo: &Memo) -> Result<()> {
    if let Some(first) = missing(data, plan, memo)?.first() {
        return Err(crate::Error::new(
            "APPROVAL_REQUIRED",
            format!(
                "Explicit local approval required for {} (SHA-256 {})",
                first.artifact.name, first.artifact.sha256
            ),
        ));
    }
    Ok(())
}
