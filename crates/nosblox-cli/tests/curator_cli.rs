use nosblox_core::{curator, deploy::Engine, util};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
struct Fixture {
    root: PathBuf,
    catalog: PathBuf,
    data: PathBuf,
    input: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("nosblox-curator-cli-{}", util::unique_id()));
        let catalog = root.join("catalog");
        let data = root.join("data");
        let input = root.join("input.json");
        fs::create_dir_all(catalog.join("registry/catalog/skycraft")).unwrap();
        fs::create_dir_all(catalog.join("manifests")).unwrap();
        fs::create_dir_all(&data).unwrap();
        let fixture: Value = serde_json::from_str(include_str!(
            "../../nosblox-social/tests/data/curator-fixtures.json"
        ))
        .unwrap();
        fs::write(
            catalog.join("registry/catalog/curators.json"),
            serde_json::to_vec(&fixture["curators"]).unwrap(),
        )
        .unwrap();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut manifest: Value = util::read_json(&repo.join("manifests/skycraft.json")).unwrap();
        let mut entry: Value =
            util::read_json(&repo.join("registry/catalog/skycraft/entry.json")).unwrap();
        for (i, a) in manifest["artifacts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            a["sha256"] = util::sha256(format!("synthetic artifact {i}").as_bytes()).into();
            a["source_url"] = format!("https://example.test/fixture/{i}.zip").into();
        }
        entry["releases"][0]["artifacts"] = json!(
            manifest["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| json!({"id":a["id"],"sha256":a["sha256"]}))
                .collect::<Vec<_>>()
        );
        for (p, v) in [
            ("manifests/skycraft.json", manifest),
            ("registry/catalog/skycraft/entry.json", entry),
            (
                "registry/catalog/index.json",
                json!({"schema":"nosblox-catalog/v1","entries":["skycraft"]}),
            ),
        ] {
            fs::write(catalog.join(p), serde_json::to_vec(&v).unwrap()).unwrap();
        }
        fs::write(
            &input,
            serde_json::to_vec(
                &json!({"schema":curator::SCHEMA,"events":[fixture["events"][0].clone()]}),
            )
            .unwrap(),
        )
        .unwrap();
        Self {
            root,
            catalog,
            data,
            input,
        }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .arg("--catalog-dir")
            .arg(&self.catalog)
            .arg("--data-dir")
            .arg(&self.data)
            .arg("--steam-root")
            .arg(self.root.join("empty-steam"))
            .args(args)
            .output()
            .unwrap()
    }
    fn listing(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(&self.data)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                (
                    p.file_name().unwrap().to_str().unwrap().into(),
                    fs::read(p).unwrap_or_default(),
                )
            })
            .collect();
        files.sort();
        files
    }
    fn check(&self, cmd: &str, yes: bool) -> Output {
        let file = self.input.to_str().unwrap();
        let mut args = vec!["catalog", cmd, file, "--json"];
        if yes {
            args.push("--yes");
        }
        self.run(&args)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn json_out(o: Output) -> Value {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}
fn error(o: Output, code: &str) {
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains(code),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}
#[test]
fn va42_check_is_read_only_confirmation_busy_dedupe_and_views() {
    let f = Fixture::new();
    let before = f.listing();
    let report = json_out(f.check("check-records", false));
    assert_eq!(report["events"][0]["outcome"], "accepted");
    assert_eq!(before, f.listing());
    error(f.check("import-records", false), "CONFIRMATION_REQUIRED");
    assert_eq!(before, f.listing());
    let engine = Engine::with_steam_roots(&f.data, Vec::new()).unwrap();
    let lock = engine.lock().unwrap();
    error(f.check("import-records", true), "BUSY");
    drop(lock);
    assert_eq!(
        json_out(f.check("import-records", true))["events"][0]["outcome"],
        "accepted"
    );
    let before = f.listing();
    assert_eq!(
        json_out(f.check("import-records", true))["events"][0]["outcome"],
        "duplicate"
    );
    assert_eq!(before, f.listing());
    for args in [
        &["catalog", "show", "skycraft", "--json"][..],
        &["catalog", "list", "--json"][..],
    ] {
        let v = json_out(f.run(args));
        let entry = if v["entries"].is_array() {
            &v["entries"][0]
        } else {
            &v
        };
        assert_eq!(entry["records_state"]["imported"], "read");
        assert_eq!(
            entry["current_pin"]["artifacts"][0]["records"]["reviews"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            fs::metadata(f.data.join(curator::STORE)).unwrap().nlink(),
            1
        );
    }
}
#[test]
fn va42_integrity_refuses_whole_input_and_show_handles_unreadable_store() {
    let f = Fixture::new();
    let mut value: Value = util::read_json(&f.input).unwrap();
    let good = value["events"][0].clone();
    value["events"][0]["content"] = "changed".into();
    value["events"].as_array_mut().unwrap().push(good);
    fs::write(&f.input, serde_json::to_vec(&value).unwrap()).unwrap();
    let before = f.listing();
    assert_eq!(
        json_out(f.check("check-records", false))["events"][0]["outcome"],
        "invalid"
    );
    error(f.check("import-records", true), "INVALID_CURATOR_RECORDS");
    assert_eq!(before, f.listing());
    fs::write(f.data.join(curator::STORE), b"tampered").unwrap();
    let view = json_out(f.run(&["catalog", "show", "skycraft", "--json"]));
    assert_eq!(view["records_state"]["imported"], "unreadable");
}
#[test]
fn va42_links_are_refused_on_input_and_store() {
    let f = Fixture::new();
    #[cfg(unix)]
    {
        let linked = f.root.join("linked.json");
        std::os::unix::fs::symlink(&f.input, &linked).unwrap();
        error(
            f.run(&[
                "catalog",
                "check-records",
                linked.to_str().unwrap(),
                "--json",
            ]),
            "INVALID_CURATOR_RECORDS",
        );
        std::os::unix::fs::symlink(&f.input, f.data.join(curator::STORE)).unwrap();
        error(f.check("import-records", true), "INVALID_CURATOR_RECORDS");
    }
    #[cfg(windows)]
    {
        let linked = f.root.join("linked");
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&linked)
            .arg(&f.data)
            .status()
            .unwrap();
        assert!(status.success());
        let mut value: Value = util::read_json(&f.input).unwrap();
        value["events"] = json!([]);
        fs::write(
            f.data.join(curator::STORE),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .arg("--catalog-dir")
            .arg(&f.catalog)
            .arg("--data-dir")
            .arg(&linked)
            .args(["catalog", "import-records"])
            .arg(&f.input)
            .args(["--yes", "--json"])
            .output()
            .unwrap();
        error(output, "INVALID_CURATOR_RECORDS");
    }
}
#[test]
fn va42_full_store_is_byte_identical_after_refusal() {
    let f = Fixture::new();
    let vectors: Value = serde_json::from_str(include_str!(
        "../../nosblox-social/tests/data/curator-vectors.json"
    ))
    .unwrap();
    // Large, correctly signed envelope set: duplicate ids count towards the reader's
    // bound, while importing an accepted new review exceeds it without trimming.
    let event = vectors["valid"][0].clone();
    let store = json!({"schema":curator::SCHEMA,"events":vec![event;1024]});
    let bytes = serde_json::to_vec(&store).unwrap();
    fs::write(f.data.join(curator::STORE), &bytes).unwrap();
    error(f.check("import-records", true), "CURATOR_RECORDS_FULL");
    assert_eq!(fs::read(f.data.join(curator::STORE)).unwrap(), bytes);
}

#[test]
fn va42_envelope_shape_errors_are_indexed_invalid_outcomes() {
    let f = Fixture::new();
    let original = fs::read_to_string(&f.input).unwrap();
    let v: Value = serde_json::from_str(&original).unwrap();
    let event = serde_json::to_string(&v["events"][0]).unwrap();
    for bad in [
        event.replacen('{', "{\"extra\":1,", 1),
        event.replacen('{', "{\"kind\":1985,", 1),
        event.replace("1795780800", "1.5"),
    ] {
        fs::write(
            &f.input,
            format!("{{\"schema\":\"{}\",\"events\":[{bad}]}}", curator::SCHEMA),
        )
        .unwrap();
        let v = json_out(f.check("check-records", false));
        assert_eq!(v["events"][0]["index"], 0);
        assert_eq!(v["events"][0]["outcome"], "invalid");
        let o = f.check("import-records", true);
        assert!(String::from_utf8_lossy(&o.stderr).contains("Event 0:"));
        error(o, "INVALID_CURATOR_RECORDS");
        assert!(!f.data.join(curator::STORE).exists());
    }
}

#[path = "../../nosblox-core/tests/port_fixture.rs"]
mod port_fixture;
#[test]
fn va39_port_status_reports_an_unreadable_record_store_without_failing() {
    let f = Fixture::new();
    let p = port_fixture::Setup::new("curator-status");
    p.build();
    p.approve();
    fs::write(
        f.catalog.join("manifests/bo2rust.json"),
        serde_json::to_vec(&p.package).unwrap(),
    )
    .unwrap();
    fs::write(p.data.join(curator::STORE), b"damaged").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        // These tests check that a command writes nothing in the data folder;
        // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
        .env("NOSBLOX_DIAG", "off")
        .arg("--catalog-dir")
        .arg(&f.catalog)
        .arg("--data-dir")
        .arg(&p.data)
        .arg("--steam-root")
        .arg(f.root.join("empty-steam"))
        .args(["port-status", "bo2rust", "--json", "--game-dir"])
        .arg(&p.game)
        .output()
        .unwrap();
    let v = json_out(out);
    assert_eq!(v["evidence"]["checks"][2]["outcome"], "unreadable");
}
#[test]
fn va42_no_catalog_and_hardlinked_input_are_refused() {
    let f = Fixture::new();
    let linked = f.root.join("hardlinked.json");
    fs::hard_link(&f.input, &linked).unwrap();
    error(
        f.run(&[
            "catalog",
            "check-records",
            linked.to_str().unwrap(),
            "--json",
        ]),
        "INVALID_CURATOR_RECORDS",
    );
    fs::remove_file(linked).unwrap();
    fs::remove_dir_all(f.catalog.join("registry")).unwrap();
    error(f.check("import-records", true), "NO_CATALOG");
}

#[test]
fn va41_prepare_and_launch_commands_refuse_imported_output_revocation() {
    use nosblox_core::ports::runtime;
    let f = Fixture::new();
    let mut p = port_fixture::Setup::new("curator-command-gate");
    // Check only a commit already present in this worktree; never change git metadata.
    // These synthetic pre-existing outputs let prepare reach its approval gate
    // without building or running any port code.
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let git = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(git.status.success());
    let rev = String::from_utf8(git.stdout).unwrap().trim().to_owned();
    p.package.port.as_mut().unwrap().runtime.rev = rev.clone();
    fs::write(
        f.catalog.join("manifests/bo2rust.json"),
        serde_json::to_vec(&p.package).unwrap(),
    )
    .unwrap();
    let mut entry: Value =
        util::read_json(&repo.join("registry/catalog/bo2rust/entry.json")).unwrap();
    entry["releases"][0]["source_rev"] = rev.clone().into();
    fs::create_dir_all(f.catalog.join("registry/catalog/bo2rust")).unwrap();
    fs::write(
        f.catalog.join("registry/catalog/bo2rust/entry.json"),
        serde_json::to_vec(&entry).unwrap(),
    )
    .unwrap();
    fs::write(
        f.catalog.join("registry/catalog/index.json"),
        serde_json::to_vec(
            &json!({"schema":"nosblox-catalog/v1","entries":["skycraft","bo2rust"]}),
        )
        .unwrap(),
    )
    .unwrap();
    let dir = runtime::runtime_dir(&p.data, &p.package).unwrap();
    let recipe = runtime::recipe(&p.package).unwrap();
    let bytes = b"synthetic artifact 0";
    let mut outputs = Vec::new();
    for path in recipe.outputs {
        let file = dir.join(&path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
        outputs.push(json!({"path":path,"size":bytes.len(),"sha256":util::sha256(bytes)}));
    }
    fs::write(
        dir.join("runtime.json"),
        serde_json::to_vec(
            &json!({"schema":runtime::SCHEMA,"package":"bo2rust","rev":rev,"outputs":outputs}),
        )
        .unwrap(),
    )
    .unwrap();
    let fixture: Value = serde_json::from_str(include_str!(
        "../../nosblox-social/tests/data/curator-fixtures.json"
    ))
    .unwrap();
    fs::write(
        p.data.join(curator::STORE),
        serde_json::to_vec(
            &json!({"schema":curator::SCHEMA,"events":[fixture["events"][1].clone()]}),
        )
        .unwrap(),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nosblox"))
            // These tests check that a command writes nothing in the data folder;
            // its diagnostics (docs/design/diagnostics.md) are tested in diag_cli.rs.
            .env("NOSBLOX_DIAG", "off")
            .arg("--catalog-dir")
            .arg(&f.catalog)
            .arg("--data-dir")
            .arg(&p.data)
            .arg("--steam-root")
            .arg(f.root.join("empty-steam"))
            .args(args)
            .output()
            .unwrap()
    };
    error(
        run(&[
            "prepare",
            "bo2rust",
            "--source",
            repo.to_str().unwrap(),
            "--yes",
            "--approve-native",
            "--json",
        ]),
        "REVOKED_HASH",
    );
    error(
        run(&[
            "launch",
            "bo2rust",
            "--game-dir",
            p.game.to_str().unwrap(),
            "--yes",
            "--json",
        ]),
        "REVOKED_HASH",
    );
}

#[test]
fn fix7_check_records_survives_a_damaged_store_and_import_still_refuses() {
    let f = Fixture::new();
    fs::write(f.data.join(curator::STORE), b"damaged").unwrap();
    let before = f.listing();
    let view = json_out(f.check("check-records", false));
    assert_eq!(view["store"], "unreadable");
    assert_eq!(view["events"][0]["outcome"], "accepted");
    let human = f.run(&["catalog", "check-records", f.input.to_str().unwrap()]);
    assert!(human.status.success());
    assert!(String::from_utf8_lossy(&human.stdout).contains("store: unreadable"));
    error(f.check("import-records", true), "INVALID_CURATOR_RECORDS");
    assert_eq!(before, f.listing());
}
#[test]
fn fix7_a_hardlinked_store_is_unreadable_and_never_replaced() {
    let f = Fixture::new();
    let peer = f.root.join("store-peer.json");
    let bytes =
        serde_json::to_vec(&serde_json::json!({"schema":curator::SCHEMA,"events":[]})).unwrap();
    fs::write(&peer, &bytes).unwrap();
    fs::hard_link(&peer, f.data.join(curator::STORE)).unwrap();
    assert_eq!(
        curator::read(&f.data.join(curator::STORE))
            .unwrap_err()
            .code,
        "INVALID_CURATOR_RECORDS"
    );
    assert_eq!(
        json_out(f.check("check-records", false))["store"],
        "unreadable"
    );
    error(f.check("import-records", true), "INVALID_CURATOR_RECORDS");
    assert_eq!(fs::read(peer).unwrap(), bytes);
}
