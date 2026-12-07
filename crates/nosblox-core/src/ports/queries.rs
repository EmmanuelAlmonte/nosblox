//! Read and exchange port state through the same contracts in the CLI and desktop.

use crate::{
    Error, Result,
    catalog::Package,
    ports::{
        active,
        ingame::{self, IngameReport, IngameRequest},
        prepared,
        runtime::{self, RuntimeRecord},
        session,
    },
    reports::{
        self as core, BlocklistCheck, CapabilityCheck, Collected, Diff, EvidenceInput, HashPin,
        Lineage, LocalApproval, Options, PinnedSource, ReportStore,
    },
    signature::{self, SourceSignatureFact},
    trust::TrustStore,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, path::Path};

pub const PORT_PACKAGE: &str = "bo2rust";

pub fn load(catalog: &Path, package: &str) -> Result<Package> {
    if package != PORT_PACKAGE {
        return Err(Error::new(
            "UNSUPPORTED_PACKAGE",
            format!("Only {PORT_PACKAGE} is a runnable port; other ports validate only"),
        ));
    }
    Package::load(&catalog.join(format!("manifests/{PORT_PACKAGE}.json")))
}

/// Decode the bounded SD15 request before touching the session's control directory.
pub fn exchange_invites(package: &Package, data: &Path, bytes: &[u8]) -> Result<IngameReport> {
    if bytes.len() > ingame::MAX_FILE {
        return Err(Error::new(
            "INGAME_REQUEST",
            "The in-game invite request is too large",
        ));
    }
    let (offers, since) = if bytes.iter().all(u8::is_ascii_whitespace) {
        (None, None)
    } else {
        let request = IngameRequest::parse(bytes)?;
        (request.offers, request.answers_since)
    };
    ingame::ingame_since(package, data, offers.as_deref(), since)
}

pub struct ReportView {
    pub collected: Collected,
    pub diffs: BTreeMap<String, Diff>,
    pub record_outcomes: (bool, bool),
}

pub fn warn(lines: &[String], err: &mut dyn Write) {
    for line in lines {
        let _ = writeln!(err, "warning: {line}");
    }
}

/// What a command may do with the report store.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `plan`, `port-status`: write nothing. A stored report may stand in for
    /// an approved hash whose bytes are no longer on this PC.
    Read,
    /// `inspect`, `install`, `prepare`: every report computed from the bytes is
    /// written over whatever is stored.
    Write,
}

pub fn read_lineage(data: &Path, err: &mut dyn Write) -> Option<Lineage> {
    match core::read_lineage(data) {
        Ok(lineage) => Some(lineage),
        Err(error) => {
            warn(
                &[format!(
                    "the lineage record could not be read and is treated as missing: {error}"
                )],
                err,
            );
            None
        }
    }
}

pub fn finish_reports(
    data: &Path,
    package: &str,
    mut collected: Collected,
    mode: Mode,
    err: &mut dyn Write,
) -> ReportView {
    warn(&collected.warnings, err);
    let lineage = read_lineage(data, err);
    let diffs = match ReportStore::new(data) {
        Ok(store) => {
            match mode {
                Mode::Write => warn(&collected.store(&store), err),
                Mode::Read => {
                    if let Some(lineage) = &lineage {
                        collected.fill_from_store(package, lineage, &store);
                    }
                }
            }
            core::diffs(package, &collected, lineage.as_ref(), &store)
        }
        Err(error) => {
            warn(&[format!("the report store is not usable: {error}")], err);
            BTreeMap::new()
        }
    };
    ReportView {
        record_outcomes: crate::hub::bound_record_outcomes(data, package),
        collected,
        diffs,
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PortStatusOut<'a> {
    package: &'a str,
    content: &'a session::ContentStatus,
    runtime: PortRuntimeOut<'a>,
    /// The rev-independent launch folder (`active/`): path, rev and whether it holds
    /// the pinned rev's outputs.
    active: &'a active::ActiveStatus,
    prepared: &'a prepared::PreparedStatus,
    session: &'a session::SessionPresence,
    evidence: Value,
    /// HX16 in the desktop: the stored fact about the pinned commit (or null), and
    /// the same plain sentences `inspect` prints. Facts only: nothing is checked.
    source_signature: Option<SourceSignatureFact>,
    source_signature_lines: Vec<String>,
}

#[derive(serde::Serialize)]
struct PortRuntimeOut<'a> {
    #[serde(flatten)]
    base: &'a session::RuntimeStatus,
    reports: Value,
    diffs: Value,
    unavailable: Value,
}

