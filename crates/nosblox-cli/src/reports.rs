//! Capability reports, diffs and evidence in CLI output
//! (docs/design/verification-and-tips.md 2.2 to 2.5, rows TV2 to TV4).
//!
//! Same-run content decisions supply the approval set and its separate digest.
//! Reports never change a Plan, its digest or a ledger: every report, store or lineage
//! problem becomes one warning line on the given error stream and the file is
//! treated as missing. `plan`, `status` and `port-status` only read; `inspect`,
//! `install` and `prepare` are the writers of `<data>/reports/`.
use super::*;
use nosblox_core::{
    inspect::{Analysis, Reason, Report},
    ports::{runtime::RuntimeRecord, session},
    reports::{
        self as core, BlocklistCheck, CapabilityCheck, Collected, Diff, DiffReason, EvidenceInput,
        HashPin, Lineage, LocalApproval, Options, PinnedSource, ReportStore, Slot,
        UnavailableReason,
    },
    signature::{self, SourceSignatureFact},
    trust::TrustStore,
};

// The fixed sentences of this surface. A report says what code can do; none of
// these is a verdict.
pub(crate) const NONE_FOUND: &str =
    "None of the listed capabilities found in what nosblox read. This is not a safety result.";
pub(crate) const PARTIAL_BEFORE: &str = "Only part of this file could be read (";
pub(crate) const PARTIAL_AFTER: &str = "). The list may be incomplete.";
pub(crate) const UNKNOWN_KIND_BEFORE: &str = "nosblox cannot read this kind of file yet (";
pub(crate) const NOT_READ_BEFORE: &str = "nosblox could not read this file (";
pub(crate) const NO_LIST_AFTER: &str = "). No capability list.";
pub(crate) const NO_REPORT_BEFORE: &str = "No capability report: ";
pub(crate) const CAN_NOW_BEFORE: &str =
    "Compared with the version you approved before, this file can now: ";
pub(crate) const NOTHING_ADDED: &str = "No listed capability was added since the version you approved before. This is not a safety result.";
pub(crate) const MAY_BE_INCOMPLETE: &str =
    "nosblox could not read all of one version. This comparison may be incomplete.";
pub(crate) const NOT_COMPARED: &str =
    "nosblox could not compare this file with the version you approved before.";
pub(crate) const NO_BASELINE: &str = "No earlier approved version of this file to compare with.";
pub(crate) const NEW_NOTES_BEFORE: &str = "New notes since the version you approved before: ";
pub(crate) const RUNTIME_DOWNLOADS: &str = "This package says it downloads more code when it runs.";
pub(crate) const NOT_BUILT: &str = "not built";
pub(crate) const SIGNATURE_LABEL: &str = "signature: ";

/// The text after "No capability report: ".
pub(crate) fn unavailable_text(reason: UnavailableReason) -> &'static str {
    match reason {
        UnavailableReason::ArchiveNotCached => "the archive is not downloaded yet",
        UnavailableReason::RuntimeNotBuilt => "the port is not built yet",
        UnavailableReason::FileMissing => "the file is not there",
        UnavailableReason::HashMismatch => "the file does not match its recorded hash",
        UnavailableReason::Unreadable => "the file could not be opened",
    }
}

/// Every fixed text this file can print, for the wording check (VA17).
#[cfg(test)]
pub(crate) fn fixed_texts() -> Vec<&'static str> {
    let mut texts = vec![
        NONE_FOUND,
        PARTIAL_BEFORE,
        PARTIAL_AFTER,
        UNKNOWN_KIND_BEFORE,
        NOT_READ_BEFORE,
        NO_LIST_AFTER,
        NO_REPORT_BEFORE,
        CAN_NOW_BEFORE,
        NOTHING_ADDED,
        MAY_BE_INCOMPLETE,
        NOT_COMPARED,
        NO_BASELINE,
        NEW_NOTES_BEFORE,
        RUNTIME_DOWNLOADS,
        NOT_BUILT,
        SIGNATURE_LABEL,
    ];
    texts.extend(UnavailableReason::ALL.map(unavailable_text));
    texts.extend(signature::fixed_texts());
    texts
}

