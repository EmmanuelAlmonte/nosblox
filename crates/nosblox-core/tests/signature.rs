//! Signature facts (verification-and-tips.md 2.1.1 and section 6, rows VA19
//! and VA20; ADR 0015). Fixtures are synthetic bytes, or a copy of a Windows
//! system file, in a temporary folder that is removed afterwards. Nothing here
//! contacts a network: Authenticode runs with revocation off and URL retrieval
//! from the local cache only, and the commit tests use a local repository.
mod inspect_support;

use inspect_support::*;
use nosblox_core::{
    catalog::Package,
    inspect::{self, Format},
    ports::runtime::{RuntimeOutput, RuntimeRecord, SCHEMA},
    reports::{
        self, Options, ReportStore, SOURCE_SIGNATURE_FILE, collect_plan, collect_port,
        read_source_signature, too_large_report, write_source_signature,
    },
    signature::{
        self, AuthenticodeResult, CommitSignature, MAX_NAME_BYTES, NotCheckedReason, Origin,
        Outcome, SignatureFact, SignatureFormat, SourceSignatureFact, TRUST_E_NOSIGNATURE,
        classify, commit_fact, is_escaped_text,
    },
    util::{self, sha256},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let base = if cfg!(unix) {
            std::env::temp_dir().canonicalize().unwrap()
        } else {
            std::env::temp_dir()
        };
        let root = base.join(format!("nosblox-signature-{name}-{}", util::unique_id()));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const REV: &str = "0123456789abcdef0123456789abcdef01234567";

fn plain_pe() -> Vec<u8> {
    pe_importing(true, "kernel32.dll", &["Sleep"])
}

fn fact_of(dir: &Temp, rel: &str, bytes: &[u8], cap: u64) -> SignatureFact {
    dir.put(rel, bytes);
    let report = inspect::analyze(rel, bytes);
    signature::authenticode(
        &report,
        Origin::File {
            root: &dir.0,
            rel,
            cap,
        },
    )
}

// ---------------------------------------------------------------- VA19: Authenticode

/// The flags every `WinVerifyTrust` call passes, read back from the structure
/// it builds: no UI, no revocation check, URL retrieval from the local cache
/// only, one file's embedded signature (no catalog), state kept for closing.
#[cfg(windows)]
#[test]
fn va19_every_call_passes_no_ui_no_revocation_and_cache_only_retrieval() {
    let flags = signature::trust_flags();
    assert_eq!(flags.ui_choice, 2, "WTD_UI_NONE");
    assert_eq!(flags.revocation_checks, 0, "WTD_REVOKE_NONE");
    assert_eq!(
        flags.union_choice, 1,
        "WTD_CHOICE_FILE, not WTD_CHOICE_CATALOG (2)"
    );
    assert_eq!(flags.state_action, 1, "WTD_STATEACTION_VERIFY, then CLOSE");
    assert_eq!(
        flags.provider_flags,
        0x1000 | 0x10,
        "exactly WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE"
    );
    assert_eq!(flags.ui_context, 0, "WTD_UICONTEXT_EXECUTE");
}

#[test]
fn va19_an_unsigned_synthetic_pe_has_no_embedded_signature() {
    let dir = Temp::new("unsigned");
    let pe = plain_pe();
    let fact = fact_of(&dir, "bin/plain.exe", &pe, 1 << 20);
    assert_eq!(fact.sha256, sha256(&pe));
    if cfg!(windows) {
        assert_eq!(
            fact.result,
            AuthenticodeResult::NoEmbeddedSignature,
            "{fact:?}"
        );
        assert_eq!(fact.reason, None);
        assert_eq!(
            fact.text(),
            "No embedded signature. Windows catalog signatures are not checked."
        );
    } else {
        assert_eq!(fact.reason, Some(NotCheckedReason::OtherPlatform));
    }
    assert!(fact.signer.is_none() && fact.status.is_none());
    assert!(fact.is_well_formed());
    let json = serde_json::to_value(&fact).unwrap();
    assert_eq!(json["revocation"], "not-checked");
    assert_eq!(json["catalog"], "not-checked");
}

#[test]
fn va19_a_file_that_is_not_pe_is_not_checked() {
    let dir = Temp::new("not-pe");
    for bytes in [&b"just text"[..], &elf(), &zip(&[("a.dll", &plain_pe())])] {
        let fact = fact_of(&dir, "x.bin", bytes, 1 << 20);
        assert_eq!(fact.result, AuthenticodeResult::NotChecked);
        assert_eq!(fact.reason, Some(NotCheckedReason::NotPe), "{fact:?}");
        assert_eq!(
            fact.text(),
            "Not checked: the file is not a Windows program file."
        );
    }
}

#[test]
fn va19_a_pe_inside_an_archive_is_not_checked() {
    let report = inspect::analyze("member", &plain_pe());
    assert_eq!(report.format, Format::Pe);
    let fact = signature::authenticode(&report, Origin::Member);
    assert_eq!(fact.reason, Some(NotCheckedReason::InsideArchive));
    // Control: the same report from a file on disk is asked about.
    let dir = Temp::new("member-control");
    let fact = fact_of(&dir, "a.dll", &plain_pe(), 1 << 20);
    assert_ne!(fact.reason, Some(NotCheckedReason::InsideArchive));
}

#[test]
fn va19_a_file_over_its_cap_is_not_read_or_checked() {
    let fact = signature::authenticode(&too_large_report(HASH, 1 << 40), Origin::Member);
    assert_eq!(fact.reason, Some(NotCheckedReason::TooLarge));
    if cfg!(windows) {
        // On disk: the cap is applied before any byte is read.
        let dir = Temp::new("cap");
        let pe = plain_pe();
        let fact = fact_of(&dir, "big.exe", &pe, pe.len() as u64 - 1);
        assert_eq!(fact.reason, Some(NotCheckedReason::TooLarge), "{fact:?}");
        // Control: at exactly the cap it is checked.
        let fact = fact_of(&dir, "big.exe", &pe, pe.len() as u64);
        assert_ne!(fact.reason, Some(NotCheckedReason::TooLarge));
    }
}

#[test]
fn va19_other_platforms_report_not_checked_on_this_platform() {
    let fact = signature::other_platform(HASH);
    assert_eq!(fact.result, AuthenticodeResult::NotChecked);
    assert_eq!(fact.reason, Some(NotCheckedReason::OtherPlatform));
    assert_eq!(fact.text(), "Not checked: not checked on this platform.");
    assert!(fact.is_well_formed());
}

#[cfg(windows)]
#[test]
fn va19_bytes_that_no_longer_have_the_recorded_hash_are_not_checked() {
    let dir = Temp::new("changed");
    let pe = plain_pe();
    dir.put("a.exe", b"other bytes");
    let mut report = inspect::analyze("a.exe", &pe);
    report.sha256 = sha256(&pe);
    let fact = signature::authenticode(
        &report,
        Origin::File {
            root: &dir.0,
            rel: "a.exe",
            cap: 1 << 20,
        },
    );
    assert_eq!(fact.reason, Some(NotCheckedReason::Error), "{fact:?}");
    // A missing file and a path that leaves the root are errors too.
    for rel in ["gone.exe", "../a.exe"] {
        let fact = signature::authenticode(
            &report,
            Origin::File {
                root: &dir.0,
                rel,
                cap: 1 << 20,
            },
        );
        assert_eq!(fact.reason, Some(NotCheckedReason::Error), "{rel}");
    }
}

#[test]
fn va19_windows_answers_map_to_the_closed_set() {
    let outcome = |status: u32| Outcome {
        status: status as i32,
        signer: Some("Example Signer".into()),
        issuer: Some("Example CA".into()),
        timestamp: Some(1_700_000_000),
    };
    let valid = classify(HASH, &outcome(0));
    assert_eq!(valid.result, AuthenticodeResult::SignedValid);
    assert_eq!(valid.signer.as_deref(), Some("Example Signer"));
    assert_eq!(valid.timestamp.as_deref(), Some("unix:1700000000"));
    assert_eq!(
        valid.text(),
        "Windows accepted the embedded Authenticode signature, checked offline. Signed by \
         Example Signer, certificate issued by Example CA, timestamp unix:1700000000. \
         Revocation was not checked. A signature says who signed the file, not what it does."
    );
    assert_eq!(
        classify(HASH, &outcome(TRUST_E_NOSIGNATURE)).result,
        AuthenticodeResult::NoEmbeddedSignature
    );
    // A signature Windows did not accept: the code is kept and the names the
    // file claims are dropped.
    for status in [
        0x8009_6010_u32,
        0x800B_0109,
        0x800B_010A,
        0x800B_0101,
        0x8009_310B,
    ] {
        let fact = classify(HASH, &outcome(status));
        assert_eq!(fact.result, AuthenticodeResult::SignedInvalid);
        assert_eq!(fact.status, Some(format!("0x{status:08x}")));
        assert!(fact.signer.is_none() && fact.issuer.is_none() && fact.timestamp.is_none());
        assert!(fact.text().contains(&format!("(0x{status:08x})")));
        assert!(fact.text().ends_with("Revocation was not checked."));
    }
    // The check itself did not run.
    // Codes outside the trust and crypto ranges never claim a signature.
    for status in [
        0x800B_0003_u32,
        0x800B_0001,
        0x8007_0005,
        0x8007_0020,
        0x8000_4005,
        0x8001_0001,
        1,
    ] {
        let fact = classify(HASH, &outcome(status));
        assert_eq!(fact.reason, Some(NotCheckedReason::Error), "{status:x}");
        assert!(fact.signer.is_none());
    }
}

#[test]
fn va19_hostile_signer_names_are_escaped_and_bounded() {
    let long = "A".repeat(10_000);
    let hostile = [
        "\u{1b}[31mMicrosoft Corporation\u{1b}[0m",
        "..\\..\\Windows\\System32\\evil.dll",
        "Evil\u{202e}exe.txt",
        "line\nbreak\r\0nul",
        long.as_str(),
        "\u{feff}\u{200b}",
    ];
    for name in hostile {
        let fact = classify(
            HASH,
            &Outcome {
                status: 0,
                signer: Some(name.into()),
                issuer: Some(name.into()),
                timestamp: None,
            },
        );
        for shown in [
            fact.signer.as_deref().unwrap(),
            fact.issuer.as_deref().unwrap(),
        ] {
            assert!(shown.len() <= MAX_NAME_BYTES, "{}", shown.len());
            assert!(is_escaped_text(shown), "{shown}");
            assert!(!shown.contains('\\') || shown.contains("\\x"), "{shown}");
            assert!(shown.bytes().all(|b| (0x20..=0x7e).contains(&b)));
        }
        assert!(fact.is_well_formed());
        assert!(fact.text().bytes().all(|b| (0x20..=0x7e).contains(&b)));
    }
    let escaped = signature::name_text("..\\x").unwrap();
    assert_eq!(escaped, "..\\x5cx");
    // An empty name is no name.
    assert_eq!(signature::name_text(""), None);
    // Control: a plain name is kept as it is.
    assert_eq!(
        signature::name_text("Example Signer").as_deref(),
        Some("Example Signer")
    );
}

/// A positive case on a real embedded signature, and a copy changed after
/// signing. Skips, and says so, when no system file with an embedded
/// signature is found.
#[cfg(windows)]
#[test]
fn va19_a_signed_system_file_and_a_changed_copy_of_it() {
    let root =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()));
    let candidates = [
        "System32\\ntoskrnl.exe",
        "System32\\ci.dll",
        "System32\\winload.exe",
        "System32\\drivers\\ntfs.sys",
        "System32\\smss.exe",
        "System32\\kernel32.dll",
        "explorer.exe",
        "System32\\notepad.exe",
    ];
    let found = candidates.iter().find_map(|rel| {
        let bytes = fs::read(root.join(rel)).ok()?;
        let report = inspect::analyze(rel, &bytes);
        (report.format == Format::Pe
            && report.notes.contains(&Note::SignatureBlockPresent)
            && bytes.len() <= 128 << 20)
            .then_some((rel, bytes))
    });
    let Some((name, bytes)) = found else {
        eprintln!("SKIPPED: no system file with an embedded signature was found");
        return;
    };
    let dir = Temp::new("system");
    // An extensionless name, as in the cache folder.
    let fact = fact_of(&dir, "copy", &bytes, 128 << 20);
    eprintln!("{name}: {fact:?}");
    assert_eq!(
        fact.result,
        AuthenticodeResult::SignedValid,
        "{name}: {fact:?}"
    );
    assert!(fact.signer.is_some(), "{fact:?}");
    assert!(fact.is_well_formed());
    if let Some(timestamp) = &fact.timestamp {
        let seconds: u64 = timestamp.strip_prefix("unix:").unwrap().parse().unwrap();
        // After 2001 and not in the future.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!((978_307_200..=now).contains(&seconds), "{timestamp}");
    }
    // One byte of the DOS stub changed after signing: the digest no longer
    // matches. Offset 0x60 is inside the stub text, before `e_lfanew`'s target.
    let mut changed = bytes.clone();
    changed[0x60] ^= 0x20;
    let report = inspect::analyze("changed", &changed);
    assert_eq!(report.format, Format::Pe);
    let fact = fact_of(&dir, "changed.exe", &changed, 128 << 20);
    eprintln!("changed {name}: {fact:?}");
    assert_eq!(fact.result, AuthenticodeResult::SignedInvalid, "{fact:?}");
    assert_eq!(
        fact.status.as_deref(),
        Some("0x80096010"),
        "TRUST_E_BAD_DIGEST"
    );
    assert!(fact.signer.is_none());
}

