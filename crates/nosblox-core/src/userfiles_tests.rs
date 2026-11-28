//! HX10 tests. Every manifest, file and byte here is synthetic and made at test
//! time in a temp directory; the data root is always overridden.
use super::*;
use serde_json::{Value, json};
use std::{
    io::Write,
    time::{Duration, SystemTime},
};

const ID: &str = "game-data";
/// A distinctive marker in every synthetic player file and its name.
const MARKER: &str = "hx10-synthetic-player-bytes-q7z";

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nosblox-userfiles-{}", util::unique_id()));
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("player")).unwrap();
        Self(root)
    }
    fn data(&self) -> PathBuf {
        self.0.join("data")
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join("player").join(format!("{MARKER}-{name}"));
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    let mut out = MARKER.as_bytes().to_vec();
    out.extend((0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)));
    out
}
fn accepted(label: &str, content: &[u8]) -> Value {
    json!({
        "label": label,
        "sha256": util::sha256(content),
        "size": content.len(),
        "source_url": "https://example.test/fixture/hashes",
        "checked_on": "2026-11-19"
    })
}
/// A synthetic v2 pinned-release entry with one player-file requirement.
fn package(accepted: Vec<Value>) -> Package {
    Package::from_value(json!({
        "schema_version": 2,
        "id": "fixture-release",
        "version": "1.0.0",
        "kind": "port",
        "entry_kind": "recompilation",
        "title": "Fixture Release",
        "summary": "A synthetic entry built at test time.",
        "licence_spdx": "MIT",
        "platforms": ["windows"],
        "creator": "Fixture author",
        "repo": "https://example.test/fixture/project",
        "license": "MIT",
        "notices": ["Synthetic test entry."],
        "provenance": [{
            "source_repo": "https://example.test/fixture/project",
            "commit": "a".repeat(40),
            "licence_identifier": "MIT",
            "notices_path": "LICENSE",
            "source_url": "https://example.test/fixture/project/releases",
            "checked_on": "2026-11-19",
            "note": "Synthetic test record."
        }],
        "status": {"works": [], "missing": []},
        "requires": {"games": [], "components": [], "accounts": []},
        "artifacts": [],
        "runtimeDownloads": false,
        "user_files": [{"id": ID, "label": "Your own game file", "accepted": accepted}],
        "release": {
            "execution": "pinned-release",
            "artifacts": [{
                "id": "win",
                "filename": "fixture-win.zip",
                "size": 10,
                "sha256": "2".repeat(64),
                "source_url": "https://example.test/fixture/releases/fixture-win.zip",
                "checked_on": "2026-11-19",
                "acquired_by": "Fixture reviewer",
                "acquisition": "direct",
                "format": "zip"
            }],
            "run": [{"platform": "windows", "artifact": "win", "exe": "fixture.exe", "args": []}]
        }
    }))
    .unwrap()
}
fn list(package: &Package) -> Vec<AcceptedFile> {
    package.user_files[0].accepted.clone()
}
fn set_mtime(path: &Path, time: SystemTime) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}
fn mtime(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}
fn record_file(temp: &Temp) -> PathBuf {
    record_path(&temp.data(), "fixture-release", ID).unwrap()
}
fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if fs::symlink_metadata(&path).unwrap().is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn vocabulary_is_closed_and_matches_serialization() {
    let all = [
        Outcome::Matched,
        Outcome::NoMatch,
        Outcome::TooLarge,
        Outcome::Unreadable,
        Outcome::NotARegularFile,
        Outcome::ChangedWhileReading,
    ];
    for (outcome, name) in all.iter().zip(OUTCOMES) {
        assert_eq!(outcome.as_str(), name);
        assert_eq!(serde_json::to_value(outcome).unwrap(), json!(name));
    }
    for code in ERROR_CODES {
        assert!(
            code.starts_with("USER_FILE_")
                && code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        );
    }
}