/// The state of one artifact's report: one of the fixed sentences, with the
/// `can:` line only when a capability was found and the notes line only when
/// the report has a note. Never a bare `can:` line.
pub(crate) fn state_lines(
    report: Option<&Report>,
    unavailable: Option<UnavailableReason>,
) -> Vec<String> {
    let Some(report) = report else {
        let reason = unavailable.unwrap_or(UnavailableReason::Unreadable);
        return vec![format!("  {NO_REPORT_BEFORE}{}.", unavailable_text(reason))];
    };
    let can = (!report.capabilities.is_empty()).then(|| {
        let listed: Vec<String> = report
            .capabilities
            .iter()
            .map(|found| format!("{} ({})", found.id.text(), found.count))
            .collect();
        format!("  can: {}", listed.join(", "))
    });
    let notes = (!report.notes.is_empty()).then(|| {
        let texts: Vec<&str> = report.notes.iter().map(|note| note.text()).collect();
        format!("  notes: {}", texts.join("; "))
    });
    let reason = report.reason.map_or("unknown", Reason::id);
    let mut lines = Vec::new();
    match report.analysis {
        Analysis::Full => {
            lines.push(can.unwrap_or_else(|| format!("  {NONE_FOUND}")));
            lines.extend(notes);
        }
        Analysis::Partial => {
            lines.extend(can);
            lines.extend(notes);
            lines.push(format!("  {PARTIAL_BEFORE}{reason}{PARTIAL_AFTER}"));
        }
        Analysis::None if report.reason == Some(Reason::FormatNotAnalysed) => lines.push(format!(
            "  {UNKNOWN_KIND_BEFORE}{}{NO_LIST_AFTER}",
            report.format.id()
        )),
        Analysis::None => lines.push(format!("  {NOT_READ_BEFORE}{reason}{NO_LIST_AFTER}")),
    }
    lines
}

/// The fixed text of one diff. `removed` and `notes_removed` are JSON only.
pub(crate) fn diff_lines(diff: &Diff) -> Vec<String> {
    let can_now = (!diff.added.is_empty()).then(|| {
        let texts: Vec<&str> = diff.added.iter().map(|id| id.text()).collect();
        format!("  {CAN_NOW_BEFORE}{}.", texts.join(", "))
    });
    let mut lines = Vec::new();
    match diff.reason {
        None => lines.push(can_now.unwrap_or_else(|| format!("  {NOTHING_ADDED}"))),
        Some(DiffReason::NotFullyAnalysed) => {
            lines.extend(can_now);
            lines.push(format!("  {MAY_BE_INCOMPLETE}"));
        }
        Some(DiffReason::NoBaseline) => lines.push(format!("  {NO_BASELINE}")),
        Some(
            DiffReason::NotAnalysed
            | DiffReason::AnalyzerChanged
            | DiffReason::BaselineReportMissing
            | DiffReason::LineageUnreadable,
        ) => lines.push(format!("  {NOT_COMPARED}")),
    }
    if !diff.notes_added.is_empty() {
        let texts: Vec<&str> = diff.notes_added.iter().map(|note| note.text()).collect();
        lines.push(format!("  {NEW_NOTES_BEFORE}{}.", texts.join("; ")));
    }
    lines
}

fn warn(lines: &[String], err: &mut dyn Write) {
    for line in lines {
        let _ = writeln!(err, "warning: {line}");
    }
}

/// What a command may do with the report store.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `plan`, `port-status`: write nothing. A stored report may stand in for
    /// an approved hash whose bytes are no longer on this PC.
    Read,
    /// `inspect`, `install`, `prepare`: every report computed from the bytes is
    /// written over whatever is stored.
    Write,
}

/// The reports and diffs of one package in one command run.
pub(crate) struct View {
    record_outcomes: (bool, bool),
    pub package: String,
    pub collected: Collected,
    pub diffs: BTreeMap<String, Diff>,
    pub runtime_downloads: bool,
}