#[test]
fn va19_only_inspect_options_compute_facts_and_they_are_stored_beside_the_report() {
    let dir = Temp::new("collect");
    let data = dir.0.join("data");
    let package = Package::from_value(
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap(),
    )
    .unwrap();
    let port = package.port.as_ref().unwrap();
    let runtime = data.join("ports/bo2rust/runtime").join(&port.runtime.rev);
    let files: [Vec<u8>; 3] = [plain_pe(), b"not a program".to_vec(), plain_pe()];
    let mut outputs = Vec::new();
    for (output, bytes) in port.runtime.build.outputs.iter().zip(&files) {
        let path = runtime.join(&output.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        outputs.push(RuntimeOutput {
            path: output.path.clone(),
            size: bytes.len() as u64,
            sha256: sha256(bytes),
        });
    }
    let record = RuntimeRecord {
        schema: SCHEMA.into(),
        package: "bo2rust".into(),
        rev: port.runtime.rev.clone(),
        outputs,
    };
    // Every other command: no fact, and the reports are unchanged.
    let plain = collect_port(&data, &package, Some(&record), &Options::default());
    assert!(plain.signatures.is_empty());
    let options = Options {
        signatures: true,
        ..Options::default()
    };
    let collected = collect_port(&data, &package, Some(&record), &options);
    assert_eq!(
        collected.reports, plain.reports,
        "a fact never enters a report"
    );
    assert_eq!(collected.signatures.len(), 2, "one fact per distinct hash");
    assert_eq!(
        collected.signatures[&sha256(&files[1])].reason,
        Some(NotCheckedReason::NotPe)
    );
    let store = ReportStore::new(&data).unwrap();
    assert!(collected.store(&store).is_empty());
    for (hash, fact) in &collected.signatures {
        assert_eq!(store.read_signature(hash).unwrap().as_ref(), Some(fact));
        assert!(data.join(format!("reports/{hash}.json")).is_file());
    }
    // A plan: an archive member is not checked, the archive itself is not PE.
    let held = plain_pe();
    let archive = zip(&[("SKSE/Plugins/x.dll", &held)]);
    let plan = plan_for(&data, &archive, &held);
    let collected = collect_plan(&data, &plan, None, &options);
    assert_eq!(
        collected.signatures[&sha256(&held)].reason,
        Some(NotCheckedReason::InsideArchive)
    );
    assert_eq!(
        collected.signatures[&sha256(&archive)].reason,
        Some(NotCheckedReason::NotPe)
    );
}

/// A fixture game folder and a plan that writes `member` from the cached
/// `archive` (the shape of `fixture_plan` in `tests/reports.rs`).
fn plan_for(data: &Path, archive: &[u8], member: &[u8]) -> nosblox_core::deploy::Plan {
    use nosblox_core::catalog::{Artifact, PinSize};
    use nosblox_core::deploy::{self, Change, PlanRequest};
    let cache = data.join("cache");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join(sha256(archive)), archive).unwrap();
    let game = data.parent().unwrap().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("SkyrimSE.exe"), b"synthetic executable").unwrap();
    let mut plan = deploy::plan_with_present(
        PlanRequest {
            package_id: "skycraft",
            package_version: "fixture",
            game_id: "skyrim-se",
            root: &game,
            game_executable: "SkyrimSE.exe",
            external_state: vec![],
            full_baseline: false,
        },
        &[Change {
            path: "Data/SKSE/Plugins/x.dll".into(),
            bytes: member.to_vec(),
        }],
        &[],
    )
    .unwrap();
    plan.source_artifacts = vec![Artifact {
        id: "skycraft".into(),
        filename: "SkyCraft-1.zip".into(),
        size: PinSize::Resolved(archive.len() as u64),
        sha256: sha256(archive),
        source_url: "https://example.test/archive".into(),
        checked_on: "2026-11-19".into(),
        acquisition: "direct".into(),
        format: "zip".into(),
    }];
    plan
}