#[test]
fn matched_file_writes_one_user_only_record_and_verifies() {
    let temp = Temp::new();
    let content = bytes(1, 5000);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    let before = mtime(&path);
    let check = check(&temp.data(), &pkg, ID, &path).unwrap();
    assert_eq!(check.result, Outcome::Matched);
    assert_eq!(check.accepted_label.as_deref(), Some("Synthetic copy"));
    assert_eq!(check.size, Some(content.len() as u64));
    assert_eq!(
        check.sha256.as_deref(),
        Some(util::sha256(&content).as_str())
    );
    assert_eq!(check.hashed_bytes, content.len() as u64);
    assert!(check.recorded);
    assert!(
        !serde_json::to_string(&check).unwrap().contains(MARKER),
        "check output holds no path"
    );

    let record_file = record_file(&temp);
    secret::check_user_only(&record_file).unwrap();
    let record = read_record(&temp.data(), "fixture-release", ID)
        .unwrap()
        .unwrap();
    assert_eq!(record.schema, RECORD_SCHEMA);
    assert_eq!(record.sha256, util::sha256(&content));
    assert_eq!(record.size, content.len() as u64);
    assert_eq!(record.path, path);
    assert_eq!(record.modified_unix_ns, unix_ns(before).unwrap());
    assert!(record.file_identity.is_some());
    assert!(record.checked_at_unix > 0);

    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap(),
        path
    );
    // The player's file is untouched.
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(mtime(&path), before);
}

#[test]
fn size_mismatch_stops_before_hashing() {
    let temp = Temp::new();
    let pkg = package(vec![accepted("Synthetic copy", &bytes(1, 100))]);
    let path = temp.file("other-size.bin", &bytes(1, 101));
    let mut chunks = 0;
    let check = check_with(
        &temp.data(),
        &pkg,
        ID,
        &path,
        MAX_USER_FILE_BYTES,
        &mut |_| chunks += 1,
    )
    .unwrap();
    assert_eq!(check.result, Outcome::NoMatch);
    assert_eq!(check.mismatch, Some("size"));
    assert_eq!(chunks, 0, "no byte was hashed");
    assert_eq!(check.hashed_bytes, 0);
    assert!(check.sha256.is_none());
    let size = (MARKER.len() + 101) as u64;
    assert_eq!(check.size, Some(size));
    assert_eq!(
        check.message,
        format!("size does not match any accepted file ({size} bytes)")
    );
    assert!(!check.recorded);
    assert!(!temp.data().join(RECORD_DIR).exists());
}

#[test]
fn hash_mismatch_reports_measured_values_and_records_nothing() {
    let temp = Temp::new();
    let good = bytes(1, 300);
    let other = bytes(2, 300);
    let pkg = package(vec![accepted("Synthetic copy", &good)]);
    let path = temp.file("same-size.bin", &other);
    let mut chunks = 0;
    let check = check_with(
        &temp.data(),
        &pkg,
        ID,
        &path,
        MAX_USER_FILE_BYTES,
        &mut |_| chunks += 1,
    )
    .unwrap();
    assert_eq!(check.result, Outcome::NoMatch);
    assert_eq!(check.mismatch, Some("sha256"));
    assert_eq!(check.sha256.as_deref(), Some(util::sha256(&other).as_str()));
    assert_eq!(check.size, Some(other.len() as u64));
    assert!(chunks > 0);
    assert!(!check.recorded);
    assert!(!temp.data().join(RECORD_DIR).exists());
}

#[test]
fn too_large_stops_before_hashing() {
    let temp = Temp::new();
    let content = bytes(1, 64);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("big.bin", &content);
    let mut chunks = 0;
    let cap = content.len() as u64 - 1;
    let check = check_with(&temp.data(), &pkg, ID, &path, cap, &mut |_| chunks += 1).unwrap();
    assert_eq!(check.result, Outcome::TooLarge);
    assert_eq!((chunks, check.hashed_bytes), (0, 0));
    assert!(!check.recorded);
    // Negative control: the same file at the real cap matches.
    assert_eq!(
        super::check(&temp.data(), &pkg, ID, &path).unwrap().result,
        Outcome::Matched
    );
}

