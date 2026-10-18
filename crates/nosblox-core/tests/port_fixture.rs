//! Shared fixture for port-session tests (core and CLI). It compiles one
//! std-only program with rustc that acts as `t6-session` (server) and
//! `t6-client` (client) the way BO2Rust's launch contract at 26e88487 does:
//! the server writes readiness and honours the shutdown file and token; each
//! client reads the launch file. Behaviour comes from `fixture-behavior.txt` in
//! the test's own assets folder. No real BO2Rust binary is built or run.
#![allow(dead_code)]

use nosblox_core::{
    catalog::Package,
    ports::session::{self, Layout},
    trust::TrustStore,
    util,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub const FIXTURE_SOURCE: &str = r#"
use std::{fs, io::Write, path::{Path, PathBuf}, thread, time::Duration};
fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}
fn behavior(assets: &Path) -> String {
    fs::read_to_string(assets.join("fixture-behavior.txt")).unwrap_or_default().trim().to_owned()
}
fn requested(path: &Path, token: &str) -> bool {
    fs::read_to_string(path).map(|text| {
        text.contains("\"schema\":\"t6-session/shutdown-v1\"")
            && text.contains(&format!("\"token\":\"{token}\""))
    }).unwrap_or(false)
}
fn sleep() { thread::sleep(Duration::from_millis(20)); }
fn server(args: &[String]) {
    let profile = PathBuf::from(arg(args, "--profile").unwrap());
    let assets = profile.parent().unwrap().to_owned();
    let ready = PathBuf::from(arg(args, "--ready").unwrap());
    let shutdown = PathBuf::from(arg(args, "--shutdown").unwrap());
    let token = arg(args, "--shutdown-token").unwrap();
    let session = ready.parent().unwrap().to_owned();
    fs::write(session.join("server-args.txt"), args.join("\n")).unwrap();
    let keys: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    fs::write(session.join("server-env.txt"), keys.join("\n")).unwrap();
    fs::write(session.join("server-cwd.txt"), std::env::current_dir().unwrap().to_string_lossy().as_bytes()).unwrap();
    println!("fixture server stdout");
    eprintln!("fixture server stderr");
    let mode = behavior(&assets);
    if shutdown.exists() { std::process::exit(9); }
    if mode == "crash" { std::process::exit(3); }
    if mode == "timeout" {
        loop { if requested(&shutdown, &token) { std::process::exit(0); } sleep(); }
    }
    let doc = fs::read(assets.join("fixture-ready.json")).unwrap();
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&ready).unwrap();
    if mode == "partial" {
        file.write_all(&doc[..doc.len() / 2]).unwrap();
        file.flush().unwrap();
        thread::sleep(Duration::from_millis(500));
        file.write_all(&doc[doc.len() / 2..]).unwrap();
    } else {
        file.write_all(&doc).unwrap();
    }
    drop(file);
    if mode == "crash-after-ready" {
        thread::sleep(Duration::from_millis(300));
        std::process::exit(4);
    }
    let mut beat = 0u64;
    loop {
        if mode != "ignore-shutdown" && requested(&shutdown, &token) {
            fs::write(session.join("server-stopped"), b"orderly").unwrap();
            std::process::exit(0);
        }
        beat += 1;
        let _ = fs::write(session.join("server-alive"), beat.to_string());
        sleep();
    }
}
fn field(text: &str, key: &str) -> String {
    let start = text.find(&format!("\"{key}\"")).unwrap() + key.len() + 2;
    let rest = &text[start..];
    let open = rest.find('"').unwrap() + 1;
    let close = rest[open..].find('"').unwrap() + open;
    rest[open..close].replace("\\\\", "\\")
}
fn client(args: &[String]) {
    let launch = PathBuf::from(arg(args, "--launch").unwrap());
    let session = launch.parent().unwrap().to_owned();
    let text = fs::read_to_string(&launch).unwrap();
    let profile = PathBuf::from(field(&text, "authority_profile_path"));
    let assets = profile.parent().unwrap().to_owned();
    fs::write(session.join(format!("client-{}.seen.json", std::process::id())), &text).unwrap();
    println!("fixture client stdout");
    if behavior(&assets) == "client-crash" { std::process::exit(5); }
    loop {
        if session.join("server-stopped").exists() { std::process::exit(0); }
        sleep();
    }
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("server") { server(&args) } else { client(&args) }
}
"#;

/// Compiled once per test binary; the build folder is removed at once.
pub fn fixture_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("nosblox-port-fixture-{}", util::unique_id()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("fixture.rs");
        let exe = dir.join("fixture.exe");
        fs::write(&source, FIXTURE_SOURCE).unwrap();
        let output = Command::new("rustc")
            .args(["--edition=2021", "--crate-name=port_session_fixture", "-O"])
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = fs::read(&exe).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        bytes
    })
}