// ---------------------------------------------------------------- store

#[test]
fn va19_the_store_uses_only_well_formed_facts_of_their_own_file() {
    let dir = Temp::new("store");
    let data = dir.0.join("data");
    let store = ReportStore::new(&data).unwrap();
    assert_eq!(store.read_signature(HASH).unwrap(), None);
    assert!(!data.exists(), "reading creates nothing");
    let fact = classify(
        HASH,
        &Outcome {
            status: 0,
            signer: Some("Example".into()),
            issuer: None,
            timestamp: None,
        },
    );
    store.write_signature(&fact).unwrap();
    assert_eq!(store.read_signature(HASH).unwrap(), Some(fact.clone()));
    let path = data.join(format!("reports/{HASH}.signature.json"));
    let value = serde_json::to_value(&fact).unwrap();
    let planted = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut copy = value.clone();
        change(&mut copy);
        fs::write(&path, serde_json::to_vec(&copy).unwrap()).unwrap();
        store.read_signature(HASH)
    };
    // Each hand-made change is refused.
    assert!(planted(&|v| v["trusted"] = true.into()).is_err());
    assert!(planted(&|v| v["result"] = "verified".into()).is_err());
    assert!(planted(&|v| v["revocation"] = "checked".into()).is_err());
    assert!(planted(&|v| v["signer"] = "\u{1b}[31mx".into()).is_err());
    assert!(planted(&|v| v["signer"] = "a\\b".into()).is_err());
    assert!(planted(&|v| v["signer"] = "A".repeat(MAX_NAME_BYTES + 1).into()).is_err());
    assert!(planted(&|v| v["sha256"] = "c".repeat(64).into()).is_err());
    assert!(planted(&|v| v["schema_version"] = 2.into()).is_err());
    assert!(
        planted(&|v| {
            v["result"] = "signed-invalid".into();
            v["status"] = "0x80096010".into();
        })
        .is_err(),
        "a refused signature never carries a signer"
    );
    assert!(planted(&|v| v["reason"] = "error".into()).is_err());
    fs::write(&path, b"{ not json").unwrap();
    assert!(store.read_signature(HASH).is_err());
    // The next write replaces the planted file.
    store.write_signature(&fact).unwrap();
    assert_eq!(store.read_signature(HASH).unwrap(), Some(fact.clone()));
    // A fact that is not well formed is never written.
    let mut bad = fact;
    bad.signer = Some("\u{7}".into());
    assert!(store.write_signature(&bad).is_err());

    // A fact is stored only beside a stored report: a report the store refuses
    // (here one of a file that was never read) takes its fact with it.
    let other = "d".repeat(64);
    let collected = reports::Collected {
        memo: Default::default(),
        approval_incomplete: false,
        slots: Vec::new(),
        reports: [(other.clone(), too_large_report(&other, 1))].into(),
        computed: [other.clone()].into(),
        unavailable: Vec::new(),
        signatures: [(other.clone(), signature::other_platform(&other))].into(),
        hash_pin: reports::HashPin::Matches,
        warnings: Vec::new(),
    };
    assert_eq!(collected.store(&store).len(), 1);
    assert_eq!(store.read_signature(&other).unwrap(), None);
}