#[test]
fn bad_requests_are_errors_without_the_path() {
    let temp = Temp::new();
    let content = bytes(1, 10);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    let relative = PathBuf::from(format!("{MARKER}-relative.bin"));
    let error = check(&temp.data(), &pkg, ID, &relative).unwrap_err();
    assert_eq!(error.code, PATH);
    assert!(!error.message.contains(MARKER));
    let dotted = temp
        .0
        .join("player")
        .join("..")
        .join("player")
        .join(format!("{MARKER}-good.bin"));
    assert_eq!(
        check(&temp.data(), &pkg, ID, &dotted).unwrap_err().code,
        PATH
    );
    assert_eq!(
        check(&temp.data(), &pkg, "other-file", &path)
            .unwrap_err()
            .code,
        UNKNOWN
    );
    assert_eq!(
        record_path(&temp.data(), "../x", ID).unwrap_err().code,
        UNKNOWN
    );
    assert_eq!(
        record_path(&temp.data(), "fixture-release", "A")
            .unwrap_err()
            .code,
        UNKNOWN
    );
    assert_eq!(
        verified_path(&temp.data(), "x/y", ID, &list(&pkg))
            .unwrap_err()
            .code,
        UNKNOWN
    );
    assert_eq!(
        record_path(Path::new("relative-data"), "a", "b")
            .unwrap_err()
            .code,
        RECORD
    );
}

#[test]
fn directories_missing_files_and_special_paths_are_refused() {
    let temp = Temp::new();
    let content = bytes(1, 10);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let run = |path: &Path| check(&temp.data(), &pkg, ID, path).unwrap();

    let dir = temp.0.join("player").join("a-folder");
    fs::create_dir(&dir).unwrap();
    let result = run(&dir);
    assert_eq!(result.result, Outcome::NotARegularFile);
    assert_eq!(result.message, "This is a folder, not a file");

    let missing = run(&temp.0.join("player").join("missing.bin"));
    assert_eq!(missing.result, Outcome::Unreadable);

    #[cfg(windows)]
    {
        let good = temp.file("good.bin", &content);
        let text = good.to_str().unwrap().to_owned();
        // An alternate data stream that really exists, so the refusal is not "not found".
        fs::write(format!("{text}:hidden"), &content).unwrap();
        for special in [
            PathBuf::from(format!("{text}:hidden")),
            PathBuf::from(r"\\.\NUL"),
            PathBuf::from(format!(r"\\?\{text}")),
            PathBuf::from(r"\\?\GLOBALROOT\Device\Null"),
            temp.0.join("player").join("NUL"),
            temp.0.join("player").join("com1.txt"),
        ] {
            let result = run(&special);
            assert_eq!(result.result, Outcome::NotARegularFile, "{special:?}");
            assert!(!result.recorded);
        }
        // Negative control: the plain path of the same file matches.
        assert_eq!(run(&good).result, Outcome::Matched);
    }
    #[cfg(unix)]
    assert_eq!(run(Path::new("/dev/null")).result, Outcome::NotARegularFile);
}

#[test]
fn symlink_to_an_accepted_file_is_refused() {
    let temp = Temp::new();
    let content = bytes(1, 10);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let target = temp.file("target.bin", &content);
    let link = temp.0.join("player").join("link.bin");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    if let Err(error) = made {
        eprintln!("SKIPPED symlink refusal: unelevated symlink unavailable: {error}");
        return;
    }
    let result = check(&temp.data(), &pkg, ID, &link).unwrap();
    assert_eq!(result.result, Outcome::NotARegularFile);
    assert!(!result.recorded);
    assert_eq!(
        check(&temp.data(), &pkg, ID, &target).unwrap().result,
        Outcome::Matched
    );
}

#[cfg(windows)]
#[test]
fn file_held_exclusively_by_another_program_is_unreadable() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = Temp::new();
    let content = bytes(1, 10);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("locked.bin", &content);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let result = check(&temp.data(), &pkg, ID, &path).unwrap();
    assert_eq!(result.result, Outcome::Unreadable);
    assert!(!result.message.contains(MARKER));
    drop(lock);
    assert_eq!(
        check(&temp.data(), &pkg, ID, &path).unwrap().result,
        Outcome::Matched
    );
}