/// The runtime record `port-status` already read, in the shape the collectors
/// take. No outputs means no record.
fn status_record(status: &session::PortStatus) -> Option<RuntimeRecord> {
    (!status.runtime.outputs.is_empty()).then(|| RuntimeRecord {
        schema: runtime::SCHEMA.to_owned(),
        package: status.package.clone(),
        rev: status.runtime.rev.clone(),
        outputs: status
            .runtime
            .outputs
            .iter()
            .map(|output| runtime::RuntimeOutput {
                path: output.path.clone(),
                size: output.size,
                sha256: output.sha256.clone(),
            })
            .collect(),
    })
}

/// `port-status <port> --json`: the existing members in their existing order,
/// plus `runtime.reports`, `runtime.diffs`, `runtime.unavailable`, `evidence`,
/// and HX16's `sourceSignature` (the stored fact or null) and
/// `sourceSignatureLines` (the sentences `inspect` prints). Reads only.
pub fn status_json(
    data: &Path,
    package: &Package,
    status: &session::PortStatus,
    err: &mut dyn Write,
) -> Result<String> {
    let record = status_record(status);
    let view = finish_reports(
        data,
        &package.id,
        core::collect_port(data, package, record.as_ref(), &Options::default()),
        Mode::Read,
        err,
    );
    let hashes: Vec<String> = status
        .runtime
        .outputs
        .iter()
        .map(|output| output.sha256.clone())
        .collect();
    let blocklist =
        BlocklistCheck::of(&TrustStore::new(data).and_then(|store| store.check_hashes(&hashes)));
    let evidence = json!(core::evidence(&EvidenceInput {
        hash_pin: match &record {
            None => HashPin::NotChecked,
            Some(_) if !status.runtime.built => HashPin::Mismatch,
            Some(_) => HashPin::Matches,
        },
        local_approval: if status.runtime.approved {
            LocalApproval::Present
        } else {
            LocalApproval::Missing
        },
        blocklist,
        capability_report: CapabilityCheck::of(&view.collected),
        curator_recorded: view.record_outcomes.0,
        rebuild_recorded: view.record_outcomes.1,
        built_from_pinned_source: if record.is_some() {
            PinnedSource::Recorded
        } else {
            PinnedSource::NotApplicable
        },
    }));
    let (_, source) = read_source_signature(data, package, err);
    let source_signature_lines = match &source {
        Some(fact) => fact.lines().to_vec(),
        None => vec![signature::SOURCE_NOT_RECORDED.to_owned()],
    };
    Ok(serde_json::to_string_pretty(&PortStatusOut {
        package: &status.package,
        content: &status.content,
        runtime: PortRuntimeOut {
            base: &status.runtime,
            reports: json!(view.collected.reports),
            diffs: json!(view.diffs),
            unavailable: json!(view.collected.unavailable),
        },
        active: &status.active,
        prepared: &status.prepared,
        session: &status.session,
        evidence,
        source_signature: source,
        source_signature_lines,
    })?)
}

/// The recorded source fact of a port's pinned commit, read only. An unusable
/// file is one warning and shows as not recorded.
pub fn read_source_signature(
    data: &Path,
    package: &Package,
    err: &mut dyn Write,
) -> (String, Option<SourceSignatureFact>) {
    let rev = package
        .port
        .as_ref()
        .map(|port| port.runtime.rev.clone())
        .unwrap_or_default();
    let tag = package
        .port
        .as_ref()
        .and_then(|port| port.runtime.tag.as_deref());
    let fact = runtime::runtime_dir(data, package)
        .and_then(|dir| core::read_source_signature(&dir, &rev))
        .and_then(|fact| {
            if fact
                .as_ref()
                .is_some_and(|fact| fact.tag_name.as_deref() != tag)
            {
                return Err(Error::new(
                    "REPORT_UNREADABLE",
                    "The source fact names another tag",
                ));
            }
            Ok(fact)
        })
        .unwrap_or_else(|error| {
            warn(
                &[format!(
                    "the source signature fact could not be read and is treated as missing: {error}"
                )],
                err,
            );
            None
        });
    (rev, fact)
}