// ---------------------------------------------------------------- VA20: source signatures

fn commit_object(headers: &str, message: &str) -> Vec<u8> {
    format!(
        "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\n\
         author A <a@example.invalid> 1700000000 +0000\n\
         committer A <a@example.invalid> 1700000000 +0000\n\
         {headers}\n{message}"
    )
    .into_bytes()
}

const SSH_SIG: &str =
    "gpgsig -----BEGIN SSH SIGNATURE-----\n U1NIU0lH\n -----END SSH SIGNATURE-----\n";

#[test]
fn va20_a_signature_header_is_present_and_never_checked() {
    for (header, format) in [
        (
            "gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQ==\n -----END PGP SIGNATURE-----\n",
            SignatureFormat::Openpgp,
        ),
        (SSH_SIG, SignatureFormat::Ssh),
        (
            "gpgsig -----BEGIN SIGNED MESSAGE-----\n MII=\n -----END SIGNED MESSAGE-----\n",
            SignatureFormat::X509,
        ),
        (
            "gpgsig-sha256 -----BEGIN PGP SIGNATURE-----\n iQ==\n -----END PGP SIGNATURE-----\n",
            SignatureFormat::Openpgp,
        ),
        ("gpgsig something else\n", SignatureFormat::Unknown),
    ] {
        let fact = commit_fact(REV, Some(&commit_object(header, "message\n")));
        assert_eq!(fact.commit, CommitSignature::PresentNotChecked, "{header}");
        assert_eq!(fact.format, Some(format));
        assert!(fact.is_well_formed());
        assert!(fact.lines()[0].contains("did not check it"));
        let json = serde_json::to_value(&fact).unwrap();
        assert_eq!(json["key"], "none-pinned");
        assert_eq!(json["tag"], "not-named");
    }
}