#[cfg(unix)]
#[test]
fn file_without_read_permission_is_unreadable() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("SKIPPED unreadable check: running as root");
        return;
    }
    let temp = Temp::new();
    let content = bytes(1, 10);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("locked.bin", &content);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(
        check(&temp.data(), &pkg, ID, &path).unwrap().result,
        Outcome::Unreadable
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn other_programs_keep_using_the_file_while_it_is_checked() {
    let temp = Temp::new();
    let content = bytes(1, 3 * HASH_BUFFER_BYTES);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("shared.bin", &content);
    let mut opened_beside = false;
    let check = check_with(
        &temp.data(),
        &pkg,
        ID,
        &path,
        MAX_USER_FILE_BYTES,
        &mut |_| {
            // Another reader and writer can open it while nosblox holds its handle.
            opened_beside |= fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .is_ok();
        },
    )
    .unwrap();
    assert!(opened_beside);
    assert_eq!(check.result, Outcome::Matched);
}

#[test]
fn file_changed_while_reading_is_refused() {
    let temp = Temp::new();
    let content = bytes(1, 3 * HASH_BUFFER_BYTES);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("growing.bin", &content);
    let mut once = false;
    let check = check_with(
        &temp.data(),
        &pkg,
        ID,
        &path,
        MAX_USER_FILE_BYTES,
        &mut |_| {
            if !once {
                once = true;
                let mut writer = fs::OpenOptions::new().append(true).open(&path).unwrap();
                writer.write_all(b"more").unwrap();
            }
        },
    )
    .unwrap();
    assert_eq!(check.result, Outcome::ChangedWhileReading);
    assert!(!check.recorded);
    assert!(!temp.data().join(RECORD_DIR).exists());
}

#[test]
fn touched_file_is_rehashed_once_and_its_record_updated() {
    let temp = Temp::new();
    let content = bytes(1, 2000);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    let first = read_record(&temp.data(), "fixture-release", ID)
        .unwrap()
        .unwrap();

    // Unchanged: no hashing at all.
    let mut hashed = 0;
    verify(
        &temp.data(),
        "fixture-release",
        ID,
        &list(&pkg),
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap();
    assert_eq!(hashed, 0);

    // Same bytes, new time: one re-hash, then the record carries the new time.
    let later = mtime(&path) + Duration::from_secs(60);
    set_mtime(&path, later);
    let mut hashed = 0;
    let verified = verify(
        &temp.data(),
        "fixture-release",
        ID,
        &list(&pkg),
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap();
    assert_eq!(verified, path);
    assert_eq!(hashed, content.len() as u64);
    let second = read_record(&temp.data(), "fixture-release", ID)
        .unwrap()
        .unwrap();
    assert_eq!(second.modified_unix_ns, unix_ns(later).unwrap());
    assert_ne!(second.modified_unix_ns, first.modified_unix_ns);
    assert_eq!(
        (second.sha256.as_str(), second.size),
        (first.sha256.as_str(), first.size)
    );
    secret::check_user_only(&record_file(&temp)).unwrap();
    // And the next use needs no hashing again.
    let mut hashed = 0;
    verify(
        &temp.data(),
        "fixture-release",
        ID,
        &list(&pkg),
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap();
    assert_eq!(hashed, 0);
}

#[test]
fn file_replaced_by_a_copy_with_the_same_time_is_rehashed() {
    let temp = Temp::new();
    let content = bytes(1, 500);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    let first = read_record(&temp.data(), "fixture-release", ID)
        .unwrap()
        .unwrap();
    let time = mtime(&path);
    let copy = temp.0.join("player").join("copy.bin");
    fs::write(&copy, &content).unwrap();
    set_mtime(&copy, time);
    fs::rename(&copy, &path).unwrap();
    assert_eq!(mtime(&path), time);
    let mut hashed = 0;
    verify(
        &temp.data(),
        "fixture-release",
        ID,
        &list(&pkg),
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap();
    assert_eq!(
        hashed,
        content.len() as u64,
        "a new file identity triggers a re-hash"
    );
    let second = read_record(&temp.data(), "fixture-release", ID)
        .unwrap()
        .unwrap();
    assert_ne!(second.file_identity, first.file_identity);
}

#[test]
fn changed_file_fails_with_closed_codes_and_keeps_its_record() {
    let temp = Temp::new();
    let content = bytes(1, 800);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    let recorded = fs::read(record_file(&temp)).unwrap();
    let accepted = list(&pkg);

    // Same size, other bytes, new time: re-hashed, no match.
    fs::write(&path, bytes(9, 800)).unwrap();
    set_mtime(&path, SystemTime::now() + Duration::from_secs(120));
    let mut hashed = 0;
    let error = verify(
        &temp.data(),
        "fixture-release",
        ID,
        &accepted,
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap_err();
    assert_eq!(error.code, CHANGED);
    assert!(hashed > 0);
    assert_eq!(
        fs::read(record_file(&temp)).unwrap(),
        recorded,
        "a failed re-check never rewrites the record"
    );

    // Other size: no hashing needed to know.
    fs::write(&path, bytes(1, 801)).unwrap();
    let mut hashed = 0;
    let error = verify(
        &temp.data(),
        "fixture-release",
        ID,
        &accepted,
        Some(MAX_USER_FILE_BYTES),
        &mut |n| hashed = n,
    )
    .unwrap_err();
    assert_eq!((error.code, hashed), (CHANGED, 0));

    // A directory where the file was.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &accepted)
            .unwrap_err()
            .code,
        NOT_REGULAR
    );

    // Gone.
    fs::remove_dir(&path).unwrap();
    let error = verified_path(&temp.data(), "fixture-release", ID, &accepted).unwrap_err();
    assert_eq!(error.code, MISSING);
    assert!(!error.message.contains(MARKER));

    // No record at all.
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", "no-record", &accepted)
            .unwrap_err()
            .code,
        MISSING
    );
}

#[test]
fn withdrawn_hash_is_not_accepted() {
    let temp = Temp::new();
    let content = bytes(1, 50);
    let other = bytes(2, 60);
    let pkg = package(vec![
        accepted("Old copy", &content),
        accepted("New copy", &other),
    ]);
    let path = temp.file("good.bin", &content);
    assert_eq!(
        check(&temp.data(), &pkg, ID, &path)
            .unwrap()
            .accepted_label
            .as_deref(),
        Some("Old copy")
    );
    let updated = package(vec![accepted("New copy", &other)]);
    let error = verified_path(&temp.data(), "fixture-release", ID, &list(&updated)).unwrap_err();
    assert_eq!(error.code, NOT_ACCEPTED);
    let statuses = status(&temp.data(), &updated, false).unwrap();
    assert_eq!(statuses[0].state, State::Changed);
    assert_eq!(statuses[0].reason, Some(NOT_ACCEPTED));
    // Negative control: the original list still verifies.
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap(),
        path
    );
}

#[test]
fn status_never_shows_the_path_unless_asked_and_never_hashes() {
    let temp = Temp::new();
    let content = bytes(1, 40);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let fresh = status(&temp.data(), &pkg, true).unwrap();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].state, State::NotProvided);
    assert_eq!(fresh[0].label, "Your own game file");
    assert_eq!(
        (
            fresh[0].accepted[0].label.as_str(),
            fresh[0].accepted[0].size
        ),
        ("Synthetic copy", content.len() as u64)
    );
    assert!(fresh[0].path.is_none());

    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    let matched = status(&temp.data(), &pkg, false).unwrap();
    assert_eq!(matched[0].state, State::Matched);
    assert_eq!(matched[0].matched_label.as_deref(), Some("Synthetic copy"));
    assert!(matched[0].path.is_none());
    assert!(!serde_json::to_string(&matched).unwrap().contains(MARKER));
    assert_eq!(
        status(&temp.data(), &pkg, true).unwrap()[0].path.as_deref(),
        Some(path.as_path())
    );

    // A touched file shows as changed without hashing; using it re-hashes.
    set_mtime(&path, mtime(&path) + Duration::from_secs(30));
    let changed = status(&temp.data(), &pkg, false).unwrap();
    assert_eq!(
        (changed[0].state, changed[0].reason),
        (State::Changed, Some(CHANGED))
    );
    verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap();
    assert_eq!(
        status(&temp.data(), &pkg, false).unwrap()[0].state,
        State::Matched
    );
}

#[test]
fn record_that_is_not_user_only_or_not_ours_is_refused() {
    let temp = Temp::new();
    let content = bytes(1, 40);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    let file = record_file(&temp);
    let bytes_of_record = fs::read(&file).unwrap();

    // Same bytes, ordinary permissions.
    fs::remove_file(&file).unwrap();
    fs::write(&file, &bytes_of_record).unwrap();
    assert!(secret::check_user_only(&file).is_err());
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg))
            .unwrap_err()
            .code,
        MISSING
    );
    assert_eq!(
        status(&temp.data(), &pkg, false).unwrap()[0].reason,
        Some(MISSING)
    );

    // A user-only record of another requirement under this name.
    fs::remove_file(&file).unwrap();
    let mut other: Record = serde_json::from_slice(&bytes_of_record).unwrap();
    other.user_file = "other-file".into();
    secret::create_user_only(&file, &serde_json::to_vec(&other).unwrap()).unwrap();
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg))
            .unwrap_err()
            .code,
        MISSING
    );

    // Checking again replaces it with a good record.
    check(&temp.data(), &pkg, ID, &path).unwrap();
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap(),
        path
    );
}

