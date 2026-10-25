//! The prepared folder (ports-m4.md slice 2, JF1): import by copy (JA2), world
//! splice and drift cross-check (JA3), prepared digest (JA4) and the mapping of
//! `t6-prepare verify` results. Fixture folders and the fixture verify only.
mod port_fixture;

use nosblox_core::{
    Error, Result,
    catalog::{self, Package},
    ports::{
        prepared::{self, ImportOptions, ImportReport, Receipt, RoleValues, Tokens},
        session,
    },
    util,
};
use port_fixture::Setup;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn code<T: std::fmt::Debug>(result: Result<T>) -> &'static str {
    result.unwrap_err().code
}

fn receipt_of(value: &serde_json::Value) -> Receipt {
    Receipt::parse(&serde_json::to_vec(value).unwrap()).unwrap()
}

fn options() -> ImportOptions {
    ImportOptions::default()
}

fn import(setup: &Setup, source: &Path) -> Result<ImportReport> {
    prepared::import(
        &setup.package,
        &setup.data,
        source,
        Some(&setup.game),
        &options(),
    )
}

fn import_with(
    setup: &Setup,
    source: &Path,
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<ImportReport> {
    prepared::import_with(
        &setup.package,
        &setup.data,
        source,
        Some(&setup.game),
        &options(),
        hook,
    )
}

/// Every file below `dir` with its bytes, for before/after comparisons.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = vec![];
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path.strip_prefix(dir).unwrap().to_owned(), bytes));
            }
        }
    }
    found.sort();
    found
}

/// `.import-`, `.ready-` and `.trash-` folders in the port folder.
fn leftovers(setup: &Setup) -> Vec<String> {
    let Ok(entries) = fs::read_dir(setup.layout().port_dir()) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with(".import-")
                || name.starts_with(".ready-")
                || name.starts_with(".trash-")
        })
        .collect();
    names.sort();
    names
}

fn flip_byte(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    bytes[0] ^= 1;
    fs::write(path, bytes).unwrap();
}

fn staged(setup: &Setup) -> PathBuf {
    let port = setup.layout().port_dir();
    fs::read_dir(&port)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".import-")
        })
        .unwrap()
}

/// Built and approved runtime, no prepared folder yet.
fn runtime_ready(prefix: &str) -> Setup {
    let setup = Setup::new(prefix);
    setup.build();
    setup.approve();
    setup
}

// --- JA2: import ----------------------------------------------------------

#[cfg(windows)]
#[test]
fn import_copies_verifies_and_replaces_the_previous_folder() {
    let setup = runtime_ready("prep-import");
    let source = setup.source("prepared-a");
    let before = tree(&source);
    let report = import(&setup, &source).unwrap();
    let value = serde_json::to_value(&report).unwrap();
    let digest = prepared::prepared_digest(&prepared::read_folder(&source).unwrap().receipt);
    assert_eq!(
        value,
        serde_json::json!({
            "package": "bo2rust",
            "prepared": {"imported": true, "complete": true, "seeded": true, "digest": digest, "dropped": ["client.skate_board"]}
        })
    );
    let assets = setup.layout().assets_dir();
    assert_eq!(tree(&assets), before, "a byte copy");
    assert_eq!(tree(&source), before, "the source is only read");
    assert!(leftovers(&setup).is_empty());
    assert_eq!(
        session::port_status(&setup.package, &setup.data, None)
            .unwrap()
            .prepared,
        report.prepared
    );

    // A second import replaces the folder; nothing of the old one stays.
    let source_b = setup.source("prepared-b");
    fs::write(source_b.join("notes-b.txt"), b"only in b").unwrap();
    fs::write(assets.join("only-in-old.txt"), b"old").unwrap();
    import(&setup, &source_b).unwrap();
    assert!(assets.join("notes-b.txt").is_file());
    assert!(!assets.join("only-in-old.txt").exists());
    assert!(leftovers(&setup).is_empty());
    // The tool's temporary capture folder is gone too.
    assert!(!setup.layout().port_dir().join("tmp").exists());
}