#[test]
fn va20_no_header_a_header_in_the_message_or_no_object_is_not_a_signature() {
    let unsigned = commit_fact(REV, Some(&commit_object("", "message\n")));
    assert_eq!(unsigned.commit, CommitSignature::None);
    assert_eq!(unsigned.format, None);
    assert_eq!(
        unsigned.lines()[0],
        "The pinned commit carries no signature."
    );
    // "gpgsig" only in the message body, and only as a continuation line.
    let in_body = commit_fact(REV, Some(&commit_object("", SSH_SIG)));
    assert_eq!(in_body.commit, CommitSignature::None);
    let continuation = commit_fact(
        REV,
        Some(&commit_object(
            "mergetag object x\n gpgsig -----BEGIN PGP SIGNATURE-----\n",
            "m\n",
        )),
    );
    assert_eq!(continuation.commit, CommitSignature::None);
    // Not a commit object, nothing at all, or a rev that is not 40 hex.
    for (rev, object) in [
        (REV, Some(&b"blob 3\0abc"[..])),
        (REV, None),
        ("abc", Some(&commit_object(SSH_SIG, "m\n")[..])),
    ] {
        let fact = commit_fact(rev, object);
        assert_eq!(fact.commit, CommitSignature::NotRead);
    }
    let oversize = vec![b'x'; signature::MAX_COMMIT_BYTES as usize + 1];
    assert_eq!(
        commit_fact(REV, Some(&oversize)).commit,
        CommitSignature::NotRead
    );
}