#[test]
fn forget_removes_the_record_only() {
    let temp = Temp::new();
    let content = bytes(1, 40);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    let before = mtime(&path);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    assert!(forget(&temp.data(), "fixture-release", ID).unwrap());
    assert!(!record_file(&temp).exists());
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(mtime(&path), before);
    assert!(!forget(&temp.data(), "fixture-release", ID).unwrap());
    assert_eq!(
        verified_path(&temp.data(), "fixture-release", ID, &list(&pkg))
            .unwrap_err()
            .code,
        MISSING
    );
    assert_eq!(
        status(&temp.data(), &pkg, false).unwrap()[0].state,
        State::NotProvided
    );
}

#[test]
fn no_copy_of_the_bytes_and_no_path_outside_the_one_record() {
    let temp = Temp::new();
    let content = bytes(1, 3 * HASH_BUFFER_BYTES + 17);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    check(&temp.data(), &pkg, ID, &path).unwrap();
    set_mtime(&path, mtime(&path) + Duration::from_secs(5));
    status(&temp.data(), &pkg, true).unwrap();
    verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap();
    // A rejected file leaves nothing either.
    let rejected = temp.file("rejected.bin", &bytes(3, 3 * HASH_BUFFER_BYTES + 17));
    check(&temp.data(), &pkg, ID, &rejected).unwrap();

    let mut files = Vec::new();
    walk(&temp.data(), &mut files);
    assert_eq!(
        files,
        vec![record_file(&temp)],
        "the record is the only file under the data root"
    );
    let record = fs::read(&files[0]).unwrap();
    assert!(record.len() < 4096);
    assert!(!contains(
        &record,
        &content[MARKER.len()..MARKER.len() + 64]
    ));
    assert!(!contains(&record, b"rejected"));
    let text = String::from_utf8(record).unwrap();
    assert_eq!(
        text.matches(MARKER).count(),
        1,
        "the path appears once, in the record"
    );
    for file in &files {
        assert!(!file.to_string_lossy().contains(MARKER));
    }
}