#[test]
fn refused_sources_write_nothing() {
    let setup = runtime_ready("prep-refuse");
    let assets = setup.layout().assets_dir();
    let refused = |source: &Path, expected: &str| {
        let error = import(&setup, source).unwrap_err();
        assert_eq!(
            error.code,
            expected,
            "{}: {}",
            source.display(),
            error.message
        );
        assert!(!assets.exists(), "{}", source.display());
        assert!(leftovers(&setup).is_empty());
    };
    // Inside a git work tree (keeps BO2Rust's private/ out), at any depth.
    let repo = setup.root.join("BO2Rust");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let inside = repo.join("private/prepared");
    port_fixture::write_prepared(&inside, &setup.game);
    refused(&inside, "PREPARED_SOURCE");
    let own = setup.source("own-git");
    fs::create_dir(own.join(".git")).unwrap();
    refused(&own, "PREPARED_SOURCE");
    // Inside the Black Ops 2 folder or the nosblox data folder.
    let in_game = setup.game.join("prepared");
    port_fixture::write_prepared(&in_game, &setup.game);
    refused(&in_game, "PREPARED_SOURCE");
    let in_data = setup.data.join("prepared");
    port_fixture::write_prepared(&in_data, &setup.game);
    refused(&in_data, "PREPARED_SOURCE");
    refused(&setup.data, "PREPARED_SOURCE");
    // Not an absolute folder.
    refused(Path::new("relative/prepared"), "PREPARED_SOURCE");
    refused(&setup.root.join("absent"), "PREPARED_SOURCE");
    // Missing or wrong marker, missing receipt, invalid receipt.
    let no_marker = setup.source("no-marker");
    fs::remove_file(no_marker.join("t6-prepared-root.json")).unwrap();
    refused(&no_marker, "PREPARED_INVALID");
    let bad_marker = setup.source("bad-marker");
    fs::write(
        bad_marker.join("t6-prepared-root.json"),
        b"{\"schema\":\"other\"}\n",
    )
    .unwrap();
    refused(&bad_marker, "PREPARED_INVALID");
    let no_receipt = setup.source("no-receipt");
    fs::remove_file(no_receipt.join("prepared.json")).unwrap();
    refused(&no_receipt, "PREPARED_INVALID");
    // A receipt that is not complete.
    let incomplete = setup.source("incomplete");
    let mut receipt = port_fixture::receipt();
    receipt["status"] = "incomplete".into();
    port_fixture::write_receipt(&incomplete, &receipt);
    refused(&incomplete, "PREPARED_INCOMPLETE");
    // A receipt whose world or recipes disagree with the manifest.
    let drift = setup.source("drift");
    let mut receipt = port_fixture::receipt();
    receipt["launch"]["roles"]["server_barrier"]["argv"][0] = "client".into();
    port_fixture::write_receipt(&drift, &receipt);
    refused(&drift, "PORT_CONTRACT_DRIFT");
}

#[cfg(windows)]
#[test]
fn links_and_junctions_in_or_above_the_source_are_refused() {
    let setup = runtime_ready("prep-links");
    let assets = setup.layout().assets_dir();
    let outside = setup.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"outside the folder").unwrap();
    let with_junction = setup.source("with-junction");
    junction(&outside, &with_junction.join("cache/escape"));
    assert_eq!(code(import(&setup, &with_junction)), "PREPARED_SOURCE");
    let real = setup.source("real");
    let alias = setup.root.join("alias");
    junction(&real, &alias);
    assert_eq!(code(import(&setup, &alias)), "PREPARED_SOURCE");
    // A junction above the source: canonicalizing would hide it, so each ancestor
    // of the path as given is checked.
    let nested = setup.source("holder/prepared");
    let holder_alias = setup.root.join("holder-alias");
    junction(nested.parent().unwrap(), &holder_alias);
    let above = import(&setup, &holder_alias.join("prepared")).unwrap_err();
    assert_eq!(above.code, "PREPARED_SOURCE");
    assert!(
        above.message.contains("link or junction"),
        "{}",
        above.message
    );
    assert!(!assets.exists() && leftovers(&setup).is_empty());
}

#[cfg(windows)]
fn junction(target: &Path, link: &Path) {
    // New fixture junction only; cmd's mklink needs backslash separators.
    let status = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link.to_string_lossy().replace('/', "\\"))
        .arg(target.to_string_lossy().replace('/', "\\"))
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "Fixture junction creation failed");
}

#[test]
fn sources_over_the_bounds_are_refused() {
    let setup = runtime_ready("prep-bounds");
    let source = setup.source("bounded");
    let files = tree(&source);
    let bytes: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    // The bound logic with small limits; the defaults are the specification's.
    assert_eq!(options().max_files, 50_000);
    assert_eq!(options().max_bytes, 4 << 30);
    for limits in [
        ImportOptions {
            max_files: files.len() as u64 - 1,
            ..options()
        },
        ImportOptions {
            max_bytes: bytes - 1,
            ..options()
        },
    ] {
        let result = prepared::import(
            &setup.package,
            &setup.data,
            &source,
            Some(&setup.game),
            &limits,
        );
        assert_eq!(code(result), "PREPARED_TOO_LARGE");
    }
    assert!(!setup.layout().assets_dir().exists() && leftovers(&setup).is_empty());
}