/// No fact can say a signature was checked: the state does not exist, and a
/// stored file that claims it is refused.
#[test]
fn va20_a_checked_or_verified_state_is_unreachable() {
    for id in ["verified", "checked", "valid", "signed-valid", "trusted"] {
        assert!(
            serde_json::from_value::<CommitSignature>(id.into()).is_err(),
            "{id}"
        );
    }
    assert_eq!(CommitSignature::ALL.len(), 3);
    for commit in CommitSignature::ALL {
        assert!(!commit.id().contains("verified"));
    }
    let dir = Temp::new("source-store");
    let runtime = dir.0.join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    assert_eq!(read_source_signature(&runtime, REV).unwrap(), None);
    let fact = commit_fact(REV, Some(&commit_object(SSH_SIG, "m\n")));
    write_source_signature(&runtime, &fact).unwrap();
    assert_eq!(
        read_source_signature(&runtime, REV).unwrap(),
        Some(fact.clone())
    );
    // Another commit's fact is not this commit's.
    assert!(read_source_signature(&runtime, &"f".repeat(40)).is_err());
    let path = runtime.join(SOURCE_SIGNATURE_FILE);
    for change in [
        ("commit", serde_json::json!("verified")),
        ("key", serde_json::json!("pinned")),
        ("format", serde_json::Value::Null),
        ("checked_with", serde_json::json!("a key")),
    ] {
        let mut value = serde_json::to_value(&fact).unwrap();
        value[change.0] = change.1.clone();
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(read_source_signature(&runtime, REV).is_err(), "{change:?}");
    }
    // An absent runtime folder has no fact and is not created.
    let absent = dir.0.join("absent");
    assert_eq!(read_source_signature(&absent, REV).unwrap(), None);
    assert!(!absent.exists());
    let _: Option<SourceSignatureFact> = None;
}