#[test]
fn record_write_and_read_failures_keep_closed_codes() {
    let temp = Temp::new();
    let content = bytes(1, 40);
    let pkg = package(vec![accepted("Synthetic copy", &content)]);
    let path = temp.file("good.bin", &content);
    // A plain file where the package's record folder belongs.
    fs::create_dir_all(temp.data().join(RECORD_DIR)).unwrap();
    let blocker = temp.data().join(RECORD_DIR).join("fixture-release");
    fs::write(&blocker, b"not a folder").unwrap();
    let error = check(&temp.data(), &pkg, ID, &path).unwrap_err();
    assert_eq!(error.code, RECORD);
    assert!(ERROR_CODES.contains(&error.code));
    assert!(!error.message.contains(MARKER));
    let error = verified_path(&temp.data(), "fixture-release", ID, &list(&pkg)).unwrap_err();
    assert!(ERROR_CODES.contains(&error.code), "{error}");
    // Nothing is recorded there, so forget has nothing to remove (or a closed code).
    match forget(&temp.data(), "fixture-release", ID) {
        Ok(forgotten) => assert!(!forgotten),
        Err(error) => assert!(ERROR_CODES.contains(&error.code), "{error}"),
    }
    assert_eq!(fs::read(&blocker).unwrap(), b"not a folder");
    assert_eq!(fs::read(&path).unwrap(), content);
    // Negative control: without the blocker the same check records.
    fs::remove_file(&blocker).unwrap();
    assert!(check(&temp.data(), &pkg, ID, &path).unwrap().recorded);
}