#[test]
fn import_needs_the_approved_t6_prepare_and_the_black_ops_2_folder() {
    let setup = Setup::new("prep-runtime");
    let source = setup.source("prepared");
    assert_eq!(code(import(&setup, &source)), "RUNTIME_MISSING");
    setup.build();
    assert_eq!(code(import(&setup, &source)), "NATIVE_APPROVAL_REQUIRED");
    setup.approve();
    let result = prepared::import(&setup.package, &setup.data, &source, None, &options());
    assert_eq!(code(result), "GAME_MISSING");
    let mut validate_only = setup.package.clone();
    validate_only.port.as_mut().unwrap().execution = "validate-only".into();
    let result = prepared::import(
        &validate_only,
        &setup.data,
        &source,
        Some(&setup.game),
        &options(),
    );
    assert_eq!(code(result), "PORT_NOT_EXECUTABLE");
    assert!(!setup.layout().assets_dir().exists());
}

/// JA2: verify exit 1 removes the copy, keeps the old folder and reports paths.
#[cfg(windows)]
#[test]
fn verify_failure_removes_the_copy_and_reports_the_paths() {
    let setup = runtime_ready("prep-verify-fail");
    let old = setup.source("old");
    import(&setup, &old).unwrap();
    let assets = setup.layout().assets_dir();
    let before = tree(&assets);
    let source = setup.source("new");
    fs::write(
        setup.game.join("zone/all/mp_raid.ff"),
        b"another raid build",
    )
    .unwrap();
    let error = import(&setup, &source).unwrap_err();
    assert_eq!(error.code, "PREPARED_VERIFY_FAILED", "{}", error.message);
    assert!(
        error.message.contains("zone/all/mp_raid.ff"),
        "{}",
        error.message
    );
    assert_eq!(tree(&assets), before, "old folder intact");
    assert!(leftovers(&setup).is_empty(), "copy removed");
}