/// The commit object comes from the local repository through the same git
/// isolation as the build; no gpg, key or network is involved.
#[test]
fn va20_the_commit_object_is_read_from_the_checkout() {
    let Ok(git) =
        nosblox_core::ports::runtime::find_on_path(if cfg!(windows) { "git.exe" } else { "git" })
    else {
        eprintln!("SKIPPED: git is not on PATH");
        return;
    };
    let dir = Temp::new("commit");
    let repo = dir.0.join("repo");
    let work = dir.0.join("work");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&work).unwrap();
    let run = |args: &[&str], input: Option<&[u8]>| -> String {
        use std::io::Write;
        let mut child = std::process::Command::new(&git)
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = input {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        drop(child.stdin.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    run(&["init", "-q"], None);
    let signed = commit_object(SSH_SIG, "signed\n");
    let unsigned = commit_object("", "gpgsig in the message only\n");
    for (object, expected) in [
        (&signed, CommitSignature::PresentNotChecked),
        (&unsigned, CommitSignature::None),
    ] {
        let rev = run(
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            Some(object),
        );
        let read =
            nosblox_core::ports::runtime::read_commit_object(&git, &repo, &rev, &work).unwrap();
        assert_eq!(&read, object, "the stored object, byte for byte");
        assert_eq!(commit_fact(&rev, Some(&read)).commit, expected);
    }
    // A commit that is not in the checkout is an error, never a fact of its own.
    assert!(
        nosblox_core::ports::runtime::read_commit_object(&git, &repo, &"1".repeat(40), &work)
            .is_err()
    );
    let _ = reports::SOURCE_SIGNATURE_FILE;
}

// Authenticode signature notes are produced by the Windows verifier only.
#[cfg(windows)]
use nosblox_core::inspect::Note;
