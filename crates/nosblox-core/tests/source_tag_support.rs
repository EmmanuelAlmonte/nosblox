//! Local synthetic Git objects only. No keys, signatures, hooks or remotes run.
#![allow(dead_code)]
use nosblox_core::{catalog::Package, ports::runtime, util};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

pub struct Fixture {
    pub root: PathBuf,
    pub git: PathBuf,
    pub repo: PathBuf,
    pub work: PathBuf,
    pub rev: String,
    pub other: String,
}
impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}
impl Fixture {
    pub fn new() -> Self {
        // canonicalize gives a verbatim `\\?\C:\…` path on Windows, which nosblox
        // refuses as a Steam root (INVALID_STEAM_METADATA); the ordinary form names the
        // same folder.
        let root = util::ordinary_child_path(&std::env::temp_dir().canonicalize().unwrap())
            .unwrap()
            .join(format!("nosblox-source-tags-{}", util::unique_id()));
        let repo = root.join("repo");
        let work = root.join("work");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&work).unwrap();
        let mut f = Self {
            git: runtime::find_on_path(if cfg!(windows) { "git.exe" } else { "git" }).unwrap(),
            root,
            repo,
            work,
            rev: String::new(),
            other: String::new(),
        };
        f.run(&["init", "-q"], None);
        let tree = f.run(&["mktree"], Some(b""));
        for message in ["pinned", "another"] {
            let object = format!(
                "tree {tree}\nauthor Fixture <fixture@example.invalid> 1700000000 +0000\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\n\n{message}\n"
            );
            let rev = f.run(
                &["hash-object", "-t", "commit", "-w", "--stdin"],
                Some(object.as_bytes()),
            );
            if message == "pinned" {
                f.rev = rev;
            } else {
                f.other = rev;
            }
        }
        f
    }
    pub fn run(&self, args: &[&str], input: Option<&[u8]>) -> String {
        let mut child = Command::new(&self.git)
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.root.join("no-global-config"))
            .env("GIT_NO_LAZY_FETCH", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = input {
            child.stdin.take().unwrap().write_all(input).unwrap();
        }
        drop(child.stdin.take());
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    pub fn annotated(&self, name: &str, target: &str, armour: &str) -> Vec<u8> {
        self.annotated_type(name, target, "commit", armour)
    }
    pub fn annotated_type(&self, name: &str, target: &str, kind: &str, armour: &str) -> Vec<u8> {
        let object = format!(
            "object {target}\ntype {kind}\ntag {}\ntagger Fixture <fixture@example.invalid> 1700000000 +0000\n\nfixture tag\n{armour}",
            name.strip_prefix("refs/tags/").unwrap()
        );
        let oid = self.run(
            &["hash-object", "-t", "tag", "-w", "--stdin"],
            Some(object.as_bytes()),
        );
        self.run(&["update-ref", name, &oid], None);
        object.into_bytes()
    }
    pub fn read(&self, name: &str) -> nosblox_core::Result<Vec<u8>> {
        runtime::read_tag_object(&self.git, &self.repo, name, &self.rev, &self.work)
    }
    pub fn manifest(&self, tag: Option<&str>) -> Value {
        let mut v: Value =
            serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
        v["port"]["runtime"]["rev"] = self.rev.clone().into();
        if let Some(tag) = tag {
            v["port"]["runtime"]["tag"] = tag.into();
        }
        v
    }
    pub fn package(&self, tag: Option<&str>) -> Package {
        Package::from_value(self.manifest(tag)).unwrap()
    }
    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn seed_runtime(&self, tag: &str) -> PathBuf {
        let package = self.package(Some(tag));
        let dir = runtime::runtime_dir(&self.data(), &package).unwrap();
        let mut outputs = Vec::new();
        for (i, output) in package
            .port
            .as_ref()
            .unwrap()
            .runtime
            .build
            .outputs
            .iter()
            .enumerate()
        {
            let path = dir.join(&output.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let bytes = format!("synthetic output {i}\n");
            fs::write(path, &bytes).unwrap();
            outputs.push(json!({"path": output.path, "size": bytes.len(), "sha256": util::sha256(bytes.as_bytes())}));
        }
        fs::write(dir.join("runtime.json"), serde_json::to_vec(&json!({
            "schema": runtime::SCHEMA, "package": package.id, "rev": self.rev, "outputs": outputs,
        })).unwrap()).unwrap();
        self.save_manifest(Some(tag));
        dir
    }
    pub fn save_manifest(&self, tag: Option<&str>) {
        let dir = self.root.join("catalog/manifests");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("bo2rust.json"),
            serde_json::to_vec(&self.manifest(tag)).unwrap(),
        )
        .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}