pub fn package() -> Package {
    Package::from_value(
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap(),
    )
    .unwrap()
}

pub const TRANSFORM: &[u8] = br#"{"schema":"fixture-transform","scale":1}"#;

pub fn profile_bytes() -> Vec<u8> {
    format!(
        r#"{{"schema":"fixture-profile","tick_duration_us":20000,"coordinate_transform_sha256":"{}"}}"#,
        util::sha256(TRANSFORM)
    )
    .into_bytes()
}

/// A readiness document matching the fixture assets.
pub fn ready_doc() -> serde_json::Value {
    let scene = util::sha256(b"fixture scene");
    serde_json::json!({
        "schema": "t6-session/ready-v1",
        "address": "127.0.0.1:47123",
        "baseline": {
            "scene_sha256": scene,
            "world_sha256": util::sha256(b"fixture world"),
            "profile_sha256": util::sha256(&profile_bytes()),
            "tick_duration_us": 20000
        },
        "world": {
            "schema": "t6-session/world-v1",
            "scene_sha256": scene,
            "collision_scene_sha256": scene,
            "collision_source_sha256": util::sha256(b"t6-direct-raid-clipmap/v1"),
            "transform_sha256": util::sha256(TRANSFORM),
            "brush_contents_mask": 8454161,
            "include_unclassified_triangles": true,
            "world_kind": "owned_fastfile_clipmap"
        }
    })
}

/// Test-owned data, game and assets folders below TEMP; removed on drop.
pub struct Setup {
    pub root: PathBuf,
    pub data: PathBuf,
    pub game: PathBuf,
    pub package: Package,
}

impl Setup {
    pub fn new(prefix: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nosblox-{prefix}-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("Black Ops II");
        fs::create_dir_all(game.join("zone/all")).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(game.join("zone/all/common_mp.ff"), b"synthetic common").unwrap();
        fs::write(game.join("zone/all/mp_raid.ff"), b"synthetic raid").unwrap();
        Self {
            root,
            data,
            game,
            package: package(),
        }
    }

    pub fn layout(&self) -> Layout {
        Layout::new(&self.data, "bo2rust").unwrap()
    }

    pub fn rev(&self) -> String {
        self.package.port.as_ref().unwrap().runtime.rev.clone()
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.layout().runtime_dir(&self.rev())
    }

    /// Writes both outputs and runtime.json the way `prepare` does.
    pub fn build(&self) {
        let dir = self.runtime_dir();
        fs::create_dir_all(dir.join("release")).unwrap();
        let bytes = fixture_bytes();
        let mut outputs = vec![];
        for name in ["release/t6-session.exe", "release/t6-client.exe"] {
            fs::write(dir.join(name), bytes).unwrap();
            outputs.push(serde_json::json!({"path": name, "size": bytes.len(), "sha256": util::sha256(bytes)}));
        }
        let record = serde_json::json!({
            "schema": "nosblox-port-runtime/v1",
            "package": "bo2rust",
            "rev": self.rev(),
            "outputs": outputs,
        });
        fs::write(
            dir.join("runtime.json"),
            serde_json::to_vec_pretty(&record).unwrap(),
        )
        .unwrap();
    }

    pub fn approve(&self) {
        let port = self.package.port.as_ref().unwrap();
        let record = session::read_runtime(&self.layout(), port).unwrap();
        let store = TrustStore::new(&self.data).unwrap();
        for output in &record.outputs {
            store
                .approve(&session::output_artifact(port, output), true)
                .unwrap();
        }
    }

    pub fn assets(&self) -> PathBuf {
        let dir = self.layout().assets_dir();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("profile.json"), profile_bytes()).unwrap();
        fs::write(dir.join("transform.json"), TRANSFORM).unwrap();
        self.set_ready(&serde_json::to_vec(&ready_doc()).unwrap());
        dir
    }

    pub fn behave(&self, behavior: &str) {
        fs::write(
            self.layout().assets_dir().join("fixture-behavior.txt"),
            behavior,
        )
        .unwrap();
    }

    pub fn set_ready(&self, bytes: &[u8]) {
        fs::write(self.layout().assets_dir().join("fixture-ready.json"), bytes).unwrap();
    }

    /// Runtime built and approved, assets bound, content present.
    pub fn ready_to_launch(prefix: &str) -> Self {
        let setup = Self::new(prefix);
        setup.build();
        setup.approve();
        setup.assets();
        setup
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        // A session that is still running is stopped before its folder is removed.
        let _ = session::stop(&self.package, &self.data);
        for _ in 0..50 {
            if fs::remove_dir_all(&self.root).is_ok() || !self.root.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        eprintln!("leftover fixture folder: {}", self.root.display());
    }
}

pub fn wait_until(what: &str, timeout_ms: u64, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub fn session_files(plan_session_dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(plan_session_dir).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(suffix))
        {
            found.push(path);
        }
    }
    found
}