fn read_lineage(data: &Path, err: &mut dyn Write) -> Option<Lineage> {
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

fn finish(
    data: &Path,
    package: &str,
    mut collected: Collected,
    runtime_downloads: bool,
    mode: Mode,
    err: &mut dyn Write,
) -> View {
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
    View {
        record_outcomes: nosblox_core::hub::bound_record_outcomes(data, package),
        package: package.to_owned(),
        collected,
        diffs,
        runtime_downloads,
    }
}

/// Reports of a passthrough plan. `held` is the member bytes `install` already
/// holds; without it the cached archives are read.
pub(crate) fn plan_view(
    data: &Path,
    plan: &Plan,
    held: Option<&[Change]>,
    runtime_downloads: bool,
    mode: Mode,
    err: &mut dyn Write,
) -> View {
    let collected = core::collect_plan(data, plan, held, &Options::default());
    finish(
        data,
        &plan.package_id,
        collected,
        runtime_downloads,
        mode,
        err,
    )
}

/// Reports of a port's recorded build outputs.
pub(crate) fn port_view(
    data: &Path,
    package: &Package,
    record: Option<&RuntimeRecord>,
    mode: Mode,
    err: &mut dyn Write,
) -> View {
    let collected = core::collect_port(data, package, record, &Options::default());
    finish(
        data,
        &package.id,
        collected,
        package.runtime_downloads,
        mode,
        err,
    )
}

/// Appends lineage after the native approval gate returned success. Best
/// effort: a failure is one warning and the command carries on unchanged.
pub(crate) fn append_lineage(data: &Path, package: &str, slots: &[Slot], err: &mut dyn Write) {
    match core::append_lineage(data, package, slots) {
        Ok(done) => {
            if done.replaced_unreadable {
                warn(
                    &["the lineage record could not be read and was replaced".to_owned()],
                    err,
                );
            }
            if !done.skipped.is_empty() {
                warn(
                    &[format!(
                        "the lineage record is at its size limit; {} entries were not added",
                        done.skipped.len()
                    )],
                    err,
                );
            }
            if !done.refused.is_empty() {
                warn(
                    &[format!(
                        "the lineage record cannot hold a file name that is too long or has a control character; {} entries were not added",
                        done.refused.len()
                    )],
                    err,
                );
            }
        }
        Err(error) => warn(
            &[format!("the lineage record was not updated: {error}")],
            err,
        ),
    }
}

impl View {
    fn slot(&self, sha256: &str) -> Option<&Slot> {
        self.collected
            .slots
            .iter()
            .find(|slot| slot.sha256 == sha256)
    }

    /// The lines shown before one artifact's `NATIVE APPROVAL:` line: the state
    /// of its report, then the diff text.
    pub(crate) fn lines_for(&self, sha256: &str) -> Vec<String> {
        match self.collected.reports.get(sha256) {
            Some(report) => {
                let mut lines = state_lines(Some(report), None);
                if let Some(diff) = self.diffs.get(sha256) {
                    lines.extend(diff_lines(diff));
                }
                lines
            }
            None => state_lines(
                None,
                self.slot(sha256)
                    .and_then(|slot| self.collected.unavailable_for(slot)),
            ),
        }
    }

    pub(crate) fn reports_json(&self) -> Value {
        json!(self.collected.reports)
    }

    pub(crate) fn diffs_json(&self) -> Value {
        json!(self.diffs)
    }

    pub(crate) fn unavailable_json(&self) -> Value {
        json!(self.collected.unavailable)
    }

    /// Human `plan` and `inspect`: per file of the report set its slot name and
    /// hash, the state sentence and the diff text. `evidence` adds the escaped
    /// evidence strings, which only `inspect` prints.
    pub(crate) fn print(&self, evidence: bool, out: &mut dyn Write) -> io::Result<()> {
        if self.runtime_downloads {
            writeln!(out, "{RUNTIME_DOWNLOADS}")?;
        }
        for slot in &self.collected.slots {
            writeln!(out, "REPORT {} | sha256 {}", slot.name, slot.sha256)?;
            for line in self.lines_for(&slot.sha256) {
                writeln!(out, "{line}")?;
            }
            if evidence && let Some(report) = self.collected.reports.get(&slot.sha256) {
                for found in &report.capabilities {
                    for entry in &found.evidence {
                        writeln!(out, "    {}: {entry}", found.id.id())?;
                    }
                }
            }
            // `inspect` only: the Authenticode fact, after the evidence.
            if evidence && let Some(fact) = self.collected.signatures.get(&slot.sha256) {
                writeln!(out, "  {SIGNATURE_LABEL}{}", fact.text())?;
            }
        }
        // A port that is not built has no recorded hash and so no slot.
        for missing in self
            .collected
            .unavailable
            .iter()
            .filter(|entry| entry.sha256.is_none())
        {
            writeln!(out, "REPORT {} | {NOT_BUILT}", missing.name)?;
            for line in state_lines(None, Some(missing.reason)) {
                writeln!(out, "{line}")?;
            }
        }
        Ok(())
    }
}

fn evidence_json(input: &EvidenceInput) -> Value {
    json!(core::evidence(input))
}

/// The blocklist outcome `install` would reach for this plan. `preview` checks
/// the archives the plan reads, its writes and its kept files. `install` and
/// `fetch` also check every hash the package pins (`known_hashes`: an archive
/// kept in place and the `require-file` pins included), and the approval gate
/// adds the game executable (`Engine::check_blocklist`). A pin that is not a
/// hash yet is left out: it is no blocklist finding.
pub(crate) fn install_blocklist(catalog: &Path, engine: &Engine, plan: &Plan) -> BlocklistCheck {
    let checked =
        util::read_json::<Package>(&catalog.join("manifests/skycraft.json")).and_then(|package| {
            let mut hashes = known_hashes(&package);
            hashes.extend(plan.source_artifacts.iter().map(|a| a.sha256.clone()));
            hashes.extend(plan.writes.iter().map(|w| w.post_sha256.clone()));
            hashes.extend(plan.verified_present.iter().map(|p| p.sha256.clone()));
            hashes.push(plan.game_sha256.clone());
            hashes.retain(|hash| util::valid_hash(hash));
            TrustStore::new(&engine.data_dir)?.check_hashes(&hashes)
        });
    BlocklistCheck::of(&checked)
}

/// `plan <passthrough> --json`: the members next to `required_approvals`,
/// outside `plan` and outside the digest. Computed after `preview` returned,
/// from this command's own hash-checked read. Writes nothing. `blocklist` is
/// the outcome of [`install_blocklist`].
pub(crate) fn add_plan_members(
    view: &mut Value,
    data: &Path,
    plan: &Plan,
    blocklist: BlocklistCheck,
    err: &mut dyn Write,
) -> Result<()> {
    let reports = plan_view(data, plan, None, false, Mode::Read, err);
    // Only the same-run memo decides consent. Stored display reports cannot narrow it.
    let mut known = plan.clone();
    known
        .source_artifacts
        .retain(|a| nosblox_core::util::valid_hash(&a.sha256) && a.size.resolved().is_ok());
    let missing = nosblox_core::approval::missing(data, &known, &reports.collected.memo)?;
    view["approvals_digest"] = if view["digest"].is_null()
        || (!missing.is_empty() && reports.collected.approval_incomplete)
    {
        Value::Null
    } else {
        Value::String(nosblox_core::approval::digest(&missing)?)
    };
    view["required_approvals"]["native"] = serde_json::to_value(missing)?;
    let native_missing = view["required_approvals"]["native"]
        .as_array()
        .is_some_and(|missing| !missing.is_empty());
    let local_approval = if !reports.collected.slots.iter().any(|slot| slot.native) {
        LocalApproval::NotNeeded
    } else if native_missing {
        LocalApproval::Missing
    } else {
        LocalApproval::Present
    };
    view["capability_reports"] = reports.reports_json();
    view["capability_diffs"] = reports.diffs_json();
    view["capability_unavailable"] = reports.unavailable_json();
    view["evidence"] = evidence_json(&EvidenceInput {
        hash_pin: reports.collected.hash_pin,
        local_approval,
        blocklist,
        capability_report: CapabilityCheck::of(&reports.collected),
        built_from_pinned_source: PinnedSource::NotApplicable,
        curator_recorded: reports.record_outcomes.0,
        rebuild_recorded: reports.record_outcomes.1,
    });
    Ok(())
}

/// One `status --json` item's evidence, from the ledger's recorded plan, the
/// approval store, the blocklist and the stored reports. Reads only.
pub(crate) fn ledger_evidence(
    engine: &Engine,
    ledger: &deploy::Ledger,
    approval: &Result<()>,
    kept_changed: bool,
    lineage: Option<&Lineage>,
) -> Value {
    let slots = core::plan_slots(&ledger.plan);
    // An unreadable plan counts as holding a native file.
    let native = slots
        .as_ref()
        .map_or(true, |slots| slots.iter().any(|slot| slot.native));
    let capability_report = match (slots, ReportStore::new(&engine.data_dir)) {
        (Ok(slots), Ok(store)) => CapabilityCheck::of(&core::collect_stored(
            slots,
            &ledger.plan.package_id,
            lineage,
            &store,
        )),
        _ => CapabilityCheck::NotAvailable,
    };
    let blocklist = match approval {
        Err(error) if error.code == "REVOKED_HASH" => BlocklistCheck::Listed,
        _ => BlocklistCheck::of(&engine.check_blocklist(&ledger.plan)),
    };
    let record_outcomes =
        nosblox_core::hub::bound_record_outcomes(&engine.data_dir, &ledger.plan.package_id);
    evidence_json(&EvidenceInput {
        // `status` hashes only the kept files, so it never reports `matches`.
        hash_pin: if kept_changed {
            HashPin::Mismatch
        } else {
            HashPin::NotChecked
        },
        local_approval: if !native {
            LocalApproval::NotNeeded
        } else if approval.is_ok() {
            LocalApproval::Present
        } else {
            LocalApproval::Missing
        },
        blocklist,
        capability_report,
        built_from_pinned_source: PinnedSource::NotApplicable,
        curator_recorded: record_outcomes.0,
        rebuild_recorded: record_outcomes.1,
    })
}

/// The lineage record for a whole `status --json` run, read once.
pub(crate) fn status_lineage(data: &Path) -> Option<Lineage> {
    read_lineage(data, &mut io::stderr())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PortStatusOut<'a> {
    package: &'a str,
    content: &'a session::ContentStatus,
    runtime: PortRuntimeOut<'a>,
    /// The rev-independent launch folder (`active/`): path, rev and whether it holds
    /// the pinned rev's outputs.
    active: &'a nosblox_core::ports::active::ActiveStatus,
    prepared: &'a nosblox_core::ports::prepared::PreparedStatus,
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
pub(crate) fn print_port_status(
    data: &Path,
    package: &Package,
    status: &session::PortStatus,
    err: &mut dyn Write,
) -> Result<()> {
    let record = status_record(status);
    let view = port_view(data, package, record.as_ref(), Mode::Read, err);
    let hashes: Vec<String> = status
        .runtime
        .outputs
        .iter()
        .map(|output| output.sha256.clone())
        .collect();
    let blocklist =
        BlocklistCheck::of(&TrustStore::new(data).and_then(|store| store.check_hashes(&hashes)));
    let evidence = evidence_json(&EvidenceInput {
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
    });
    let (_, source) = read_source_signature(data, package, err);
    let source_signature_lines = match &source {
        Some(fact) => fact.lines().to_vec(),
        None => vec![signature::SOURCE_NOT_RECORDED.to_owned()],
    };
    print_json(PortStatusOut {
        package: &status.package,
        content: &status.content,
        runtime: PortRuntimeOut {
            base: &status.runtime,
            reports: view.reports_json(),
            diffs: view.diffs_json(),
            unavailable: view.unavailable_json(),
        },
        active: &status.active,
        prepared: &status.prepared,
        session: &status.session,
        evidence,
        source_signature: source,
        source_signature_lines,
    })
}

/// The evidence of a `prepare` that just passed its launch gate: the outputs
/// match `runtime.json`, every hash is approved and none is on the blocklist.
pub(crate) fn prepared_evidence(view: &View) -> Value {
    evidence_json(&EvidenceInput {
        hash_pin: HashPin::Matches,
        local_approval: LocalApproval::Present,
        blocklist: BlocklistCheck::NotListed,
        capability_report: CapabilityCheck::of(&view.collected),
        built_from_pinned_source: PinnedSource::Recorded,
        curator_recorded: view.record_outcomes.0,
        rebuild_recorded: view.record_outcomes.1,
    })
}

/// The manifest's own declaration, shown as one fixed line. Never a report note.
pub(crate) fn runtime_downloads(catalog: &Path) -> bool {
    util::read_json::<Value>(&catalog.join("manifests/skycraft.json"))
        .is_ok_and(|manifest| manifest["runtimeDownloads"] == true)
}

/// `inspect <package> [--json]`: every report nosblox can compute now, for both
/// package kinds, and no evidence. It never downloads or approves and writes
/// only `<data>/reports/`.
pub(crate) fn inspect(
    catalog: &Path,
    engine: &Engine,
    package: &str,
    game_dir: Option<&Path>,
    json: bool,
) -> Result<()> {
    let mut err = io::stderr();
    // Only `inspect` asks for signature facts (TV12).
    let options = Options {
        signatures: true,
        ..Options::default()
    };
    let data = &engine.data_dir;
    let (view, source) = if package == ports::PORT_PACKAGE {
        let package = Package::load(&catalog.join(format!("manifests/{package}.json")))?;
        let record = runtime::load_record(data, &package)?;
        let collected = core::collect_port(data, &package, record.as_ref(), &options);
        let view = finish(
            data,
            &package.id,
            collected,
            package.runtime_downloads,
            Mode::Write,
            &mut err,
        );
        let source = read_source_signature(data, &package, &mut err);
        (view, Some(source))
    } else {
        // The same set and the same errors as `plan --json`.
        let (_, plan) = preview(catalog, engine, package, game_dir, false)?;
        let collected = core::collect_plan(data, &plan, None, &options);
        let view = finish(
            data,
            &plan.package_id,
            collected,
            runtime_downloads(catalog),
            Mode::Write,
            &mut err,
        );
        (view, None)
    };
    if json {
        let mut out = json!({
            "package": view.package,
            "reports": view.reports_json(),
            "diffs": view.diffs_json(),
            "unavailable": view.unavailable_json(),
            "signatures": view.collected.signatures,
        });
        // A port also gets the fact about its pinned commit (HX16), or null.
        if let Some((_, fact)) = &source {
            out["source_signature"] = json!(fact);
        }
        return print_json(out);
    }
    let mut out = io::stdout();
    view.print(true, &mut out)?;
    if let Some((rev, fact)) = &source {
        writeln!(out, "SOURCE {} | rev {rev}", view.package)?;
        match fact {
            Some(fact) => {
                for line in fact.lines() {
                    writeln!(out, "  {line}")?;
                }
            }
            None => writeln!(out, "  {}", signature::SOURCE_NOT_RECORDED)?,
        }
    }
    Ok(())
}

/// The recorded source fact of a port's pinned commit, read only. An unusable
/// file is one warning and shows as not recorded.
fn read_source_signature(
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
                return Err(nosblox_core::Error::new(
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

/// `prepare`: records whether the pinned commit carries a signature, from the
/// objects already in the checkout, beside the build in its runtime folder.
/// Read failures warn and record `not-read` when possible. A tag that peels to
/// another commit is a pin mismatch and refuses prepare.
pub(crate) fn record_source_signature(
    data: &Path,
    package: &Package,
    source: &Path,
    rev: &str,
    err: &mut dyn Write,
) -> Result<()> {
    let mut fact = signature::commit_fact(rev, None);
    let tag = package
        .port
        .as_ref()
        .and_then(|port| port.runtime.tag.as_deref());
    if let Some(tag) = tag {
        signature::tag_fact(&mut fact, tag, None);
    }
    let read = (|| -> Result<()> {
        let work = runtime::WorkDir::new(data, package)?;
        let git = runtime::find_on_path(if cfg!(windows) { "git.exe" } else { "git" })?;
        let checkout = runtime::check_source(&git, source, rev, work.path())?;
        match runtime::read_commit_object(&git, &checkout, rev, work.path()) {
            Ok(object) => {
                let commit = signature::commit_fact(rev, Some(&object));
                fact.commit = commit.commit;
                fact.format = commit.format;
            }
            Err(error) => warn(
                &[format!(
                    "the pinned commit could not be read for its signature fact: {error}"
                )],
                err,
            ),
        }
        if let Some(tag) = tag {
            match runtime::read_tag_object(&git, &checkout, tag, rev, work.path()) {
                Ok(object) => signature::tag_fact(&mut fact, tag, Some(&object)),
                Err(error) if error.code == "TAG_REV_MISMATCH" => return Err(error),
                Err(error) => warn(
                    &[format!(
                        "the named tag could not be read for its signature fact: {error}"
                    )],
                    err,
                ),
            }
        }
        work.remove()?;
        Ok(())
    })();
    if let Err(error) = read {
        if error.code == "TAG_REV_MISMATCH" {
            return Err(error);
        }
        warn(
            &[format!(
                "the source could not be read for its signature fact: {error}"
            )],
            err,
        );
    }
    if let Err(error) = runtime::runtime_dir(data, package)
        .and_then(|dir| core::write_source_signature(&dir, &fact))
    {
        warn(
            &[format!("the source signature fact was not stored: {error}")],
            err,
        );
    }
    Ok(())
}