/// JA2 negative control: one flipped byte in the copy makes the fake verify fail;
/// the same import without the flip passes.
#[cfg(windows)]
#[test]
fn a_flipped_byte_in_the_copy_fails_verify() {
    let setup = runtime_ready("prep-flip");
    let source = setup.source("prepared");
    let error = import_with(&setup, &source, &mut |step| {
        if step == "copied" {
            flip_byte(&staged(&setup).join("mp_raid/scene.json"));
        }
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.code, "PREPARED_VERIFY_FAILED", "{}", error.message);
    assert!(
        error.message.contains("mp_raid/scene.json"),
        "{}",
        error.message
    );
    assert!(!setup.layout().assets_dir().exists());
    assert!(leftovers(&setup).is_empty());
    let mut steps = vec![];
    import_with(&setup, &source, &mut |step| {
        steps.push(step.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(steps, ["copied", "verified", "moved-old", "swapped"]);
}

fn crash_at(at: &'static str) -> impl FnMut(&str) -> Result<()> {
    move |step| {
        if step == at {
            Err(Error::new("INJECTED_CRASH", format!("crash at {step}")))
        } else {
            Ok(())
        }
    }
}

/// JA2: a crash between copy and swap leaves the old folder intact; the next
/// import or recovery removes the leftovers and never mixes two folders.
#[cfg(windows)]
#[test]
fn a_crash_leaves_the_old_folder_or_the_new_one_never_a_mix() {
    let setup = runtime_ready("prep-crash");
    let old = setup.source("old");
    import(&setup, &old).unwrap();
    let assets = setup.layout().assets_dir();
    let old_tree = tree(&assets);
    let new = setup.source("new");
    fs::write(new.join("notes-new.txt"), b"new folder").unwrap();
    let new_tree = tree(&new);

    for step in ["copied", "verified"] {
        assert_eq!(
            code(import_with(&setup, &new, &mut crash_at(step))),
            "INJECTED_CRASH"
        );
        assert_eq!(tree(&assets), old_tree, "{step}: old folder intact");
        assert_eq!(
            leftovers(&setup).len(),
            1,
            "{step}: the crash left its copy"
        );
        // Recovery keeps the old folder and removes the copy.
        assert!(prepared::recover(&setup.layout()).unwrap().is_empty());
        assert_eq!(tree(&assets), old_tree, "{step}");
        assert!(leftovers(&setup).is_empty(), "{step}");
    }

    // Between the two renames neither folder is at `assets`; recovery finishes
    // the swap with the verified copy.
    assert_eq!(
        code(import_with(&setup, &new, &mut crash_at("moved-old"))),
        "INJECTED_CRASH"
    );
    assert!(!assets.exists());
    assert_eq!(leftovers(&setup).len(), 2);
    prepared::recover(&setup.layout()).unwrap();
    assert_eq!(tree(&assets), new_tree, "rolled forward to the new folder");
    assert!(leftovers(&setup).is_empty());

    // After the swap only the old copy is left; the next import removes it.
    assert_eq!(
        code(import_with(&setup, &old, &mut crash_at("swapped"))),
        "INJECTED_CRASH"
    );
    assert_eq!(tree(&assets), old_tree);
    assert_eq!(leftovers(&setup).len(), 1);
    import(&setup, &new).unwrap();
    assert_eq!(tree(&assets), new_tree);
    assert!(leftovers(&setup).is_empty());

    // With no verified copy, a lost `assets` comes back from the trash.
    fs::rename(&assets, setup.layout().port_dir().join(".trash-1-2-3")).unwrap();
    fs::create_dir(setup.layout().port_dir().join(".import-4-5-6")).unwrap();
    prepared::recover(&setup.layout()).unwrap();
    assert_eq!(tree(&assets), new_tree, "rolled back");
    assert!(leftovers(&setup).is_empty());
}

#[cfg(windows)]
#[test]
fn import_is_refused_while_a_session_runs_from_the_folder() {
    let setup = Setup::ready_to_launch("prep-running");
    let plan = session::plan_session(
        &setup.package,
        &setup.data,
        Some(&setup.game),
        &session::SessionRequest::Play,
        session::Timeouts::default(),
    )
    .unwrap();
    let data = setup.data.clone();
    session::start(&plan, &setup.data, move |dir| {
        let dir = dir.to_owned();
        let host = std::thread::spawn(move || session::host_session(&data, &dir));
        Ok(Box::new(move || {
            host.is_finished().then(|| "host finished".to_owned())
        }))
    })
    .unwrap();
    let assets = setup.layout().assets_dir();
    let before = tree(&assets);
    let source = setup.source("replacement");
    assert_eq!(code(import(&setup, &source)), "SESSION_RUNNING");
    assert_eq!(tree(&assets), before);
    session::stop(&setup.package, &setup.data).unwrap();
}

// --- JA3: world splice and drift -------------------------------------------

struct Roots {
    prepared: PathBuf,
    game: PathBuf,
    session: PathBuf,
}
impl Roots {
    fn new() -> Self {
        let base = PathBuf::from(r"C:\nosblox-fixture");
        Self {
            prepared: base.join("data").join("assets"),
            game: base.join("Black Ops II"),
            session: base.join("data").join("sessions").join("1"),
        }
    }
    fn tokens(&self) -> Tokens<'_> {
        Tokens {
            prepared: &self.prepared,
            game: &self.game,
            session: &self.session,
        }
    }
}

fn reserved() -> BTreeSet<String> {
    prepared::reserved_session_names(port_fixture::package().port.as_ref().unwrap())
}

fn splice(world: &[&str]) -> Result<Vec<String>> {
    let roots = Roots::new();
    let world: Vec<String> = world.iter().map(|arg| (*arg).to_owned()).collect();
    prepared::expand_world(&world, &roots.tokens(), &reserved())
}

#[test]
fn the_receipt_world_splices_with_its_three_tokens() {
    let roots = Roots::new();
    let world =
        prepared::expand_world(&port_fixture::world(), &roots.tokens(), &reserved()).unwrap();
    assert_eq!(world.len(), port_fixture::world().len());
    assert_eq!(
        world[1],
        roots
            .prepared
            .join("mp_raid")
            .join("profile.json")
            .to_str()
            .unwrap()
    );
    assert_eq!(world[5], roots.game.to_str().unwrap());
    assert_eq!(
        world[17],
        roots.session.join("script-shadow.json").to_str().unwrap()
    );
    assert!(world.contains(&"fiveseven_mp".to_owned()));
    assert!(!world.iter().any(|arg| arg.contains(['{', '}'])));
}

#[test]
fn world_reserved_flags_tokens_escapes_and_absolute_literals_are_refused() {
    for flag in prepared::RESERVED_WORLD_FLAGS {
        assert_eq!(code(splice(&[flag, "x"])), "PORT_CONTRACT", "{flag}");
    }
    for refused in [
        // Unknown or role-only tokens, and tokens inside an argument.
        &["{shutdown_token}"][..],
        &["{bind}"],
        &["{slot}"],
        &["{assets_dir}/x"],
        &["{other}/x"],
        &["{prepared"],
        &["x{game}"],
        &["--root={game}"],
        &["{game}x"],
        &["{prepared}/{game}"],
        // Escaping paths.
        &["{prepared}/../outside.json"],
        &["{prepared}/a/../../x"],
        &["{game}/C:/x"],
        &["{session}/x\\..\\..\\y"],
        &["{prepared}/NUL.txt"],
        // Absolute or path-like literals.
        &["C:\\Windows\\x.json"],
        &["C:x"],
        &["/etc/x"],
        &["\\\\server\\share\\x"],
        &["mp_raid/profile.json"],
        // Flags outside --[a-z0-9-]{1,64}.
        &["--Profile"],
        &["--"],
        &["--x_y"],
        // Session files nosblox owns.
        &["{session}/plan.json"],
        &["{session}/STATE.JSON"],
        &["{session}/logs/x.log"],
        &["{session}/client-b-userinfo.json"],
        &["{session}/join-code.token"],
        &["{session}/.nosblox-1.tmp"],
        &["{session}/server-ready.json"],
        // Empty and control characters.
        &[""],
        &["a\nb"],
    ] {
        assert_eq!(code(splice(refused)), "PORT_CONTRACT", "{refused:?}");
    }
    let long_flag = format!("--{}", "a".repeat(65));
    assert_eq!(code(splice(&[long_flag.as_str()])), "PORT_CONTRACT");
    let ok_flag = format!("--{}", "a".repeat(64));
    splice(&[ok_flag.as_str()]).unwrap();
    let long = "a".repeat(prepared::MAX_WORLD_ARG_BYTES + 1);
    assert_eq!(code(splice(&[long.as_str()])), "PORT_CONTRACT");
    let many = vec!["true"; prepared::MAX_WORLD_ARGS + 1];
    assert_eq!(code(splice(&many)), "PORT_CONTRACT");
    splice(&vec!["true"; prepared::MAX_WORLD_ARGS]).unwrap();
    splice(&[
        "--secondary",
        "fiveseven_mp",
        "-1",
        "0.5",
        "{session}/report.json",
    ])
    .unwrap();
}

fn drift(receipt: &serde_json::Value, role: &str, slot: Option<&str>) -> Result<()> {
    let package = port_fixture::package();
    let port = package.port.as_ref().unwrap();
    let role = port.roles.iter().find(|r| r.id == role).unwrap();
    let roots = Roots::new();
    let receipt = receipt_of(receipt);
    let world =
        prepared::expand_world(&receipt.launch.world, &roots.tokens(), &reserved()).unwrap();
    let values = RoleValues {
        tokens: roots.tokens(),
        slot,
        bind: Some("192.168.1.20:0"),
    };
    // The manifest's arguments, expanded the way a session does.
    let expanded: Vec<String> = role
        .args
        .iter()
        .flat_map(|arg| -> Vec<String> {
            match arg.as_str() {
                "{world}" => world.clone(),
                "{shutdown_token}" => vec![arg.clone()],
                "{bind}" => vec!["192.168.1.20:0".into()],
                _ => {
                    let (root, tail) = match arg.split_once('}') {
                        Some(("{session_dir", tail)) => (&roots.session, tail),
                        Some(("{assets_dir", tail)) => (&roots.prepared, tail),
                        Some(("{game_dir", tail)) => (&roots.game, tail),
                        _ => return vec![arg.clone()],
                    };
                    let rel = tail
                        .trim_start_matches('/')
                        .replace("{slot}", slot.unwrap_or("a"));
                    let mut path = root.clone();
                    for part in rel.split('/').filter(|part| !part.is_empty()) {
                        path.push(part);
                    }
                    vec![path.to_str().unwrap().to_owned()]
                }
            }
        })
        .collect();
    prepared::check_drift(&receipt, role, &expanded, &values)
}

#[test]
fn identical_recipes_pass_and_one_differing_argument_is_drift() {
    let good = port_fixture::receipt();
    for (role, slot) in [
        ("server", None),
        ("client", Some("a")),
        ("client", Some("b")),
        ("server-lobby-host", None),
        ("client-lobby-host", None),
        ("server-identity-only", None),
        ("client-joiner", None),
        ("protocol-probe", None),
    ] {
        drift(&good, role, slot).unwrap_or_else(|error| panic!("{role}: {error}"));
    }
    type Edit = fn(&mut serde_json::Value);
    let cases: [(&str, &str, Option<&str>, Edit); 7] = [
        ("one argument", "client", Some("b"), |r| {
            r["launch"]["roles"]["client_barrier"]["argv"][3] =
                "{session}/client-a-userinfo.json".into()
        }),
        ("an extra argument", "server", None, |r| {
            r["launch"]["roles"]["server_barrier"]["argv"]
                .as_array_mut()
                .unwrap()
                .push("--extra".into())
        }),
        ("a missing argument", "client-joiner", None, |r| {
            r["launch"]["roles"]["client_joiner"]["argv"]
                .as_array_mut()
                .unwrap()
                .pop();
        }),
        ("a missing role", "server-identity-only", None, |r| {
            r["launch"]["roles"]
                .as_object_mut()
                .unwrap()
                .remove("server_identity_only");
        }),
        ("another executable", "protocol-probe", None, |r| {
            r["launch"]["roles"]["joiner_preflight"]["exe"] = "t6-session".into()
        }),
        ("an unknown token", "server-lobby-host", None, |r| {
            r["launch"]["roles"]["server_lobby_host"]["argv"][1] = "{home}".into()
        }),
        ("a different wait", "server", None, |r| {
            let argv = r["launch"]["roles"]["server_barrier"]["argv"]
                .as_array_mut()
                .unwrap();
            let at = argv.iter().position(|arg| arg == "--wait-clients").unwrap();
            argv[at + 1] = "1".into();
        }),
    ];
    for (what, role, slot, edit) in cases {
        let mut receipt = good.clone();
        edit(&mut receipt);
        let error = drift(&receipt, role, slot).unwrap_err();
        assert_eq!(
            error.code, "PORT_CONTRACT_DRIFT",
            "{what}: {}",
            error.message
        );
    }
    // The manifest roles each have a receipt counterpart, except verify.
    for role in catalog::PORT_ROLE_IDS {
        assert_eq!(
            prepared::receipt_role(role).is_some(),
            role != prepared::VERIFY_ROLE,
            "{role}"
        );
    }
}

#[test]
fn client_launch_members_are_checked_and_expanded() {
    let roots = Roots::new();
    let package = port_fixture::package();
    let launch = package
        .port
        .as_ref()
        .unwrap()
        .generated_files
        .iter()
        .find(|file| file.schema == catalog::LAUNCH_SCHEMA)
        .unwrap()
        .clone();
    let keys = prepared::receipt_keys(&launch.fields);
    assert_eq!(keys.len(), catalog::LAUNCH_RECEIPT_FIELDS.len());
    let good = port_fixture::receipt();
    let members =
        prepared::client_launch_members(&receipt_of(&good), &keys, &roots.tokens()).unwrap();
    assert_eq!(
        members["authority_profile_path"],
        roots
            .prepared
            .join("mp_raid")
            .join("profile.json")
            .to_str()
            .unwrap()
    );
    assert_eq!(
        members["prepared_assets"],
        serde_json::json!({"root": roots.prepared.to_str().unwrap(), "bo2_root": roots.game.to_str().unwrap()})
    );
    assert_eq!(
        members["weapon_source"]["cache_root"],
        roots
            .prepared
            .join("cache")
            .join("zone-install")
            .to_str()
            .unwrap()
    );
    for (pointer, value) in [
        (
            "/render_scene_path",
            serde_json::json!("{game}/zone/all/mp_raid.ff"),
        ),
        (
            "/render_scene_path",
            serde_json::json!("{prepared}/../x.json"),
        ),
        (
            "/authority_profile_path",
            serde_json::json!("C:/profile.json"),
        ),
        ("/coordinate_transform_path", serde_json::json!(5)),
        ("/render_scene_format", serde_json::json!("dll")),
        ("/weapon_source/kind", serde_json::json!("download")),
        (
            "/weapon_source/cache_root",
            serde_json::json!("{session}/cache"),
        ),
        ("/prepared_assets/root", serde_json::json!("{game}")),
        ("/prepared_assets/bo2_root", serde_json::json!("C:/Other")),
        ("/width", serde_json::json!(0)),
        ("/height", serde_json::json!(16385)),
        ("/fov", serde_json::json!(180)),
        ("/near", serde_json::json!(100001)),
        ("/far", serde_json::json!(-1)),
        ("/schema", serde_json::json!("t6-mp-client-launch/v2")),
    ] {
        let mut receipt = good.clone();
        *receipt["launch"]["client_launch"]
            .pointer_mut(pointer)
            .unwrap() = value.clone();
        let result = prepared::client_launch_members(&receipt_of(&receipt), &keys, &roots.tokens());
        assert_eq!(code(result), "PORT_CONTRACT", "{pointer} = {value}");
    }
    for edit in [
        |r: &mut serde_json::Value| r["launch"]["client_launch"]["map"] = "mp_hijacked".into(),
        |r: &mut serde_json::Value| {
            r["launch"]["client_launch"]["weapon_source"]["extra"] = 1.into()
        },
        |r: &mut serde_json::Value| {
            r["launch"]["client_launch"]
                .as_object_mut()
                .unwrap()
                .remove("far");
        },
    ] {
        let mut receipt = good.clone();
        edit(&mut receipt);
        let result = prepared::client_launch_members(&receipt_of(&receipt), &keys, &roots.tokens());
        assert_eq!(code(result), "PORT_CONTRACT");
    }
}

#[test]
fn the_receipt_world_must_name_its_profile_and_transform_products() {
    let good = port_fixture::receipt();
    let receipt = receipt_of(&good);
    let profile = port_fixture::products()[0].1.clone();
    assert_eq!(
        receipt.world_product_sha256("--profile").unwrap(),
        util::sha256(&profile)
    );
    let mut other = good.clone();
    other["launch"]["world"][1] = "{prepared}/mp_raid/elsewhere.json".into();
    assert_eq!(
        code(receipt_of(&other).world_product_sha256("--profile")),
        "PORT_CONTRACT"
    );
}

// --- JA4: digest -------------------------------------------------------------

#[test]
fn the_digest_ignores_location_and_changes_with_any_hash() {
    let setup = Setup::new("prep-digest");
    let a = setup.source("copy-a");
    let b = setup.source("nested/elsewhere/copy-b");
    let digest =
        |dir: &Path| prepared::prepared_digest(&prepared::read_folder(dir).unwrap().receipt);
    assert_eq!(digest(&a), digest(&b), "a copy at another path");
    assert!(util::valid_hash(&digest(&a)));

    let good = port_fixture::receipt();
    let of = |value: &serde_json::Value| prepared::prepared_digest(&receipt_of(value));
    // The preparing PC's install root and product order do not count.
    let mut moved = good.clone();
    moved["install"]["root"] = "D:\\Games\\Black Ops II".into();
    moved["products"].as_array_mut().unwrap().reverse();
    moved["tool"]["exe_sha256"] = "c".repeat(64).into();
    assert_eq!(of(&moved), of(&good));
    for edit in [
        |r: &mut serde_json::Value| r["products"][2]["files"][0]["sha256"] = "d".repeat(64).into(),
        |r: &mut serde_json::Value| r["products"][0]["files"][0]["size"] = 1.into(),
        |r: &mut serde_json::Value| r["install"]["refs"][1]["sha256"] = "e".repeat(64).into(),
        |r: &mut serde_json::Value| r["install"]["refs"][0]["path"] = "zone/all/other.ff".into(),
    ] {
        let mut changed = good.clone();
        edit(&mut changed);
        assert_ne!(of(&changed), of(&good));
    }
    // The documented line form.
    let receipt = receipt_of(&good);
    let mut lines: Vec<String> = receipt
        .products
        .iter()
        .flat_map(|product| &product.files)
        .map(|f| format!("p\t{}\t{}\t{}\n", f.path, f.size, f.sha256))
        .chain(
            receipt
                .install
                .refs
                .iter()
                .map(|f| format!("i\t{}\t{}\t{}\n", f.path, f.size, f.sha256)),
        )
        .collect();
    lines.sort();
    assert_eq!(of(&good), util::sha256(lines.concat().as_bytes()));
}

#[test]
fn receipts_with_unsafe_or_duplicate_entries_are_refused() {
    let good = port_fixture::receipt();
    let parse = |value: &serde_json::Value| Receipt::parse(&serde_json::to_vec(value).unwrap());
    parse(&good).unwrap();
    let cases: [fn(&mut serde_json::Value); 8] = [
        |r| r["products"][0]["files"][0]["path"] = "../escape.json".into(),
        |r| r["products"][0]["files"][0]["path"] = "C:/abs.json".into(),
        |r| r["products"][0]["files"][0]["sha256"] = "ABC".into(),
        |r| r["install"]["refs"][0]["sha256"] = "A".repeat(64).into(),
        |r| r["products"][1]["files"][0]["path"] = "mp_raid/PROFILE.json".into(),
        |r| r["status"] = "partial".into(),
        |r| r["dropped"][0]["id"] = "".into(),
        |r| {
            r.as_object_mut().unwrap().remove("launch");
        },
    ];
    for edit in cases {
        let mut receipt = good.clone();
        edit(&mut receipt);
        assert_eq!(code(parse(&receipt)), "PREPARED_INVALID", "{receipt}");
    }
}

// --- verify results ----------------------------------------------------------

fn report(status: &str, install: &str, mismatches: &[&str]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "schema": "t6-prepare-verify/v1",
        "status": status,
        "install": install,
        "unsupported": if status == "incomplete" { serde_json::json!(["raid.scene"]) } else { serde_json::json!([]) },
        "mismatches": mismatches.iter().map(|path| serde_json::json!({"kind": "product", "path": path, "expected": "1:aa", "actual": "C:\\Users\\someone\\secret"})).collect::<Vec<_>>()
    }))
    .unwrap()
}

