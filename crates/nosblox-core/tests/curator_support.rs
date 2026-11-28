#![allow(dead_code)]
use nosblox_core::{
    curator::{self, Curators, Event, Records},
    hub::Catalog,
    util,
};
use secp256k1::{Keypair, Secp256k1};
use serde_json::{Value, json};
#[path = "test_paths.rs"]
mod test_paths;
use std::{
    fs,
    path::{Path, PathBuf},
};
pub const NOW: u64 = 1795867200;
pub fn key(n: u8) -> Keypair {
    let mut bytes = [0; 32];
    bytes[31] = n;
    Keypair::from_seckey_slice(&Secp256k1::new(), &bytes).unwrap()
}
pub fn signed(n: u8, kind: u16, tags: Vec<Vec<String>>, content: &str, time: u64) -> Event {
    let kp = key(n);
    let mut e = Event {
        id: String::new(),
        pubkey: kp.x_only_public_key().0.to_string(),
        created_at: time as u32,
        kind,
        tags,
        content: content.into(),
        sig: String::new(),
    };
    e.id = e.computed_id();
    let bytes: Vec<_> =
        e.id.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
    e.sig = Secp256k1::new()
        .sign_schnorr_with_aux_rand(&bytes, &kp, &[0; 32])
        .to_string();
    e
}
pub fn tags(label: &str, hash: &str, url: &str) -> Vec<Vec<String>> {
    vec![
        vec!["L".into(), "nosblox.trust".into()],
        vec!["l".into(), label.into(), "nosblox.trust".into()],
        vec!["r".into(), url.into()],
        vec!["x".into(), hash.into()],
    ]
}
pub fn records(events: Vec<Event>) -> Records {
    Records {
        schema: curator::SCHEMA.into(),
        events,
    }
}
pub fn root() -> Curators {
    serde_json::from_value(json!({"schema":curator::ROOT_SCHEMA,"curators":[
    {"pubkey":key(1).x_only_public_key().0.to_string(),"name":"Fixture curator","roles":["curator"],"status":"active","added_on":"2026-11-28","added_by":"Fixture","evidence":"Synthetic test key."},
    {"pubkey":key(2).x_only_public_key().0.to_string(),"name":"Fixture verifier","roles":["verifier"],"status":"active","added_on":"2026-11-28","added_by":"Fixture","evidence":"Synthetic test key."},
    {"pubkey":key(4).x_only_public_key().0.to_string(),"name":"Fixture old curator","roles":["curator"],"status":"retired","added_on":"2026-11-01","added_by":"Fixture","evidence":"Synthetic test key.","retired_on":"2026-11-20","retired_reason":"Rotated."}
]})).unwrap()
}
pub struct Fixture {
    pub base: PathBuf,
    pub catalog: PathBuf,
    pub data: PathBuf,
    pub hash: String,
    pub url: String,
}
impl Fixture {
    pub fn new() -> Self {
        let base = test_paths::temp_root().join(format!("nosblox-curator-{}", util::unique_id()));
        let catalog = base.join("catalog");
        let data = base.join("data");
        fs::create_dir_all(&data).unwrap();
        let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(repo.join("manifests/skycraft.json")).unwrap())
                .unwrap();
        let mut record: Value = serde_json::from_slice(
            &fs::read(repo.join("registry/catalog/skycraft/entry.json")).unwrap(),
        )
        .unwrap();
        for (i, a) in manifest["artifacts"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            a["sha256"] = util::sha256(format!("synthetic artifact {i}").as_bytes()).into();
            a["source_url"] = format!("https://example.test/fixture/{i}.zip").into();
        }
        for r in record["releases"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .filter(|r| r["manifest"].is_string())
        {
            r["artifacts"] = json!(
                manifest["artifacts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| json!({"id":a["id"],"sha256":a["sha256"]}))
                    .collect::<Vec<_>>()
            );
        }
        let f = Self {
            base,
            catalog,
            data,
            hash: manifest["artifacts"][0]["sha256"].as_str().unwrap().into(),
            url: manifest["artifacts"][0]["source_url"]
                .as_str()
                .unwrap()
                .into(),
        };
        f.write("manifests/skycraft.json", &manifest);
        f.write("registry/catalog/skycraft/entry.json", &record);
        f.write(
            "registry/catalog/index.json",
            &json!({"schema":"nosblox-catalog/v1","entries":["skycraft"]}),
        );
        f.write(
            "registry/catalog/curators.json",
            &serde_json::to_value(root()).unwrap(),
        );
        f
    }
    pub fn write(&self, rel: &str, v: &Value) {
        let p = self.catalog.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, serde_json::to_vec(v).unwrap()).unwrap();
    }
    pub fn load(&self) -> Catalog {
        Catalog::load(&self.catalog).unwrap().unwrap()
    }
    pub fn event(&self, label: &str) -> Event {
        let mut t = tags(label, &self.hash, &self.url);
        match label {
            "reviewed" => t.push(vec!["read".into(), "licence".into()]),
            "build-provenance" | "rebuilt-and-matched" => {
                t.push(vec!["repo".into(), "https://example.test/fixture".into()]);
                t.push(vec!["commit".into(), "a".repeat(40)]);
                if label == "build-provenance" {
                    t.push(vec![
                        "workflow".into(),
                        ".github/workflows/build.yml".into(),
                    ]);
                }
            }
            _ => {}
        }
        signed(1, 1985, t, "Dated observation.", NOW)
    }
    pub fn outcome(&self, e: &Event) -> curator::Outcome {
        curator::evaluate(e, 0, std::slice::from_ref(e), Some(&self.load()), NOW)
    }
}
impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}
pub fn resign(e: &Event) -> Event {
    signed(
        1,
        e.kind,
        e.tags.clone(),
        &e.content,
        u64::from(e.created_at),
    )
}
pub fn listing(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    if path.exists() {
        for entry in fs::read_dir(path).unwrap() {
            let p = entry.unwrap().path();
            v.push((
                p.file_name().unwrap().to_str().unwrap().into(),
                fs::read(&p).unwrap_or_default(),
            ));
        }
    }
    v.sort();
    v
}