#[test]
fn verify_exit_codes_map_to_codes_and_failure_wins() {
    prepared::verify_result(0, &report("complete", "checked", &[])).unwrap();
    let cases: &[(u32, Vec<u8>, &str)] = &[
        (
            1,
            report("complete", "checked", &["mp_raid/scene.json"]),
            "PREPARED_VERIFY_FAILED",
        ),
        (1, b"garbage".to_vec(), "PREPARED_VERIFY_FAILED"),
        (
            3,
            report("incomplete", "checked", &[]),
            "PREPARED_INCOMPLETE",
        ),
        // A failure anywhere wins over incomplete.
        (
            1,
            report("incomplete", "checked", &["mp_raid/scene.json"]),
            "PREPARED_VERIFY_FAILED",
        ),
        (
            3,
            report("incomplete", "checked", &["mp_raid/scene.json"]),
            "PREPARED_VERIFY_FAILED",
        ),
        // Exit 0 must come with a complete, install-checked report.
        (
            0,
            report("complete", "checked", &["mp_raid/scene.json"]),
            "PREPARED_VERIFY_FAILED",
        ),
        (
            0,
            report("incomplete", "checked", &[]),
            "PREPARED_INCOMPLETE",
        ),
        (
            0,
            report("complete", "not_checked", &[]),
            "PREPARED_VERIFY_FAILED",
        ),
        (0, b"not json".to_vec(), "PREPARED_VERIFY_FAILED"),
        (0, b"".to_vec(), "PREPARED_VERIFY_FAILED"),
        (
            2,
            report("complete", "checked", &[]),
            "PREPARED_VERIFY_FAILED",
        ),
        (101, b"".to_vec(), "PREPARED_VERIFY_FAILED"),
    ];
    for (exit, stdout, expected) in cases {
        let error = prepared::verify_result(*exit, stdout).unwrap_err();
        assert_eq!(error.code, *expected, "exit {exit}: {}", error.message);
    }
    // Paths only: no hashes or tool text, unsafe paths left out, long lists cut.
    let many: Vec<String> = (0..25).map(|i| format!("mp_raid/file-{i}.json")).collect();
    let mut paths: Vec<&str> = many.iter().map(String::as_str).collect();
    paths.push("C:\\outside.json");
    let error = prepared::verify_result(1, &report("complete", "checked", &paths)).unwrap_err();
    assert!(
        error.message.contains("mp_raid/file-0.json"),
        "{}",
        error.message
    );
    assert!(
        !error.message.contains("mp_raid/file-24.json"),
        "{}",
        error.message
    );
    assert!(error.message.contains("and 6 more"), "{}", error.message);
    assert!(!error.message.contains("secret") && !error.message.contains("C:\\"));
    let error = prepared::verify_result(3, &report("incomplete", "checked", &[])).unwrap_err();
    assert!(error.message.contains("raid.scene"), "{}", error.message);
}

#[test]
fn the_shipped_manifest_wires_verify_and_every_receipt_role() {
    let package: Package = port_fixture::package();
    let port = package.port.as_ref().unwrap();
    let verify = port
        .roles
        .iter()
        .find(|role| role.id == prepared::VERIFY_ROLE)
        .unwrap();
    assert_eq!(verify.exe.path, "release/t6-prepare.exe");
    assert_eq!(
        verify.args,
        [
            "verify",
            "--out",
            "{assets_dir}",
            "--bo2-root",
            "{game_dir}"
        ]
    );
    let roots = Roots::new();
    let receipt = receipt_of(&port_fixture::receipt());
    prepared::check_contract(port, &receipt, &roots.tokens()).unwrap();
}
